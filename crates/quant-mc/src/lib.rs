//! quant-mc: Monte Carlo path generator + variance-reduction primitives.
//!
//! Multi-step Euler-Maruyama, Heston stochastic volatility, local-vol,
//! correlated multi-asset via Cholesky, Sobol QMC, and control variates.
//!
//! **Phase 7 (structured scale):** prefer [`sobol::SobolGenerator`] for quasi-random path ladders and
//! combine with [`control_variate`] when a cheap closed-form control exists (see `tests/convergence.rs`).

#![forbid(unsafe_code)]

pub mod brownian_bridge;
pub mod cholesky;
pub mod control_variate;
pub mod de;
pub mod euler_maruyama;
pub mod forward;
pub mod hazard;
pub mod heston;
pub mod heston_calib;
pub mod heston_slv;
pub mod local_vol;
pub mod multi_asset;
pub mod sobol;

pub use forward::{
    compute_forward, correlated_gbm_paths_obs, gbm_drift_at, AssetGbmParams, DiscreteDividend,
};
pub use hazard::{
    flat_correlation_matrix, invert_survival, nearest_psd, simulate_default_time,
    simulate_ftd_default_times, survival_at, HazardPillars,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum McError {
    #[error("paths must be > 0")]
    ZeroPaths,
    #[error("steps must be > 0")]
    ZeroSteps,
    #[error("bounds must not be empty")]
    EmptyBounds,
    #[error("invalid bounds: require finite lo <= hi for every dimension")]
    InvalidBounds,
    #[error("objective is non-finite across the entire search space")]
    NonFiniteObjective,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GbmParams {
    pub s0: f64,
    pub drift: f64,
    pub vol: f64,
    pub maturity: f64,
}

/// Draw one-step lognormal terminal prices for `n` paths, antithetic.
/// Deterministic by seed: unit-testable without external randomness deps.
/// Budget helper for structured MC / QMC jobs: total path-steps for capacity planning.
#[inline]
pub fn structured_mc_path_steps(paths: u32, steps: u32) -> u64 {
    paths as u64 * steps.max(1) as u64
}

pub fn gbm_terminal_antithetic(p: GbmParams, n: usize, seed: u64) -> Result<Vec<f64>, McError> {
    if n == 0 {
        return Err(McError::ZeroPaths);
    }
    let mut out = Vec::with_capacity(n);
    let mut rng_state = seed | 1;
    for i in 0..(n / 2).max(1) {
        let u1 = next_u01(&mut rng_state);
        let u2 = next_u01(&mut rng_state);
        let (z1, z2) = box_muller(u1, u2);
        for &z in &[z1, -z1, z2, -z2] {
            let st = p.s0
                * ((p.drift - 0.5 * p.vol * p.vol) * p.maturity + p.vol * p.maturity.sqrt() * z)
                    .exp();
            out.push(st);
            if out.len() == n {
                return Ok(out);
            }
        }
        let _ = i;
    }
    Ok(out)
}

fn next_u01(state: &mut u64) -> f64 {
    // xorshift64*: good enough for MC scaffolding, NOT for production crypto.
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    ((*state as f64) / (u64::MAX as f64)).clamp(1e-12, 1.0 - 1e-12)
}

fn box_muller(u1: f64, u2: f64) -> (f64, f64) {
    let r = (-2.0 * u1.ln()).sqrt();
    let theta = 2.0 * std::f64::consts::PI * u2;
    (r * theta.cos(), r * theta.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gbm_mean_is_close_to_forward() {
        let p = GbmParams {
            s0: 100.0,
            drift: 0.0,
            vol: 0.2,
            maturity: 1.0,
        };
        let paths = gbm_terminal_antithetic(p, 40_000, 42).unwrap();
        let mean: f64 = paths.iter().sum::<f64>() / paths.len() as f64;
        // Antithetic reduces variance but doesn't eliminate it under the
        // nonlinear exp(). Stay well inside 5% at 20% vol.
        assert!((mean - p.s0).abs() / p.s0 < 0.05, "mean was {mean}");
    }

    #[test]
    fn bench_gbm_terminal_100k() {
        let p = GbmParams {
            s0: 100.0,
            drift: 0.05,
            vol: 0.2,
            maturity: 1.0,
        };
        let t0 = std::time::Instant::now();
        let paths = gbm_terminal_antithetic(p, 100_000, 42).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(paths.len(), 100_000);
        eprintln!("GBM terminal 100k paths: {}ms", elapsed.as_millis());
    }

    #[test]
    fn bench_gbm_multistep_100k_252steps() {
        use crate::euler_maruyama::{gbm_paths, GbmPathParams};
        let p = GbmPathParams {
            s0: 100.0,
            drift: 0.05,
            vol: 0.2,
            steps: 252,
            maturity: 1.0,
        };
        let t0 = std::time::Instant::now();
        let paths = gbm_paths(p, 100_000, 42).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(paths.len(), 100_000);
        eprintln!(
            "GBM 252-step 100k paths: {}ms (release target: <500ms)",
            elapsed.as_millis()
        );
    }

    #[test]
    fn bench_heston_100k_52steps() {
        use crate::heston::{heston_paths, HestonParams};
        let p = HestonParams {
            s0: 100.0,
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.7,
            mu: 0.05,
        };
        let t0 = std::time::Instant::now();
        let paths = heston_paths(p, 52, 100_000, 42).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(paths.len(), 100_000);
        eprintln!(
            "Heston 52-step 100k paths: {}ms (release target: <500ms)",
            elapsed.as_millis()
        );
    }

    #[test]
    fn bench_sobol_100k_252steps() {
        use crate::brownian_bridge::brownian_bridge_increments;
        use crate::sobol::{owen_scramble, SobolGenerator};

        let s0 = 100.0_f64;
        let rate = 0.05_f64;
        let vol = 0.2_f64;
        let steps = 252_usize;
        let maturity = 1.0_f64;
        let n_paths = 100_000_usize;

        let t0 = std::time::Instant::now();

        let dt = maturity / steps as f64;
        let sqrt_dt = dt.sqrt();
        let sobol_dim = steps.min(32);
        let drift_coeff = (rate - 0.5 * vol * vol) * dt;
        let diff_coeff = vol * sqrt_dt;

        let mut gen = SobolGenerator::new(sobol_dim);
        gen.skip(43);

        let mut paths = Vec::with_capacity(n_paths);
        for _ in 0..n_paths {
            let mut sobol_point = gen.next_point();
            owen_scramble(&mut sobol_point, 42);

            let uniforms: Vec<f64> = sobol_point;
            let dw = brownian_bridge_increments(&uniforms, steps, dt);

            let mut path = vec![0.0; steps + 1];
            path[0] = s0;
            for i in 0..steps {
                path[i + 1] = path[i] * (drift_coeff + diff_coeff * dw[i]).exp();
            }
            paths.push(path);
        }

        let elapsed = t0.elapsed();
        assert_eq!(paths.len(), n_paths);
        eprintln!(
            "Sobol+BB 252-step 100k paths: {}ms (release target: <500ms)",
            elapsed.as_millis()
        );
    }
}
