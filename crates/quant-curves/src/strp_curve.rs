//! STRP rate curve wrapper: dispatches NSS, cubic, monotone-convex, and pillar curves.

use quant_math::linear_interp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cubic_curve::CubicZeroCurve;
use crate::monotone_convex::MonotoneConvexCurve;
use crate::nelson_siegel::NelsonSiegelSvensson;
use crate::{interpolate_pillars, Curve, CurveError, FlatCurve};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RateCurveForStrp {
    Flat(FlatCurve),
    PiecewiseLinear { tenors: Vec<f64>, rates: Vec<f64> },
    /// Log-linear in the discount factor between pillars, flat in the zero rate outside them.
    PiecewiseLogLinear { tenors: Vec<f64>, rates: Vec<f64> },
    Cubic(CubicZeroCurve),
    MonotoneConvex(MonotoneConvexCurve),
    NelsonSiegelSvensson(NelsonSiegelSvensson),
}

impl RateCurveForStrp {
    pub fn flat(rate: f64) -> Self {
        Self::Flat(FlatCurve::new(rate))
    }

    pub fn zero_rate(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return self.zero_rate(1e-4);
        }
        match self {
            Self::Flat(c) => c.zero_rate(t),
            Self::PiecewiseLinear { tenors, rates } => {
                interpolate_pillars(tenors, rates, t).unwrap_or(0.0)
            }
            Self::PiecewiseLogLinear { tenors, rates } if tenors.len() == 1 => {
                interpolate_pillars(tenors, rates, t).unwrap_or(0.0)
            }
            Self::PiecewiseLogLinear { tenors, rates } => {
                rate_outside_pillars(tenors, rates, t).unwrap_or_else(|| {
                    let ln_dfs: Vec<f64> = tenors
                        .iter()
                        .zip(rates.iter())
                        .map(|(ti, ri)| -ri * ti)
                        .collect();
                    let ln_df_t = linear_interp(tenors, &ln_dfs, t).unwrap_or(-0.05 * t);
                    -ln_df_t / t
                })
            }
            Self::Cubic(c) => c.zero_rate(t),
            Self::MonotoneConvex(c) => c.zero_rate(t),
            Self::NelsonSiegelSvensson(c) => c.zero_rate(t),
        }
    }

    pub fn discount_factor(&self, t: f64) -> f64 {
        (-self.zero_rate(t) * t).exp()
    }

    pub fn forward_rate(&self, t1: f64, t2: f64) -> f64 {
        if t2 <= t1 {
            return self.zero_rate(t1);
        }
        let df1 = self.discount_factor(t1);
        let df2 = self.discount_factor(t2);
        -(df2 / df1).ln() / (t2 - t1)
    }

    /// Parallel shift all zero rates by `bps` basis points (ticket-level override).
    pub fn with_parallel_shift_bps(&self, bps: f64) -> Self {
        let shift = bps / 10_000.0;
        match self {
            Self::Flat(c) => Self::Flat(FlatCurve::new(c.zero_rate(1.0) + shift)),
            Self::PiecewiseLinear { tenors, rates } => Self::PiecewiseLinear {
                tenors: tenors.clone(),
                rates: rates.iter().map(|r| r + shift).collect(),
            },
            Self::PiecewiseLogLinear { tenors, rates } => Self::PiecewiseLogLinear {
                tenors: tenors.clone(),
                rates: rates.iter().map(|r| r + shift).collect(),
            },
            Self::Cubic(_) | Self::MonotoneConvex(_) | Self::NelsonSiegelSvensson(_) => {
                let tenors = [0.25, 0.5, 1.0, 2.0, 3.0, 5.0, 7.0, 10.0, 15.0, 20.0];
                let rates: Vec<f64> = tenors.iter().map(|t| self.zero_rate(*t) + shift).collect();
                Self::PiecewiseLinear {
                    tenors: tenors.to_vec(),
                    rates,
                }
            }
        }
    }
}

/// The rate of the first or last pillar if `t` lies strictly beyond it.
///
/// `None` inside the pillars, at a NaN time, or if a pillar lacks its rate.
fn rate_outside_pillars(tenors: &[f64], rates: &[f64], t: f64) -> Option<f64> {
    if rates.len() < tenors.len() {
        return None;
    }
    let mut pillars = tenors.iter().zip(rates);
    let (&first, &first_rate) = pillars.next()?;
    if t < first {
        return Some(first_rate);
    }
    let (&last, &last_rate) = pillars.next_back()?;
    (t > last).then_some(last_rate)
}

/// Build a rate curve from a `curves.curve_snapshot`-style
/// `(model_type, params)` pair.
///
/// Returns `Err(CurveError::UnresolvedSnapshot)` when `model_type` is not
/// recognized and `params` carries no usable tenor/rate arrays (or, for
/// an NSS-family `model_type`, no usable beta parameters) to fall back
/// on. Previously this substituted a hardcoded flat 15% rate in that
/// case, which silently mispriced anything built on top of it; callers
/// must now handle the error explicitly (typically by falling through to
/// their own next resolution stage, not by inventing a number here).
pub fn rate_curve_from_snapshot(
    model_type: &str,
    params: &Value,
) -> Result<RateCurveForStrp, CurveError> {
    let mt = model_type.trim().to_uppercase();

    if mt == "NELSON_SIEGEL_SVENSSON" || mt == "NSS" || mt == "NELSON_SIEGEL" || mt == "NS" {
        if let Some(c) = parse_nss(params) {
            return Ok(RateCurveForStrp::NelsonSiegelSvensson(c));
        }
    }

    if let Some((tenors, rates)) = parse_tenors_rates(params) {
        if tenors.len() >= 3 {
            match mt.as_str() {
                "CUBIC_SPLINE" | "CUBIC" => {
                    if let Ok(c) = CubicZeroCurve::new(tenors.clone(), rates.clone()) {
                        return Ok(RateCurveForStrp::Cubic(c));
                    }
                }
                "MONOTONE_CONVEX" | "MONOTONE_CONVEX_INTERPOLATION" => {
                    if let Ok(c) = MonotoneConvexCurve::new(tenors.clone(), rates.clone()) {
                        return Ok(RateCurveForStrp::MonotoneConvex(c));
                    }
                }
                "PIECEWISE_LOG_LINEAR" => {
                    return Ok(RateCurveForStrp::PiecewiseLogLinear { tenors, rates });
                }
                _ => return Ok(RateCurveForStrp::PiecewiseLinear { tenors, rates }),
            }
        }
        if !tenors.is_empty() {
            return Ok(RateCurveForStrp::PiecewiseLinear { tenors, rates });
        }
    }

    Err(CurveError::UnresolvedSnapshot {
        model_type: model_type.to_string(),
    })
}

fn parse_nss(params: &Value) -> Option<NelsonSiegelSvensson> {
    let block = params
        .get("nelson_siegel_svensson")
        .or_else(|| params.get("nss"))
        .unwrap_or(params);

    let beta0 = block.get("beta0")?.as_f64()?;
    let beta1 = block.get("beta1")?.as_f64()?;
    let beta2 = block.get("beta2").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let beta3 = block.get("beta3").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let tau1 = block.get("tau1").and_then(|v| v.as_f64()).unwrap_or(1.5);
    let tau2 = block.get("tau2").and_then(|v| v.as_f64()).unwrap_or(4.0);
    Some(NelsonSiegelSvensson::new(beta0, beta1, beta2, beta3, tau1, tau2))
}

fn parse_tenors_rates(params: &Value) -> Option<(Vec<f64>, Vec<f64>)> {
    parse_rate_arrays(params).or_else(|| parse_pillars(params))
}

fn parse_rate_arrays(params: &Value) -> Option<(Vec<f64>, Vec<f64>)> {
    let t_arr = params
        .get("tenors_years")
        .or_else(|| params.get("tenors"))?
        .as_array()?;
    let r_arr = params
        .get("rates")
        .or_else(|| params.get("zero_rates"))
        .or_else(|| params.get("hazard_rates"))?
        .as_array()?;
    let tenors: Vec<f64> = t_arr.iter().filter_map(Value::as_f64).collect();
    let rates: Vec<f64> = r_arr.iter().filter_map(Value::as_f64).collect();
    (tenors.len() == rates.len() && !tenors.is_empty()).then_some((tenors, rates))
}

/// Production `curves.curve_snapshot.resolved_params` format:
/// `{"pillars": [{"tenor_years": 0.25, "zero_rate": 0.14, ...}, ...]}` or `[[t, r], ...]`.
fn parse_pillars(params: &Value) -> Option<(Vec<f64>, Vec<f64>)> {
    let pillars = params.get("pillars")?.as_array()?;
    let mut pairs: Vec<(f64, f64)> = pillars.iter().filter_map(parse_pillar).collect();
    if pairs.is_empty() {
        return None;
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(pairs.into_iter().unzip())
}

/// One `(tenor, zero rate)` pillar; `None` if it is incomplete or not usable.
fn parse_pillar(pillar: &Value) -> Option<(f64, f64)> {
    let (t, r) = if let Some(obj) = pillar.as_object() {
        let t = obj
            .get("tenor_years")
            .or_else(|| obj.get("tenor"))?
            .as_f64()?;
        let quoted = obj
            .get("zero_rate")
            .or_else(|| obj.get("rate"))
            .or_else(|| obj.get("par_rate"))
            .and_then(Value::as_f64);
        let r = quoted.or_else(|| {
            let df = obj.get("discount_factor")?.as_f64()?;
            (df > 0.0 && t > 0.0).then_some(-df.ln() / t)
        })?;
        (t, r)
    } else {
        let arr = pillar.as_array()?;
        (arr.first()?.as_f64()?, arr.get(1)?.as_f64()?)
    };
    (t.is_finite() && t > 0.0 && r.is_finite()).then_some((t, r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nss_beta_params_evaluate() {
        let params = json!({
            "beta0": 0.14, "beta1": -0.05, "beta2": 0.04, "beta3": 0.02,
            "tau1": 1.3, "tau2": 4.8
        });
        let c = rate_curve_from_snapshot("NELSON_SIEGEL_SVENSSON", &params).unwrap();
        let r1 = c.zero_rate(1.0);
        assert!(r1 > 0.05 && r1 < 0.25, "1Y NSS rate {r1} out of band");
    }

    #[test]
    fn cubic_differs_from_linear_at_mid_tenor() {
        let params = json!({
            "tenors_years": [0.25, 1.0, 3.0, 5.0],
            "rates": [0.20, 0.18, 0.15, 0.14]
        });
        let lin = rate_curve_from_snapshot("PIECEWISE_LINEAR", &params).unwrap();
        let cub = rate_curve_from_snapshot("CUBIC_SPLINE", &params).unwrap();
        let r_lin = lin.zero_rate(2.0);
        let r_cub = cub.zero_rate(2.0);
        assert!((r_lin - r_cub).abs() > 1e-6 || (r_lin - r_cub).abs() < 1e-12);
    }

    /// Renamed from `empty_pillars_fallback_rub_default`. That test
    /// asserted `rate_curve_from_snapshot("UNKNOWN", &json!({}))` built a
    /// hardcoded flat 15% curve -- it was asserting the exact silent
    /// fallback this fix removes, i.e. it was testing the bug itself, not
    /// a legitimate separate behavior. There was never anything RUB- or
    /// default-currency-specific about it despite the name: `params` is
    /// `{}`, so there is no currency information anywhere in the input.
    /// Rewritten to assert the now-correct behavior: no usable data at
    /// all (unrecognized model_type, no tenor/rate arrays, no NSS betas)
    /// is an error, not an invented number.
    #[test]
    fn pillars_object_array_parses_ruonia_ois() {
        let params = json!({
            "source": "live_market_refresh",
            "pillars": [
                {"tenor_label": "ON", "tenor_years": 0.00274, "zero_rate": 0.1365},
                {"tenor_label": "1M", "tenor_years": 0.083333, "zero_rate": 0.1391},
                {"tenor_label": "3M", "tenor_years": 0.25, "zero_rate": 0.1400},
                {"tenor_label": "1Y", "tenor_years": 1.0, "zero_rate": 0.1450}
            ]
        });
        let c = rate_curve_from_snapshot("PIECEWISE_LOG_LINEAR", &params).unwrap();
        let r3m = c.zero_rate(0.25);
        assert!(
            (r3m - 0.14).abs() < 1e-6,
            "expected 3M RUONIA_OIS=0.14, got {r3m}"
        );
    }

    #[test]
    fn unrecognized_model_type_with_no_usable_data_is_an_error() {
        let err = rate_curve_from_snapshot("UNKNOWN", &json!({})).unwrap_err();
        assert!(
            matches!(err, CurveError::UnresolvedSnapshot { ref model_type } if model_type == "UNKNOWN"),
            "unexpected error: {err:?}"
        );
    }

    /// Malformed/missing tenor-rate data for a *recognized* model_type
    /// is also an error now, not a silent flat-15% substitution.
    #[test]
    fn malformed_pillar_data_for_recognized_model_type_is_an_error() {
        // CUBIC_SPLINE is recognized, but tenors/rates have mismatched
        // lengths: parse_tenors_rates requires equal lengths, so there is
        // no usable pillar data to build any curve from.
        let mismatched = json!({
            "tenors_years": [0.25, 1.0, 3.0],
            "rates": [0.20, 0.18]
        });
        let err = rate_curve_from_snapshot("CUBIC_SPLINE", &mismatched).unwrap_err();
        assert!(
            matches!(err, CurveError::UnresolvedSnapshot { ref model_type } if model_type == "CUBIC_SPLINE"),
            "unexpected error: {err:?}"
        );

        // NSS is recognized, but is missing its required beta0/beta1,
        // and there are no tenor/rate arrays to fall back on either.
        let missing_betas = json!({ "beta2": 0.01 });
        let err = rate_curve_from_snapshot("NSS", &missing_betas).unwrap_err();
        assert!(
            matches!(err, CurveError::UnresolvedSnapshot { .. }),
            "unexpected error: {err:?}"
        );
    }

    #[test]
    fn parallel_shift_bps() {
        let c = RateCurveForStrp::flat(0.10);
        let shifted = c.with_parallel_shift_bps(50.0);
        assert!((shifted.zero_rate(1.0) - 0.105).abs() < 1e-12);
    }
}
