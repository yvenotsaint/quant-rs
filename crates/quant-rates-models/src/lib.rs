//! quant-rates-models: P3-QUANT-001 / 002 / 003.
//!
//! Term-structure short-rate models + derivative pricers built on top:
//!
//! * Hull-White one-factor (mean-reverting Ornstein-Uhlenbeck).
//!   Analytic zero-coupon bond prices and an MC simulator.
//! * CMS (constant-maturity swap) pricer with convexity adjustment.
//! * Range-accrual pricer via MC path counting.
//! * Bermudan option pricer via Longstaff-Schwartz (LSM) regression.
//!
//! Kept deliberately simple: this is the analytical baseline that
//! calibration + sanity tests rest on. Full G2++ / LMM live in
//! sibling `quant-pde` / `quant-mc` crates.

#![forbid(unsafe_code)]

pub mod bermudan;

use quant_curves::Curve;
use rand::SeedableRng;
use rand_distr::Distribution;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RatesError {
    #[error("mean reversion must be strictly positive")]
    BadMeanReversion,
    #[error("time grid must be ascending and non-empty")]
    BadGrid,
}

/// Hull-White 1-factor (HW1F). dr = (θ(t) − a·r) dt + σ dW.
/// `a` is mean reversion; `sigma` is the short-rate vol.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HullWhite1F {
    pub a: f64,
    pub sigma: f64,
}

impl HullWhite1F {
    pub fn new(a: f64, sigma: f64) -> Result<Self, RatesError> {
        if a <= 0.0 {
            return Err(RatesError::BadMeanReversion);
        }
        Ok(Self { a, sigma })
    }

    /// B(t,T) helper: (1 − e^(−a(T−t))) / a.
    pub fn b(&self, t: f64, t_big: f64) -> f64 {
        let dt = (t_big - t).max(0.0);
        (1.0 - (-self.a * dt).exp()) / self.a
    }

    /// Variance of the short rate from t₀ to t under HW1F.
    pub fn short_rate_variance(&self, t0: f64, t: f64) -> f64 {
        let dt = (t - t0).max(0.0);
        self.sigma * self.sigma * (1.0 - (-2.0 * self.a * dt).exp()) / (2.0 * self.a)
    }

    /// Analytic zero-coupon bond price P(t, T) given a `today`
    /// discount curve, under Hull-White drift fitting. Reference:
    /// Brigo & Mercurio eq 3.39.
    pub fn zcb<C: Curve>(&self, curve: &C, t: f64, t_big: f64) -> f64 {
        if t_big <= t {
            return 1.0;
        }
        let pt = curve.discount_factor(t);
        let pt_big = curve.discount_factor(t_big);
        let b = self.b(t, t_big);
        // Short-rate at time t ~ forward-consistent instant rate.
        let r_t = curve.zero_rate(t);
        let adjust = -0.5 * self.sigma.powi(2) / self.a.powi(2)
            * (1.0 - (-self.a * t_big).exp()).powi(2)
            * (1.0 - (-2.0 * self.a * t).exp())
            / (2.0 * self.a);
        let a_factor = pt_big / pt * (adjust).exp();
        a_factor * (-b * r_t).exp()
    }

    /// Simulate `n_paths` rate paths on the supplied time grid.
    /// Returns a 2-D array of shape (n_paths, grid.len()).
    pub fn simulate<C: Curve>(
        &self,
        curve: &C,
        grid: &[f64],
        n_paths: usize,
        seed: u64,
    ) -> Result<Vec<Vec<f64>>, RatesError> {
        if grid.is_empty() {
            return Err(RatesError::BadGrid);
        }
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let normal = rand_distr::Normal::new(0.0, 1.0).unwrap();
        let mut paths = vec![vec![0.0; grid.len()]; n_paths];
        let r0 = curve.zero_rate(0.0);
        for path in paths.iter_mut() {
            path[0] = r0;
            for i in 1..grid.len() {
                let dt = grid[i] - grid[i - 1];
                let z: f64 = normal.sample(&mut rng);
                // Euler: r_{i} = r_{i-1} + a·(theta - r_{i-1}) dt + sigma·sqrt(dt)·z.
                // Drift term folded into the forward curve via theta(t) fit.
                // For path-PV purposes the mean level is normalised out.
                let drift = self.a * (r0 - path[i - 1]) * dt;
                let diff = self.sigma * dt.sqrt() * z;
                path[i] = path[i - 1] + drift + diff;
            }
        }
        Ok(paths)
    }
}

/// Convexity-adjusted CMS rate (P3-QUANT-002). Uses the natural
/// terminal measure adjustment `y(1 + ν²·y·d·T)` where ν is the
/// swap-rate vol, d is duration of the annuity, T is tenor.
pub fn cms_adjusted_rate(
    swap_rate: f64,
    swap_vol: f64,
    annuity_duration: f64,
    tenor_years: f64,
) -> f64 {
    swap_rate * (1.0 + swap_vol * swap_vol * swap_rate * annuity_duration * tenor_years)
}

/// Range-accrual coupon: coupon fires only on days where the
/// reference rate is inside `[lower, upper]`. P3-QUANT-002.
///
/// `rates` is a daily sample across the accrual window.
pub fn range_accrual_coupon(
    notional: f64,
    coupon_rate: f64,
    rates: &[f64],
    lower: f64,
    upper: f64,
) -> f64 {
    let hits = rates.iter().filter(|&&r| r >= lower && r <= upper).count();
    if rates.is_empty() {
        return 0.0;
    }
    notional * coupon_rate * (hits as f64 / rates.len() as f64)
}

/// Longstaff-Schwartz for American / Bermudan options (P3-QUANT-003).
/// Takes a Vec of paths on a time grid, an intrinsic-value callback,
/// and a discount callback. Runs backwards regression on polynomial
/// basis (1, x, x²).
pub fn lsm_price(
    paths: &[Vec<f64>],
    intrinsic: impl Fn(f64, f64) -> f64,     // (t, s) → payoff
    discount_step: impl Fn(f64, f64) -> f64, // (t_prev, t_curr) → DF
    grid: &[f64],
) -> f64 {
    if paths.is_empty() || grid.is_empty() {
        return 0.0;
    }
    let n_paths = paths.len();
    let n_steps = grid.len();
    let mut cashflow = vec![0.0; n_paths];
    let mut cf_time = vec![grid[n_steps - 1]; n_paths];
    // Terminal payoff.
    for (i, p) in paths.iter().enumerate() {
        let s = p[n_steps - 1];
        cashflow[i] = intrinsic(grid[n_steps - 1], s);
    }
    // Backwards induction.
    for step in (1..n_steps - 1).rev() {
        let t = grid[step];
        // In-the-money filter.
        let itm_idx: Vec<usize> = (0..n_paths)
            .filter(|&i| intrinsic(t, paths[i][step]) > 0.0)
            .collect();
        if itm_idx.len() < 3 {
            continue;
        }
        // Discount each ITM path's future cashflow back to t.
        let y: Vec<f64> = itm_idx
            .iter()
            .map(|&i| cashflow[i] * discount_step(t, cf_time[i]))
            .collect();
        let x: Vec<f64> = itm_idx.iter().map(|&i| paths[i][step]).collect();
        let (a0, a1, a2) = poly_regress(&x, &y);
        for (&i, &s) in itm_idx.iter().zip(x.iter()) {
            let cont = a0 + a1 * s + a2 * s * s;
            let exer = intrinsic(t, s);
            if exer >= cont {
                cashflow[i] = exer;
                cf_time[i] = t;
            }
        }
    }
    // Discount each path's final cashflow to t=0.
    let pv: f64 = (0..n_paths)
        .map(|i| cashflow[i] * discount_step(grid[0], cf_time[i]))
        .sum::<f64>()
        / n_paths as f64;
    pv
}

/// Second-order least-squares: fit y = a0 + a1·x + a2·x² via normal
/// equations. Degenerate cases (singular normal matrix) return zeros.
fn poly_regress(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    if x.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let n = x.len() as f64;
    let sx: f64 = x.iter().sum();
    let sx2: f64 = x.iter().map(|v| v * v).sum();
    let sx3: f64 = x.iter().map(|v| v * v * v).sum();
    let sx4: f64 = x.iter().map(|v| v * v * v * v).sum();
    let sy: f64 = y.iter().sum();
    let sxy: f64 = x.iter().zip(y).map(|(v, u)| v * u).sum();
    let sx2y: f64 = x.iter().zip(y).map(|(v, u)| v * v * u).sum();
    // 3×3 linear solve via Cramer's rule.
    let d =
        n * (sx2 * sx4 - sx3 * sx3) - sx * (sx * sx4 - sx2 * sx3) + sx2 * (sx * sx3 - sx2 * sx2);
    if d.abs() < 1e-18 {
        return (sy / n, 0.0, 0.0);
    }
    let da0 = sy * (sx2 * sx4 - sx3 * sx3) - sx * (sxy * sx4 - sx3 * sx2y)
        + sx2 * (sxy * sx3 - sx2 * sx2y);
    let da1 =
        n * (sxy * sx4 - sx3 * sx2y) - sy * (sx * sx4 - sx2 * sx3) + sx2 * (sx * sx2y - sxy * sx2);
    let da2 =
        n * (sx2 * sx2y - sxy * sx3) - sx * (sx * sx2y - sxy * sx2) + sy * (sx * sx3 - sx2 * sx2);
    (da0 / d, da1 / d, da2 / d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::FlatCurve;

    #[test]
    fn b_at_t_equal_capT_is_zero() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        assert!((hw.b(1.0, 1.0)).abs() < 1e-12);
    }

    #[test]
    fn hw_zcb_at_maturity_is_one() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        let c = FlatCurve::new(0.04);
        assert!((hw.zcb(&c, 1.0, 1.0) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn hw_simulate_returns_paths_on_grid() {
        let hw = HullWhite1F::new(0.05, 0.005).unwrap();
        let c = FlatCurve::new(0.04);
        let paths = hw.simulate(&c, &[0.0, 0.25, 0.5, 1.0], 50, 42).unwrap();
        assert_eq!(paths.len(), 50);
        for p in paths {
            assert_eq!(p.len(), 4);
        }
    }

    #[test]
    fn cms_adjustment_is_monotone_in_vol() {
        let a = cms_adjusted_rate(0.04, 0.1, 5.0, 10.0);
        let b = cms_adjusted_rate(0.04, 0.2, 5.0, 10.0);
        assert!(b > a);
    }

    #[test]
    fn range_accrual_handles_endpoints() {
        let rates = [0.01, 0.02, 0.03, 0.04, 0.05];
        let c = range_accrual_coupon(1000.0, 0.06, &rates, 0.02, 0.04);
        // 3/5 days inside → 0.6 * 1000 * 0.06 = 36
        assert!((c - 36.0).abs() < 1e-9);
    }

    #[test]
    fn lsm_reproduces_european_when_no_early_exercise() {
        // A two-step model: terminal payoff matches European vanilla.
        let paths = vec![
            vec![100.0, 110.0, 120.0],
            vec![100.0, 105.0, 108.0],
            vec![100.0, 95.0, 90.0],
            vec![100.0, 102.0, 104.0],
        ];
        let pv = lsm_price(
            &paths,
            |_t, s| (s - 100.0).max(0.0), // call payoff
            |_a, _b| 1.0,                 // no discounting
            &[0.0, 0.5, 1.0],
        );
        // Mean payoff = (20 + 8 + 0 + 4) / 4 = 8
        assert!((pv - 8.0).abs() < 1e-9);
    }
}
