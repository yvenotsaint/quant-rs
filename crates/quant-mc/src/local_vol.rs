//! Local-vol path generation via Euler-Maruyama with Dupire σ_loc lookup.

use crate::{box_muller, next_u01, McError};

/// Trait for querying local volatility at a given strike and expiry.
pub trait LocalVolSurface {
    fn local_vol(&self, strike: f64, expiry: f64) -> f64;
}

impl LocalVolSurface for quant_surfaces::local_vol::LocalVolSurface {
    fn local_vol(&self, strike: f64, expiry: f64) -> f64 {
        quant_surfaces::local_vol::LocalVolSurface::local_vol(self, strike, expiry)
    }
}

/// Generate local-vol paths via Euler-Maruyama.
///
/// At each step, Dupire `σ_loc(S[i], t[i])` is looked up via the
/// provided surface. σ_loc is clamped to [0.01, 5.0] for numerical stability.
///
/// Returns `n_paths` paths, each of length `steps + 1` (including t=0).
/// Uses antithetic variates for variance reduction.
pub fn local_vol_paths(
    surface: &dyn LocalVolSurface,
    s0: f64,
    rate: f64,
    steps: usize,
    maturity: f64,
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<f64>>, McError> {
    if n_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if steps == 0 {
        return Err(McError::ZeroSteps);
    }
    let dt = maturity / steps as f64;
    let sqrt_dt = dt.sqrt();
    let n_full = n_paths.div_ceil(2);
    let mut rng_state = seed | 1;
    let mut paths = Vec::with_capacity(n_paths);

    for _ in 0..n_full {
        let mut anti_rng_state = rng_state;
        let path = simulate_lv_path(surface, s0, rate, steps, dt, sqrt_dt, &mut rng_state, false);
        paths.push(path);
        if paths.len() < n_paths {
            let anti_path =
                simulate_lv_path(surface, s0, rate, steps, dt, sqrt_dt, &mut anti_rng_state, true);
            paths.push(anti_path);
        }
    }
    paths.truncate(n_paths);
    Ok(paths)
}

fn simulate_lv_path(
    surface: &dyn LocalVolSurface,
    s0: f64,
    rate: f64,
    steps: usize,
    dt: f64,
    sqrt_dt: f64,
    rng_state: &mut u64,
    negate_zs: bool,
) -> Vec<f64> {
    let mut spot = vec![0.0; steps + 1];
    spot[0] = s0;

    for i in 0..steps {
        let t_i = i as f64 * dt;
        let sigma_loc = surface.local_vol(spot[i], t_i).clamp(0.01, 5.0);

        let u1 = next_u01(rng_state);
        let u2 = next_u01(rng_state);
        let (z, _) = box_muller(u1, u2);
        let z = if negate_zs { -z } else { z };

        let drift = (rate - 0.5 * sigma_loc * sigma_loc) * dt;
        let diffusion = sigma_loc * sqrt_dt * z;
        spot[i + 1] = spot[i] * (drift + diffusion).exp();
    }
    spot
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FlatVolSurface(f64);

    impl LocalVolSurface for FlatVolSurface {
        fn local_vol(&self, _strike: f64, _expiry: f64) -> f64 {
            self.0
        }
    }

    #[test]
    fn local_vol_paths_converge_to_forward() {
        let surface = FlatVolSurface(0.2);
        let s0 = 100.0;
        let rate = 0.05;
        let maturity = 1.0;
        let paths = local_vol_paths(&surface, s0, rate, 252, maturity, 100_000, 42).unwrap();
        let terminal_mean: f64 =
            paths.iter().map(|p| *p.last().unwrap()).sum::<f64>() / paths.len() as f64;
        let forward = s0 * (rate * maturity).exp();
        assert!(
            (terminal_mean - forward).abs() / forward < 0.02,
            "terminal mean {terminal_mean} vs forward {forward}"
        );
    }

    #[test]
    fn local_vol_paths_have_correct_length() {
        let surface = FlatVolSurface(0.2);
        let paths = local_vol_paths(&surface, 100.0, 0.05, 50, 1.0, 10, 1).unwrap();
        for path in &paths {
            assert_eq!(path.len(), 51);
        }
    }

    #[test]
    fn local_vol_paths_start_at_s0() {
        let surface = FlatVolSurface(0.3);
        let paths = local_vol_paths(&surface, 50.0, 0.0, 100, 0.5, 100, 99).unwrap();
        for path in &paths {
            assert!((path[0] - 50.0).abs() < 1e-12);
        }
    }
}
