use crate::nelder_mead::{count, minimize, Vertex};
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

const MAX_RHO: f64 = 0.999;
const MIN_B: f64 = 1e-8;
/// Lee's moment formula: total variance cannot grow faster than `2 * |k|` without arbitrage, so
/// `b * (1 + |rho|)` must not exceed this.
const MAX_WING_SLOPE: f64 = 2.0;
const SIGMA_BOUNDS: (f64, f64) = (1e-6, 10.0);

/// Calibrate SVI parameters by least squares on total variance.
///
/// For a fixed `m` and `sigma`, raw SVI is linear in `a`, `b * rho` and `b`, so those three are
/// solved exactly and only `m` and `sigma` are searched (Zeliade Systems, "Quasi-explicit
/// calibration of Gatheral's SVI model", 2009).
pub fn calibrate_svi(input: &SviCalibInput) -> Result<SviCalibResult, SurfaceError> {
    if input.market_vols.is_empty() || input.expiry <= 0.0 {
        return Err(SurfaceError::CalibrationFailed(
            "need market data and positive expiry".into(),
        ));
    }

    // (log-moneyness, total variance)
    let quotes: Vec<(f64, f64)> = input
        .market_vols
        .iter()
        .map(|&(strike, vol)| ((strike / input.forward).ln(), vol * vol * input.expiry))
        .collect();
    if !quotes.iter().all(|(k, w)| k.is_finite() && w.is_finite()) {
        return Err(SurfaceError::CalibrationFailed(
            "quotes must be finite, with positive strikes and forward".into(),
        ));
    }

    let best = search_m_and_sigma(&quotes, |p| ssr_svi(p, input))
        .ok_or_else(|| SurfaceError::CalibrationFailed("no starting point".into()))?;
    let [a, b, rho, m, sigma] = best.x;
    Ok(SviCalibResult {
        a,
        b,
        rho,
        m,
        sigma,
        ssr: best.cost,
    })
}

/// The best fit over `m` and `sigma`: a coarse grid, then a simplex search from its best points.
fn search_m_and_sigma(quotes: &[(f64, f64)], cost: impl Fn(SviParams) -> f64) -> Option<Vertex<5>> {
    let params = |[m, ln_sigma]: [f64; 2]| solve_linear_part(quotes, m, ln_sigma.exp());
    let cost_at = |x: [f64; 2]| cost(params(x));
    let project =
        |[m, ln_sigma]: [f64; 2]| [m, ln_sigma.clamp(SIGMA_BOUNDS.0.ln(), SIGMA_BOUNDS.1.ln())];

    let mut starts: Vec<Vertex<2>> = starting_grid(quotes)
        .into_iter()
        .map(|x| Vertex {
            x,
            cost: cost_at(x),
        })
        .collect();
    starts.sort_by(|p, q| p.cost.total_cmp(&q.cost));

    starts
        .into_iter()
        .take(5)
        .map(|start| {
            let mut best = start;
            // Restarting from the best point rebuilds a simplex that collapsed too early.
            for _ in 0..20 {
                let [m, ln_sigma] = best.x;
                let simplex = [best.x, [m + 0.05, ln_sigma], [m, ln_sigma + 0.3]];
                let next = minimize(simplex, project, cost_at, 500).unwrap_or(best);
                let settled = best.cost - next.cost <= 1e-6 * next.cost + 1e-16;
                best = next;
                if settled {
                    break;
                }
            }
            best
        })
        .min_by(|p, q| p.cost.total_cmp(&q.cost))
        .map(|best| Vertex {
            x: params(best.x),
            cost: best.cost,
        })
}

/// `[m, ln(sigma)]` around the quoted strikes.
fn starting_grid(quotes: &[(f64, f64)]) -> Vec<[f64; 2]> {
    let (lo, hi) = quotes
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (k, _)| {
            (lo.min(*k), hi.max(*k))
        });
    let width = (hi - lo).max(0.01);
    let offsets = [-1.0, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
    let sigmas = [0.005, 0.02, 0.05, 0.1, 0.2, 0.4, 0.8, 1.6, 3.2];
    offsets
        .iter()
        .flat_map(|offset| {
            sigmas
                .iter()
                .map(move |sigma| [lo + offset * width, (sigma * width).ln()])
        })
        .collect()
}

/// The least-squares `a`, `b` and `rho` for a given `m` and `sigma`, with `b >= 0`,
/// `|rho| <= MAX_RHO` and `b * (1 + |rho|) <= MAX_WING_SLOPE`.
fn solve_linear_part(quotes: &[(f64, f64)], m: f64, sigma: f64) -> SviParams {
    // w = a + slope * x + b * y, where x = k - m and y = sqrt(x^2 + sigma^2)
    let xy = |k: f64| {
        let x = k - m;
        (x, (x * x + sigma * sigma).sqrt())
    };
    let n = count(quotes);
    let (sum_x, sum_y, sum_w) = quotes
        .iter()
        .fold((0.0, 0.0, 0.0), |(sx, sy, sw), &(k, w)| {
            let (x, y) = xy(k);
            (sx + x, sy + y, sw + w)
        });
    let (mean_x, mean_y, mean_w) = (sum_x / n, sum_y / n, sum_w / n);
    let centered: Vec<[f64; 3]> = quotes
        .iter()
        .map(|&(k, w)| {
            let (x, y) = xy(k);
            [x - mean_x, y - mean_y, w - mean_w]
        })
        .collect();

    // Project out x, so that nearly parallel columns do not lose precision.
    let x_per_y = slope(centered.iter().map(|&[x, y, _]| (x, y)));
    let b = slope(centered.iter().map(|&[x, y, w]| (y - x_per_y * x, w)));
    let x_slope = slope(centered.iter().map(|&[x, y, w]| (x, w - b * y)));

    let allowed = x_slope.abs() <= MAX_RHO * b && b + x_slope.abs() <= MAX_WING_SLOPE;
    let (x_slope, b) = if allowed {
        (x_slope, b)
    } else {
        best_on_boundary(&centered)
    };
    let b = b.max(MIN_B);
    let rho = (x_slope / b).clamp(-MAX_RHO, MAX_RHO);
    [mean_w - b * (rho * mean_x + mean_y), b, rho, m, sigma]
}

/// The best `(b * rho, b)` on the edges of the allowed region.
///
/// The least-squares problem is convex, so its solution is here if the free one is not allowed.
fn best_on_boundary(centered: &[[f64; 3]]) -> (f64, f64) {
    let steepest_b = MAX_WING_SLOPE / (1.0 + MAX_RHO);
    let right = (MAX_RHO * steepest_b, steepest_b);
    let left = (-MAX_RHO * steepest_b, steepest_b);
    let top = (0.0, MAX_WING_SLOPE);
    let flat = (0.0, 0.0);

    let best_on_edge = |((p0, b0), (p1, b1)): ((f64, f64), (f64, f64))| {
        let (dp, db) = (p1 - p0, b1 - b0);
        let along = slope(
            centered
                .iter()
                .map(|&[x, y, w]| (dp * x + db * y, w - p0 * x - b0 * y)),
        )
        .clamp(0.0, 1.0);
        let (p, b) = (p0 + along * dp, b0 + along * db);
        let error: f64 = centered
            .iter()
            .map(|&[x, y, w]| (w - p * x - b * y).powi(2))
            .sum();
        (error, (p, b))
    };
    [(flat, right), (flat, left), (right, top), (left, top)]
        .map(best_on_edge)
        .into_iter()
        .min_by(|e, f| e.0.total_cmp(&f.0))
        .map_or(flat, |(_, best)| best)
}

/// Least-squares slope through the origin. Zero if every `x` is zero.
fn slope(points: impl Iterator<Item = (f64, f64)>) -> f64 {
    let (xx, xy) = points.fold((0.0, 0.0), |(xx, xy), (x, y)| (xx + x * x, xy + x * y));
    if xx > 0.0 {
        xy / xx
    } else {
        0.0
    }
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

    fn assert_recovers(svi: &Svi) {
        let market_vols: Vec<(f64, f64)> = (0..13)
            .map(|i| 70.0 + 5.0 * f64::from(i))
            .map(|k| (k, svi.implied_vol(k, svi.expiry)))
            .collect();
        let fit = calibrate_svi(&SviCalibInput {
            forward: svi.forward,
            expiry: svi.expiry,
            market_vols,
        })
        .unwrap();
        let fitted = Svi {
            a: fit.a,
            b: fit.b,
            rho: fit.rho,
            m: fit.m,
            sigma: fit.sigma,
            ..svi.clone()
        };
        // Includes strikes outside the quotes.
        for strike in [55.0, 70.0, 85.0, 100.0, 115.0, 130.0, 150.0] {
            let (got, expected) = (
                fitted.implied_vol(strike, svi.expiry),
                svi.implied_vol(strike, svi.expiry),
            );
            assert!(
                (got - expected).abs() < 1e-4,
                "rho {} expiry {} strike {strike}: got {got}, expected {expected}",
                svi.rho,
                svi.expiry
            );
        }
    }

    #[test]
    fn exact_smiles_are_recovered() {
        for expiry in [0.05, 0.25, 1.0, 2.0] {
            for rho in [-0.9, -0.5, -0.3, 0.0, 0.3, 0.8] {
                for (m, sigma) in [(0.0, 0.1), (-0.1, 0.3), (0.2, 0.05)] {
                    assert_recovers(&Svi {
                        a: 0.02 * expiry,
                        b: 0.15 * expiry.sqrt(),
                        rho,
                        m,
                        sigma,
                        forward: 100.0,
                        expiry,
                    });
                }
            }
        }
    }

    #[test]
    fn wings_stay_within_the_moment_bound() {
        // A V-shape far steeper than any arbitrage-free smile.
        let market_vols = vec![
            (80.0, 3.0),
            (90.0, 1.5),
            (100.0, 0.1),
            (110.0, 1.5),
            (120.0, 3.0),
        ];
        let fit = calibrate_svi(&SviCalibInput {
            forward: 100.0,
            expiry: 1.0,
            market_vols,
        })
        .unwrap();
        assert!(fit.b * (1.0 + fit.rho.abs()) <= MAX_WING_SLOPE + 1e-9);
    }

    #[test]
    fn unusable_quotes_are_an_error() {
        for quote in [
            (100.0, f64::NAN),
            (100.0, f64::INFINITY),
            (-1.0, 0.2),
            (0.0, 0.2),
        ] {
            let result = calibrate_svi(&SviCalibInput {
                forward: 100.0,
                expiry: 1.0,
                market_vols: vec![(90.0, 0.2), quote],
            });
            assert!(result.is_err(), "{quote:?}");
        }
    }
}
