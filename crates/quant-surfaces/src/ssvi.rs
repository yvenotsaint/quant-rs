use crate::VolSurface;
use serde::{Deserialize, Serialize};

/// Gatheral's SSVI (Surface SVI) whole-surface parameterization.
///
/// Raw SSVI formula:
///   w(k) = theta/2 * (1 + rho*phi*k + sqrt((phi*k + rho)^2 + (1 - rho^2)))
/// where k = log(strike/forward), theta = sigma_atm^2 * T.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Ssvi {
    pub theta: f64,
    pub phi: f64,
    pub rho: f64,
    pub eta: f64,
    pub lambda: f64,
    pub forward: f64,
    pub expiry: f64,
}

impl Ssvi {
    pub fn total_variance(&self, strike: f64) -> f64 {
        let k = (strike / self.forward).ln();
        let theta = self.theta.max(1e-12);
        let rho = self.rho.clamp(-0.9999, 0.9999);
        let phi = self.phi.max(0.0);
        let pk = phi * k;
        let discriminant = (pk + rho).powi(2) + (1.0 - rho * rho);
        theta / 2.0 * (1.0 + rho * pk + discriminant.sqrt())
    }
}

impl VolSurface for Ssvi {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        if expiry <= 0.0 || self.expiry <= 0.0 {
            return 0.0;
        }
        let w = self.total_variance(strike);
        (w.max(0.0) / self.expiry).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ssvi() -> Ssvi {
        Ssvi {
            theta: 0.04,
            phi: 0.5,
            rho: -0.3,
            eta: 0.4,
            lambda: 0.1,
            forward: 100.0,
            expiry: 1.0,
        }
    }

    #[test]
    fn ssvi_produces_positive_vol() {
        let s = sample_ssvi();
        let v = s.implied_vol(100.0, 1.0);
        assert!(v > 0.0 && v.is_finite());
    }

    #[test]
    fn ssvi_otm_puts_higher_than_atm_for_negative_rho() {
        let s = sample_ssvi();
        let v_atm = s.implied_vol(100.0, 1.0);
        let v_otm_put = s.implied_vol(90.0, 1.0);
        let v_otm_call = s.implied_vol(110.0, 1.0);
        assert!(
            v_otm_put > v_atm,
            "OTM put vol should exceed ATM for rho < 0"
        );
        assert!(
            v_otm_call < v_atm,
            "OTM call vol should be below ATM for rho < 0"
        );
    }

    #[test]
    fn ssvi_zero_expiry_returns_zero() {
        let s = sample_ssvi();
        assert_eq!(s.implied_vol(100.0, 0.0), 0.0);
    }
}
