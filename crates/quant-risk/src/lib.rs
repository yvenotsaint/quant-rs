//! quant-risk: VaR, expected shortfall, stress scenarios.
//!
//! Historical and parametric VaR, plus named stress scenarios (parallel
//! shift, vol bump, correlation break). MC-VaR lives in the sibling
//! `quant-mc` crate; this module only owns the statistical primitives.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RiskError {
    #[error("empty sample")]
    Empty,
    #[error("confidence must be in (0,1): got {0}")]
    BadConfidence(f64),
}

/// Historical VaR: the loss level exceeded with probability `1 - confidence`.
/// Positive returns are gains; positive VaR number is a positive loss.
pub fn historical_var(returns: &[f64], confidence: f64) -> Result<f64, RiskError> {
    if returns.is_empty() {
        return Err(RiskError::Empty);
    }
    if !(0.0..1.0).contains(&confidence) {
        return Err(RiskError::BadConfidence(confidence));
    }
    let mut sorted: Vec<f64> = returns.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((1.0 - confidence) * sorted.len() as f64).floor() as usize;
    let idx = idx.min(sorted.len().saturating_sub(1));
    Ok(-sorted[idx])
}

/// Expected shortfall (CVaR): average of the tail worse than VaR.
pub fn expected_shortfall(returns: &[f64], confidence: f64) -> Result<f64, RiskError> {
    if returns.is_empty() {
        return Err(RiskError::Empty);
    }
    if !(0.0..1.0).contains(&confidence) {
        return Err(RiskError::BadConfidence(confidence));
    }
    let mut sorted: Vec<f64> = returns.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let cutoff = ((1.0 - confidence) * sorted.len() as f64).ceil() as usize;
    let cutoff = cutoff.max(1).min(sorted.len());
    let tail = &sorted[..cutoff];
    Ok(-tail.iter().sum::<f64>() / cutoff as f64)
}

/// Named stress scenario. Shocks are expressed as *additive* for rates and
/// *multiplicative* for levels: callers interpret them per input.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StressScenario {
    pub name: String,
    pub rate_shift_bps: f64,
    pub vol_bump_abs: f64,
    pub correlation_adjust: f64,
    pub spot_bump_pct: f64,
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
}
