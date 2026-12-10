//! MAVR parametric smile: closed-form implied vol without full calibration.

use serde::{Deserialize, Serialize};

use crate::VolSurface;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ParametricSmileParams {
    pub short: f64,
    pub long: f64,
    pub skew: f64,
    pub curve: f64,
    pub speed: f64,
    pub eps_skew: f64,
    pub eps_curve: f64,
    pub ref_spot: f64,
    pub vol_floor: f64,
    pub vol_cap: f64,
}

impl Default for ParametricSmileParams {
    fn default() -> Self {
        Self {
            short: 0.30,
            long: 0.22,
            skew: -0.05,
            curve: 0.10,
            speed: 2.0,
            eps_skew: 0.0,
            eps_curve: 0.0,
            ref_spot: 100.0,
            vol_floor: 0.005,
            vol_cap: 5.0,
        }
    }
}

impl ParametricSmileParams {
    pub fn atm_vol(&self, tau: f64) -> f64 {
        let t = tau.max(1e-8);
        self.long + (self.short - self.long) * (-self.speed * t).exp()
    }

    pub fn implied_vol(&self, forward: f64, strike: f64, tau: f64) -> f64 {
        let f = forward.max(1e-12);
        let k = (strike.max(1e-12) / f).ln();
        let atm = self.atm_vol(tau);
        let adj = (self.skew + self.eps_skew) * k + (self.curve + self.eps_curve) * k * k;
        let raw = atm + adj;
        raw.max(self.vol_floor)
            .min(self.vol_cap * atm.max(1e-8))
    }
}

/// Vol surface adapter: fixed forward, params drive smile/term structure.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ParametricSmile {
    pub params: ParametricSmileParams,
    pub forward: f64,
}

impl ParametricSmile {
    pub fn new(params: ParametricSmileParams, forward: f64) -> Self {
        Self {
            params,
            forward: forward.max(1e-12),
        }
    }
}

impl VolSurface for ParametricSmile {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        self.params.implied_vol(self.forward, strike, expiry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_params() -> ParametricSmileParams {
        ParametricSmileParams {
            short: 0.35,
            long: 0.20,
            speed: 2.0,
            skew: 0.0,
            curve: 0.0,
            eps_skew: 0.0,
            eps_curve: 0.0,
            ..Default::default()
        }
    }

    /// V-01: ATM term structure monotone decreasing to long.
    #[test]
    fn v01_atm_term_structure_monotone() {
        let p = base_params();
        let tenors = [0.25, 0.5, 1.0, 2.0, 5.0];
        let mut prev = f64::MAX;
        for t in tenors {
            let atm = p.atm_vol(t);
            assert!(atm < prev, "ATM must decrease in T (T={t})");
            prev = atm;
        }
        assert!((p.atm_vol(0.25) - p.short).abs() < 0.06);
        assert!((p.atm_vol(5.0) - p.long).abs() < 0.01);
        assert!(p.atm_vol(0.0) - p.short < 1e-6 || (p.atm_vol(1e-6) - p.short).abs() < 1e-4);
    }

    /// V-02: symmetric wings at zero skew.
    #[test]
    fn v02_symmetric_curve_zero_skew() {
        let p = ParametricSmileParams {
            short: 0.25,
            long: 0.25,
            speed: 2.0,
            skew: 0.0,
            curve: 0.15,
            ..Default::default()
        };
        let f = 100.0;
        let v_low = p.implied_vol(f, 90.0, 1.0);
        let v_high = p.implied_vol(f, 111.1, 1.0);
        assert!((v_low - v_high).abs() < 0.001);
    }

    /// V-03: negative skew: OTM put vol > ATM > OTM call.
    #[test]
    fn v03_skew_direction() {
        let p = ParametricSmileParams {
            short: 0.25,
            long: 0.25,
            speed: 2.0,
            skew: -0.06,
            curve: 0.10,
            ..Default::default()
        };
        let f = 100.0;
        let v_put = p.implied_vol(f, 90.0, 1.0);
        let v_atm = p.implied_vol(f, 100.0, 1.0);
        let v_call = p.implied_vol(f, 110.0, 1.0);
        assert!(v_put > v_atm);
        assert!(v_atm > v_call);
    }

    /// V-04: vol floor binding.
    #[test]
    fn v04_vol_floor_binding() {
        let p = ParametricSmileParams {
            short: 0.05,
            long: 0.05,
            speed: 2.0,
            skew: -0.30,
            curve: 0.0,
            vol_floor: 0.08,
            ..Default::default()
        };
        let v = p.implied_vol(100.0, 130.0, 1.0);
        assert!((v - 0.08).abs() < 1e-6);
    }

    /// V-05: vol cap binding (relative to ATM).
    #[test]
    fn v05_vol_cap_binding() {
        let p = ParametricSmileParams {
            short: 0.25,
            long: 0.25,
            speed: 2.0,
            skew: 0.0,
            curve: 2.0,
            vol_cap: 1.5,
            ..Default::default()
        };
        let v = p.implied_vol(100.0, 50.0, 1.0);
        assert!((v - 0.375).abs() < 0.001);
    }
}
