//! quant-rates-models: P3-QUANT-001 / 002 / 003.
//!
//! Term-structure short-rate models + derivative pricers built on top:
//!
//! * Hull-White one-factor (mean-reverting Ornstein-Uhlenbeck).
//!   Analytic zero-coupon bond prices and an MC simulator.
//! * CMS (constant-maturity swap) pricer with convexity adjustment.
//! * Range-accrual pricer via MC path counting.
//! * Bermudan option pricer via Longstaff-Schwartz (LSM) regression.
//!
//! Kept deliberately simple: this is the analytical baseline that
//! calibration + sanity tests rest on. Full G2++ / LMM live in
//! sibling `quant-pde` / `quant-mc` crates.

#![forbid(unsafe_code)]

pub mod bermudan;
pub mod cancellable_swap;
pub mod g2pp;
pub mod lgm;
pub mod pde;

pub use g2pp::G2pp;

pub use cancellable_swap::{
    CancellableParRateResult, CancellableSmileParRateResult, CancellableSwap,
    CancellableSwapConventions, CancellableSwapResult, GeneratedCancellableSchedule,
};
pub use lgm::{ExitConvention, LgmModel, SigmaPillar, SwapPeriod, SwapSide};
pub use pde::{
    calibrate_caplets, calibrate_coterminal_swaptions, calibrate_from_capfloor_surface,
    price_swaption_pde, price_swaption_pde_dual_curve, price_swaption_pde_full, CapletQuote,
    CapletVolConvention, CoterminalSwaptionQuote, ExerciseStyle, LgmPdeConfig,
};

use quant_curves::Curve;
use rand::SeedableRng;
use rand_distr::Distribution;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RatesError {
    #[error("mean reversion must be strictly positive")]
    BadMeanReversion,
    #[error("time grid must be ascending and non-empty")]
    BadGrid,
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("calibration failed: {0}")]
    CalibrationFailed(String),
}

/// Hull-White 1-factor (HW1F). dr = (θ(t) − a·r) dt + σ dW.
/// `a` is mean reversion; `sigma` is the short-rate vol.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HullWhite1F {
    pub a: f64,
    pub sigma: f64,
}

impl HullWhite1F {
    pub fn new(a: f64, sigma: f64) -> Result<Self, RatesError> {
        if a <= 0.0 {
            return Err(RatesError::BadMeanReversion);
        }
        Ok(Self { a, sigma })
    }

    /// B(t,T) helper: (1 − e^(−a(T−t))) / a.
    pub fn b(&self, t: f64, t_big: f64) -> f64 {
        let dt = (t_big - t).max(0.0);
        (1.0 - (-self.a * dt).exp()) / self.a
    }

    /// Variance of the short rate from t₀ to t under HW1F.
    pub fn short_rate_variance(&self, t0: f64, t: f64) -> f64 {
        let dt = (t - t0).max(0.0);
        self.sigma * self.sigma * (1.0 - (-2.0 * self.a * dt).exp()) / (2.0 * self.a)
    }

    /// Analytic zero-coupon bond price `P(t, T)` at `x_t = 0` given a `today`
    /// discount curve, under exact Hull-White drift fitting (Brigo & Mercurio eq. 3.39).
    pub fn zcb<C: Curve>(&self, curve: &C, t: f64, t_big: f64) -> f64 {
        self.zcb_given_x(curve, t, t_big, 0.0)
    }

    /// Convert to the exact curve-fitted `LgmModel` (G1++) parameterization.
    pub fn to_lgm(&self) -> LgmModel {
        LgmModel {
            mean_reversion: self.a,
            sigma_pillars: vec![SigmaPillar {
                end_time: f64::INFINITY,
                sigma: self.sigma,
            }],
        }
    }

    /// Exact curve-fitted zero-coupon bond price `P(t, T; x_t)` given the zero-mean
    /// Hull-White state factor `x_t` (where `r_t = f(0, t) + x_t + phi(t)`).
    pub fn zcb_given_x<C: Curve>(&self, curve: &C, t: f64, t_big: f64, x_t: f64) -> f64 {
        self.to_lgm().zcb_given_x(curve, t, t_big, x_t)
    }

    /// Instantaneous forward rate `f(0, t)` via centered finite difference on `-ln P(0, t)`.
    pub fn inst_forward<C: Curve>(&self, curve: &C, t: f64) -> f64 {
        let eps = 1e-4;
        let t1 = (t - eps).max(0.0);
        let t2 = t + eps;
        let p1 = curve.discount_factor(t1).max(1e-30);
        let p2 = curve.discount_factor(t2).max(1e-30);
        -(p2.ln() - p1.ln()) / (t2 - t1)
    }

    /// Deterministic Hull-White shift `phi(t) = (sigma^2 / (2 a^2)) * (1 - e^{-a t})^2`.
    pub fn phi(&self, t: f64) -> f64 {
        let e = 1.0 - (-self.a * t.max(0.0)).exp();
        0.5 * (self.sigma / self.a).powi(2) * e * e
    }

    /// Simulate `n_paths` exact zero-mean OU state paths `x_t` on `grid`.
    pub fn simulate_state(
        &self,
        grid: &[f64],
        n_paths: usize,
        seed: u64,
    ) -> Result<Vec<Vec<f64>>, RatesError> {
        if grid.is_empty() {
            return Err(RatesError::BadGrid);
        }
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let normal = rand_distr::Normal::new(0.0, 1.0).unwrap();
        let mut paths = vec![vec![0.0; grid.len()]; n_paths];
        for path in paths.iter_mut() {
            path[0] = 0.0;
            for i in 1..grid.len() {
                let dt = (grid[i] - grid[i - 1]).max(0.0);
                let decay = (-self.a * dt).exp();
                let std_dev = self.short_rate_variance(0.0, dt).sqrt();
                let z: f64 = normal.sample(&mut rng);
                path[i] = path[i - 1] * decay + std_dev * z;
            }
        }
        Ok(paths)
    }

    /// Simulate `n_paths` curve-fitted short-rate paths `r_t = f(0, t) + phi(t) + x_t`
    /// on the supplied time grid using exact Gaussian OU transitions.
    pub fn simulate<C: Curve>(
        &self,
        curve: &C,
        grid: &[f64],
        n_paths: usize,
        seed: u64,
    ) -> Result<Vec<Vec<f64>>, RatesError> {
        let mut paths = self.simulate_state(grid, n_paths, seed)?;
        let shifts: Vec<f64> = grid
            .iter()
            .map(|&t| self.inst_forward(curve, t) + self.phi(t))
            .collect();
        for path in paths.iter_mut() {
            for (i, val) in path.iter_mut().enumerate() {
                *val += shifts[i];
            }
        }
        Ok(paths)
    }
}

/// Convexity-adjusted CMS rate (P3-QUANT-002). Uses the natural
/// terminal measure adjustment `y(1 + ν²·y·d·T)` where ν is the
/// swap-rate vol, d is duration of the annuity, T is tenor.
pub fn cms_adjusted_rate(
    swap_rate: f64,
    swap_vol: f64,
    annuity_duration: f64,
    tenor_years: f64,
) -> f64 {
    swap_rate * (1.0 + swap_vol * swap_vol * swap_rate * annuity_duration * tenor_years)
}

/// Range-accrual coupon: coupon fires only on days where the
/// reference rate is inside `[lower, upper]`. P3-QUANT-002.
///
/// `rates` is a daily sample across the accrual window.
pub fn range_accrual_coupon(
    notional: f64,
    coupon_rate: f64,
    rates: &[f64],
    lower: f64,
    upper: f64,
) -> f64 {
    let hits = rates.iter().filter(|&&r| r >= lower && r <= upper).count();
    if rates.is_empty() {
        return 0.0;
    }
    notional * coupon_rate * (hits as f64 / rates.len() as f64)
}

/// Longstaff-Schwartz for American / Bermudan options (P3-QUANT-003).
/// Takes a Vec of paths on a time grid, an intrinsic-value callback,
/// and a discount callback. Runs backwards regression on polynomial
/// basis (1, x, x²).
pub fn lsm_price(
    paths: &[Vec<f64>],
    intrinsic: impl Fn(f64, f64) -> f64,     // (t, s) → payoff
    discount_step: impl Fn(f64, f64) -> f64, // (t_prev, t_curr) → DF
    grid: &[f64],
) -> f64 {
    if paths.is_empty() || grid.is_empty() {
        return 0.0;
    }
    let n_paths = paths.len();
    let n_steps = grid.len();
    let mut cashflow = vec![0.0; n_paths];
    let mut cf_time = vec![grid[n_steps - 1]; n_paths];
    // Terminal payoff.
    for (i, p) in paths.iter().enumerate() {
        let s = p[n_steps - 1];
        cashflow[i] = intrinsic(grid[n_steps - 1], s);
    }
    // Backwards induction.
    for step in (1..n_steps - 1).rev() {
        let t = grid[step];
        // In-the-money filter.
        let itm_idx: Vec<usize> = (0..n_paths)
            .filter(|&i| intrinsic(t, paths[i][step]) > 0.0)
            .collect();
        if itm_idx.len() < 3 {
            continue;
        }
        // Discount each ITM path's future cashflow back to t.
        let y: Vec<f64> = itm_idx
            .iter()
            .map(|&i| cashflow[i] * discount_step(t, cf_time[i]))
            .collect();
        let x: Vec<f64> = itm_idx.iter().map(|&i| paths[i][step]).collect();
        let (a0, a1, a2) = poly_regress(&x, &y);
        for (&i, &s) in itm_idx.iter().zip(x.iter()) {
            let cont = a0 + a1 * s + a2 * s * s;
            let exer = intrinsic(t, s);
            if exer >= cont {
                cashflow[i] = exer;
                cf_time[i] = t;
            }
        }
    }
    // Discount each path's final cashflow to t=0.
    let pv: f64 = (0..n_paths)
        .map(|i| cashflow[i] * discount_step(grid[0], cf_time[i]))
        .sum::<f64>()
        / n_paths as f64;
    pv
}

/// Second-order least-squares: fit y = a0 + a1·x + a2·x² via normal
/// equations. Degenerate cases (singular normal matrix) return zeros.
fn poly_regress(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    if x.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let n = x.len() as f64;
    let sx: f64 = x.iter().sum();
    let sx2: f64 = x.iter().map(|v| v * v).sum();
    let sx3: f64 = x.iter().map(|v| v * v * v).sum();
    let sx4: f64 = x.iter().map(|v| v * v * v * v).sum();
    let sy: f64 = y.iter().sum();
    let sxy: f64 = x.iter().zip(y).map(|(v, u)| v * u).sum();
    let sx2y: f64 = x.iter().zip(y).map(|(v, u)| v * v * u).sum();
    // 3×3 linear solve via Cramer's rule.
    let d =
        n * (sx2 * sx4 - sx3 * sx3) - sx * (sx * sx4 - sx2 * sx3) + sx2 * (sx * sx3 - sx2 * sx2);
    if d.abs() < 1e-18 {
        return (sy / n, 0.0, 0.0);
    }
    let da0 = sy * (sx2 * sx4 - sx3 * sx3) - sx * (sxy * sx4 - sx3 * sx2y)
        + sx2 * (sxy * sx3 - sx2 * sx2y);
    let da1 =
        n * (sxy * sx4 - sx3 * sx2y) - sy * (sx * sx4 - sx2 * sx3) + sx2 * (sx * sx2y - sxy * sx2);
    let da2 =
        n * (sx2 * sx2y - sxy * sx3) - sx * (sx * sx2y - sxy * sx2) + sy * (sx * sx3 - sx2 * sx2);
    (da0 / d, da1 / d, da2 / d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::FlatCurve;

    #[test]
    fn b_at_t_equal_cap_t_is_zero() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        assert!((hw.b(1.0, 1.0)).abs() < 1e-12);
    }

    #[test]
    fn hw_zcb_at_maturity_is_one() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        let c = FlatCurve::new(0.04);
        assert!((hw.zcb(&c, 1.0, 1.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn hw_simulate_returns_paths_on_grid() {
        let hw = HullWhite1F::new(0.05, 0.005).unwrap();
        let c = FlatCurve::new(0.04);
        let paths = hw.simulate(&c, &[0.0, 0.25, 0.5, 1.0], 50, 42).unwrap();
        assert_eq!(paths.len(), 50);
        for p in paths {
            assert_eq!(p.len(), 4);
        }
    }

    #[test]
    fn cms_adjustment_is_monotone_in_vol() {
        let a = cms_adjusted_rate(0.04, 0.1, 5.0, 10.0);
        let b = cms_adjusted_rate(0.04, 0.2, 5.0, 10.0);
        assert!(b > a);
    }

    #[test]
    fn range_accrual_handles_endpoints() {
        let rates = [0.01, 0.02, 0.03, 0.04, 0.05];
        let c = range_accrual_coupon(1000.0, 0.06, &rates, 0.02, 0.04);
        // 3/5 days inside → 0.6 * 1000 * 0.06 = 36
        assert!((c - 36.0).abs() < 1e-9);
    }

    #[test]
    fn lsm_reproduces_european_when_no_early_exercise() {
        // A two-step model: terminal payoff matches European vanilla.
        let paths = vec![
            vec![100.0, 110.0, 120.0],
            vec![100.0, 105.0, 108.0],
            vec![100.0, 95.0, 90.0],
            vec![100.0, 102.0, 104.0],
        ];
        let pv = lsm_price(
            &paths,
            |_t, s| (s - 100.0).max(0.0), // call payoff
            |_a, _b| 1.0,                 // no discounting
            &[0.0, 0.5, 1.0],
        );
        // Mean payoff = (20 + 8 + 0 + 4) / 4 = 8
        assert!((pv - 8.0).abs() < 1e-9);
    }

    #[test]
    fn lgm_zcb_matches_initial_curve_exactly() {
        let curve = quant_curves::ZeroCurve::new(
            vec![0.5, 1.0, 2.0, 5.0, 10.0],
            vec![0.04, 0.045, 0.05, 0.055, 0.06],
        )
        .unwrap();
        let lgm = LgmModel::constant(0.05, 0.012).unwrap();
        for &t in &[0.25, 1.0, 3.0, 7.5, 10.0] {
            let p_lgm = lgm.zcb(&curve, 0.0, t, 0.0);
            let p_mkt = curve.discount_factor(t);
            assert!(
                (p_lgm - p_mkt).abs() < 1e-14,
                "t={t}: p_lgm={p_lgm} vs p_mkt={p_mkt}"
            );
        }
    }

    #[test]
    fn jamshidian_put_call_parity_holds_exactly() {
        let curve = quant_curves::ZeroCurve::new(
            vec![0.5, 1.0, 2.0, 5.0, 10.0],
            vec![0.04, 0.045, 0.05, 0.055, 0.06],
        )
        .unwrap();
        let lgm = LgmModel::constant(0.03, 0.01).unwrap();
        let schedule = SwapPeriod::regular_schedule(1.0, 5.0, 2);
        let strike = 0.052;
        let notional = 1_000_000.0;

        let payer = lgm
            .european_swaption_jamshidian(&curve, 1.0, notional, strike, SwapSide::Payer, &schedule)
            .unwrap();
        let receiver = lgm
            .european_swaption_jamshidian(
                &curve,
                1.0,
                notional,
                strike,
                SwapSide::Receiver,
                &schedule,
            )
            .unwrap();
        let fwd_swap = lgm.swap_pv(
            &curve,
            0.0,
            0.0,
            notional,
            strike,
            SwapSide::Payer,
            &schedule,
            ExitConvention::Clean,
        );
        assert!(
            ((payer - receiver) - fwd_swap).abs() < 1e-6,
            "put-call parity failed: payer={payer}, receiver={receiver}, fwd_swap={fwd_swap}"
        );
    }

    #[test]
    fn pde_european_matches_jamshidian_within_1bp() {
        let curve = quant_curves::ZeroCurve::new(
            vec![0.5, 1.0, 2.0, 5.0, 10.0],
            vec![0.04, 0.045, 0.05, 0.055, 0.06],
        )
        .unwrap();
        let lgm = LgmModel::constant(0.05, 0.012).unwrap();
        let schedule = SwapPeriod::regular_schedule(0.0, 5.0, 2);
        let (fwd, _) = LgmModel::forward_par_swap_rate(&curve, 1.0, &schedule);
        let cfg = LgmPdeConfig {
            n_space: 201,
            n_std: 6.0,
            steps_per_year: 40,
        };

        for side in [SwapSide::Payer, SwapSide::Receiver] {
            let exact = lgm
                .european_swaption_jamshidian(&curve, 1.0, 1.0, fwd, side, &schedule)
                .unwrap();
            let pde = price_swaption_pde(
                &lgm,
                &curve,
                1.0,
                fwd,
                side,
                &schedule,
                &ExerciseStyle::European { expiry: 1.0 },
                ExitConvention::Clean,
                cfg,
            )
            .unwrap();
            let diff_bps = (pde - exact).abs() * 10_000.0;
            assert!(
                diff_bps < 1.0,
                "side={side:?}: pde={pde:.8}, exact={exact:.8}, diff={diff_bps:.3} bps"
            );
        }
    }

    #[test]
    fn coterminal_calibration_reprices_strip_accurately() {
        let curve = quant_curves::ZeroCurve::new(
            vec![0.5, 1.0, 2.0, 3.0, 5.0],
            vec![0.04, 0.043, 0.046, 0.049, 0.052],
        )
        .unwrap();
        let schedule = SwapPeriod::regular_schedule(0.0, 5.0, 2);
        let expiries = [1.0, 2.0, 3.0, 4.0];
        let normal_vols = [0.0085, 0.0095, 0.0100, 0.0105];

        let quotes: Vec<CoterminalSwaptionQuote> = expiries
            .iter()
            .zip(normal_vols.iter())
            .map(|(&exp, &vol)| {
                CoterminalSwaptionQuote::from_bachelier_vol(
                    &curve,
                    &schedule,
                    exp,
                    None,
                    SwapSide::Receiver,
                    vol,
                )
                .unwrap()
            })
            .collect();

        let calibrated = calibrate_coterminal_swaptions(&curve, 0.03, &schedule, &quotes).unwrap();
        assert_eq!(calibrated.sigma_pillars.len(), quotes.len());

        for q in &quotes {
            let repriced = calibrated
                .european_swaption_jamshidian(
                    &curve,
                    q.expiry,
                    1.0,
                    q.strike.unwrap(),
                    q.side,
                    &schedule,
                )
                .unwrap();
            assert!(
                (repriced - q.target_price).abs() < 1e-9,
                "expiry={}: repriced={repriced}, target={}",
                q.expiry,
                q.target_price
            );
        }
    }

    #[test]
    fn american_ge_bermudan_ge_max_european() {
        let curve = FlatCurve::new(0.05);
        let lgm = LgmModel::constant(0.03, 0.012).unwrap();
        let schedule = SwapPeriod::regular_schedule(0.0, 3.0, 2);
        let (par_rate, _) = LgmModel::forward_par_swap_rate(&curve, 0.0, &schedule);
        let berm_dates = vec![0.5, 1.0, 1.5, 2.0, 2.5];
        let cfg = LgmPdeConfig {
            n_space: 161,
            n_std: 6.0,
            steps_per_year: 52,
        };

        let mut max_eu = 0.0_f64;
        let mut sum_eu = 0.0_f64;
        for &ex in &berm_dates {
            let eu = lgm
                .european_swaption_jamshidian(&curve, ex, 1.0, par_rate, SwapSide::Receiver, &schedule)
                .unwrap();
            max_eu = max_eu.max(eu);
            sum_eu += eu;
        }

        let berm = price_swaption_pde(
            &lgm,
            &curve,
            1.0,
            par_rate,
            SwapSide::Receiver,
            &schedule,
            &ExerciseStyle::Bermudan {
                exercise_times: berm_dates,
            },
            ExitConvention::Clean,
            cfg,
        )
        .unwrap();

        let amer = price_swaption_pde(
            &lgm,
            &curve,
            1.0,
            par_rate,
            SwapSide::Receiver,
            &schedule,
            &ExerciseStyle::American {
                start_time: 0.0,
                end_time: 2.5,
            },
            ExitConvention::Clean,
            cfg,
        )
        .unwrap();

        assert!(
            berm >= max_eu - 1e-4,
            "Bermudan {berm} should be >= max European {max_eu}"
        );
        assert!(
            berm <= sum_eu + 1e-4,
            "Bermudan {berm} should be <= sum European {sum_eu}"
        );
        assert!(
            amer >= berm - 1e-5,
            "American {amer} should be >= Bermudan {berm}"
        );
    }

    #[test]
    fn cancellable_swap_par_rate_solver_and_symmetry() {
        let curve = FlatCurve::new(0.05);
        let lgm = LgmModel::constant(0.03, 0.012).unwrap();
        let schedule = SwapPeriod::regular_schedule(0.0, 3.0, 2);
        let cfg = LgmPdeConfig {
            n_space: 141,
            n_std: 6.0,
            steps_per_year: 26,
        };

        // 1. Client pays fixed + owns American cancel right (with 6M non-call lockout) => K* > S_0
        let client_payer = CancellableSwap {
            notional: 1_000_000.0,
            fixed_rate: 0.05,
            side: SwapSide::Payer,
            schedule: schedule.clone(),
            float_schedule: None,
            float_spread_bps: 0.0,
            exercise: ExerciseStyle::American {
                start_time: 0.5,
                end_time: 2.5,
            },
            exit_convention: ExitConvention::Clean,
            holder_owns_cancel: true,
            notice_lag_years: 0.0,
            termination_fee_bps: 0.0,
        };
        let sol_payer = client_payer.solve_par_rate(&lgm, &curve, cfg).unwrap();
        assert!(
            sol_payer.cancellable_par_rate > sol_payer.vanilla_par_rate,
            "Client payer cancellable par rate should exceed vanilla par rate"
        );
        assert!(
            sol_payer.residual_npv.abs() < 1e-2,
            "Residual NPV should be ~0, got {}",
            sol_payer.residual_npv
        );

        // Zero-lockout (start_time = 0.0) cannot be funded via running spread (must be charged upfront).
        let zero_lockout = CancellableSwap {
            exercise: ExerciseStyle::American {
                start_time: 0.0,
                end_time: 2.5,
            },
            ..client_payer.clone()
        };
        assert!(zero_lockout.solve_par_rate(&lgm, &curve, cfg).is_err());
        assert!(zero_lockout.price(&lgm, &curve, cfg).unwrap().option_npv > 0.0);

        // 2. Bank perspective (Receiver, !holder_owns_cancel) => identical K* and exact negative NPV
        let bank_receiver = CancellableSwap {
            side: SwapSide::Receiver,
            holder_owns_cancel: false,
            ..client_payer.clone()
        };
        let sol_bank = bank_receiver.solve_par_rate(&lgm, &curve, cfg).unwrap();
        assert!(
            (sol_bank.cancellable_par_rate - sol_payer.cancellable_par_rate).abs() < 1e-9,
            "Zero-sum symmetry violated: client={} vs bank={}",
            sol_payer.cancellable_par_rate,
            sol_bank.cancellable_par_rate
        );

        let p_client = client_payer.price(&lgm, &curve, cfg).unwrap();
        let p_bank = bank_receiver.price(&lgm, &curve, cfg).unwrap();
        assert!((p_client.total_npv + p_bank.total_npv).abs() < 1e-6);

        // 3. Client receives fixed + owns American cancel right => K* < S_0
        let client_receiver = CancellableSwap {
            side: SwapSide::Receiver,
            holder_owns_cancel: true,
            ..client_payer
        };
        let sol_rec = client_receiver.solve_par_rate(&lgm, &curve, cfg).unwrap();
        assert!(
            sol_rec.cancellable_par_rate < sol_rec.vanilla_par_rate,
            "Client receiver cancellable par rate should be below vanilla par rate"
        );
        assert!(sol_rec.residual_npv.abs() < 1e-2);
    }

    #[test]
    fn caplet_floorlet_put_call_parity_dual_curve() {
        let disc = quant_curves::ZeroCurve::new(
            vec![0.5, 1.0, 2.0, 5.0],
            vec![0.150, 0.152, 0.155, 0.158],
        )
        .unwrap();
        let proj = quant_curves::ZeroCurve::new(
            vec![0.5, 1.0, 2.0, 5.0],
            vec![0.155, 0.158, 0.161, 0.165],
        )
        .unwrap();
        let lgm = LgmModel::constant(0.05, 0.025).unwrap();
        let (ts, te, tau, strike) = (1.0, 1.5, 0.5, 0.16);

        let cap = lgm.caplet_price(&disc, &proj, ts, te, tau, strike);
        let flr = lgm.floorlet_price(&disc, &proj, ts, te, tau, strike);
        let fwd_l = (proj.discount_factor(ts) / proj.discount_factor(te) - 1.0) / tau;
        let expected_diff = tau * disc.discount_factor(te) * (fwd_l - strike);

        assert!(
            ((cap - flr) - expected_diff).abs() < 1e-12,
            "dual-curve caplet/floorlet parity failed: cap={cap}, flr={flr}, expected={expected_diff}"
        );
    }

    #[test]
    fn dual_curve_swap_pv_matches_analytic_t0() {
        let disc = FlatCurve::new(0.15);
        let proj = FlatCurve::new(0.16);
        let lgm = LgmModel::constant(0.03, 0.02).unwrap();
        let schedule = SwapPeriod::regular_schedule(0.0, 3.0, 4);
        let k = 0.165;
        let notional = 10_000_000.0;

        let pv = lgm.swap_pv_dual_curve(
            &disc,
            &proj,
            0.0,
            0.0,
            notional,
            k,
            SwapSide::Payer,
            &schedule,
            ExitConvention::Clean,
        );
        let manual: f64 = schedule
            .iter()
            .map(|p| {
                let fwd = (proj.discount_factor(p.start) / proj.discount_factor(p.end) - 1.0)
                    / p.accrual;
                notional * p.accrual * disc.discount_factor(p.pay) * (fwd - k)
            })
            .sum();
        assert!((pv - manual).abs() < 1e-6, "pv={pv} vs manual={manual}");
    }

    #[test]
    fn caplet_calibration_from_sabr_smile_and_dual_curve_par_rate() {
        use quant_surfaces::strp_surface::{SabrSliceForStrp, VolSurfaceForStrp};

        // RUB-style dual-curve setup: RUONIA OIS discounting + KeyRate IRS projection.
        let disc = quant_curves::ZeroCurve::new(
            vec![0.25, 0.5, 1.0, 2.0, 3.0],
            vec![0.150, 0.152, 0.155, 0.157, 0.158],
        )
        .unwrap();
        let proj = quant_curves::ZeroCurve::new(
            vec![0.25, 0.5, 1.0, 2.0, 3.0],
            vec![0.155, 0.158, 0.160, 0.163, 0.165],
        )
        .unwrap();
        let schedule = SwapPeriod::regular_schedule(0.0, 3.0, 2);

        // Cap/floor SABR smile slices (skewed via rho = -0.35).
        let sabr_surface = VolSurfaceForStrp::SabrSlices(vec![
            SabrSliceForStrp {
                expiry_years: 0.5,
                alpha: 0.22,
                beta: 1.0,
                rho: -0.35,
                nu: 0.40,
                forward: 0.16,
            },
            SabrSliceForStrp {
                expiry_years: 1.5,
                alpha: 0.20,
                beta: 1.0,
                rho: -0.35,
                nu: 0.35,
                forward: 0.162,
            },
            SabrSliceForStrp {
                expiry_years: 2.5,
                alpha: 0.19,
                beta: 1.0,
                rho: -0.35,
                nu: 0.30,
                forward: 0.165,
            },
        ]);

        // 1. Direct caplet calibration from SABR smile reprices every caplet to < 1e-10.
        let (par_s0, _) = LgmModel::forward_par_swap_rate_dual_curve(&disc, &proj, 0.0, &schedule);
        let calibrated = calibrate_from_capfloor_surface(
            &disc,
            &proj,
            0.05,
            &schedule,
            &sabr_surface,
            CapletVolConvention::Black76,
            Some(par_s0),
        )
        .unwrap();
        assert_eq!(calibrated.sigma_pillars.len(), 5); // 0.5, 1.0, 1.5, 2.0, 2.5

        for p in schedule.iter().filter(|p| p.start > 0.0) {
            let fwd = (proj.discount_factor(p.start) / proj.discount_factor(p.end) - 1.0)
                / p.accrual;
            let vol = sabr_surface.vol_at_moneyness(par_s0 / fwd, p.start, fwd);
            let target = CapletQuote::from_black_vol(
                &disc,
                &proj,
                p.start,
                p.end,
                p.accrual,
                Some(par_s0),
                vol,
            )
            .unwrap()
            .target_price;
            let repriced = calibrated.caplet_price(&disc, &proj, p.start, p.end, p.accrual, par_s0);
            assert!(
                (repriced - target).abs() < 1e-10,
                "start={}: repriced={repriced} vs target={target}",
                p.start
            );
        }

        // 2. Smile-aware cancellable par-rate fixed-point solver converges cleanly.
        let swap = CancellableSwap {
            notional: 100_000_000.0,
            fixed_rate: par_s0,
            side: SwapSide::Payer,
            schedule,
            float_schedule: None,
            float_spread_bps: 0.0,
            exercise: ExerciseStyle::American {
                start_time: 0.5,
                end_time: 2.5,
            },
            exit_convention: ExitConvention::Clean,
            holder_owns_cancel: true,
            notice_lag_years: 0.0,
            termination_fee_bps: 0.0,
        };
        let cfg = LgmPdeConfig {
            n_space: 121,
            n_std: 6.0,
            steps_per_year: 26,
        };
        let smile_sol = swap
            .solve_par_rate_with_smile(
                &disc,
                &proj,
                0.05,
                &sabr_surface,
                CapletVolConvention::Black76,
                cfg,
            )
            .unwrap();
        assert!(smile_sol.par_rate.cancellable_par_rate > smile_sol.par_rate.vanilla_par_rate);
        assert!(smile_sol.par_rate.option_spread_bps > 0.0);
        assert!(smile_sol.par_rate.residual_npv.abs() < 1.0);
        assert!((1..=6).contains(&smile_sol.smile_iterations));
    }

    #[test]
    fn conventions_asymmetric_legs_notice_and_termination_fee_monotonicity() {
        use chrono::NaiveDate;
        use pe_conventions::{
            DayCountConvention, FinancialCalendar, Frequency, RollConvention, StubRule,
        };
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        let curve = FlatCurve::new(0.15);
        let lgm = LgmModel::constant(0.05, 0.025).unwrap();
        let cfg = LgmPdeConfig {
            n_space: 121,
            n_std: 6.0,
            steps_per_year: 26,
        };

        let base_conv = CancellableSwapConventions {
            valuation_date: d(2026, 6, 1),
            effective_date: d(2026, 6, 1),
            maturity_date: d(2029, 6, 1),
            notional: 10_000_000.0,
            fixed_rate: 0.16,
            float_spread_bps: 50.0,
            side: SwapSide::Payer,
            calendar: FinancialCalendar::Moex,
            fixed_frequency: Frequency::Semiannual,
            float_frequency: Frequency::Quarterly,
            fixed_day_count: DayCountConvention::Act365F,
            float_day_count: DayCountConvention::Act365F,
            roll_convention: RollConvention::ModifiedFollowing,
            stub_rule: StubRule::ShortInitial,
            payment_lag_days: 1,
            fixing_lag_days: -2,
            observation_shift_days: 2,
            exercise_style_kind: "BERMUDAN".into(),
            first_exercise_date: Some(d(2026, 12, 1)),
            last_exercise_date: Some(d(2028, 12, 1)),
            exercise_frequency: Some(Frequency::Semiannual),
            explicit_exercise_dates: vec![],
            notice_period_days: 0,
            termination_fee_bps: 0.0,
            exit_convention: ExitConvention::Clean,
            holder_owns_cancel: true,
        };
        let (swap_base, gen) = CancellableSwap::from_conventions(&base_conv).unwrap();
        assert_eq!(gen.fixed_leg.len(), 6);
        assert_eq!(gen.float_leg.len(), 12);
        assert_eq!(gen.exercise_dates.len(), 5);

        let r_base = swap_base.price(&lgm, &curve, cfg).unwrap();

        // Adding a 50 bps termination fee must strictly reduce the cancellation option value.
        let mut with_fee = base_conv.clone();
        with_fee.termination_fee_bps = 50.0;
        let (swap_fee, _) = CancellableSwap::from_conventions(&with_fee).unwrap();
        let r_fee = swap_fee.price(&lgm, &curve, cfg).unwrap();
        assert!(
            r_fee.option_npv < r_base.option_npv,
            "termination fee should reduce option value: fee={} vs base={}",
            r_fee.option_npv,
            r_base.option_npv
        );

        // Adding a 10 business day notice period should keep option value <= zero-notice value.
        let mut with_notice = base_conv;
        with_notice.notice_period_days = 10;
        let (swap_notice, gen_notice) = CancellableSwap::from_conventions(&with_notice).unwrap();
        assert!(gen_notice.exercise_dates[0].notice_date < gen_notice.exercise_dates[0].exercise_date);
        let r_notice = swap_notice.price(&lgm, &curve, cfg).unwrap();
        assert!(
            r_notice.option_npv <= r_base.option_npv + 1.0,
            "notice lag should not inflate option value: notice={} vs base={}",
            r_notice.option_npv,
            r_base.option_npv
        );
    }
}
