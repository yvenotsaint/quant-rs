//! Heston stochastic volatility path generator.
//!
//! Euler-Maruyama with full truncation (Andersen 2008) for the
//! variance process. This scheme is weak-order 1 and avoids
//! negative variance in the discretization.

use crate::{box_muller, next_u01, McError};
use serde::{Deserialize, Serialize};

/// Heston model parameters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HestonParams {
    pub s0: f64,
    pub v0: f64,
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
    pub mu: f64,
}

/// Generate Heston paths over maturity `1.0` year using Euler-Maruyama with full truncation
/// and true antithetic variates.
pub fn heston_paths(
    params: HestonParams,
    steps: usize,
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<f64>>, McError> {
    heston_paths_with_maturity(params, 1.0, steps, n_paths, seed)
}

/// Generate Heston paths over an explicit `maturity` (in years) using Euler-Maruyama
/// with full truncation and true antithetic variates (reusing and negating primary Z draws).
pub fn heston_paths_with_maturity(
    params: HestonParams,
    maturity: f64,
    steps: usize,
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<f64>>, McError> {
    if n_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if steps == 0 || maturity <= 0.0 {
        return Err(McError::ZeroSteps);
    }
    let rho = params.rho.clamp(-0.9999, 0.9999);
    let sqrt_1mr2 = (1.0 - rho * rho).sqrt();
    let dt = maturity / steps as f64;
    let sqrt_dt = dt.sqrt();
    let n_full = n_paths.div_ceil(2);

    let mut rng_state = seed | 1;
    let mut paths = Vec::with_capacity(n_paths);

    for _ in 0..n_full {
        let mut anti_rng_state = rng_state;
        let (path, _v_path) = simulate_one_path(
            &params,
            steps,
            dt,
            sqrt_dt,
            rho,
            sqrt_1mr2,
            &mut rng_state,
            false,
        );
        paths.push(path);
        if paths.len() < n_paths {
            let (anti_path, _) = simulate_one_path(
                &params,
                steps,
                dt,
                sqrt_dt,
                rho,
                sqrt_1mr2,
                &mut anti_rng_state,
                true,
            );
            paths.push(anti_path);
        }
    }
    paths.truncate(n_paths);
    Ok(paths)
}

/// Generate Heston paths returning both spot and variance.
pub fn heston_paths_with_variance(
    params: HestonParams,
    steps: usize,
    n_paths: usize,
    seed: u64,
) -> Result<(Vec<Vec<f64>>, Vec<Vec<f64>>), McError> {
    if n_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if steps == 0 {
        return Err(McError::ZeroSteps);
    }
    let rho = params.rho.clamp(-0.9999, 0.9999);
    let sqrt_1mr2 = (1.0 - rho * rho).sqrt();
    let dt = 1.0 / steps as f64;
    let sqrt_dt = dt.sqrt();

    let mut rng_state = seed | 1;
    let mut spot_paths = Vec::with_capacity(n_paths);
    let mut var_paths = Vec::with_capacity(n_paths);

    for _ in 0..n_paths {
        let (spot, var) = simulate_one_path(
            &params,
            steps,
            dt,
            sqrt_dt,
            rho,
            sqrt_1mr2,
            &mut rng_state,
            false,
        );
        spot_paths.push(spot);
        var_paths.push(var);
    }
    Ok((spot_paths, var_paths))
}

fn simulate_one_path(
    params: &HestonParams,
    steps: usize,
    dt: f64,
    sqrt_dt: f64,
    rho: f64,
    sqrt_1mr2: f64,
    rng_state: &mut u64,
    negate_zs: bool,
) -> (Vec<f64>, Vec<f64>) {
    let mut spot = vec![0.0; steps + 1];
    let mut var = vec![0.0; steps + 1];
    spot[0] = params.s0;
    var[0] = params.v0;

    for i in 0..steps {
        let u1 = next_u01(rng_state);
        let u2 = next_u01(rng_state);
        let (z1_raw, z2_raw) = box_muller(u1, u2);
        let (z1, z2) = if negate_zs {
            (-z1_raw, -z2_raw)
        } else {
            (z1_raw, z2_raw)
        };

        let v_plus = var[i].max(0.0);
        let sqrt_v = v_plus.sqrt();

        // Correlated normals: z_v = z1, z_s = rho*z1 + sqrt(1-rho^2)*z2
        let z_v = z1;
        let z_s = rho * z1 + sqrt_1mr2 * z2;

        // Spot: log-Euler
        spot[i + 1] = spot[i] * ((params.mu - 0.5 * v_plus) * dt + sqrt_v * sqrt_dt * z_s).exp();

        // Variance: full truncation (Andersen 2008)
        let v_next = var[i]
            + params.kappa * (params.theta - v_plus) * dt
            + params.sigma_v * sqrt_v * sqrt_dt * z_v;
        var[i + 1] = v_next.max(0.0);
    }
    (spot, var)
}

/// Heston implied vol from MC terminal prices via Black inversion (bisection).
pub fn implied_vol_from_mc(
    terminal_prices: &[f64],
    s0: f64,
    strike: f64,
    t: f64,
    rate: f64,
) -> f64 {
    let n = terminal_prices.len() as f64;
    let payoff_sum: f64 = terminal_prices.iter().map(|&s| (s - strike).max(0.0)).sum();
    let mc_price = (-rate * t).exp() * payoff_sum / n;

    // Bisection on BS implied vol
    let mut lo = 0.001;
    let mut hi = 5.0;
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let bs = bs_call(s0, strike, rate, mid, t);
        if bs > mc_price {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    0.5 * (lo + hi)
}

fn bs_call(s0: f64, k: f64, r: f64, sigma: f64, t: f64) -> f64 {
    let d1 = ((s0 / k).ln() + (r + 0.5 * sigma * sigma) * t) / (sigma * t.sqrt());
    let d2 = d1 - sigma * t.sqrt();
    s0 * norm_cdf(d1) - k * (-r * t).exp() * norm_cdf(d2)
}

fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / 2f64.sqrt()))
}

fn erf(x: f64) -> f64 {
    let a1 = 0.254829592;
    let a2 = -0.284496736;
    let a3 = 1.421413741;
    let a4 = -1.453152027;
    let a5 = 1.061405429;
    let p = 0.3275911;
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + p * x);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();
    sign * y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heston_paths_are_finite() {
        let p = HestonParams {
            s0: 100.0,
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.7,
            mu: 0.05,
        };
        let paths = heston_paths(p, 252, 1000, 42).unwrap();
        for path in &paths {
            for &s in path {
                assert!(s.is_finite() && s >= 0.0, "non-finite spot: {s}");
            }
        }
    }

    #[test]
    fn heston_terminal_mean_near_forward() {
        let p = HestonParams {
            s0: 100.0,
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.7,
            mu: 0.05,
        };
        let paths = heston_paths(p, 252, 50_000, 42).unwrap();
        let mean: f64 = paths.iter().map(|p| *p.last().unwrap()).sum::<f64>() / paths.len() as f64;
        let forward = p.s0 * p.mu.exp();
        assert!(
            (mean - forward).abs() / forward < 0.05,
            "mean {mean} vs forward {forward}"
        );
    }

    #[test]
    fn heston_variance_stays_positive() {
        let p = HestonParams {
            s0: 100.0,
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.7,
            mu: 0.05,
        };
        let (_, var_paths) = heston_paths_with_variance(p, 252, 100, 42).unwrap();
        for path in &var_paths {
            for &v in path {
                assert!(v >= -1e-12, "negative variance: {v}");
            }
        }
    }
}
