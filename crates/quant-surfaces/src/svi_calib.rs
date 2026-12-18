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

struct SviParams {
    a: f64,
    b: f64,
    rho: f64,
    m: f64,
    sigma: f64,
}

fn svi_total_var(p: &SviParams, k: f64) -> f64 {
    let dk = k - p.m;
    p.a + p.b * (p.rho * dk + (dk * dk + p.sigma * p.sigma).sqrt())
}

fn ssr_svi(params: &SviParams, input: &SviCalibInput) -> f64 {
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
        / input.market_vols.len() as f64;

    // Full-rank 5D simplex requires n + 1 = 6 vertices
    let initial = [
        SviParams {
            a: avg_var * 0.5,
            b: 0.1,
            rho: -0.3,
            m: 0.0,
            sigma: 0.2,
        },
        SviParams {
            a: avg_var * 0.3,
            b: 0.05,
            rho: -0.5,
            m: 0.01,
            sigma: 0.3,
        },
        SviParams {
            a: avg_var * 0.7,
            b: 0.15,
            rho: 0.0,
            m: -0.01,
            sigma: 0.15,
        },
        SviParams {
            a: avg_var * 0.4,
            b: 0.08,
            rho: -0.1,
            m: 0.0,
            sigma: 0.25,
        },
        SviParams {
            a: avg_var * 0.6,
            b: 0.12,
            rho: -0.4,
            m: 0.03,
            sigma: 0.18,
        },
        SviParams {
            a: avg_var * 0.45,
            b: 0.20,
            rho: 0.2,
            m: -0.03,
            sigma: 0.35,
        },
    ];

    let mut vertices: Vec<(SviParams, f64)> = initial
        .into_iter()
        .map(|p| {
            let f = ssr_svi(&p, input);
            (p, f)
        })
        .collect();

    let max_iter = 3000;

    for _ in 0..max_iter {
        vertices.sort_by(|a, b| a.1.total_cmp(&b.1));

        let n = vertices.len();
        let worst_idx = n - 1;
        let second_worst_idx = n - 2;

        let centroid = {
            let mut ca = 0.0;
            let mut cb = 0.0;
            let mut cr = 0.0;
            let mut cm = 0.0;
            let mut cs = 0.0;
            for i in 0..n - 1 {
                ca += vertices[i].0.a;
                cb += vertices[i].0.b;
                cr += vertices[i].0.rho;
                cm += vertices[i].0.m;
                cs += vertices[i].0.sigma;
            }
            let d = (n - 1) as f64;
            SviParams {
                a: ca / d,
                b: cb / d,
                rho: cr / d,
                m: cm / d,
                sigma: cs / d,
            }
        };

        let reflect = |factor: f64| -> (SviParams, f64) {
            let a = centroid.a + factor * (centroid.a - vertices[worst_idx].0.a);
            let b = centroid.b + factor * (centroid.b - vertices[worst_idx].0.b);
            let rho = centroid.rho + factor * (centroid.rho - vertices[worst_idx].0.rho);
            let m = centroid.m + factor * (centroid.m - vertices[worst_idx].0.m);
            let sigma = centroid.sigma + factor * (centroid.sigma - vertices[worst_idx].0.sigma);
            let p = SviParams {
                a,
                b: b.max(1e-8),
                rho: rho.clamp(-0.999, 0.999),
                m,
                sigma: sigma.max(1e-6),
            };
            let f = ssr_svi(&p, input);
            (p, f)
        };

        let (reflected, f_reflected) = reflect(1.0);

        if f_reflected < vertices[second_worst_idx].1 && f_reflected >= vertices[0].1 {
            vertices[worst_idx] = (reflected, f_reflected);
        } else if f_reflected < vertices[0].1 {
            let (expanded, f_expanded) = reflect(2.0);
            if f_expanded < f_reflected {
                vertices[worst_idx] = (expanded, f_expanded);
            } else {
                vertices[worst_idx] = (reflected, f_reflected);
            }
        } else {
            let (contracted, f_contracted) = reflect(-0.5);
            if f_contracted < vertices[worst_idx].1 {
                vertices[worst_idx] = (contracted, f_contracted);
            } else {
                let b_a = vertices[0].0.a;
                let b_b = vertices[0].0.b;
                let b_rho = vertices[0].0.rho;
                let b_m = vertices[0].0.m;
                let b_sigma = vertices[0].0.sigma;
                for i in 1..vertices.len() {
                    vertices[i].0.a = b_a + 0.5 * (vertices[i].0.a - b_a);
                    vertices[i].0.b = b_b + 0.5 * (vertices[i].0.b - b_b);
                    vertices[i].0.rho = b_rho + 0.5 * (vertices[i].0.rho - b_rho);
                    vertices[i].0.m = b_m + 0.5 * (vertices[i].0.m - b_m);
                    vertices[i].0.sigma = b_sigma + 0.5 * (vertices[i].0.sigma - b_sigma);
                    vertices[i].1 = ssr_svi(&vertices[i].0, input);
                }
            }
        }

        let spread = {
            let f_best = vertices[0].1;
            let f_worst = vertices[worst_idx].1;
            (f_worst - f_best).abs()
        };
        if spread < 1e-14 {
            break;
        }
    }

    vertices.sort_by(|a, b| a.1.total_cmp(&b.1));
    let best = &vertices[0];

    Ok(SviCalibResult {
        a: best.0.a,
        b: best.0.b,
        rho: best.0.rho.clamp(-0.999, 0.999),
        m: best.0.m,
        sigma: best.0.sigma.max(1e-6),
        ssr: best.1,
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
