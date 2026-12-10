//! SVI re-export from quant-surfaces.
//!
//! Provides a convenience wrapper for SVI total-variance computation.

pub use quant_surfaces::Svi;

/// Compute SVI total variance at a given log-moneyness.
///
/// `k = log(strike / forward)`. The raw SVI formula:
///   w(k) = a + b · (ρ · (k − m) + sqrt((k − m)² + σ²))
pub fn svi_total_variance(k: f64, a: f64, b: f64, rho: f64, m: f64, sigma: f64) -> f64 {
    let dk = k - m;
    a + b * (rho * dk + (dk * dk + sigma * sigma).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svi_total_variance_at_atm() {
        let w = svi_total_variance(0.0, 0.04, 0.1, -0.5, 0.0, 0.2);
        assert!(w > 0.0);
    }

    #[test]
    fn svi_total_variance_is_finite() {
        let w = svi_total_variance(0.5, 0.04, 0.1, -0.5, 0.0, 0.2);
        assert!(w.is_finite());
    }

    #[test]
    fn svi_minimal_b_is_constant() {
        let w = svi_total_variance(0.5, 0.04, 0.0, -0.5, 0.0, 0.2);
        assert!((w - 0.04).abs() < 1e-12);
    }
}
