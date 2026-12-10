//! Multi-step GBM path generator via Euler-Maruyama discretization.
//!
//! Produces full price paths (not just terminal values) for
//! path-dependent payoff evaluation (Asian, autocall, barrier).

use crate::{box_muller, next_u01, GbmParams, McError};

/// Multi-step GBM path parameters.
#[derive(Debug, Clone, Copy)]
pub struct GbmPathParams {
    pub s0: f64,
    pub drift: f64,
    pub vol: f64,
    pub steps: usize,
    pub maturity: f64,
}

impl From<GbmParams> for GbmPathParams {
    fn from(p: GbmParams) -> Self {
        Self {
            s0: p.s0,
            drift: p.drift,
            vol: p.vol,
            steps: 1,
            maturity: p.maturity,
        }
    }
}

/// Generate multi-step GBM paths via Euler-Maruyama.
///
/// Returns `n_paths` paths, each of length `steps + 1` (including t=0).
/// Uses antithetic variates for variance reduction.
pub fn gbm_paths(
    params: GbmPathParams,
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<f64>>, McError> {
    if n_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if params.steps == 0 {
        return Err(McError::ZeroSteps);
    }
    let dt = params.maturity / params.steps as f64;
    let sqrt_dt = dt.sqrt();
    let drift_coeff = (params.drift - 0.5 * params.vol * params.vol) * dt;
    let diff_coeff = params.vol * sqrt_dt;
    let n_full = (n_paths + 1) / 2;

    let mut rng_state = seed | 1;
    let mut paths = Vec::with_capacity(n_paths);
    for _ in 0..n_full {
        let mut z_buf = Vec::with_capacity(params.steps);
        for _ in 0..params.steps {
            let u1 = next_u01(&mut rng_state);
            let u2 = next_u01(&mut rng_state);
            let (z, _) = box_muller(u1, u2);
            z_buf.push(z);
        }
        let mut path = vec![0.0; params.steps + 1];
        path[0] = params.s0;
        for i in 0..params.steps {
            path[i + 1] = path[i] * (drift_coeff + diff_coeff * z_buf[i]).exp();
        }
        paths.push(path);
        if paths.len() < n_paths {
            let mut anti_path = vec![0.0; params.steps + 1];
            anti_path[0] = params.s0;
            for i in 0..params.steps {
                anti_path[i + 1] = anti_path[i] * (drift_coeff + diff_coeff * (-z_buf[i])).exp();
            }
            paths.push(anti_path);
        }
    }
    paths.truncate(n_paths);
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_mean_converges_to_forward() {
        let p = GbmPathParams {
            s0: 100.0,
            drift: 0.05,
            vol: 0.2,
            steps: 252,
            maturity: 1.0,
        };
        let paths = gbm_paths(p, 100_000, 42).unwrap();
        let terminal: f64 =
            paths.iter().map(|p| *p.last().unwrap()).sum::<f64>() / paths.len() as f64;
        let forward = p.s0 * (p.drift * p.maturity).exp();
        assert!(
            (terminal - forward).abs() / forward < 0.02,
            "terminal mean {terminal} vs forward {forward}"
        );
    }

    #[test]
    fn path_length_is_steps_plus_one() {
        let p = GbmPathParams {
            s0: 100.0,
            drift: 0.0,
            vol: 0.2,
            steps: 50,
            maturity: 1.0,
        };
        let paths = gbm_paths(p, 10, 1).unwrap();
        for path in &paths {
            assert_eq!(path.len(), 51);
        }
    }

    #[test]
    fn paths_start_at_s0() {
        let p = GbmPathParams {
            s0: 50.0,
            drift: 0.1,
            vol: 0.3,
            steps: 100,
            maturity: 0.5,
        };
        let paths = gbm_paths(p, 1000, 99).unwrap();
        for path in &paths {
            assert!((path[0] - 50.0).abs() < 1e-12);
        }
    }
}
