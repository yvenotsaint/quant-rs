//! Variance swap replication via log-strip.
//!
//! Replicates realized variance using a portfolio of log-weighted
//! options across strikes.

use crate::ModelError;

/// Variance swap fair strike via log-strip replication.
///
/// `strikes` and `weights` define the discrete option strip. `forward`
/// is the forward price of the underlying, `df` is the discount factor
/// to expiry, and `t` is time to expiry in years.
pub fn variance_swap_replication(
    strikes: &[f64],
    weights: &[f64],
    forward: f64,
    df: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if strikes.is_empty() || strikes.len() != weights.len() {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok(0.0);
    }

    if df <= 0.0 || forward <= 0.0 {
        return Err(ModelError::BadInput);
    }

    // Carr-Madan / CBOE VIX log-strip replication:
    // K_0 is the highest strike <= forward (or strikes[0] if all strikes > forward).
    let k0 = strikes
        .iter()
        .copied()
        .filter(|&k| k <= forward)
        .fold(strikes[0], f64::max);

    let sum: f64 = strikes
        .iter()
        .zip(weights.iter())
        .map(|(&k, &w)| w / (k * k))
        .sum();

    let variance = (2.0 / t) * (sum / df) - ((forward / k0 - 1.0).powi(2)) / t;
    Ok(variance.max(0.0))
}

/// Approximate convexity adjustment from variance swap rate to vol swap rate.
///
/// `vol_swap ≈ sqrt(var_swap) - var_of_var / (8 * var_swap^(3/2))`.
///
/// The adjustment is always negative (or zero), reflecting the fact that
/// `E[sqrt(X)] ≤ sqrt(E[X])` by Jensen's inequality.
pub fn vol_swap_convexity_adjustment(var_swap_rate: f64, var_of_var: f64, t: f64) -> f64 {
    if var_swap_rate <= 0.0 || t <= 0.0 {
        return 0.0;
    }
    let sqrt_var = var_swap_rate.sqrt();
    let adjustment = -var_of_var / (8.0 * var_swap_rate * sqrt_var);
    adjustment
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variance_swap_non_negative() {
        let strikes = vec![80.0, 90.0, 100.0, 110.0, 120.0];
        let weights = vec![5.0, 5.0, 5.0, 5.0, 5.0];
        let v = variance_swap_replication(&strikes, &weights, 100.0, 0.95, 1.0).unwrap();
        assert!(v >= 0.0);
    }

    #[test]
    fn empty_strikes_is_error() {
        let r = variance_swap_replication(&[], &[], 100.0, 0.95, 1.0);
        assert!(r.is_err());
    }

    #[test]
    fn t_zero_returns_zero() {
        let strikes = vec![90.0, 100.0, 110.0];
        let weights = vec![5.0, 5.0, 5.0];
        let v = variance_swap_replication(&strikes, &weights, 100.0, 1.0, 0.0).unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn convexity_adjustment_is_negative() {
        let adj = vol_swap_convexity_adjustment(0.04, 0.001, 1.0);
        assert!(adj < 0.0, "adj={adj}");
    }

    #[test]
    fn convexity_adjustment_zero_when_var_of_var_zero() {
        let adj = vol_swap_convexity_adjustment(0.04, 0.0, 1.0);
        assert!((adj).abs() < 1e-15);
    }

    #[test]
    fn vol_swap_less_than_sqrt_var() {
        let var_swap = 0.04; // 20% vol
        let var_of_var = 0.002;
        let adj = vol_swap_convexity_adjustment(var_swap, var_of_var, 1.0);
        let vol_swap = var_swap.sqrt() + adj;
        assert!(
            vol_swap < var_swap.sqrt(),
            "vol_swap={vol_swap} sqrt_var={}",
            var_swap.sqrt()
        );
    }
}
