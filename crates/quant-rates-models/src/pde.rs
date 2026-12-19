//! 1D LGM / Hull-White 1F Crank-Nicolson PDE pricer for European, Bermudan,
//! and American swaptions, plus piecewise-constant `sigma(t)` bootstrap calibration
//! to a co-terminal European swaption strip.
//!
//! Under the LGM numeraire measure `Q^N`, the deflated option value
//! `V_tilde(t, z) = V(t, z) / N(t, z)` satisfies the pure 1D heat equation:
//!
//!   dV_tilde / d(zeta) + 0.5 * d^2 V_tilde / dz^2 = 0
//!
//! with no drift and no discounting term. Backward induction uses Crank-Nicolson
//! with Rannacher 2-half-step implicit-Euler damping after exercise dates to
//! suppress kink oscillations.

use quant_curves::Curve;
use quant_models::{swaption_bachelier, swaption_black, SwaptionKind};
use quant_surfaces::strp_surface::VolSurfaceForStrp;
use serde::{Deserialize, Serialize};

use crate::lgm::{ExitConvention, LgmModel, SigmaPillar, SwapPeriod, SwapSide};
use crate::RatesError;

/// Exercise style for LGM swaption / cancellable swap valuation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExerciseStyle {
    /// Single exercise at `expiry`.
    European { expiry: f64 },
    /// Discrete exercise on the specified times (in years from valuation date).
    Bermudan { exercise_times: Vec<f64> },
    /// Continuous (fine-grid) exercise on `[start_time, end_time]`.
    American { start_time: f64, end_time: f64 },
}

/// Numerical configuration for the 1D LGM Crank-Nicolson PDE grid.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LgmPdeConfig {
    /// Number of spatial nodes in `z` (forced odd so `z = 0` is an exact grid node).
    pub n_space: usize,
    /// Spatial half-width in standard deviations of `z(T_max)`.
    pub n_std: f64,
    /// Minimum time steps per year (controls resolution of American exercise and diffusion).
    pub steps_per_year: usize,
}

impl Default for LgmPdeConfig {
    fn default() -> Self {
        Self {
            n_space: 161,
            n_std: 6.0,
            steps_per_year: 52,
        }
    }
}

/// Solve tridiagonal system `lower[i]*x[i-1] + main[i]*x[i] + upper[i]*x[i+1] = rhs[i]`
/// via the Thomas algorithm.
fn solve_tridiagonal(lower: &[f64], main: &[f64], upper: &[f64], rhs: &[f64], out: &mut [f64]) {
    let n = main.len();
    debug_assert_eq!(n, rhs.len());
    debug_assert_eq!(n, out.len());
    if n == 0 {
        return;
    }
    if n == 1 {
        out[0] = rhs[0] / main[0];
        return;
    }
    let mut c_prime = vec![0.0; n];
    let mut d_prime = vec![0.0; n];

    c_prime[0] = upper[0] / main[0];
    d_prime[0] = rhs[0] / main[0];

    for i in 1..n {
        let denom = main[i] - lower[i] * c_prime[i - 1];
        c_prime[i] = if i + 1 < n { upper[i] / denom } else { 0.0 };
        d_prime[i] = (rhs[i] - lower[i] * d_prime[i - 1]) / denom;
    }

    out[n - 1] = d_prime[n - 1];
    for i in (0..n - 1).rev() {
        out[i] = d_prime[i] - c_prime[i] * out[i + 1];
    }
}

/// Perform one theta-scheme step (`theta = 1.0` implicit Euler, `theta = 0.5` Crank-Nicolson)
/// for `du/d(zeta) + 0.5 * d^2 u / dz^2 = 0` with linear boundary conditions (`u'' = 0`).
fn diffusion_step(v: &mut [f64], d_zeta: f64, dz: f64, theta: f64, buf: &mut [f64]) {
    if d_zeta <= 1e-16 || v.len() < 3 {
        return;
    }
    let n = v.len();
    let lambda = d_zeta / (2.0 * dz * dz);
    let a_imp = -theta * lambda;
    let b_imp = 1.0 + 2.0 * theta * lambda;
    let c_imp = -theta * lambda;
    let w_exp = (1.0 - theta) * lambda;

    let mut lower = vec![a_imp; n];
    let mut main = vec![b_imp; n];
    let mut upper = vec![c_imp; n];
    let mut rhs = vec![0.0; n];

    // Linear (zero-gamma) boundary conditions at z_min and z_max.
    lower[0] = 0.0;
    main[0] = 1.0;
    upper[0] = 0.0;
    rhs[0] = v[0];

    lower[n - 1] = 0.0;
    main[n - 1] = 1.0;
    upper[n - 1] = 0.0;
    rhs[n - 1] = v[n - 1];

    for j in 1..n - 1 {
        rhs[j] = v[j] + w_exp * (v[j - 1] - 2.0 * v[j] + v[j + 1]);
    }

    solve_tridiagonal(&lower, &main, &upper, &rhs, buf);
    v.copy_from_slice(buf);
}

/// Build an ascending time grid from `0.0` to `t_max` containing all mandatory dates
/// plus uniform intermediate points respecting `steps_per_year`.
fn build_time_grid(t_max: f64, mandatory: &[f64], steps_per_year: usize) -> Vec<f64> {
    let mut pts = vec![0.0, t_max];
    for &t in mandatory {
        if t > 1e-12 && t < t_max - 1e-12 {
            pts.push(t);
        }
    }
    let n_uniform = ((t_max * steps_per_year.max(4) as f64).ceil() as usize).max(4);
    for k in 1..n_uniform {
        pts.push(t_max * (k as f64) / (n_uniform as f64));
    }
    pts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut deduped = Vec::with_capacity(pts.len());
    for t in pts {
        if deduped
            .last()
            .is_none_or(|&prev: &f64| (t - prev).abs() > 1e-9)
        {
            deduped.push(t);
        }
    }
    deduped
}

/// Price a European, Bermudan, or American swaption via 1D LGM Crank-Nicolson PDE (single-curve).
///
/// The option holder has the right to enter a swap on the remaining periods of `schedule`
/// with fixed rate `strike` and direction `side`.
#[allow(clippy::too_many_arguments)]
pub fn price_swaption_pde<C: Curve>(
    model: &LgmModel,
    curve: &C,
    notional: f64,
    strike: f64,
    side: SwapSide,
    schedule: &[SwapPeriod],
    exercise: &ExerciseStyle,
    exit_convention: ExitConvention,
    config: LgmPdeConfig,
) -> Result<f64, RatesError> {
    price_swaption_pde_dual_curve(
        model,
        curve,
        curve,
        notional,
        strike,
        side,
        schedule,
        exercise,
        exit_convention,
        config,
    )
}

/// Price a European, Bermudan, or American swaption via 1D LGM Crank-Nicolson PDE
/// with separate `discount_curve` (e.g. RUONIA OIS) and `projection_curve` (e.g. KEYRATE IRS).
#[allow(clippy::too_many_arguments)]
pub fn price_swaption_pde_dual_curve<Cd: Curve, Cf: Curve>(
    model: &LgmModel,
    discount_curve: &Cd,
    projection_curve: &Cf,
    notional: f64,
    strike: f64,
    side: SwapSide,
    schedule: &[SwapPeriod],
    exercise: &ExerciseStyle,
    exit_convention: ExitConvention,
    config: LgmPdeConfig,
) -> Result<f64, RatesError> {
    price_swaption_pde_full(
        model,
        discount_curve,
        projection_curve,
        notional,
        strike,
        0.0,
        side,
        schedule,
        schedule,
        exercise,
        exit_convention,
        0.0,
        0.0,
        config,
    )
}

/// Full 1D LGM Crank-Nicolson PDE pricer supporting asymmetric `fixed_schedule` vs. `float_schedule`,
/// `float_spread` (decimal), `notice_lag_years` (decision at `t`, effective termination at `t + notice_lag`),
/// and `termination_fee` (currency units paid on exercise; `0.0` = zero-MtM exit).
#[allow(clippy::too_many_arguments)]
pub fn price_swaption_pde_full<Cd: Curve, Cf: Curve>(
    model: &LgmModel,
    discount_curve: &Cd,
    projection_curve: &Cf,
    notional: f64,
    strike: f64,
    float_spread: f64,
    side: SwapSide,
    fixed_schedule: &[SwapPeriod],
    float_schedule: &[SwapPeriod],
    exercise: &ExerciseStyle,
    exit_convention: ExitConvention,
    notice_lag_years: f64,
    termination_fee: f64,
    config: LgmPdeConfig,
) -> Result<f64, RatesError> {
    if (fixed_schedule.is_empty() && float_schedule.is_empty()) || notional <= 0.0 {
        return Ok(0.0);
    }
    let notice_lag = notice_lag_years.max(0.0);
    let fee = termination_fee.max(0.0);

    let eval_deflated_intrinsic = |t_decision: f64, z: f64| -> f64 {
        let t_eff = t_decision + notice_lag;
        let swap_pv = model.swap_pv_legs(
            discount_curve,
            projection_curve,
            t_decision,
            t_eff,
            z,
            notional,
            strike,
            float_spread,
            side,
            fixed_schedule,
            float_schedule,
            exit_convention,
        );
        let fee_pv = if fee > 0.0 {
            fee * model.zcb(discount_curve, t_decision, t_eff, z)
        } else {
            0.0
        };
        let net = (swap_pv - fee_pv).max(0.0);
        net / model.numeraire(discount_curve, t_decision, z)
    };

    // Determine terminal exercise time and mandatory grid dates.
    let (t_max, mandatory): (f64, Vec<f64>) = match exercise {
        ExerciseStyle::European { expiry } => {
            if *expiry <= 0.0 {
                return Ok(eval_deflated_intrinsic(0.0, 0.0));
            }
            (*expiry, vec![*expiry])
        }
        ExerciseStyle::Bermudan { exercise_times } => {
            let mut valid: Vec<f64> = exercise_times
                .iter()
                .copied()
                .filter(|&t| t >= 0.0)
                .collect();
            if valid.is_empty() {
                return Ok(0.0);
            }
            valid.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let last = *valid.last().unwrap();
            if last <= 0.0 {
                return Ok(eval_deflated_intrinsic(0.0, 0.0));
            }
            (last, valid)
        }
        ExerciseStyle::American {
            start_time,
            end_time,
        } => {
            let t_end = end_time.max(0.0);
            if t_end <= 0.0 || *start_time > t_end {
                return Ok(0.0);
            }
            let mut mand = vec![*start_time, t_end];
            for p in fixed_schedule.iter().chain(float_schedule.iter()) {
                if p.start > 0.0 && p.start < t_end {
                    mand.push(p.start);
                }
                if p.pay > 0.0 && p.pay < t_end {
                    mand.push(p.pay);
                }
            }
            (t_end, mand)
        }
    };

    let zeta_max = model.zeta(t_max);
    if zeta_max <= 1e-16 {
        let grid = build_time_grid(t_max, &mandatory, config.steps_per_year);
        let mut best = 0.0_f64;
        for &t in &grid {
            if is_exercise_time(t, exercise) {
                best = best.max(eval_deflated_intrinsic(t, 0.0));
            }
        }
        return Ok(best);
    }

    let n_space = if config.n_space < 11 {
        11
    } else if config.n_space % 2 == 0 {
        config.n_space + 1
    } else {
        config.n_space
    };
    let z_max = config.n_std.max(3.0) * zeta_max.sqrt();
    let dz = 2.0 * z_max / (n_space - 1) as f64;
    let z_grid: Vec<f64> = (0..n_space).map(|j| -z_max + j as f64 * dz).collect();

    let time_grid = build_time_grid(t_max, &mandatory, config.steps_per_year);
    let n_t = time_grid.len();

    let mut v = vec![0.0; n_space];
    if is_exercise_time(time_grid[n_t - 1], exercise) {
        for (j, &z) in z_grid.iter().enumerate() {
            v[j] = eval_deflated_intrinsic(time_grid[n_t - 1], z);
        }
    }

    let mut buf = vec![0.0; n_space];
    let mut rannacher_steps_left = 2usize;

    for k in (0..n_t - 1).rev() {
        let t_curr = time_grid[k];
        let t_next = time_grid[k + 1];
        let d_zeta = (model.zeta(t_next) - model.zeta(t_curr)).max(0.0);

        if rannacher_steps_left > 0 {
            diffusion_step(&mut v, 0.5 * d_zeta, dz, 1.0, &mut buf);
            diffusion_step(&mut v, 0.5 * d_zeta, dz, 1.0, &mut buf);
            rannacher_steps_left -= 1;
        } else {
            diffusion_step(&mut v, d_zeta, dz, 0.5, &mut buf);
        }

        if is_exercise_time(t_curr, exercise) {
            let mut exercised_any = false;
            for (j, &z) in z_grid.iter().enumerate() {
                let intr = eval_deflated_intrinsic(t_curr, z);
                if intr > v[j] {
                    v[j] = intr;
                    exercised_any = true;
                }
            }
            if exercised_any && matches!(exercise, ExerciseStyle::Bermudan { .. }) {
                rannacher_steps_left = 1;
            }
        }
    }

    let center = (n_space - 1) / 2;
    Ok(v[center].max(0.0))
}

fn is_exercise_time(t: f64, exercise: &ExerciseStyle) -> bool {
    match exercise {
        ExerciseStyle::European { expiry } => (t - *expiry).abs() <= 1e-8,
        ExerciseStyle::Bermudan { exercise_times } => {
            exercise_times.iter().any(|&ex| (t - ex).abs() <= 1e-8)
        }
        ExerciseStyle::American {
            start_time,
            end_time,
        } => t >= *start_time - 1e-8 && t <= *end_time + 1e-8,
    }
}

/// Market quote for a single co-terminal European swaption used to bootstrap `sigma(t)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoterminalSwaptionQuote {
    /// Option expiry in years.
    pub expiry: f64,
    /// Swaption strike rate (if `None`, forward ATM par swap rate is used).
    pub strike: Option<f64>,
    /// Payer or Receiver.
    pub side: SwapSide,
    /// Target European swaption price per unit notional (i.e. notional = 1.0).
    pub target_price: f64,
}

impl CoterminalSwaptionQuote {
    /// Build a co-terminal swaption quote from a Black-76 lognormal implied volatility.
    pub fn from_black_vol<C: Curve>(
        curve: &C,
        schedule: &[SwapPeriod],
        expiry: f64,
        strike: Option<f64>,
        side: SwapSide,
        black_vol: f64,
    ) -> Result<Self, RatesError> {
        let (fwd, annuity) = LgmModel::forward_par_swap_rate(curve, expiry, schedule);
        let k = strike.unwrap_or(fwd);
        let kind = match side {
            SwapSide::Payer => SwaptionKind::Payer,
            SwapSide::Receiver => SwaptionKind::Receiver,
        };
        let price = swaption_black(kind, fwd, k, annuity, black_vol, expiry)
            .map_err(|e| RatesError::InvalidInput(e.to_string()))?;
        Ok(Self {
            expiry,
            strike: Some(k),
            side,
            target_price: price,
        })
    }

    /// Build a co-terminal swaption quote from a Bachelier normal implied volatility.
    pub fn from_bachelier_vol<C: Curve>(
        curve: &C,
        schedule: &[SwapPeriod],
        expiry: f64,
        strike: Option<f64>,
        side: SwapSide,
        normal_vol: f64,
    ) -> Result<Self, RatesError> {
        let (fwd, annuity) = LgmModel::forward_par_swap_rate(curve, expiry, schedule);
        let k = strike.unwrap_or(fwd);
        let kind = match side {
            SwapSide::Payer => SwaptionKind::Payer,
            SwapSide::Receiver => SwaptionKind::Receiver,
        };
        let price = swaption_bachelier(kind, fwd, k, annuity, normal_vol, expiry)
            .map_err(|e| RatesError::InvalidInput(e.to_string()))?;
        Ok(Self {
            expiry,
            strike: Some(k),
            side,
            target_price: price,
        })
    }
}

/// Bootstrap a piecewise-constant `sigma(t)` LGM / HW1F model to a strip of
/// co-terminal European swaptions using exact Jamshidian pricing.
///
/// Quotes are sorted ascending by `expiry` and calibrated sequentially:
/// `sigma_k` on `(T_{k-1}, T_k]` is solved via bisection so that the model
/// reprices quote `k` to `< 1e-10` per unit notional.
pub fn calibrate_coterminal_swaptions<C: Curve>(
    curve: &C,
    mean_reversion: f64,
    schedule: &[SwapPeriod],
    quotes: &[CoterminalSwaptionQuote],
) -> Result<LgmModel, RatesError> {
    if !mean_reversion.is_finite() || mean_reversion < 0.0 {
        return Err(RatesError::BadMeanReversion);
    }
    if quotes.is_empty() {
        return Err(RatesError::InvalidInput(
            "at least one co-terminal swaption quote is required".into(),
        ));
    }

    let mut sorted = quotes.to_vec();
    sorted.sort_by(|a, b| {
        a.expiry
            .partial_cmp(&b.expiry)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut pillars: Vec<SigmaPillar> = Vec::with_capacity(sorted.len());

    for q in &sorted {
        if q.expiry <= 0.0 {
            return Err(RatesError::InvalidInput(
                "calibration swaption expiry must be > 0".into(),
            ));
        }
        let (fwd, _) = LgmModel::forward_par_swap_rate(curve, q.expiry, schedule);
        let strike = q.strike.unwrap_or(fwd);

        let eval_price = |sigma_k: f64| -> Result<f64, RatesError> {
            let mut trial = pillars.clone();
            trial.push(SigmaPillar {
                end_time: q.expiry,
                sigma: sigma_k,
            });
            let model = LgmModel::piecewise(mean_reversion, trial)?;
            model.european_swaption_jamshidian(curve, q.expiry, 1.0, strike, q.side, schedule)
        };

        let p_low = eval_price(1e-7)?;
        if q.target_price <= p_low + 1e-12 {
            // Prior cumulative variance already reaches or exceeds target price:
            // clamp this segment's incremental vol to floor (prevents negative variance).
            pillars.push(SigmaPillar {
                end_time: q.expiry,
                sigma: 1e-7,
            });
            continue;
        }

        let mut lo = 1e-7_f64;
        let mut hi = 0.05_f64;
        while eval_price(hi)? < q.target_price && hi < 5.0 {
            hi *= 2.0;
        }
        if eval_price(hi)? < q.target_price {
            return Err(RatesError::CalibrationFailed(format!(
                "could not bracket target price {} at expiry {}",
                q.target_price, q.expiry
            )));
        }

        let mut sigma_star = 0.5 * (lo + hi);
        for _ in 0..80 {
            sigma_star = 0.5 * (lo + hi);
            let p_mid = eval_price(sigma_star)?;
            if (p_mid - q.target_price).abs() < 1e-12 || (hi - lo) < 1e-11 {
                break;
            }
            if p_mid < q.target_price {
                lo = sigma_star;
            } else {
                hi = sigma_star;
            }
        }

        pillars.push(SigmaPillar {
            end_time: q.expiry,
            sigma: sigma_star,
        });
    }

    LgmModel::piecewise(mean_reversion, pillars)
}

/// Volatility quoting convention for caplet / cap-floor smile calibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CapletVolConvention {
    /// Black-76 lognormal implied volatility (standard for `VolSurfaceForStrp` SABR/SVI/Parametric).
    #[default]
    Black76,
    /// Bachelier normal implied volatility.
    Bachelier,
}

/// Market quote for a single caplet on `[start, end]` used to bootstrap `sigma(t)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CapletQuote {
    /// Caplet fixing / expiry time in years (`> 0`).
    pub start: f64,
    /// Caplet accrual end / payment time in years (`> start`).
    pub end: f64,
    /// Accrual fraction `tau`.
    pub accrual: f64,
    /// Caplet strike rate (if `None`, ATM forward rate on `[start, end]` is used).
    pub strike: Option<f64>,
    /// Target caplet price per unit notional.
    pub target_price: f64,
}

impl CapletQuote {
    /// Build a caplet quote from a Black-76 lognormal implied volatility (single- or dual-curve).
    pub fn from_black_vol<Cd: Curve, Cf: Curve>(
        discount_curve: &Cd,
        projection_curve: &Cf,
        start: f64,
        end: f64,
        accrual: f64,
        strike: Option<f64>,
        black_vol: f64,
    ) -> Result<Self, RatesError> {
        let pf_s = projection_curve.discount_factor(start);
        let pf_e = projection_curve.discount_factor(end);
        let fwd = (pf_s / pf_e - 1.0) / accrual.max(1e-12);
        let k = strike.unwrap_or(fwd);
        let df_pay = discount_curve.discount_factor(end);
        let price = swaption_black(
            SwaptionKind::Payer,
            fwd,
            k,
            accrual * df_pay,
            black_vol,
            start,
        )
        .map_err(|e| RatesError::InvalidInput(e.to_string()))?;
        Ok(Self {
            start,
            end,
            accrual,
            strike: Some(k),
            target_price: price,
        })
    }

    /// Build a caplet quote from a Bachelier normal implied volatility (single- or dual-curve).
    pub fn from_bachelier_vol<Cd: Curve, Cf: Curve>(
        discount_curve: &Cd,
        projection_curve: &Cf,
        start: f64,
        end: f64,
        accrual: f64,
        strike: Option<f64>,
        normal_vol: f64,
    ) -> Result<Self, RatesError> {
        let pf_s = projection_curve.discount_factor(start);
        let pf_e = projection_curve.discount_factor(end);
        let fwd = (pf_s / pf_e - 1.0) / accrual.max(1e-12);
        let k = strike.unwrap_or(fwd);
        let df_pay = discount_curve.discount_factor(end);
        let price = swaption_bachelier(
            SwaptionKind::Payer,
            fwd,
            k,
            accrual * df_pay,
            normal_vol,
            start,
        )
        .map_err(|e| RatesError::InvalidInput(e.to_string()))?;
        Ok(Self {
            start,
            end,
            accrual,
            strike: Some(k),
            target_price: price,
        })
    }
}

/// Bootstrap a piecewise-constant `sigma(t)` LGM/HW1F model to a strip of caplets
/// using exact closed-form LGM caplet pricing (single- or dual-curve).
pub fn calibrate_caplets<Cd: Curve, Cf: Curve>(
    discount_curve: &Cd,
    projection_curve: &Cf,
    mean_reversion: f64,
    quotes: &[CapletQuote],
) -> Result<LgmModel, RatesError> {
    if !mean_reversion.is_finite() || mean_reversion < 0.0 {
        return Err(RatesError::BadMeanReversion);
    }
    if quotes.is_empty() {
        return Err(RatesError::InvalidInput(
            "at least one caplet quote is required".into(),
        ));
    }

    let mut sorted = quotes.to_vec();
    sorted.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut pillars: Vec<SigmaPillar> = Vec::with_capacity(sorted.len());

    for q in &sorted {
        if q.start <= 0.0 || q.end <= q.start || q.accrual <= 0.0 {
            return Err(RatesError::InvalidInput(format!(
                "invalid caplet period [{}, {}] accrual={}",
                q.start, q.end, q.accrual
            )));
        }
        let pf_s = projection_curve.discount_factor(q.start);
        let pf_e = projection_curve.discount_factor(q.end);
        let fwd = (pf_s / pf_e - 1.0) / q.accrual;
        let strike = q.strike.unwrap_or(fwd);

        let eval_price = |sigma_k: f64| -> Result<f64, RatesError> {
            let mut trial = pillars.clone();
            trial.push(SigmaPillar {
                end_time: q.start,
                sigma: sigma_k,
            });
            let model = LgmModel::piecewise(mean_reversion, trial)?;
            Ok(model.caplet_price(
                discount_curve,
                projection_curve,
                q.start,
                q.end,
                q.accrual,
                strike,
            ))
        };

        let p_low = eval_price(1e-7)?;
        if q.target_price <= p_low + 1e-13 {
            pillars.push(SigmaPillar {
                end_time: q.start,
                sigma: 1e-7,
            });
            continue;
        }

        let mut lo = 1e-7_f64;
        let mut hi = 0.05_f64;
        while eval_price(hi)? < q.target_price && hi < 5.0 {
            hi *= 2.0;
        }
        if eval_price(hi)? < q.target_price {
            return Err(RatesError::CalibrationFailed(format!(
                "could not bracket caplet target price {} at start {}",
                q.target_price, q.start
            )));
        }

        let mut sigma_star = 0.5 * (lo + hi);
        for _ in 0..80 {
            sigma_star = 0.5 * (lo + hi);
            let p_mid = eval_price(sigma_star)?;
            if (p_mid - q.target_price).abs() < 1e-13 || (hi - lo) < 1e-11 {
                break;
            }
            if p_mid < q.target_price {
                lo = sigma_star;
            } else {
                hi = sigma_star;
            }
        }

        pillars.push(SigmaPillar {
            end_time: q.start,
            sigma: sigma_star,
        });
    }

    LgmModel::piecewise(mean_reversion, pillars)
}

/// Calibrate a piecewise-constant `sigma(t)` LGM/HW1F model directly from a `curves.*`
/// cap/floor volatility surface (`VolSurfaceForStrp` — e.g. `SabrSlices`, `ShiftedSabrSlices`,
/// `Parametric`, `SviSlices`, `Ssvi`, `Flat`) along the swap's schedule and IRS curves.
///
/// Evaluates the smile at `strike` (or ATM forward rate if `strike` is `None`) for every
/// caplet period in `schedule` with `period.start > 0`.
#[allow(clippy::too_many_arguments)]
pub fn calibrate_from_capfloor_surface<Cd: Curve, Cf: Curve>(
    discount_curve: &Cd,
    projection_curve: &Cf,
    mean_reversion: f64,
    schedule: &[SwapPeriod],
    surface: &VolSurfaceForStrp,
    vol_convention: CapletVolConvention,
    strike: Option<f64>,
) -> Result<LgmModel, RatesError> {
    let mut quotes = Vec::new();
    for p in schedule {
        if p.start <= 1e-9 || p.end <= p.start || p.accrual <= 0.0 {
            continue;
        }
        let pf_s = projection_curve.discount_factor(p.start);
        let pf_e = projection_curve.discount_factor(p.end);
        let fwd = (pf_s / pf_e - 1.0) / p.accrual;
        let k = strike.unwrap_or(fwd);
        let moneyness = if fwd.abs() > 1e-9 {
            (k / fwd).max(1e-6)
        } else {
            1.0
        };
        let vol = surface.vol_at_moneyness(moneyness, p.start, fwd.max(1e-6));
        let quote = match vol_convention {
            CapletVolConvention::Black76 => CapletQuote::from_black_vol(
                discount_curve,
                projection_curve,
                p.start,
                p.end,
                p.accrual,
                Some(k),
                vol,
            )?,
            CapletVolConvention::Bachelier => CapletQuote::from_bachelier_vol(
                discount_curve,
                projection_curve,
                p.start,
                p.end,
                p.accrual,
                Some(k),
                vol,
            )?,
        };
        quotes.push(quote);
    }

    calibrate_caplets(discount_curve, projection_curve, mean_reversion, &quotes)
}
