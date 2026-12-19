//! quant-risk: VaR, expected shortfall, stress scenarios.
//!
//! Historical and parametric (Gaussian) VaR & Expected Shortfall, plus
//! evaluatable named stress scenarios (parallel shift, vol bump, correlation
//! break, spot shock).

#![forbid(unsafe_code)]

pub mod xva;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RiskError {
    #[error("empty sample")]
    Empty,
    #[error("confidence must be in (0,1): got {0}")]
    BadConfidence(f64),
    #[error("invalid volatility: {0}")]
    BadVolatility(f64),
    #[error("invalid time grid or exposure dimensions: {0}")]
    BadGrid(String),
}

fn clean_sorted(returns: &[f64]) -> Result<Vec<f64>, RiskError> {
    let mut sorted: Vec<f64> = returns.iter().copied().filter(|x| x.is_finite()).collect();
    if sorted.is_empty() {
        return Err(RiskError::Empty);
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    Ok(sorted)
}

/// Historical VaR: the loss level exceeded with probability `1 - confidence`.
/// Positive returns are gains; positive VaR number is a positive loss.
/// Non-finite (`NaN`/`Inf`) samples are filtered before ranking.
pub fn historical_var(returns: &[f64], confidence: f64) -> Result<f64, RiskError> {
    if !(0.0..1.0).contains(&confidence) {
        return Err(RiskError::BadConfidence(confidence));
    }
    let sorted = clean_sorted(returns)?;
    let idx = ((1.0 - confidence) * sorted.len() as f64).floor() as usize;
    let idx = idx.min(sorted.len().saturating_sub(1));
    Ok(-sorted[idx])
}

/// Expected shortfall (CVaR): average of the tail worse than VaR.
pub fn expected_shortfall(returns: &[f64], confidence: f64) -> Result<f64, RiskError> {
    if !(0.0..1.0).contains(&confidence) {
        return Err(RiskError::BadConfidence(confidence));
    }
    let sorted = clean_sorted(returns)?;
    let cutoff = ((1.0 - confidence) * sorted.len() as f64).ceil() as usize;
    let cutoff = cutoff.max(1).min(sorted.len());
    let tail = &sorted[..cutoff];
    Ok(-tail.iter().sum::<f64>() / cutoff as f64)
}

/// Parametric (Gaussian) VaR for a return distribution `N(mean, std_dev^2)`.
/// Returns positive loss at confidence level `confidence in (0, 1)`.
pub fn parametric_var(mean: f64, std_dev: f64, confidence: f64) -> Result<f64, RiskError> {
    if !(0.0..1.0).contains(&confidence) {
        return Err(RiskError::BadConfidence(confidence));
    }
    if !std_dev.is_finite() || std_dev < 0.0 {
        return Err(RiskError::BadVolatility(std_dev));
    }
    let z = inv_norm_cdf(confidence);
    Ok(-(mean - z * std_dev))
}

/// Parametric (Gaussian) Expected Shortfall (CVaR) for `N(mean, std_dev^2)`.
pub fn parametric_expected_shortfall(
    mean: f64,
    std_dev: f64,
    confidence: f64,
) -> Result<f64, RiskError> {
    if !(0.0..1.0).contains(&confidence) {
        return Err(RiskError::BadConfidence(confidence));
    }
    if !std_dev.is_finite() || std_dev < 0.0 {
        return Err(RiskError::BadVolatility(std_dev));
    }
    let z = inv_norm_cdf(confidence);
    let pdf = (-0.5 * z * z).exp() / (2.0 * std::f64::consts::PI).sqrt();
    Ok(-mean + std_dev * pdf / (1.0 - confidence))
}

/// Acklam rational approximation to standard normal inverse CDF (~1e-9 accuracy).
fn inv_norm_cdf(p: f64) -> f64 {
    let a = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383577518672690e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    let b = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    let c = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    let d = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    let p_low = 0.02425;
    let p_high = 1.0 - p_low;
    if p < p_low {
        let q = (-2.0 * p.ln()).sqrt();
        (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    } else if p <= p_high {
        let q = p - 0.5;
        let r = q * q;
        (((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q
            / (((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    }
}

/// Named stress scenario. Shocks are expressed as *additive* for rates/vols/correlation
/// and *multiplicative percentage* for spot levels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StressScenario {
    pub name: String,
    pub rate_shift_bps: f64,
    pub vol_bump_abs: f64,
    pub correlation_adjust: f64,
    pub spot_bump_pct: f64,
}

/// Result of evaluating a [`StressScenario`] against a portfolio repricer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StressResult {
    pub scenario_name: String,
    pub base_npv: f64,
    pub stressed_npv: f64,
    pub pnl: f64,
}

impl StressScenario {
    /// Evaluate this stress scenario given a `base_npv` and a `reprice` closure receiving `&Self`.
    pub fn evaluate<E>(
        &self,
        base_npv: f64,
        reprice: impl FnOnce(&Self) -> Result<f64, E>,
    ) -> Result<StressResult, E> {
        let stressed_npv = reprice(self)?;
        Ok(StressResult {
            scenario_name: self.name.clone(),
            base_npv,
            stressed_npv,
            pnl: stressed_npv - base_npv,
        })
    }

    /// Evaluate a batch of scenarios against a shared repricer.
    pub fn evaluate_batch<E>(
        scenarios: &[Self],
        base_npv: f64,
        mut reprice: impl FnMut(&Self) -> Result<f64, E>,
    ) -> Result<Vec<StressResult>, E> {
        scenarios
            .iter()
            .map(|s| s.evaluate(base_npv, &mut reprice))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn var_on_symmetric_sample() {
        let returns: Vec<f64> = (-10..=10).map(|i| i as f64 / 100.0).collect();
        let var = historical_var(&returns, 0.95).unwrap();
        assert!(var > 0.0);
    }

    #[test]
    fn es_is_worse_than_var() {
        let returns = vec![-0.1, -0.08, -0.05, -0.02, 0.0, 0.02, 0.05, 0.08, 0.1];
        let var = historical_var(&returns, 0.9).unwrap();
        let es = expected_shortfall(&returns, 0.9).unwrap();
        assert!(es >= var);
    }

    #[test]
    fn parametric_var_and_es_match_normal_quantiles() {
        let var95 = parametric_var(0.0, 1.0, 0.95).unwrap();
        let es95 = parametric_expected_shortfall(0.0, 1.0, 0.95).unwrap();
        assert!((var95 - 1.6448536).abs() < 1e-5, "var95={var95}");
        assert!((es95 - 2.0627128).abs() < 1e-5, "es95={es95}");
        assert!(es95 > var95);
    }

    #[test]
    fn stress_scenario_evaluates_pnl() {
        let sc = StressScenario {
            name: "crash_20pct".into(),
            rate_shift_bps: -50.0,
            vol_bump_abs: 0.10,
            correlation_adjust: 0.15,
            spot_bump_pct: -0.20,
        };
        let res = sc
            .evaluate::<()>(100.0, |s| Ok(100.0 * (1.0 + s.spot_bump_pct)))
            .unwrap();
        assert!((res.pnl + 20.0).abs() < 1e-12);
    }
}
