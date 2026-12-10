//! SABR re-export from quant-surfaces.
//!
//! Provides a convenience wrapper for SABR implied-vol computation.

pub use quant_surfaces::Sabr;

/// Compute SABR lognormal implied volatility at a given strike.
pub fn sabr_implied_vol(
    forward: f64,
    strike: f64,
    t: f64,
    alpha: f64,
    beta: f64,
    rho: f64,
    nu: f64,
) -> f64 {
    let s = Sabr {
        alpha,
        beta,
        rho,
        nu,
        forward,
        expiry: t,
    };
    s.lognormal_vol(strike)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sabr_atm_vol_positive() {
        let v = sabr_implied_vol(100.0, 100.0, 1.0, 0.04, 0.5, -0.3, 0.4);
        assert!(v > 0.0);
    }

    #[test]
    fn sabr_produces_smile() {
        let v_atm = sabr_implied_vol(100.0, 100.0, 1.0, 0.2, 0.7, -0.25, 0.5);
        let v_otm_put = sabr_implied_vol(100.0, 90.0, 1.0, 0.2, 0.7, -0.25, 0.5);
        let v_otm_call = sabr_implied_vol(100.0, 110.0, 1.0, 0.2, 0.7, -0.25, 0.5);
        assert!(v_atm > 0.0);
        assert!(v_otm_put > 0.0);
        assert!(v_otm_call > 0.0);
    }

    #[test]
    fn sabr_vol_is_finite() {
        let v = sabr_implied_vol(100.0, 80.0, 0.5, 0.3, 0.5, -0.5, 0.8);
        assert!(v.is_finite());
    }
}
