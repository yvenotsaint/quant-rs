//! Margrabe formula for exchange options.
//!
//! Option to exchange asset 2 for asset 1. Reference: Margrabe (1978)
//! "The Value of an Option to Exchange One Asset for Another".

use crate::{norm_cdf, ModelError};

/// Price of an option to exchange asset 2 for asset 1.
///
/// At maturity the payoff is max(S1 − S2, 0). The formula is:
///   V = S1·e^(−q1·T)·N(d1) − S2·e^(−q2·T)·N(d2)
/// with σ = sqrt(σ1² + σ2² − 2·ρ·σ1·σ2).
pub fn margrabe(
    s1: f64,
    s2: f64,
    sigma1: f64,
    sigma2: f64,
    rho: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if s1 <= 0.0 || s2 <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok((s1 - s2).max(0.0));
    }

    let sigma = (sigma1 * sigma1 + sigma2 * sigma2 - 2.0 * rho * sigma1 * sigma2).sqrt();
    if sigma <= 0.0 {
        return Ok((s1 - s2).max(0.0));
    }

    let sqrt_t = t.sqrt();
    let d1 = ((s1 / s2).ln() + 0.5 * sigma * sigma * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;

    Ok(s1 * norm_cdf(d1) - s2 * norm_cdf(d2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_option_non_negative() {
        let p = margrabe(100.0, 100.0, 0.2, 0.3, 0.5, 1.0).unwrap();
        assert!(p >= 0.0);
    }

    #[test]
    fn deep_itm_exchange() {
        let p = margrabe(200.0, 100.0, 0.2, 0.2, 0.0, 1.0).unwrap();
        assert!(p > 90.0);
    }

    #[test]
    fn identical_assets_is_near_zero() {
        let p = margrabe(100.0, 100.0, 0.2, 0.2, 1.0, 1.0).unwrap();
        assert!(p < 1.0);
    }
}
