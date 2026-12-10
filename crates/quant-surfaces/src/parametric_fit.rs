//! Fit MAVR PARAMETRIC_SMILE parameters to market vol slices.

use serde::{Deserialize, Serialize};

use crate::{ParametricSmile, ParametricSmileParams, SurfaceError, VolSurface};

#[derive(Debug, Clone)]
pub struct MarketVolPoint {
    pub strike: f64,
    pub iv: f64,
}

#[derive(Debug, Clone)]
pub struct MarketVolSlice {
    pub t_years: f64,
    pub forward: f64,
    pub weight: f64,
    pub points: Vec<MarketVolPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParametricFitQuality {
    pub rmse: f64,
    pub max_abs_err: f64,
    pub n_points: usize,
    pub n_slices: usize,
}

#[derive(Debug, Clone)]
pub struct ParametricFitResult {
    pub params: ParametricSmileParams,
    pub quality: ParametricFitQuality,
}

fn lin_interp(x: f64, xs: &[f64], ys: &[f64]) -> Option<f64> {
    if xs.is_empty() || ys.len() != xs.len() || !x.is_finite() {
        return None;
    }
    if x <= xs[0] {
        return Some(ys[0]);
    }
    if x >= xs[xs.len() - 1] {
        return Some(ys[ys.len() - 1]);
    }
    for i in 0..xs.len() - 1 {
        if x >= xs[i] && x <= xs[i + 1] {
            let w = if (xs[i + 1] - xs[i]).abs() > 1e-12 {
                (x - xs[i]) / (xs[i + 1] - xs[i])
            } else {
                0.0
            };
            return Some(ys[i] + w * (ys[i + 1] - ys[i]));
        }
    }
    None
}

fn atm_from_slice(forward: f64, points: &[(f64, f64)]) -> Option<f64> {
    let mut strikes: Vec<f64> = points.iter().map(|p| p.0).collect();
    let mut vols: Vec<f64> = points.iter().map(|p| p.1).collect();
    let order: Vec<usize> = (0..strikes.len())
        .filter(|&i| strikes[i] > 0.0 && vols[i].is_finite() && vols[i] > 0.0)
        .collect();
    if order.is_empty() {
        return None;
    }
    strikes = order.iter().map(|&i| strikes[i]).collect();
    vols = order.iter().map(|&i| vols[i]).collect();
    lin_interp(forward, &strikes, &vols)
}

fn atm_model(short: f64, long: f64, speed: f64, t: f64) -> f64 {
    long + (short - long) * (-speed * t.max(1e-8)).exp()
}

fn evaluate_fit(
    short: f64,
    long: f64,
    speed: f64,
    skew: f64,
    curve: f64,
    slices: &[MarketVolSlice],
    base: &ParametricSmileParams,
) -> ParametricFitQuality {
    let mut params = *base;
    params.short = short;
    params.long = long;
    params.speed = speed;
    params.skew = skew;
    params.curve = curve;

    let mut sse = 0.0;
    let mut wsum = 0.0;
    let mut n = 0usize;
    let mut max_err = 0.0_f64;
    let mut n_slices = 0usize;

    for sl in slices {
        if sl.points.is_empty() {
            continue;
        }
        n_slices += 1;
        let surf = ParametricSmile::new(params, sl.forward);
        for pt in &sl.points {
            let model = surf.implied_vol(pt.strike, sl.t_years);
            let err = model - pt.iv;
            let w = sl.weight.max(1.0);
            sse += w * err * err;
            wsum += w;
            max_err = max_err.max(err.abs());
            n += 1;
        }
    }
    let rmse = if wsum > 0.0 {
        (sse / wsum).sqrt()
    } else {
        f64::MAX
    };
    ParametricFitQuality {
        rmse,
        max_abs_err: max_err,
        n_points: n,
        n_slices,
    }
}

struct TermSlice {
    t_years: f64,
    weight: f64,
    atm: f64,
}

fn grid_search_term_structure(slices: &[TermSlice]) -> (f64, f64, f64) {
    let mut best = (0.30_f64, 0.22_f64, 2.0_f64);
    let mut best_sse = f64::MAX;
    let mut short = 0.10_f64;
    while short <= 0.80 {
        let mut long = 0.08_f64;
        while long <= 0.70 {
            let mut speed = 0.25_f64;
            while speed <= 8.0 {
                let mut sse = 0.0;
                let mut wsum = 0.0;
                for sl in slices {
                    let model = atm_model(short, long, speed, sl.t_years);
                    let err = model - sl.atm;
                    sse += sl.weight * err * err;
                    wsum += sl.weight;
                }
                if wsum > 0.0 {
                    sse /= wsum;
                }
                if sse < best_sse {
                    best_sse = sse;
                    best = (short, long, speed);
                }
                speed += 0.25;
            }
            long += 0.02;
        }
        short += 0.02;
    }
    best
}

fn grid_search_smile(
    short: f64,
    long: f64,
    speed: f64,
    slices: &[MarketVolSlice],
    base: &ParametricSmileParams,
) -> (f64, f64, ParametricFitQuality) {
    let mut best_skew = -0.05;
    let mut best_curve = 0.10;
    let mut best_q = evaluate_fit(short, long, speed, best_skew, best_curve, slices, base);

    let mut skew = -0.35_f64;
    while skew <= 0.15 {
        let mut curve = 0.0_f64;
        while curve <= 0.60 {
            let q = evaluate_fit(short, long, speed, skew, curve, slices, base);
            if q.rmse < best_q.rmse {
                best_q = q;
                best_skew = skew;
                best_curve = curve;
            }
            curve += 0.02;
        }
        skew += 0.01;
    }
    (best_skew, best_curve, best_q)
}

fn median_forward(slices: &[MarketVolSlice]) -> f64 {
    let mut fs: Vec<f64> = slices.iter().map(|s| s.forward).filter(|f| *f > 0.0).collect();
    if fs.is_empty() {
        return 100.0;
    }
    fs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    fs[fs.len() / 2]
}

/// Fit PARAMETRIC_SMILE to MOEX-style vol slices.
pub fn fit_parametric_smile(slices: &[MarketVolSlice]) -> Result<ParametricFitResult, SurfaceError> {
    if slices.is_empty() {
        return Err(SurfaceError::CalibrationFailed(
            "no market vol slices".into(),
        ));
    }

    let mut term_slices = Vec::new();
    for sl in slices {
        let pts: Vec<(f64, f64)> = sl.points.iter().map(|p| (p.strike, p.iv)).collect();
        let Some(atm) = atm_from_slice(sl.forward, &pts) else {
            continue;
        };
        term_slices.push(TermSlice {
            t_years: sl.t_years,
            weight: sl.weight.max(1.0),
            atm,
        });
    }
    if term_slices.is_empty() {
        return Err(SurfaceError::CalibrationFailed(
            "could not extract ATM vol from any slice".into(),
        ));
    }

    let (short, long, speed) = grid_search_term_structure(&term_slices);

    let mut params = ParametricSmileParams::default();
    params.ref_spot = median_forward(slices);
    params.short = short;
    params.long = long;
    params.speed = speed;
    params.eps_skew = 0.0;
    params.eps_curve = 0.0;

    let (skew, curve, quality) = grid_search_smile(short, long, speed, slices, &params);
    params.skew = skew;
    params.curve = curve;

    Ok(ParametricFitResult { params, quality })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VolSurface;

    fn synth_slices(true_params: ParametricSmileParams, forwards: &[(f64, f64)]) -> Vec<MarketVolSlice> {
        forwards
            .iter()
            .map(|&(t, f)| {
                let surf = ParametricSmile::new(true_params, f);
                let strikes: Vec<f64> = (0..11)
                    .map(|i| {
                        let lo = 0.72_f64.ln();
                        let hi = 1.28_f64.ln();
                        let k = lo + (hi - lo) * (i as f64 / 10.0);
                        f * k.exp()
                    })
                    .collect();
                MarketVolSlice {
                    t_years: t,
                    forward: f,
                    weight: 1000.0,
                    points: strikes
                        .into_iter()
                        .map(|k| MarketVolPoint {
                            strike: k,
                            iv: surf.implied_vol(k, t),
                        })
                        .collect(),
                }
            })
            .collect()
    }

    #[test]
    fn recovers_known_params_within_tolerance() {
        let true_params = ParametricSmileParams {
            short: 0.35,
            long: 0.20,
            skew: -0.08,
            curve: 0.15,
            speed: 1.5,
            ref_spot: 320.0,
            ..Default::default()
        };
        let slices = synth_slices(
            true_params,
            &[(0.08, 320.0), (0.25, 320.0), (0.5, 320.0), (1.0, 320.0)],
        );
        let fit = fit_parametric_smile(&slices).expect("fit");
        assert!(fit.quality.rmse < 0.015, "rmse={}", fit.quality.rmse);
        assert!((fit.params.short - true_params.short).abs() < 0.06);
        assert!((fit.params.long - true_params.long).abs() < 0.06);
        assert!((fit.params.skew - true_params.skew).abs() < 0.03);
        assert!((fit.params.speed - true_params.speed).abs() < 1.0);
    }
}
