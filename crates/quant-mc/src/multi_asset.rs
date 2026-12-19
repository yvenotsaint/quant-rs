//! Correlated multi-asset GBM path generator.

use crate::cholesky::{apply_cholesky, cholesky_decompose};
use crate::euler_maruyama::GbmPathParams;
use crate::{box_muller, next_u01, McError};

/// Generate correlated GBM paths for multiple assets.
///
/// `assets`: per-asset GBM parameters.
/// `corr`: n×n correlation matrix (not covariance).
/// Returns `n_paths` paths, each containing n_assets sub-paths of
/// length `steps + 1`.
pub fn correlated_gbm_paths(
    assets: &[GbmPathParams],
    corr: &[Vec<f64>],
    steps: usize,
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<Vec<f64>>>, McError> {
    if n_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if steps == 0 {
        return Err(McError::ZeroSteps);
    }
    let n_assets = assets.len();
    if n_assets == 0 {
        return Err(McError::ZeroPaths);
    }
    let l = cholesky_decompose(corr).map_err(|_e| McError::ZeroSteps)?; // reuse error

    let dt = assets[0].maturity / steps as f64;
    let sqrt_dt = dt.sqrt();
    let mut rng_state = seed | 1;

    let mut all_paths: Vec<Vec<Vec<f64>>> = Vec::with_capacity(n_paths);
    for _ in 0..n_paths {
        let mut asset_paths: Vec<Vec<f64>> = assets.iter().map(|a| vec![a.s0; steps + 1]).collect();

        for s in 0..steps {
            let mut z_indep = Vec::with_capacity(n_assets);
            for _ in 0..n_assets {
                let u1 = next_u01(&mut rng_state);
                let u2 = next_u01(&mut rng_state);
                let (z, _) = box_muller(u1, u2);
                z_indep.push(z);
            }
            let z_corr = apply_cholesky(&l, &z_indep);

            for (ai, asset) in assets.iter().enumerate() {
                let drift = (asset.drift - 0.5 * asset.vol * asset.vol) * dt;
                let diff = asset.vol * sqrt_dt * z_corr[ai];
                asset_paths[ai][s + 1] = asset_paths[ai][s] * (drift + diff).exp();
            }
        }
        all_paths.push(asset_paths);
    }
    Ok(all_paths)
}

/// Generate correlated GBM paths evaluated on an arbitrary ascending time grid `times`
/// (in years from `t = 0`). Returns `n_paths` paths, each with `n_assets` sub-paths of
/// length `times.len() + 1` where index `0` is `t = 0` (`s0`) and index `k + 1` is `times[k]`.
pub fn correlated_gbm_paths_on_grid(
    assets: &[GbmPathParams],
    corr: &[Vec<f64>],
    times: &[f64],
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<Vec<f64>>>, McError> {
    if n_paths == 0 || assets.is_empty() {
        return Err(McError::ZeroPaths);
    }
    if times.is_empty() {
        return Err(McError::ZeroSteps);
    }
    let n_assets = assets.len();
    let steps = times.len();
    let l = cholesky_decompose(corr).map_err(|_e| McError::ZeroSteps)?;

    let mut dts = Vec::with_capacity(steps);
    let mut prev_t = 0.0;
    for &t in times {
        let dt = (t - prev_t).max(0.0);
        dts.push(dt);
        prev_t = t;
    }

    let mut rng_state = seed | 1;
    let mut all_paths: Vec<Vec<Vec<f64>>> = Vec::with_capacity(n_paths);
    for _ in 0..n_paths {
        let mut asset_paths: Vec<Vec<f64>> = assets.iter().map(|a| vec![a.s0; steps + 1]).collect();
        for (s, &dt) in dts.iter().enumerate() {
            if dt <= 0.0 {
                for ai in 0..n_assets {
                    asset_paths[ai][s + 1] = asset_paths[ai][s];
                }
                continue;
            }
            let sqrt_dt = dt.sqrt();
            let mut z_indep = Vec::with_capacity(n_assets);
            for _ in 0..n_assets {
                let u1 = next_u01(&mut rng_state);
                let u2 = next_u01(&mut rng_state);
                let (z, _) = box_muller(u1, u2);
                z_indep.push(z);
            }
            let z_corr = apply_cholesky(&l, &z_indep);
            for (ai, asset) in assets.iter().enumerate() {
                let drift = (asset.drift - 0.5 * asset.vol * asset.vol) * dt;
                let diff = asset.vol * sqrt_dt * z_corr[ai];
                asset_paths[ai][s + 1] = asset_paths[ai][s] * (drift + diff).exp();
            }
        }
        all_paths.push(asset_paths);
    }
    Ok(all_paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlation_structure_preserved() {
        let assets = vec![
            GbmPathParams {
                s0: 100.0,
                drift: 0.05,
                vol: 0.2,
                steps: 252,
                maturity: 1.0,
            },
            GbmPathParams {
                s0: 100.0,
                drift: 0.03,
                vol: 0.25,
                steps: 252,
                maturity: 1.0,
            },
        ];
        let corr = vec![vec![1.0, 0.7], vec![0.7, 1.0]];
        let paths = correlated_gbm_paths(&assets, &corr, 252, 50_000, 42).unwrap();

        let term0: Vec<f64> = paths.iter().map(|p| p[0][252]).collect();
        let term1: Vec<f64> = paths.iter().map(|p| p[1][252]).collect();

        let mean0: f64 = term0.iter().sum::<f64>() / term0.len() as f64;
        let mean1: f64 = term1.iter().sum::<f64>() / term1.len() as f64;

        let var0: f64 = term0.iter().map(|x| (x - mean0).powi(2)).sum::<f64>() / term0.len() as f64;
        let var1: f64 = term1.iter().map(|x| (x - mean1).powi(2)).sum::<f64>() / term1.len() as f64;
        let cov: f64 = term0
            .iter()
            .zip(term1.iter())
            .map(|(a, b)| (a - mean0) * (b - mean1))
            .sum::<f64>()
            / term0.len() as f64;
        let corr_sim = cov / (var0.sqrt() * var1.sqrt());

        assert!(
            (corr_sim - 0.7).abs() < 0.05,
            "simulated corr {corr_sim} vs 0.7"
        );
    }
}
