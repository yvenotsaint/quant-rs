//! quant-surfaces: implied-volatility surface parameterizations.
//!
//! SVI (Stochastic Volatility Inspired) and flat-vol surfaces. Full SABR /
//! local-vol / stochastic-vol live behind the same `VolSurface` trait so
//! downstream engines don't care which calibration was used.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

pub mod arb_check;
pub mod de;
pub mod local_vol;
pub mod model_dispatch;
mod nelder_mead;
pub mod parametric_fit;
pub mod parametric_smile;
pub mod sabr_calib;
pub mod sabr_shifted;
pub mod strp_surface;
pub mod ssvi;
pub mod ssvi_calib;
pub mod svi_calib;
pub mod versioned;

pub use model_dispatch::{
    implied_vol_from_model, parametric_smile_from_json, vol_model_from_curve_snapshot,
    vol_surface_for_strp_from_snapshot, VolModel,
};
pub use parametric_smile::{ParametricSmile, ParametricSmileParams};
pub use strp_surface::{
    SabrSliceForStrp, ShiftedSabrSliceForStrp, SsviSurface, SviSliceForStrp, VolSurfaceForStrp,
};
pub use parametric_fit::{
    fit_parametric_smile, MarketVolPoint, MarketVolSlice, ParametricFitResult,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SurfaceError {
    #[error("non-positive expiry")]
    BadExpiry,
    #[error("calibration failed: {0}")]
    CalibrationFailed(String),
    #[error("bounds must not be empty")]
    EmptyBounds,
    #[error("invalid bounds: require finite lo <= hi for every dimension")]
    InvalidBounds,
    #[error("population size must be greater than zero")]
    ZeroPopulation,
    #[error("objective is non-finite across the entire search space")]
    NonFiniteObjective,
    #[error("calibration did not converge after {generations} generations (tol={tol}, best fitness={fitness})")]
    DidNotConverge {
        generations: usize,
        tol: f64,
        fitness: f64,
    },
}

pub trait VolSurface: Send + Sync {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FlatVol {
    pub sigma: f64,
}

impl VolSurface for FlatVol {
    fn implied_vol(&self, _strike: f64, _expiry: f64) -> f64 {
        self.sigma
    }
}

/// Hagan SABR normal + lognormal approximation (P2-QUANT-003).
/// Parameters:
/// * `alpha`: instantaneous vol at F = forward
/// * `beta`: CEV exponent (0 = normal, 1 = lognormal)
/// * `rho`: correlation between forward and vol (|rho| < 1)
/// * `nu`: vol of vol
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Sabr {
    pub alpha: f64,
    pub beta: f64,
    pub rho: f64,
    pub nu: f64,
    pub forward: f64,
    pub expiry: f64,
}

impl Sabr {
    /// Hagan et al. 2002 lognormal vol approximation.
    pub fn lognormal_vol(&self, strike: f64) -> f64 {
        let f = self.forward;
        let k = strike.max(1e-12);
        let t = self.expiry.max(1e-12);
        let beta = self.beta;
        let alpha = self.alpha.max(1e-12);
        let nu = self.nu;
        let rho = self.rho;
        if (f - k).abs() < 1e-10 {
            // ATM: simplified expansion.
            let f_b = f.powf(1.0 - beta);
            let term1 = alpha / f_b;
            let c1 = ((1.0 - beta).powi(2) / 24.0) * alpha * alpha / f.powf(2.0 - 2.0 * beta);
            let c2 = 0.25 * rho * beta * nu * alpha / f_b;
            let c3 = (2.0 - 3.0 * rho * rho) / 24.0 * nu * nu;
            return term1 * (1.0 + (c1 + c2 + c3) * t);
        }
        let log_fk = (f / k).ln();
        let fk_beta = (f * k).powf((1.0 - beta) / 2.0);
        let z = (nu / alpha) * fk_beta * log_fk;
        let x_z = ((1.0 - 2.0 * rho * z + z * z).sqrt() + z - rho).ln() - (1.0_f64 - rho).ln();
        let pre = alpha
            / (fk_beta
                * (1.0
                    + (1.0 - beta).powi(2) * log_fk.powi(2) / 24.0
                    + (1.0 - beta).powi(4) * log_fk.powi(4) / 1920.0));
        let bracket = 1.0
            + ((1.0 - beta).powi(2) * alpha * alpha / (24.0 * fk_beta.powi(2))
                + 0.25 * rho * beta * nu * alpha / fk_beta
                + (2.0 - 3.0 * rho * rho) / 24.0 * nu * nu)
                * t;
        pre * (z / x_z) * bracket
    }
}

impl VolSurface for Sabr {
    fn implied_vol(&self, strike: f64, _expiry: f64) -> f64 {
        self.lognormal_vol(strike)
    }
}

/// Raw SVI total-variance parameterization:
///   w(k) = a + b * (rho * (k - m) + sqrt((k - m)^2 + sigma^2))
/// where `k = log(strike / forward)` and `w = sigma_imp^2 * T`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Svi {
    pub a: f64,
    pub b: f64,
    pub rho: f64,
    pub m: f64,
    pub sigma: f64,
    pub forward: f64,
    pub expiry: f64,
}

impl VolSurface for Svi {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        if expiry <= 0.0 || self.expiry <= 0.0 {
            return 0.0;
        }
        let k = (strike / self.forward).ln();
        let dk = k - self.m;
        let w = self.a + self.b * (self.rho * dk + (dk * dk + self.sigma * self.sigma).sqrt());
        (w.max(0.0) / self.expiry).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_always_returns_sigma() {
        let fs = FlatVol { sigma: 0.2 };
        assert!((fs.implied_vol(100.0, 1.0) - 0.2).abs() < 1e-12);
    }

    #[test]
    fn svi_is_smooth_and_positive() {
        let s = Svi {
            a: 0.04,
            b: 0.1,
            rho: -0.5,
            m: 0.0,
            sigma: 0.2,
            forward: 100.0,
            expiry: 1.0,
        };
        let v_atm = s.implied_vol(100.0, 1.0);
        let v_otm = s.implied_vol(120.0, 1.0);
        assert!(v_atm > 0.0 && v_otm > 0.0);
    }

    #[test]
    fn sabr_atm_returns_finite_positive() {
        let s = Sabr {
            alpha: 0.04,
            beta: 0.5,
            rho: -0.3,
            nu: 0.4,
            forward: 100.0,
            expiry: 1.0,
        };
        let v = s.lognormal_vol(100.0);
        assert!(v.is_finite() && v > 0.0);
    }

    #[test]
    fn sabr_produces_smile() {
        let s = Sabr {
            alpha: 0.2,
            beta: 0.7,
            rho: -0.25,
            nu: 0.5,
            forward: 100.0,
            expiry: 1.0,
        };
        let v_atm = s.lognormal_vol(100.0);
        let v_up = s.lognormal_vol(110.0);
        let v_dn = s.lognormal_vol(90.0);
        // Negative-rho cube: OTM puts should have higher vol than OTM calls.
        assert!(v_dn > v_atm || v_up < v_atm);
        assert!(v_atm > 0.0);
    }
}
