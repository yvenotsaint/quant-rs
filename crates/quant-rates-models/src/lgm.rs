//! Linear Gaussian Markov (LGM / G1++) parameterization of 1-Factor Hull-White.
//!
//! Under the LGM numeraire measure `Q^N`:
//! * State variable `z(t)` is a pure martingale with `z(0) = 0` and
//!   `z(t) ~ N(0, zeta(t))`, where `zeta(t) = int_0^t sigma(u)^2 * exp(2 a u) du`.
//! * `H(t) = (1 - exp(-a t)) / a` (with `H(t) = t` in the `a -> 0` Ho-Lee limit).
//! * Numeraire: `N(t, z) = (1 / P(0, t)) * exp(H(t) * z + 0.5 * H(t)^2 * zeta(t))`.
//! * Exact curve-fitted zero-coupon bond price:
//!   `P(t, T; z) = (P(0, T) / P(0, t)) * exp(-(H(T) - H(t)) * z - 0.5 * (H(T)^2 - H(t)^2) * zeta(t))`.
//! * Exact deflated zero-coupon bond price `P_tilde(t, T; z) = P(t, T; z) / N(t, z)`:
//!   `P_tilde(t, T; z) = P(0, T) * exp(-H(T) * z - 0.5 * H(T)^2 * zeta(t))`.
//!
//! This matches the initial discount curve `P(0, T)` identically to machine precision,
//! supports piecewise-constant short-rate volatility `sigma(t)` analytically, and provides
//! closed-form Jamshidian European swaption pricing for exact calibration and verification.

use quant_curves::Curve;
use quant_models::norm_cdf;
use serde::{Deserialize, Serialize};

use crate::RatesError;

/// Swap direction from the perspective of the holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwapSide {
    /// Pays fixed rate `K`, receives floating.
    Payer,
    /// Receives fixed rate `K`, pays floating.
    Receiver,
}

impl SwapSide {
    /// Opposite side (the offsetting swap entered upon cancellation).
    pub fn opposite(self) -> Self {
        match self {
            SwapSide::Payer => SwapSide::Receiver,
            SwapSide::Receiver => SwapSide::Payer,
        }
    }
}

/// How accrued interest on an in-progress coupon stub is treated on early exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ExitConvention {
    /// Clean exit: accrued interest up to exit time `t` is settled, only remaining PV is waived.
    #[default]
    Clean,
    /// Dirty exit: no accrued interest is settled at exit; entire remaining dirty PV is waived.
    Dirty,
}

/// A single coupon period on a swap schedule (times in years from valuation date).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SwapPeriod {
    pub start: f64,
    pub end: f64,
    pub pay: f64,
    pub accrual: f64,
}

impl SwapPeriod {
    pub fn new(start: f64, end: f64, pay: f64, accrual: f64) -> Self {
        Self {
            start,
            end,
            pay,
            accrual,
        }
    }

    /// Build a regular schedule from `start` to `end` with `periods_per_year` (e.g. 2 = semi-annual, 4 = quarterly).
    pub fn regular_schedule(start: f64, end: f64, periods_per_year: usize) -> Vec<Self> {
        if end <= start || periods_per_year == 0 {
            return Vec::new();
        }
        let step = 1.0 / periods_per_year as f64;
        let n = ((end - start) / step).round().max(1.0) as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let s = start + i as f64 * step;
            let e = if i + 1 == n { end } else { start + (i + 1) as f64 * step };
            let tau = e - s;
            out.push(Self {
                start: s,
                end: e,
                pay: e,
                accrual: tau,
            });
        }
        out
    }
}

/// Piecewise-constant volatility pillar: `sigma` applies on `(prev_t, end_time]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SigmaPillar {
    pub end_time: f64,
    pub sigma: f64,
}

/// 1-Factor LGM / Hull-White model (`G1++`) with exact initial-curve fitting and
/// piecewise-constant short-rate volatility `sigma(t)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LgmModel {
    /// Mean reversion speed `a >= 0`.
    pub mean_reversion: f64,
    /// Piecewise-constant short-rate volatility schedule, sorted ascending by `end_time`.
    /// The last pillar's `sigma` extends flatly beyond its `end_time`.
    pub sigma_pillars: Vec<SigmaPillar>,
}

impl LgmModel {
    /// Construct a constant-volatility LGM / HW1F model.
    pub fn constant(mean_reversion: f64, sigma: f64) -> Result<Self, RatesError> {
        if !mean_reversion.is_finite() || mean_reversion < 0.0 {
            return Err(RatesError::BadMeanReversion);
        }
        if !sigma.is_finite() || sigma < 0.0 {
            return Err(RatesError::InvalidInput("sigma must be finite and non-negative".into()));
        }
        Ok(Self {
            mean_reversion,
            sigma_pillars: vec![SigmaPillar {
                end_time: f64::INFINITY,
                sigma,
            }],
        })
    }

    /// Construct a piecewise-constant volatility LGM / HW1F model.
    pub fn piecewise(
        mean_reversion: f64,
        pillars: Vec<SigmaPillar>,
    ) -> Result<Self, RatesError> {
        if !mean_reversion.is_finite() || mean_reversion < 0.0 {
            return Err(RatesError::BadMeanReversion);
        }
        if pillars.is_empty() {
            return Err(RatesError::InvalidInput("sigma_pillars must be non-empty".into()));
        }
        let mut prev = 0.0;
        for p in &pillars {
            if !p.sigma.is_finite() || p.sigma < 0.0 {
                return Err(RatesError::InvalidInput("sigma must be finite and non-negative".into()));
            }
            if p.end_time <= prev {
                return Err(RatesError::BadGrid);
            }
            prev = p.end_time;
        }
        Ok(Self {
            mean_reversion,
            sigma_pillars: pillars,
        })
    }

    /// `H(t) = (1 - exp(-a t)) / a`, with smooth Ho-Lee limit `H(t) = t` as `a -> 0`.
    pub fn h(&self, t: f64) -> f64 {
        let a = self.mean_reversion;
        if a.abs() < 1e-8 {
            t * (1.0 - 0.5 * a * t + (a * t).powi(2) / 6.0)
        } else {
            (1.0 - (-a * t).exp()) / a
        }
    }

    /// Standard Hull-White `B(t, T) = (1 - exp(-a (T - t))) / a`.
    pub fn b(&self, t: f64, t_big: f64) -> f64 {
        let dt = (t_big - t).max(0.0);
        self.h(dt)
    }

    /// Analytical integral `int_{t0}^{t1} exp(2 a u) du`.
    fn int_exp_2a(&self, t0: f64, t1: f64) -> f64 {
        if t1 <= t0 {
            return 0.0;
        }
        let a = self.mean_reversion;
        let dt = t1 - t0;
        if a.abs() < 1e-8 {
            dt * (1.0 + a * (t0 + t1))
        } else {
            ((2.0 * a * t1).exp() - (2.0 * a * t0).exp()) / (2.0 * a)
        }
    }

    /// Cumulative variance `zeta(t) = int_0^t sigma(u)^2 * exp(2 a u) du`.
    pub fn zeta(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        let mut acc = 0.0;
        let mut prev = 0.0;
        for (idx, p) in self.sigma_pillars.iter().enumerate() {
            let seg_end = if idx + 1 == self.sigma_pillars.len() {
                t
            } else {
                p.end_time.min(t)
            };
            if seg_end > prev {
                acc += p.sigma * p.sigma * self.int_exp_2a(prev, seg_end);
                prev = seg_end;
            }
            if prev >= t {
                break;
            }
        }
        acc
    }

    /// Convert Hull-White short-rate factor `x(t)` to LGM martingale state `z(t) = exp(a t) * x(t)`.
    pub fn x_to_z(&self, t: f64, x: f64) -> f64 {
        (self.mean_reversion * t).exp() * x
    }

    /// Convert LGM martingale state `z(t)` to Hull-White short-rate factor `x(t) = exp(-a t) * z(t)`.
    pub fn z_to_x(&self, t: f64, z: f64) -> f64 {
        (-self.mean_reversion * t).exp() * z
    }

    /// LGM numeraire `N(t, z) = (1 / P(0, t)) * exp(H(t) * z + 0.5 * H(t)^2 * zeta(t))`.
    pub fn numeraire<C: Curve>(&self, curve: &C, t: f64, z: f64) -> f64 {
        if t <= 0.0 {
            return 1.0;
        }
        let pt = curve.discount_factor(t);
        let ht = self.h(t);
        let zt = self.zeta(t);
        (ht * z + 0.5 * ht * ht * zt).exp() / pt
    }

    /// Exact curve-fitted zero-coupon bond price `P(t, T; z)` at time `t` and LGM state `z`.
    pub fn zcb<C: Curve>(&self, curve: &C, t: f64, t_big: f64, z: f64) -> f64 {
        if t_big <= t {
            return 1.0;
        }
        let pt = curve.discount_factor(t);
        let pt_big = curve.discount_factor(t_big);
        let ht = self.h(t);
        let h_big = self.h(t_big);
        let zt = self.zeta(t);
        let exponent = -(h_big - ht) * z - 0.5 * (h_big * h_big - ht * ht) * zt;
        (pt_big / pt) * exponent.exp()
    }

    /// Exact curve-fitted zero-coupon bond price `P(t, T; x)` parameterized by HW1F state `x(t)`.
    pub fn zcb_given_x<C: Curve>(&self, curve: &C, t: f64, t_big: f64, x: f64) -> f64 {
        self.zcb(curve, t, t_big, self.x_to_z(t, x))
    }

    /// Deflated zero-coupon bond price `P(t, T; z) / N(t, z)`.
    pub fn deflated_zcb<C: Curve>(&self, curve: &C, t: f64, t_big: f64, z: f64) -> f64 {
        let pt_big = curve.discount_factor(t_big);
        let h_big = self.h(t_big);
        let zt = self.zeta(t);
        pt_big * (-h_big * z - 0.5 * h_big * h_big * zt).exp()
    }

    /// Exact remaining vanilla swap PV at `(t, z)` for a single-curve fixed-vs-floating IRS.
    ///
    /// Delegates to [`Self::swap_pv_dual_curve`] with `discount_curve == projection_curve`.
    #[allow(clippy::too_many_arguments)]
    pub fn swap_pv<C: Curve>(
        &self,
        curve: &C,
        t: f64,
        z: f64,
        notional: f64,
        fixed_rate: f64,
        side: SwapSide,
        schedule: &[SwapPeriod],
        exit_convention: ExitConvention,
    ) -> f64 {
        self.swap_pv_dual_curve(
            curve,
            curve,
            t,
            z,
            notional,
            fixed_rate,
            side,
            schedule,
            exit_convention,
        )
    }

    /// Exact remaining vanilla swap PV at `(t, z)` for a dual-curve fixed-vs-floating IRS
    /// (separate `discount_curve` e.g. RUONIA OIS and `projection_curve` e.g. KEYRATE IRS).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_pv_dual_curve<Cd: Curve, Cf: Curve>(
        &self,
        discount_curve: &Cd,
        projection_curve: &Cf,
        t: f64,
        z: f64,
        notional: f64,
        fixed_rate: f64,
        side: SwapSide,
        schedule: &[SwapPeriod],
        exit_convention: ExitConvention,
    ) -> f64 {
        self.swap_pv_legs(
            discount_curve,
            projection_curve,
            t,
            t,
            z,
            notional,
            fixed_rate,
            0.0,
            side,
            schedule,
            schedule,
            exit_convention,
        )
    }

    /// Exact remaining swap PV valued at decision time `t_val` (LGM state `z`) for a swap
    /// terminated/entered at `t_eff >= t_val` (where `t_eff - t_val` is the notice lag),
    /// supporting asymmetric `fixed_schedule` vs. `float_schedule` and `float_spread` (decimal).
    #[allow(clippy::too_many_arguments)]
    pub fn swap_pv_legs<Cd: Curve, Cf: Curve>(
        &self,
        discount_curve: &Cd,
        projection_curve: &Cf,
        t_val: f64,
        t_eff: f64,
        z: f64,
        notional: f64,
        fixed_rate: f64,
        float_spread: f64,
        side: SwapSide,
        fixed_schedule: &[SwapPeriod],
        float_schedule: &[SwapPeriod],
        exit_convention: ExitConvention,
    ) -> f64 {
        let t_cut = t_eff.max(t_val);
        let mut fixed_pv = 0.0;
        let mut fixed_accrued = 0.0;

        for p in fixed_schedule {
            if p.pay <= t_cut + 1e-12 {
                continue;
            }
            let df_pay = self.zcb(discount_curve, t_val, p.pay, z);
            fixed_pv += notional * fixed_rate * p.accrual * df_pay;
            if p.start < t_cut - 1e-12 && exit_convention == ExitConvention::Clean && p.end > p.start
            {
                let elapsed_frac = ((t_cut - p.start) / (p.end - p.start)).clamp(0.0, 1.0);
                fixed_accrued += notional * fixed_rate * p.accrual * elapsed_frac;
            }
        }

        let mut float_pv = 0.0;
        let mut float_accrued = 0.0;

        for p in float_schedule {
            if p.pay <= t_cut + 1e-12 {
                continue;
            }
            let df_pay = self.zcb(discount_curve, t_val, p.pay, z);
            if p.start >= t_cut - 1e-12 {
                let pd0_s = discount_curve.discount_factor(p.start);
                let pd0_e = discount_curve.discount_factor(p.end);
                let pf0_s = projection_curve.discount_factor(p.start);
                let pf0_e = projection_curve.discount_factor(p.end);
                let beta = if pd0_s > 1e-15 && pf0_e > 1e-15 {
                    (pf0_s / pf0_e) / (pd0_s / pd0_e)
                } else {
                    1.0
                };

                let df_start = self.zcb(discount_curve, t_val, p.start, z);
                let df_end = if (p.pay - p.end).abs() < 1e-12 {
                    df_pay
                } else {
                    self.zcb(discount_curve, t_val, p.end, z)
                };
                let index_pv = if (p.pay - p.end).abs() < 1e-12 {
                    notional * (beta * df_start - df_end)
                } else {
                    let ratio = if df_end > 1e-15 { df_pay / df_end } else { 1.0 };
                    notional * (beta * df_start - df_end) * ratio
                };
                float_pv += index_pv + notional * float_spread * p.accrual * df_pay;
            } else {
                let pf0_start = projection_curve.discount_factor(p.start);
                let pf0_end = projection_curve.discount_factor(p.end);
                let stub_float_rate = if p.accrual > 1e-12 {
                    (pf0_start / pf0_end - 1.0) / p.accrual + float_spread
                } else {
                    float_spread
                };
                float_pv += notional * stub_float_rate * p.accrual * df_pay;
                if exit_convention == ExitConvention::Clean && p.end > p.start {
                    let elapsed_frac = ((t_cut - p.start) / (p.end - p.start)).clamp(0.0, 1.0);
                    float_accrued += notional * stub_float_rate * p.accrual * elapsed_frac;
                }
            }
        }

        // Discount accrued settlement from `t_cut` back to `t_val` when notice lag > 0.
        let df_acc = if t_cut > t_val + 1e-12 {
            self.zcb(discount_curve, t_val, t_cut, z)
        } else {
            1.0
        };
        let net_accrued_payer = (float_accrued - fixed_accrued) * df_acc;
        let payer_pv = (float_pv - fixed_pv) - net_accrued_payer;
        match side {
            SwapSide::Payer => payer_pv,
            SwapSide::Receiver => -payer_pv,
        }
    }

    /// Deflated remaining swap PV `swap_pv(t, z) / N(t, z)` (single-curve).
    #[allow(clippy::too_many_arguments)]
    pub fn deflated_swap_pv<C: Curve>(
        &self,
        curve: &C,
        t: f64,
        z: f64,
        notional: f64,
        fixed_rate: f64,
        side: SwapSide,
        schedule: &[SwapPeriod],
        exit_convention: ExitConvention,
    ) -> f64 {
        self.deflated_swap_pv_dual_curve(
            curve,
            curve,
            t,
            z,
            notional,
            fixed_rate,
            side,
            schedule,
            exit_convention,
        )
    }

    /// Deflated remaining swap PV `swap_pv_dual_curve(t, z) / N_d(t, z)` (dual-curve).
    #[allow(clippy::too_many_arguments)]
    pub fn deflated_swap_pv_dual_curve<Cd: Curve, Cf: Curve>(
        &self,
        discount_curve: &Cd,
        projection_curve: &Cf,
        t: f64,
        z: f64,
        notional: f64,
        fixed_rate: f64,
        side: SwapSide,
        schedule: &[SwapPeriod],
        exit_convention: ExitConvention,
    ) -> f64 {
        let pv = self.swap_pv_dual_curve(
            discount_curve,
            projection_curve,
            t,
            z,
            notional,
            fixed_rate,
            side,
            schedule,
            exit_convention,
        );
        pv / self.numeraire(discount_curve, t, z)
    }

    /// Forward par swap rate and annuity at `t = 0` for all periods starting at or after `t_start` (single-curve).
    pub fn forward_par_swap_rate<C: Curve>(
        curve: &C,
        t_start: f64,
        schedule: &[SwapPeriod],
    ) -> (f64, f64) {
        Self::forward_par_swap_rate_dual_curve(curve, curve, t_start, schedule)
    }

    /// Forward par swap rate and annuity at `t = 0` for dual-curve discount + projection curves.
    pub fn forward_par_swap_rate_dual_curve<Cd: Curve, Cf: Curve>(
        discount_curve: &Cd,
        projection_curve: &Cf,
        t_start: f64,
        schedule: &[SwapPeriod],
    ) -> (f64, f64) {
        Self::forward_par_swap_rate_legs(
            discount_curve,
            projection_curve,
            t_start,
            schedule,
            schedule,
            0.0,
        )
    }

    /// Forward par swap rate and fixed-leg annuity at `t = 0` for asymmetric fixed/float schedules and `float_spread`.
    pub fn forward_par_swap_rate_legs<Cd: Curve, Cf: Curve>(
        discount_curve: &Cd,
        projection_curve: &Cf,
        t_start: f64,
        fixed_schedule: &[SwapPeriod],
        float_schedule: &[SwapPeriod],
        float_spread: f64,
    ) -> (f64, f64) {
        let mut annuity = 0.0;
        for p in fixed_schedule {
            if p.start < t_start - 1e-12 {
                continue;
            }
            annuity += p.accrual * discount_curve.discount_factor(p.pay);
        }
        let mut float_pv = 0.0;
        for p in float_schedule {
            if p.start < t_start - 1e-12 {
                continue;
            }
            let df_pay = discount_curve.discount_factor(p.pay);
            let pf_s = projection_curve.discount_factor(p.start);
            let pf_e = projection_curve.discount_factor(p.end);
            let fwd_rate = if p.accrual > 1e-12 {
                (pf_s / pf_e - 1.0) / p.accrual + float_spread
            } else {
                float_spread
            };
            float_pv += fwd_rate * p.accrual * df_pay;
        }
        let par_rate = if annuity > 1e-14 {
            float_pv / annuity
        } else {
            0.0
        };
        (par_rate, annuity)
    }

    /// Exact closed-form caplet price under LGM/HW1F (single- or dual-curve) per unit notional.
    ///
    /// A caplet on `[t_start, t_end]` with accrual `tau` and strike `strike` is valued as
    /// `(1 + strike * tau)` units of a ZCB put expiring at `t_start` on `P_d(t_start, t_end)`
    /// with effective strike `beta / (1 + strike * tau)`.
    #[allow(clippy::too_many_arguments)]
    pub fn caplet_price<Cd: Curve, Cf: Curve>(
        &self,
        discount_curve: &Cd,
        projection_curve: &Cf,
        t_start: f64,
        t_end: f64,
        tau: f64,
        strike: f64,
    ) -> f64 {
        self.caplet_or_floorlet_price(
            discount_curve,
            projection_curve,
            t_start,
            t_end,
            tau,
            strike,
            true,
        )
    }

    /// Exact closed-form floorlet price under LGM/HW1F (single- or dual-curve) per unit notional.
    #[allow(clippy::too_many_arguments)]
    pub fn floorlet_price<Cd: Curve, Cf: Curve>(
        &self,
        discount_curve: &Cd,
        projection_curve: &Cf,
        t_start: f64,
        t_end: f64,
        tau: f64,
        strike: f64,
    ) -> f64 {
        self.caplet_or_floorlet_price(
            discount_curve,
            projection_curve,
            t_start,
            t_end,
            tau,
            strike,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn caplet_or_floorlet_price<Cd: Curve, Cf: Curve>(
        &self,
        discount_curve: &Cd,
        projection_curve: &Cf,
        t_start: f64,
        t_end: f64,
        tau: f64,
        strike: f64,
        is_caplet: bool,
    ) -> f64 {
        if t_end <= t_start || tau <= 0.0 {
            return 0.0;
        }
        let pd_s = discount_curve.discount_factor(t_start);
        let pd_e = discount_curve.discount_factor(t_end);
        let pf_s = projection_curve.discount_factor(t_start);
        let pf_e = projection_curve.discount_factor(t_end);
        let beta = if pd_s > 1e-15 && pf_e > 1e-15 {
            (pf_s / pf_e) / (pd_s / pd_e)
        } else {
            1.0
        };

        let one_plus_ktau = 1.0 + strike * tau;
        // Deterministic / expired / negative-strike boundary check.
        let zt = self.zeta(t_start);
        let sigma_p = (self.h(t_end) - self.h(t_start)).abs() * zt.sqrt();
        if t_start <= 0.0 || sigma_p < 1e-14 || one_plus_ktau <= 0.0 {
            let fwd_l = (pf_s / pf_e - 1.0) / tau;
            let intr = if is_caplet {
                (fwd_l - strike).max(0.0)
            } else {
                (strike - fwd_l).max(0.0)
            };
            return tau * pd_e * intr;
        }

        let fp = pd_e / pd_s;
        let x_strike = beta / one_plus_ktau;
        let d1 = ((fp / x_strike).ln() + 0.5 * sigma_p * sigma_p) / sigma_p;
        let d2 = d1 - sigma_p;

        if is_caplet {
            (beta * pd_s * norm_cdf(-d2) - one_plus_ktau * pd_e * norm_cdf(-d1)).max(0.0)
        } else {
            (one_plus_ktau * pd_e * norm_cdf(d1) - beta * pd_s * norm_cdf(d2)).max(0.0)
        }
    }

    /// Exact closed-form European swaption price under LGM / HW1F via Jamshidian's decomposition.
    ///
    /// Prices an option expiring at `t_expiry` to enter a swap on all periods in `schedule`
    /// with `period.start >= t_expiry` at fixed rate `strike`.
    pub fn european_swaption_jamshidian<C: Curve>(
        &self,
        curve: &C,
        t_expiry: f64,
        notional: f64,
        strike: f64,
        side: SwapSide,
        schedule: &[SwapPeriod],
    ) -> Result<f64, RatesError> {
        let active: Vec<SwapPeriod> = schedule
            .iter()
            .copied()
            .filter(|p| p.start >= t_expiry - 1e-12)
            .collect();
        if active.is_empty() {
            return Ok(0.0);
        }
        if t_expiry <= 0.0 {
            let intrinsic = self
                .swap_pv(
                    curve,
                    0.0,
                    0.0,
                    notional,
                    strike,
                    side,
                    &active,
                    ExitConvention::Clean,
                )
                .max(0.0);
            return Ok(intrinsic);
        }

        let zt = self.zeta(t_expiry);
        let sqrt_zt = zt.sqrt();
        if sqrt_zt < 1e-14 {
            // Zero-vol limit: discounted intrinsic.
            let pv0 = self.swap_pv(
                curve,
                0.0,
                0.0,
                notional,
                strike,
                side,
                &active,
                ExitConvention::Clean,
            );
            return Ok(pv0.max(0.0));
        }

        // For a single-curve contiguous swap starting at `t_start = active[0].start`
        // and ending at `t_end = active.last().end`:
        // Receiver value at `t_expiry` is:
        //   V_rec(t_e, z) = sum_j c_j P(t_e, T_j; z) - P(t_e, T_0; z)
        // where c_j = K * tau_j (and +1 on the last payment), T_0 = active[0].start.
        let t0 = active[0].start;
        let mut cashflows: Vec<(f64, f64)> = Vec::with_capacity(active.len());
        for (idx, p) in active.iter().enumerate() {
            let mut c = strike * p.accrual;
            if idx + 1 == active.len() {
                c += 1.0;
            }
            cashflows.push((p.pay, c));
        }

        // Solve f(z*) = sum_j c_j P(t_e, T_j; z*) - P(t_e, T_0; z*) = 0.
        // Note: divided by P(t_e, T_0; z*), each term has exponent -(H(T_j) - H(T_0)) z,
        // which is strictly decreasing in z (since H(T_j) > H(T_0) and c_j > 0 for strike >= 0).
        let f_and_df = |z: f64| -> (f64, f64) {
            let p0 = self.zcb(curve, t_expiry, t0, z);
            let h0 = self.h(t0);
            let mut val = -p0;
            let mut dval = (h0 - self.h(t_expiry)) * p0;
            for &(tj, cj) in &cashflows {
                let pj = self.zcb(curve, t_expiry, tj, z);
                let hj = self.h(tj);
                val += cj * pj;
                dval -= cj * (hj - self.h(t_expiry)) * pj;
            }
            (val, dval)
        };

        // Newton-Raphson with safe bracketing fallback.
        let mut z_star = 0.0;
        let mut converged = false;
        for _ in 0..50 {
            let (v, dv) = f_and_df(z_star);
            if v.abs() < 1e-13 {
                converged = true;
                break;
            }
            if dv.abs() < 1e-18 {
                break;
            }
            let step = (v / dv).clamp(-5.0 * sqrt_zt, 5.0 * sqrt_zt);
            z_star -= step;
        }

        if !converged {
            // Bracket on [-20 * sqrt_zt, +20 * sqrt_zt] and bisect.
            let mut lo = -20.0 * sqrt_zt;
            let mut hi = 20.0 * sqrt_zt;
            let v_lo = f_and_df(lo).0;
            let v_hi = f_and_df(hi).0;
            if v_lo * v_hi > 0.0 {
                // Deep ITM or OTM everywhere on the support.
                let pv0 = self.swap_pv(
                    curve,
                    0.0,
                    0.0,
                    notional,
                    strike,
                    side,
                    &active,
                    ExitConvention::Clean,
                );
                return Ok(pv0.max(0.0));
            }
            for _ in 0..80 {
                let mid = 0.5 * (lo + hi);
                let v_mid = f_and_df(mid).0;
                if v_mid.abs() < 1e-13 || (hi - lo) < 1e-13 {
                    z_star = mid;
                    break;
                }
                if (v_lo > 0.0) == (v_mid > 0.0) {
                    lo = mid;
                } else {
                    hi = mid;
                }
                z_star = mid;
            }
        }

        let h0 = self.h(t0);
        let p0_0 = curve.discount_factor(t0);
        let sign = match side {
            SwapSide::Receiver => 1.0,
            SwapSide::Payer => -1.0,
        };

        let mut sum_bonds = 0.0;
        for &(tj, cj) in &cashflows {
            let hj = self.h(tj);
            let pj_0 = curve.discount_factor(tj);
            let d_j = sign * (z_star + hj * zt) / sqrt_zt;
            sum_bonds += cj * pj_0 * norm_cdf(d_j);
        }
        let d_0 = sign * (z_star + h0 * zt) / sqrt_zt;
        let pv_unit = sign * (sum_bonds - p0_0 * norm_cdf(d_0));
        Ok((notional * pv_unit).max(0.0))
    }
}
