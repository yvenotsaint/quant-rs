use serde::{Deserialize, Serialize};

/// Local volatility surface derived from implied vol via the Dupire equation.
///
/// Stores a grid of implied vols indexed by expiry and strike. Local vol is
/// computed on the fly via finite differences of the total variance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalVolSurface {
    pub expiries: Vec<f64>,
    pub strikes: Vec<f64>,
    pub vols: Vec<Vec<f64>>,
    pub forward: f64,
}

impl LocalVolSurface {
    pub fn new(expiries: Vec<f64>, strikes: Vec<f64>, vols: Vec<Vec<f64>>, forward: f64) -> Self {
        Self {
            expiries,
            strikes,
            vols,
            forward,
        }
    }

    fn total_var(&self, ei: usize, si: usize) -> f64 {
        let Some(&t) = self.expiries.get(ei) else {
            return 0.0;
        };
        let Some(&v) = self.vols.get(ei).and_then(|row| row.get(si)) else {
            return 0.0;
        };
        v * v * t
    }

    fn find_expiry_idx(&self, expiry: f64) -> Option<usize> {
        if self.expiries.len() < 2 {
            return Some(0);
        }
        if expiry <= self.expiries[0] {
            return Some(0);
        }
        if let Some(&last) = self.expiries.last() {
            if expiry >= last {
                return Some(self.expiries.len() - 2);
            }
        }
        for i in 0..self.expiries.len() - 1 {
            if self.expiries[i] <= expiry && expiry <= self.expiries[i + 1] {
                return Some(i);
            }
        }
        None
    }

    fn find_strike_idx(&self, strike: f64) -> Option<usize> {
        if self.strikes.len() < 2 {
            return Some(0);
        }
        if strike <= self.strikes[0] {
            return Some(0);
        }
        if let Some(&last) = self.strikes.last() {
            if strike >= last {
                return Some(self.strikes.len() - 2);
            }
        }
        for i in 0..self.strikes.len() - 1 {
            if self.strikes[i] <= strike && strike <= self.strikes[i + 1] {
                return Some(i);
            }
        }
        None
    }

    fn lerp_w(&self, strike: f64, expiry: f64) -> f64 {
        if self.expiries.is_empty() || self.strikes.is_empty() || self.vols.is_empty() {
            return 0.0;
        }
        if self.expiries.len() == 1 && self.strikes.len() == 1 {
            return self.total_var(0, 0);
        }
        if self.expiries.len() == 1 {
            let si = self.find_strike_idx(strike).unwrap_or(0).min(self.strikes.len() - 2);
            let k0 = self.strikes[si];
            let k1 = self.strikes[si + 1];
            let fk = if (k1 - k0).abs() < 1e-14 { 0.0 } else { ((strike - k0) / (k1 - k0)).clamp(0.0, 1.0) };
            return (1.0 - fk) * self.total_var(0, si) + fk * self.total_var(0, si + 1);
        }
        if self.strikes.len() == 1 {
            let ei = self.find_expiry_idx(expiry).unwrap_or(0).min(self.expiries.len() - 2);
            let t0 = self.expiries[ei];
            let t1 = self.expiries[ei + 1];
            let ft = if (t1 - t0).abs() < 1e-14 { 0.0 } else { ((expiry - t0) / (t1 - t0)).clamp(0.0, 1.0) };
            return (1.0 - ft) * self.total_var(ei, 0) + ft * self.total_var(ei + 1, 0);
        }

        let ei = self.find_expiry_idx(expiry).unwrap_or(0).min(self.expiries.len() - 2);
        let si = self.find_strike_idx(strike).unwrap_or(0).min(self.strikes.len() - 2);

        let t0 = self.expiries[ei];
        let t1 = self.expiries[ei + 1];
        let k0 = self.strikes[si];
        let k1 = self.strikes[si + 1];

        let w00 = self.total_var(ei, si);
        let w10 = self.total_var(ei + 1, si);
        let w01 = self.total_var(ei, si + 1);
        let w11 = self.total_var(ei + 1, si + 1);

        let ft = if (t1 - t0).abs() < 1e-14 {
            0.0
        } else {
            ((expiry - t0) / (t1 - t0)).clamp(0.0, 1.0)
        };
        let fk = if (k1 - k0).abs() < 1e-14 {
            0.0
        } else {
            ((strike - k0) / (k1 - k0)).clamp(0.0, 1.0)
        };

        (1.0 - ft) * (1.0 - fk) * w00
            + ft * (1.0 - fk) * w10
            + (1.0 - ft) * fk * w01
            + ft * fk * w11
    }

    /// Gatheral Dupire local volatility in log-moneyness `y = ln(K / F)`:
    ///
    /// `sigma_loc^2(y, T) = (dw/dT) / (1 - (y/w) dw/dy + 0.25 * (-0.25 - 1/w + y^2/w^2) (dw/dy)^2 + 0.5 d2w/dy2)`
    pub fn local_vol(&self, strike: f64, expiry: f64) -> f64 {
        if self.expiries.is_empty() || self.strikes.is_empty() || self.vols.is_empty() {
            return 0.0;
        }
        let t = expiry.max(1e-12);
        let k = strike.max(1e-12);
        let fwd = if self.forward.is_finite() && self.forward > 0.0 {
            self.forward
        } else {
            k
        };
        let y = (k / fwd).ln();

        let dy = if self.strikes.len() >= 2 {
            let s0 = self.strikes[0].max(1e-12);
            let s1 = self.strikes[1].max(1e-12);
            (s1 / s0).ln().abs().clamp(1e-4, 0.05)
        } else {
            0.01
        };
        let dt = if self.expiries.len() >= 2 {
            let raw = (self.expiries[1] - self.expiries[0]).abs();
            raw.clamp(1e-6, 0.05)
        } else {
            (t * 0.01).max(1e-6)
        };

        let w = self.lerp_w(k, t).max(1e-12);

        let t_lo = (t - dt).max(1e-12);
        let t_hi = t + dt;
        let w_t_lo = self.lerp_w(k, t_lo);
        let w_t_hi = self.lerp_w(k, t_hi);
        let dw_dt = (w_t_hi - w_t_lo) / (t_hi - t_lo);

        let k_lo = fwd * (y - dy).exp();
        let k_hi = fwd * (y + dy).exp();
        let w_y_lo = self.lerp_w(k_lo, t);
        let w_y_hi = self.lerp_w(k_hi, t);
        let dw_dy = (w_y_hi - w_y_lo) / (2.0 * dy);
        let d2w_dy2 = (w_y_hi - 2.0 * w + w_y_lo) / (dy * dy);

        let numerator = dw_dt;
        let denom = 1.0 - (y / w) * dw_dy
            + 0.25 * (-0.25 - 1.0 / w + (y * y) / (w * w)) * dw_dy * dw_dy
            + 0.5 * d2w_dy2;

        if !denom.is_finite() || !numerator.is_finite() || denom <= 0.0 || numerator <= 0.0 {
            return 0.0;
        }

        (numerator / denom).sqrt()
    }

    /// Bilinear-interpolated implied vol from the stored vol grid.
    pub fn implied_vol_from_grid(&self, strike: f64, expiry: f64) -> f64 {
        let t = expiry.max(1e-12);
        let w = self.lerp_w(strike.max(1e-12), t).max(0.0);
        (w / t).sqrt()
    }
}

impl crate::VolSurface for LocalVolSurface {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        self.local_vol(strike, expiry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_vol_surface() -> LocalVolSurface {
        let expiries = vec![0.25, 0.5, 1.0, 2.0];
        let strikes = vec![80.0, 90.0, 100.0, 110.0, 120.0];
        let sigma = 0.2;
        let vols: Vec<Vec<f64>> = expiries
            .iter()
            .map(|_| strikes.iter().map(|_| sigma).collect())
            .collect();
        LocalVolSurface::new(expiries, strikes, vols, 100.0)
    }

    #[test]
    fn local_vol_positive_for_flat_surface() {
        let lvs = flat_vol_surface();
        let lv = lvs.local_vol(100.0, 1.0);
        assert!(
            lv > 0.0 && lv.is_finite(),
            "local vol should be positive, got {lv}"
        );
    }

    #[test]
    fn local_vol_near_20pct_for_flat_input() {
        let lvs = flat_vol_surface();
        let lv = lvs.local_vol(100.0, 1.0);
        assert!(
            (lv - 0.2).abs() < 0.1,
            "local vol should be near 0.2 for flat input, got {lv}"
        );
    }
}
