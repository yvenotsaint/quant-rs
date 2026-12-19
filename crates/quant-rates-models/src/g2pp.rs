//! Two-factor Gaussian additive short-rate model (G2++ / 2-factor Hull-White).
//!
//! Reference: Brigo & Mercurio (2006), Chapter 4:
//!   r(t) = x(t) + y(t) + phi(t)
//!   dx(t) = -a x(t) dt + sigma dW_1(t),  x(0) = 0
//!   dy(t) = -b y(t) dt + eta   dW_2(t),  y(0) = 0
//!   dW_1 dW_2 = rho dt
//!
//! Matches QuantLib's `G2` model for zero-coupon bond reconstruction, exact 2D OU
//! path simulation, and closed-form European ZCB option / caplet pricing.

use crate::RatesError;
use quant_curves::Curve;
use rand::SeedableRng;
use rand_distr::Distribution;
use serde::{Deserialize, Serialize};

/// Two-factor Gaussian short-rate model (G2++).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct G2pp {
    pub a: f64,
    pub sigma: f64,
    pub b: f64,
    pub eta: f64,
    pub rho: f64,
}

impl G2pp {
    pub fn new(a: f64, sigma: f64, b: f64, eta: f64, rho: f64) -> Result<Self, RatesError> {
        if a <= 0.0 || b <= 0.0 || sigma < 0.0 || eta < 0.0 || !(-1.0..=1.0).contains(&rho) {
            return Err(RatesError::BadMeanReversion);
        }
        Ok(Self {
            a,
            sigma,
            b,
            eta,
            rho,
        })
    }

    /// `B(z, tau) = (1 - e^{-z * tau}) / z`.
    pub fn b_factor(z: f64, tau: f64) -> f64 {
        let t = tau.max(0.0);
        if (z * t).abs() < 1e-8 {
            t * (1.0 - 0.5 * z * t)
        } else {
            (1.0 - (-z * t).exp()) / z
        }
    }

    /// Integrated variance `V(t, T)` of `∫_t^T (x(u) + y(u)) du` (Brigo & Mercurio eq. 4.8).
    pub fn v_func(&self, t: f64, t_big: f64) -> f64 {
        let tau = (t_big - t).max(0.0);
        if tau <= 0.0 {
            return 0.0;
        }
        let a = self.a;
        let b = self.b;
        let s = self.sigma;
        let e = self.eta;
        let r = self.rho;

        let term1 = (s * s / (a * a))
            * (tau + (2.0 / a) * (-a * tau).exp() - (1.0 / (2.0 * a)) * (-2.0 * a * tau).exp()
                - 1.5 / a);
        let term2 = (e * e / (b * b))
            * (tau + (2.0 / b) * (-b * tau).exp() - (1.0 / (2.0 * b)) * (-2.0 * b * tau).exp()
                - 1.5 / b);
        let term3 = (2.0 * r * s * e / (a * b))
            * (tau + ((-a * tau).exp() - 1.0) / a + ((-b * tau).exp() - 1.0) / b
                - ((-(a + b) * tau).exp() - 1.0) / (a + b));

        (term1 + term2 + term3).max(0.0)
    }

    /// Exact curve-fitted zero-coupon bond price `P(t, T; x_t, y_t)` (Brigo & Mercurio eq. 4.14).
    /// Guaranteed `zcb(curve, 0.0, T, 0.0, 0.0) == curve.discount_factor(T)` identically.
    pub fn zcb<C: Curve>(&self, curve: &C, t: f64, t_big: f64, x_t: f64, y_t: f64) -> f64 {
        if t_big <= t {
            return 1.0;
        }
        let pm_t = curve.discount_factor(t).max(1e-30);
        let pm_big = curve.discount_factor(t_big).max(1e-30);
        let half_v = 0.5 * (self.v_func(t, t_big) - self.v_func(0.0, t_big) + self.v_func(0.0, t));
        let bx = Self::b_factor(self.a, t_big - t);
        let by = Self::b_factor(self.b, t_big - t);
        (pm_big / pm_t) * (half_v - bx * x_t - by * y_t).exp()
    }

    /// Closed-form volatility `Sigma(t_exp, t_mat)` of a zero-coupon bond option maturing at `t_exp`
    /// on a bond maturing at `t_mat` (Brigo & Mercurio Theorem 4.2.1).
    pub fn zcb_option_vol(&self, t_exp: f64, t_mat: f64) -> f64 {
        if t_exp <= 0.0 || t_mat <= t_exp {
            return 0.0;
        }
        let a = self.a;
        let b = self.b;
        let tau = t_mat - t_exp;
        let ba = Self::b_factor(a, tau);
        let bb = Self::b_factor(b, tau);

        let v1 = (self.sigma * self.sigma / (2.0 * a)) * ba * ba * (1.0 - (-2.0 * a * t_exp).exp());
        let v2 = (self.eta * self.eta / (2.0 * b)) * bb * bb * (1.0 - (-2.0 * b * t_exp).exp());
        let v12 = (2.0 * self.rho * self.sigma * self.eta / (a + b))
            * ba
            * bb
            * (1.0 - (-(a + b) * t_exp).exp());
        (v1 + v2 + v12).max(0.0).sqrt()
    }

    /// Closed-form G2++ caplet price for accrual `[t_start, t_end]` with strike `strike` and `notional`.
    /// Uses the exact duality between a caplet and a put on a zero-coupon bond.
    pub fn caplet_price<C: Curve>(
        &self,
        curve: &C,
        t_start: f64,
        t_end: f64,
        strike: f64,
        notional: f64,
    ) -> f64 {
        let tau = (t_end - t_start).max(0.0);
        if tau <= 0.0 || t_start <= 0.0 {
            return 0.0;
        }
        let p_s = curve.discount_factor(t_start);
        let p_e = curve.discount_factor(t_end);
        let k_bond = 1.0 / (1.0 + strike * tau);
        let sig = self.zcb_option_vol(t_start, t_end);
        let put_on_bond = if sig < 1e-12 {
            (k_bond * p_s - p_e).max(0.0)
        } else {
            let h = (p_e / (p_s * k_bond)).ln() / sig + 0.5 * sig;
            k_bond * p_s * norm_cdf(-h + sig) - p_e * norm_cdf(-h)
        };
        notional * (1.0 + strike * tau) * put_on_bond
    }

    /// Simulate `n_paths` exact correlated 2D OU state paths `(x_t, y_t)` on `grid`.
    pub fn simulate_states(
        &self,
        grid: &[f64],
        n_paths: usize,
        seed: u64,
    ) -> Result<(Vec<Vec<f64>>, Vec<Vec<f64>>), RatesError> {
        if grid.is_empty() {
            return Err(RatesError::BadGrid);
        }
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let normal = rand_distr::Normal::new(0.0, 1.0).unwrap();
        let mut x_paths = vec![vec![0.0; grid.len()]; n_paths];
        let mut y_paths = vec![vec![0.0; grid.len()]; n_paths];

        for p in 0..n_paths {
            for i in 1..grid.len() {
                let dt = (grid[i] - grid[i - 1]).max(0.0);
                let ex = (-self.a * dt).exp();
                let ey = (-self.b * dt).exp();
                let var_x = (self.sigma * self.sigma / (2.0 * self.a)) * (1.0 - ex * ex);
                let var_y = (self.eta * self.eta / (2.0 * self.b)) * (1.0 - ey * ey);
                let cov_xy = (self.rho * self.sigma * self.eta / (self.a + self.b))
                    * (1.0 - ex * ey);
                let std_x = var_x.max(0.0).sqrt();
                let std_y = var_y.max(0.0).sqrt();
                let corr = if std_x > 1e-15 && std_y > 1e-15 {
                    (cov_xy / (std_x * std_y)).clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                let z1: f64 = normal.sample(&mut rng);
                let z2: f64 = normal.sample(&mut rng);
                let w1 = z1;
                let w2 = corr * z1 + (1.0 - corr * corr).max(0.0).sqrt() * z2;

                x_paths[p][i] = x_paths[p][i - 1] * ex + std_x * w1;
                y_paths[p][i] = y_paths[p][i - 1] * ey + std_y * w2;
            }
        }
        Ok((x_paths, y_paths))
    }
}

fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + libm_erf(x / std::f64::consts::SQRT_2))
}

fn libm_erf(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t)
            * (-ax * ax).exp();
    sign * y
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::FlatCurve;

    #[test]
    fn g2pp_zcb_matches_initial_curve_exactly() {
        let g2 = G2pp::new(0.1, 0.01, 0.03, 0.008, -0.7).unwrap();
        let curve = FlatCurve::new(0.05);
        for t in [0.5, 1.0, 2.0, 5.0, 10.0] {
            let p_model = g2.zcb(&curve, 0.0, t, 0.0, 0.0);
            let p_curve = curve.discount_factor(t);
            assert!((p_model - p_curve).abs() < 1e-14, "t={t}: {p_model} vs {p_curve}");
        }
    }

    #[test]
    fn g2pp_caplet_positive_and_monotone_in_strike() {
        let g2 = G2pp::new(0.1, 0.015, 0.03, 0.01, -0.5).unwrap();
        let curve = FlatCurve::new(0.05);
        let c_low = g2.caplet_price(&curve, 1.0, 1.5, 0.04, 1.0);
        let c_atm = g2.caplet_price(&curve, 1.0, 1.5, 0.05, 1.0);
        let c_high = g2.caplet_price(&curve, 1.0, 1.5, 0.06, 1.0);
        assert!(c_low > c_atm && c_atm > c_high && c_high > 0.0);
    }

    #[test]
    fn g2pp_simulation_shape_and_zero_mean() {
        let g2 = G2pp::new(0.1, 0.01, 0.03, 0.008, -0.6).unwrap();
        let grid = vec![0.0, 0.5, 1.0, 2.0];
        let (xs, ys) = g2.simulate_states(&grid, 2000, 42).unwrap();
        assert_eq!(xs.len(), 2000);
        assert_eq!(ys[0].len(), 4);
        let mean_x: f64 = xs.iter().map(|p| p[3]).sum::<f64>() / 2000.0;
        assert!(mean_x.abs() < 0.003, "mean_x={mean_x}");
    }
}
