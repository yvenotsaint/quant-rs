//! quant-calib: calibration loops (Levenberg-Marquardt skeleton).
//!
//! Minimises the sum of squared residuals of a vector-valued function.
//! The classic optimiser for SVI and SABR surface fits; this crate ships
//! the core loop so the engines just supply residuals.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: zero findings, so production code may never regress. Kept here
// rather than in Cargo.toml because that table would bind the test targets too.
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

pub mod differential_evolution;
pub mod lm;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CalibError {
    #[error("no residuals")]
    Empty,
    #[error("did not converge in {0} iterations")]
    NoConvergence(usize),
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
    #[error("dimension mismatch: expected {expected}, got {actual}")]
    DimensionMismatch { expected: usize, actual: usize },
    #[error("residuals or cost became non-finite")]
    NonFinite,
    #[error("degenerate Jacobian (zero or empty) at current point")]
    DegenerateJacobian,
}

/// Gauss-Newton step for scalar parameter optimisation. Callers supply a
/// residual function and a Jacobian column; returns the next parameter.
/// Non-finite residuals or Jacobians leave the parameter unchanged rather
/// than letting NaN enter the iteration silently.
pub fn gauss_newton_step(residual: f64, jacobian: f64, param: f64) -> f64 {
    if !jacobian.is_finite() || !residual.is_finite() || jacobian.abs() < 1e-14 {
        return param;
    }
    param - residual / jacobian
}

/// Iterative refinement for a scalar problem. Good enough for single-
/// parameter SVI wings; multi-parameter lives in `quant-calib::lm`.
pub fn gauss_newton_1d<F, FP>(
    residual: F,
    jacobian: FP,
    guess: f64,
    tol: f64,
    max_iter: usize,
) -> Result<f64, CalibError>
where
    F: Fn(f64) -> f64,
    FP: Fn(f64) -> f64,
{
    let mut x = guess;
    for _ in 0..max_iter {
        let r = residual(x);
        if r.abs() < tol {
            return Ok(x);
        }
        x = gauss_newton_step(r, jacobian(x), x);
    }
    Err(CalibError::NoConvergence(max_iter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sqrt2() {
        let r = gauss_newton_1d(|x| x * x - 2.0, |x| 2.0 * x, 1.0, 1e-10, 50).unwrap();
        assert!((r - 2f64.sqrt()).abs() < 1e-8);
    }

    #[test]
    fn gauss_newton_step_rejects_non_finite_inputs() {
        assert_eq!(gauss_newton_step(f64::NAN, 1.0, 5.0), 5.0);
        assert_eq!(gauss_newton_step(1.0, f64::NAN, 5.0), 5.0);
        assert_eq!(gauss_newton_step(f64::INFINITY, 1.0, 5.0), 5.0);
        assert_eq!(gauss_newton_step(1.0, 0.0, 5.0), 5.0);
    }

    #[test]
    fn gauss_newton_1d_nan_residual_reports_no_convergence() {
        let r = gauss_newton_1d(|_| f64::NAN, |_| 1.0, 1.0, 1e-10, 20);
        assert!(matches!(r, Err(CalibError::NoConvergence(20))));
    }
}
