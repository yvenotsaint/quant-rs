use crate::nelder_mead::{count, minimize};
use crate::{Sabr, SurfaceError};

/// Input for SABR calibration.
pub struct SabrCalibInput {
    pub forward: f64,
    pub expiry: f64,
    pub market_vols: Vec<(f64, f64)>,
    pub beta: f64,
}

/// Result of SABR calibration.
pub struct SabrCalibResult {
    pub alpha: f64,
    pub rho: f64,
    pub nu: f64,
    pub ssr: f64,
    pub max_error: f64,
}

/// `[alpha, rho, nu]`
type Params = [f64; 3];

fn sabr_from([alpha, rho, nu]: Params, input: &SabrCalibInput) -> Sabr {
    Sabr {
        alpha,
        beta: input.beta,
        rho,
        nu,
        forward: input.forward,
        expiry: input.expiry,
    }
}

fn ssr(params: Params, input: &SabrCalibInput) -> f64 {
    let sabr = sabr_from(params, input);
    input
        .market_vols
        .iter()
        .map(|&(k, mkt)| {
            let model = sabr.lognormal_vol(k);
            (model - mkt).powi(2)
        })
        .sum()
}

/// Calibrate SABR alpha, rho, nu (beta fixed) using Nelder-Mead simplex.
pub fn calibrate_sabr(input: &SabrCalibInput) -> Result<SabrCalibResult, SurfaceError> {
    if input.market_vols.is_empty() {
        return Err(SurfaceError::CalibrationFailed("no market data".into()));
    }
    if input.beta < 0.0 || input.beta > 1.0 {
        return Err(SurfaceError::CalibrationFailed(
            "beta must be in [0,1]".into(),
        ));
    }

    let alpha_init =
        input.market_vols.iter().map(|&(_, v)| v).sum::<f64>() / count(&input.market_vols);
    let alpha_init = alpha_init * input.forward.powf(1.0 - input.beta);

    let initial = [
        [alpha_init.max(0.01), -0.1, 0.3],
        [alpha_init.max(0.01) * 1.1, -0.2, 0.5],
        [alpha_init.max(0.01) * 0.9, 0.1, 0.2],
        [alpha_init.max(0.01) * 0.8, -0.3, 0.6],
    ];

    let project =
        |[alpha, rho, nu]: Params| [alpha.max(1e-6), rho.clamp(-0.999, 0.999), nu.max(1e-6)];
    let best = minimize(initial, project, |p| ssr(p, input), 2000)
        .ok_or_else(|| SurfaceError::CalibrationFailed("empty simplex".into()))?;

    let sabr = sabr_from(best.x, input);
    let max_error = input
        .market_vols
        .iter()
        .map(|&(k, mkt)| (sabr.lognormal_vol(k) - mkt).abs())
        .fold(0.0_f64, f64::max);

    let [alpha, rho, nu] = best.x;
    Ok(SabrCalibResult {
        alpha,
        rho: rho.clamp(-0.999, 0.999),
        nu,
        ssr: best.cost,
        max_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrate_recovers_known_sabr() {
        let forward = 100.0;
        let expiry = 1.0;
        let true_alpha = 0.3;
        let beta = 0.5;
        let true_rho = -0.3;
        let true_nu = 0.5;

        let sabr = Sabr {
            alpha: true_alpha,
            beta,
            rho: true_rho,
            nu: true_nu,
            forward,
            expiry,
        };

        let strikes: Vec<f64> = (80..=120).step_by(5).map(|k| k as f64).collect();
        let market_vols: Vec<(f64, f64)> = strikes
            .iter()
            .map(|&k| (k, sabr.lognormal_vol(k)))
            .collect();

        let input = SabrCalibInput {
            forward,
            expiry,
            market_vols,
            beta,
        };

        let result = calibrate_sabr(&input).unwrap();
        assert!(
            (result.alpha - true_alpha).abs() < 0.05,
            "alpha: got {}, expected {}",
            result.alpha,
            true_alpha
        );
        assert!(
            (result.rho - true_rho).abs() < 0.15,
            "rho: got {}, expected {}",
            result.rho,
            true_rho
        );
        assert!(
            (result.nu - true_nu).abs() < 0.2,
            "nu: got {}, expected {}",
            result.nu,
            true_nu
        );
        assert!(
            result.max_error < 0.01,
            "max_error too large: {}",
            result.max_error
        );
    }

    #[test]
    fn calibrate_rejects_empty_input() {
        let input = SabrCalibInput {
            forward: 100.0,
            expiry: 1.0,
            market_vols: vec![],
            beta: 0.5,
        };
        assert!(calibrate_sabr(&input).is_err());
    }
}
