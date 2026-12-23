use crate::nelder_mead::{count, minimize};
use crate::SurfaceError;

/// Input for SVI calibration.
pub struct SviCalibInput {
    pub forward: f64,
    pub expiry: f64,
    pub market_vols: Vec<(f64, f64)>,
}

/// Result of SVI calibration.
pub struct SviCalibResult {
    pub a: f64,
    pub b: f64,
    pub rho: f64,
    pub m: f64,
    pub sigma: f64,
    pub ssr: f64,
}

/// `[a, b, rho, m, sigma]`
type SviParams = [f64; 5];

fn svi_total_var([a, b, rho, m, sigma]: SviParams, k: f64) -> f64 {
    let dk = k - m;
    a + b * (rho * dk + (dk * dk + sigma * sigma).sqrt())
}

fn ssr_svi(params: SviParams, input: &SviCalibInput) -> f64 {
    input
        .market_vols
        .iter()
        .map(|&(strike, mkt_vol)| {
            let k = (strike / input.forward).ln();
            let w_model = svi_total_var(params, k).max(1e-12);
            let w_mkt = mkt_vol * mkt_vol * input.expiry;
            (w_model - w_mkt).powi(2)
        })
        .sum()
}

/// Calibrate SVI parameters using Nelder-Mead simplex.
pub fn calibrate_svi(input: &SviCalibInput) -> Result<SviCalibResult, SurfaceError> {
    if input.market_vols.is_empty() || input.expiry <= 0.0 {
        return Err(SurfaceError::CalibrationFailed(
            "need market data and positive expiry".into(),
        ));
    }

    let avg_var: f64 = input
        .market_vols
        .iter()
        .map(|&(_, v)| v * v * input.expiry)
        .sum::<f64>()
        / count(&input.market_vols);

    // Full-rank 5D simplex requires n + 1 = 6 vertices
    let initial = [
        [avg_var * 0.5, 0.1, -0.3, 0.0, 0.2],
        [avg_var * 0.3, 0.05, -0.5, 0.01, 0.3],
        [avg_var * 0.7, 0.15, 0.0, -0.01, 0.15],
        [avg_var * 0.4, 0.08, -0.1, 0.0, 0.25],
        [avg_var * 0.6, 0.12, -0.4, 0.03, 0.18],
        [avg_var * 0.45, 0.20, 0.2, -0.03, 0.35],
    ];
    let project = |[a, b, rho, m, sigma]: SviParams| {
        [
            a,
            b.max(1e-8),
            rho.clamp(-0.999, 0.999),
            m,
            sigma.max(1e-6),
        ]
    };
    let best = minimize(initial, project, |p| ssr_svi(p, input), 3000)
        .ok_or_else(|| SurfaceError::CalibrationFailed("empty simplex".into()))?;

    let [a, b, rho, m, sigma] = best.x;
    Ok(SviCalibResult {
        a,
        b,
        rho: rho.clamp(-0.999, 0.999),
        m,
        sigma: sigma.max(1e-6),
        ssr: best.cost,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Svi, VolSurface};

    #[test]
    fn calibrate_recovers_known_svi() {
        let forward = 100.0;
        let expiry = 1.0;
        let true_a = 0.04;
        let true_b = 0.1;
        let true_rho = -0.4;
        let true_m = 0.0;
        let true_sigma = 0.2;

        let svi = Svi {
            a: true_a,
            b: true_b,
            rho: true_rho,
            m: true_m,
            sigma: true_sigma,
            forward,
            expiry,
        };

        let strikes: Vec<f64> = (80..=120).step_by(2).map(|k| k as f64).collect();
        let market_vols: Vec<(f64, f64)> = strikes
            .iter()
            .map(|&k| (k, svi.implied_vol(k, expiry)))
            .collect();

        let input = SviCalibInput {
            forward,
            expiry,
            market_vols,
        };

        let result = calibrate_svi(&input).unwrap();
        assert!(
            (result.a - true_a).abs() < 0.02,
            "a: got {}, expected {}",
            result.a,
            true_a
        );
        assert!(
            (result.b - true_b).abs() < 0.05,
            "b: got {}, expected {}",
            result.b,
            true_b
        );
        assert!(
            (result.rho - true_rho).abs() < 0.2,
            "rho: got {}, expected {}",
            result.rho,
            true_rho
        );
        assert!(result.ssr < 1e-6, "ssr too large: {}", result.ssr);
    }
}
