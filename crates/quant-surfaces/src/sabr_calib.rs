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

struct Params {
    alpha: f64,
    rho: f64,
    nu: f64,
}

fn ssr(params: &Params, input: &SabrCalibInput) -> f64 {
    let sabr = Sabr {
        alpha: params.alpha,
        beta: input.beta,
        rho: params.rho,
        nu: params.nu,
        forward: input.forward,
        expiry: input.expiry,
    };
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
        input.market_vols.iter().map(|&(_, v)| v).sum::<f64>() / input.market_vols.len() as f64;
    let alpha_init = alpha_init * input.forward.powf(1.0 - input.beta);

    let initial = [
        [alpha_init.max(0.01), -0.1, 0.3],
        [alpha_init.max(0.01) * 1.1, -0.2, 0.5],
        [alpha_init.max(0.01) * 0.9, 0.1, 0.2],
        [alpha_init.max(0.01) * 0.8, -0.3, 0.6],
    ];

    let mut vertices: Vec<(Params, f64)> = initial
        .iter()
        .map(|v| {
            let p = Params {
                alpha: v[0],
                rho: v[1],
                nu: v[2],
            };
            let f = ssr(&p, input);
            (p, f)
        })
        .collect();

    let max_iter = 2000;

    for _ in 0..max_iter {
        vertices.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());

        let best_alpha = vertices[0].0.alpha;
        let best_rho = vertices[0].0.rho;
        let best_nu = vertices[0].0.nu;
        let best_f = vertices[0].1;
        let worst_idx = vertices.len() - 1;
        let second_worst_idx = vertices.len() - 2;

        let n = vertices.len();
        let centroid = {
            let mut ca = 0.0;
            let mut cr = 0.0;
            let mut cn = 0.0;
            for i in 0..n - 1 {
                ca += vertices[i].0.alpha;
                cr += vertices[i].0.rho;
                cn += vertices[i].0.nu;
            }
            let d = (n - 1) as f64;
            Params {
                alpha: ca / d,
                rho: cr / d,
                nu: cn / d,
            }
        };

        let reflect = |factor: f64| -> (Params, f64) {
            let a = centroid.alpha + factor * (centroid.alpha - vertices[worst_idx].0.alpha);
            let r = centroid.rho + factor * (centroid.rho - vertices[worst_idx].0.rho);
            let nn = centroid.nu + factor * (centroid.nu - vertices[worst_idx].0.nu);
            let a = a.max(1e-6);
            let r = r.clamp(-0.999, 0.999);
            let nn = nn.max(1e-6);
            let p = Params {
                alpha: a,
                rho: r,
                nu: nn,
            };
            let f = ssr(&p, input);
            (p, f)
        };

        let (reflected, f_reflected) = reflect(1.0);

        if f_reflected < vertices[second_worst_idx].1 && f_reflected >= best_f {
            vertices[worst_idx] = (reflected, f_reflected);
        } else if f_reflected < best_f {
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
                for i in 1..vertices.len() {
                    vertices[i].0.alpha = best_alpha + 0.5 * (vertices[i].0.alpha - best_alpha);
                    vertices[i].0.rho = best_rho + 0.5 * (vertices[i].0.rho - best_rho);
                    vertices[i].0.nu = best_nu + 0.5 * (vertices[i].0.nu - best_nu);
                    vertices[i].1 = ssr(&vertices[i].0, input);
                }
            }
        }

        let spread = {
            let f_best = vertices[0].1;
            let f_worst = vertices.last().unwrap().1;
            (f_worst - f_best).abs()
        };
        if spread < 1e-14 {
            break;
        }
    }

    vertices.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    let best = &vertices[0];

    let max_err = input
        .market_vols
        .iter()
        .map(|&(k, mkt)| {
            let sabr = Sabr {
                alpha: best.0.alpha,
                beta: input.beta,
                rho: best.0.rho,
                nu: best.0.nu,
                forward: input.forward,
                expiry: input.expiry,
            };
            (sabr.lognormal_vol(k) - mkt).abs()
        })
        .fold(0.0_f64, f64::max);

    Ok(SabrCalibResult {
        alpha: best.0.alpha,
        rho: best.0.rho.clamp(-0.999, 0.999),
        nu: best.0.nu,
        ssr: best.1,
        max_error: max_err,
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
