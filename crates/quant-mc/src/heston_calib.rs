//! Heston calibration via differential evolution.
//!
//! Calibrates Heston parameters (κ, θ, σ_v, ρ, v₀) to match
//! market implied volatilities across expiries and strikes.

use crate::de::{differential_evolution, DiffEvolConfig};
use crate::heston::{heston_paths_with_maturity, implied_vol_from_mc, HestonParams};
#[cfg(test)]
use crate::heston::heston_paths;
use crate::McError;

/// Calibration input: market implied vols at (expiry, strike, vol) triples.
pub struct HestonCalibInput {
    pub spot: f64,
    pub rate: f64,
    pub market_vols: Vec<(f64, f64, f64)>, // (expiry, strike, implied_vol)
    pub n_mc_paths: usize,
    pub mc_steps: usize,
    pub seed: u64,
}

/// Calibration result.
pub struct HestonCalibResult {
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
    pub v0: f64,
    pub ssr: f64,
}

fn heston_ssr(params: &[f64], input: &HestonCalibInput) -> f64 {
    let kappa = params[0];
    let theta = params[1];
    let sigma_v = params[2];
    let rho = params[3];
    let v0 = params[4];

    if kappa <= 0.0 || theta <= 0.0 || sigma_v <= 0.0 || v0 <= 0.0 {
        return 1e10;
    }

    let heston = HestonParams {
        s0: input.spot,
        v0,
        kappa,
        theta,
        sigma_v,
        rho: rho.clamp(-0.99, 0.99),
        mu: input.rate,
    };

    let max_expiry = input
        .market_vols
        .iter()
        .map(|&(e, _, _)| e)
        .fold(0.0_f64, f64::max)
        .max(1e-4);

    let paths = match heston_paths_with_maturity(
        heston,
        max_expiry,
        input.mc_steps,
        input.n_mc_paths,
        input.seed,
    ) {
        Ok(p) => p,
        Err(_) => return f64::INFINITY,
    };

    let mut ssr = 0.0;
    for &(expiry, strike, mkt_vol) in &input.market_vols {
        let idx = ((expiry / max_expiry) * input.mc_steps as f64)
            .round()
            .clamp(1.0, input.mc_steps as f64) as usize;
        let slice_spots: Vec<f64> = paths.iter().map(|p| p[idx]).collect();
        let mc_vol = implied_vol_from_mc(&slice_spots, input.spot, strike, expiry, input.rate);
        ssr += (mc_vol - mkt_vol).powi(2);
    }
    ssr
}

/// Calibrate Heston parameters using differential evolution.
pub fn calibrate_heston(input: &HestonCalibInput) -> Result<HestonCalibResult, McError> {
    if input.market_vols.is_empty() {
        return Err(McError::ZeroPaths);
    }
    if input.n_mc_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if input.mc_steps == 0 {
        return Err(McError::ZeroSteps);
    }

    let avg_vol: f64 =
        input.market_vols.iter().map(|(_, _, v)| v).sum::<f64>() / input.market_vols.len() as f64;
    let _v0_init = avg_vol * avg_vol;

    let bounds = vec![
        (0.1, 10.0),  // kappa
        (0.001, 0.5), // theta
        (0.05, 2.0),  // sigma_v
        (-0.99, 0.3), // rho
        (0.001, 0.5), // v0
    ];

    let config = DiffEvolConfig {
        population_size: 30,
        max_generations: 100,
        tol: 1e-6,
        seed: input.seed,
        ..Default::default()
    };

    let best = differential_evolution(|params| heston_ssr(params, input), &bounds, config)?;

    let ssr = heston_ssr(&best.params, input);
    Ok(HestonCalibResult {
        kappa: best.params[0],
        theta: best.params[1],
        sigma_v: best.params[2],
        rho: best.params[3].clamp(-0.99, 0.99),
        v0: best.params[4],
        ssr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrate_heston_produces_finite_result() {
        // Generate synthetic market data from known Heston params
        let true_params = HestonParams {
            s0: 100.0,
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.5,
            mu: 0.05,
        };

        let strikes = vec![90.0, 95.0, 100.0, 105.0, 110.0];
        let expiries = vec![0.25, 0.5, 1.0];

        // Generate synthetic vols from the true model
        let paths = heston_paths(true_params, 252, 10_000, 42).unwrap();
        let mut market_vols = Vec::new();
        for &expiry in &expiries {
            let step = (expiry * 252.0) as usize;
            if step == 0 || step > 252 {
                continue;
            }
            let terminal: Vec<f64> = paths.iter().map(|p| p[step.min(p.len() - 1)]).collect();
            for &strike in &strikes {
                let iv = implied_vol_from_mc(&terminal, 100.0, strike, expiry, 0.05);
                if iv.is_finite() && iv > 0.01 {
                    market_vols.push((expiry, strike, iv));
                }
            }
        }

        if market_vols.is_empty() {
            return; // skip if no synthetic data generated
        }

        let input = HestonCalibInput {
            spot: 100.0,
            rate: 0.05,
            market_vols,
            n_mc_paths: 500,
            mc_steps: 63,
            seed: 99,
        };

        let result = calibrate_heston(&input).unwrap();
        assert!(result.kappa > 0.0, "kappa should be positive");
        assert!(result.theta > 0.0, "theta should be positive");
        assert!(result.sigma_v > 0.0, "sigma_v should be positive");
        assert!(result.rho > -1.0 && result.rho < 1.0, "rho in range");
        assert!(result.v0 > 0.0, "v0 should be positive");
    }

    #[test]
    fn zero_n_mc_paths_is_an_error_not_a_fake_fit() {
        let input = HestonCalibInput {
            spot: 100.0,
            rate: 0.05,
            market_vols: vec![(0.5, 100.0, 0.2)],
            n_mc_paths: 0,
            mc_steps: 63,
            seed: 1,
        };
        assert!(matches!(calibrate_heston(&input), Err(McError::ZeroPaths)));
    }

    #[test]
    fn zero_mc_steps_is_an_error_not_a_fake_fit() {
        let input = HestonCalibInput {
            spot: 100.0,
            rate: 0.05,
            market_vols: vec![(0.5, 100.0, 0.2)],
            n_mc_paths: 500,
            mc_steps: 0,
            seed: 1,
        };
        assert!(matches!(calibrate_heston(&input), Err(McError::ZeroSteps)));
    }
}
