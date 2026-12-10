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
        let t = self.expiries[ei];
        let v = self.vols[ei][si];
        v * v * t
    }

    fn find_expiry_idx(&self, expiry: f64) -> Option<usize> {
        if expiry <= self.expiries[0] {
            return Some(0);
        }
        if expiry >= *self.expiries.last().unwrap() {
            return Some(self.expiries.len() - 2);
        }
        for i in 0..self.expiries.len() - 1 {
            if self.expiries[i] <= expiry && expiry <= self.expiries[i + 1] {
                return Some(i);
            }
        }
        None
    }

    fn find_strike_idx(&self, strike: f64) -> Option<usize> {
        if strike <= self.strikes[0] {
            return Some(0);
        }
        if strike >= *self.strikes.last().unwrap() {
            return Some(self.strikes.len() - 2);
        }
        for i in 0..self.strikes.len() - 1 {
            if self.strikes[i] <= strike && strike <= self.strikes[i + 1] {
                return Some(i);
            }
        }
        None
    }

    fn lerp_w(&self, strike: f64, expiry: f64) -> f64 {
        let ei = self.find_expiry_idx(expiry).unwrap_or(0);
        let si = self.find_strike_idx(strike).unwrap_or(0);
        let ei = ei.min(self.expiries.len() - 2);
        let si = si.min(self.strikes.len() - 2);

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
            (expiry - t0) / (t1 - t0)
        };
        let fk = if (k1 - k0).abs() < 1e-14 {
            0.0
        } else {
            (strike - k0) / (k1 - k0)
        };

        let ft = ft.clamp(0.0, 1.0);
        let fk = fk.clamp(0.0, 1.0);

        (1.0 - ft) * (1.0 - fk) * w00
            + ft * (1.0 - fk) * w10
            + (1.0 - ft) * fk * w01
            + ft * fk * w11
    }

    /// Dupire local volatility.
    ///
    /// sigma_loc^2(K,T) = dw/dT / (1 - K/(2w) * dw/dK + K^2/(4w) * (1/w * (dw/dK)^2 + d2w/dK2))
    ///
    /// We compute partial derivatives via central finite differences on the
    /// total-variance grid.
    pub fn local_vol(&self, strike: f64, expiry: f64) -> f64 {
        let t = expiry.max(1e-12);
        let k = strike.max(1e-12);

        let dk = if self.strikes.len() >= 2 {
            let raw = (self.strikes[1] - self.strikes[0]).abs();
            raw.max(1e-6)
        } else {
            k * 0.01
        };
        let dt = if self.expiries.len() >= 2 {
            let raw = (self.expiries[1] - self.expiries[0]).abs();
            raw.max(1e-8)
        } else {
            t * 0.01
        };

        let w = self.lerp_w(k, t).max(1e-12);

        let t_lo = (t - dt).max(1e-12);
        let t_hi = t + dt;
        let w_t_lo = self.lerp_w(k, t_lo);
        let w_t_hi = self.lerp_w(k, t_hi);
        let dw_dt = (w_t_hi - w_t_lo) / (t_hi - t_lo);

        let k_lo = k - dk;
        let k_hi = k + dk;
        let w_k_lo = self.lerp_w(k_lo, t);
        let w_k_hi = self.lerp_w(k_hi, t);
        let dw_dk = (w_k_hi - w_k_lo) / (k_hi - k_lo);
        let d2w_dk2 = (w_k_hi - 2.0 * w + w_k_lo) / (dk * dk);

        let numerator = dw_dt;
        let denom =
            1.0 - k / (2.0 * w) * dw_dk + k * k / (4.0 * w) * (1.0 / w * dw_dk * dw_dk + d2w_dk2);

        if denom <= 0.0 || numerator <= 0.0 {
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
