use crate::{Sabr, VolSurface};
use serde::{Deserialize, Serialize};

/// Shifted SABR for negative-rate environments.
///
/// Applies standard SABR to `forward + shift` and `strike + shift`.
/// Typical shift for EURIBOR: 0.03.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ShiftedSabr {
    pub alpha: f64,
    pub beta: f64,
    pub rho: f64,
    pub nu: f64,
    pub shift: f64,
    pub forward: f64,
    pub expiry: f64,
}

impl ShiftedSabr {
    pub fn inner_sabr(&self) -> Sabr {
        Sabr {
            alpha: self.alpha,
            beta: self.beta,
            rho: self.rho,
            nu: self.nu,
            forward: self.forward + self.shift,
            expiry: self.expiry,
        }
    }

    pub fn lognormal_vol(&self, strike: f64) -> f64 {
        self.inner_sabr().lognormal_vol(strike + self.shift)
    }
}

impl VolSurface for ShiftedSabr {
    fn implied_vol(&self, strike: f64, _expiry: f64) -> f64 {
        self.lognormal_vol(strike)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_shifted() -> ShiftedSabr {
        ShiftedSabr {
            alpha: 0.04,
            beta: 0.5,
            rho: -0.3,
            nu: 0.4,
            shift: 0.03,
            forward: -0.01,
            expiry: 1.0,
        }
    }

    #[test]
    fn shifted_sabr_produces_positive_vol() {
        let s = sample_shifted();
        let v = s.lognormal_vol(-0.02);
        assert!(v > 0.0 && v.is_finite());
    }

    #[test]
    fn shifted_equals_unshifted_when_shift_zero() {
        let unshifted = Sabr {
            alpha: 0.3,
            beta: 0.5,
            rho: -0.2,
            nu: 0.5,
            forward: 100.0,
            expiry: 1.0,
        };
        let shifted = ShiftedSabr {
            alpha: 0.3,
            beta: 0.5,
            rho: -0.2,
            nu: 0.5,
            shift: 0.0,
            forward: 100.0,
            expiry: 1.0,
        };
        let v1 = unshifted.lognormal_vol(100.0);
        let v2 = shifted.lognormal_vol(100.0);
        assert!((v1 - v2).abs() < 1e-12);
    }
}
