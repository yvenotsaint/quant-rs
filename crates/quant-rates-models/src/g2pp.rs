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
            * (tau + (2.0 / a) * (-a * tau).exp()
                - (1.0 / (2.0 * a)) * (-2.0 * a * tau).exp()
                - 1.5 / a);
        let term2 = (e * e / (b * b))
            * (tau + (2.0 / b) * (-b * tau).exp()
                - (1.0 / (2.0 * b)) * (-2.0 * b * tau).exp()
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
                let cov_xy =
                    (self.rho * self.sigma * self.eta / (self.a + self.b)) * (1.0 - ex * ey);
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

    /// Construct an equivalent G2++ model from 2-factor Hull-White parameters
    /// (`dr = [θ(t) + u - a r]dt + σ₁ dZ₁`, `du = -b u dt + σ₂ dZ₂`, `dZ₁ dZ₂ = ρ_hw dt`)
    /// using the exact isomorphism in Brigo & Mercurio (2006) Section 4.2.1.
    pub fn from_hw2f(
        a: f64,
        sigma1: f64,
        b: f64,
        sigma2: f64,
        rho_hw: f64,
    ) -> Result<Self, RatesError> {
        if (a - b).abs() < 1e-8 {
            return Err(RatesError::BadMeanReversion);
        }
        let inv_diff = 1.0 / (a - b);
        let sigma_g2 = (sigma1 * sigma1
            + (sigma2 * inv_diff).powi(2)
            + 2.0 * rho_hw * sigma1 * sigma2 * inv_diff)
            .max(0.0)
            .sqrt();
        let eta_g2 = (sigma2 * inv_diff).abs();
        let rho_g2 = if sigma_g2 > 1e-15 && eta_g2 > 1e-15 {
            ((sigma1 * rho_hw + sigma2 * inv_diff) / sigma_g2 * (-(a - b).signum()))
                .clamp(-1.0, 1.0)
        } else {
            0.0
        };
        Self::new(a, sigma_g2, b, eta_g2, rho_g2)
    }

    /// Exact G2++ European swaption price via Brigo & Mercurio (2006) Theorem 4.2.2
    /// (1D Gaussian quadrature over `x(T)` with exact analytical integration over `y(T) | x(T)`).
    ///
    /// Matches QuantLib's `G2SwaptionEngine`.
    /// - `is_payer`: `true` for payer swaption (right to pay `strike`, receive float), `false` for receiver.
    /// - `payment_times`: fixed-leg payment times `t_1 < t_2 < ... < t_n` (all `> expiry`).
    /// - `taus`: accrual fractions corresponding to `payment_times`.
    #[allow(clippy::too_many_arguments)]
    pub fn swaption_price<C: Curve>(
        &self,
        curve: &C,
        is_payer: bool,
        notional: f64,
        strike: f64,
        expiry: f64,
        payment_times: &[f64],
        taus: &[f64],
    ) -> Result<f64, RatesError> {
        if expiry <= 0.0 || payment_times.is_empty() || payment_times.len() != taus.len() {
            return Err(RatesError::BadGrid);
        }
        let a = self.a;
        let b = self.b;
        let s = self.sigma;
        let e = self.eta;
        let r = self.rho;
        let t = expiry;

        let e_at = (-a * t).exp();
        let e_bt = (-b * t).exp();

        let sigma_x = s * ((1.0 - (-2.0 * a * t).exp()) / (2.0 * a)).max(0.0).sqrt();
        let sigma_y = e * ((1.0 - (-2.0 * b * t).exp()) / (2.0 * b)).max(0.0).sqrt();
        let rho_xy = if sigma_x > 1e-15 && sigma_y > 1e-15 {
            ((r * s * e / ((a + b) * sigma_x * sigma_y)) * (1.0 - (-(a + b) * t).exp()))
                .clamp(-0.999_999, 0.999_999)
        } else {
            0.0
        };

        // T-forward measure drifts M_x(0, T) and M_y(0, T) (Brigo & Mercurio p. 151)
        let mu_x = -((s * s / (a * a) + r * s * e / (a * b)) * (1.0 - e_at)
            - (s * s / (2.0 * a * a)) * (1.0 - e_at * e_at)
            - (r * s * e / (b * (a + b))) * (1.0 - e_at * e_bt));
        let mu_y = -((e * e / (b * b) + r * s * e / (a * b)) * (1.0 - e_bt)
            - (e * e / (2.0 * b * b)) * (1.0 - e_bt * e_bt)
            - (r * s * e / (a * (a + b))) * (1.0 - e_at * e_bt));

        // Bond cashflows c_i: strike * tau_i for i < n-1, 1 + strike * tau_{n-1} for final payment.
        let n = payment_times.len();
        let mut c_i = Vec::with_capacity(n);
        let mut a_i = Vec::with_capacity(n);
        let mut ba_i = Vec::with_capacity(n);
        let mut bb_i = Vec::with_capacity(n);
        let pm_t = curve.discount_factor(t).max(1e-30);
        for (idx, (&ti, &tau)) in payment_times.iter().zip(taus.iter()).enumerate() {
            let cf = if idx + 1 == n {
                1.0 + strike * tau
            } else {
                strike * tau
            };
            let pm_ti = curve.discount_factor(ti).max(1e-30);
            let half_v = 0.5 * (self.v_func(t, ti) - self.v_func(0.0, ti) + self.v_func(0.0, t));
            c_i.push(cf);
            a_i.push((pm_ti / pm_t) * half_v.exp());
            ba_i.push(Self::b_factor(a, ti - t));
            bb_i.push(Self::b_factor(b, ti - t));
        }

        // Degenerate zero-vol limit: intrinsic forward value.
        if sigma_x < 1e-12 && sigma_y < 1e-12 {
            let pv_bond: f64 = (0..n).map(|i| c_i[i] * a_i[i]).sum();
            let raw = if is_payer {
                (1.0 - pv_bond).max(0.0)
            } else {
                (pv_bond - 1.0).max(0.0)
            };
            return Ok(notional * pm_t * raw);
        }

        // 64-point composite midpoint integration over z in [-7.0, 7.0] where x = mu_x + sigma_x * z.
        let n_quad = 128usize;
        let z_min = -7.0_f64;
        let z_max = 7.0_f64;
        let dz = (z_max - z_min) / n_quad as f64;
        let sqrt_1m_rho2 = (1.0 - rho_xy * rho_xy).max(1e-12).sqrt();
        let inv_sqrt_2pi = 1.0 / (2.0 * std::f64::consts::PI).sqrt();

        let mut integral = 0.0;
        for q in 0..n_quad {
            let z = z_min + (q as f64 + 0.5) * dz;
            let x = mu_x + sigma_x * z;
            let pdf_z = (-0.5 * z * z).exp() * inv_sqrt_2pi;

            // Solve g(y) = sum_i c_i * A_i * exp(-Ba_i * x - Bb_i * y) - 1 = 0 via Newton-Raphson.
            let mut y_star = mu_y;
            for _ in 0..40 {
                let mut f = -1.0;
                let mut df = 0.0;
                for i in 0..n {
                    let term = c_i[i] * a_i[i] * (-ba_i[i] * x - bb_i[i] * y_star).exp();
                    f += term;
                    df -= bb_i[i] * term;
                }
                if f.abs() < 1e-13 || df.abs() < 1e-18 {
                    break;
                }
                let step = (f / df).clamp(-1.0, 1.0);
                y_star -= step;
            }

            let h1 = if sigma_y > 1e-15 {
                (y_star - mu_y) / (sigma_y * sqrt_1m_rho2) - rho_xy * z / sqrt_1m_rho2
            } else if y_star > mu_y {
                1e6
            } else {
                -1e6
            };

            let mut sum_terms = 0.0;
            for i in 0..n {
                let lambda_i = c_i[i] * a_i[i] * (-ba_i[i] * x).exp();
                let kappa_i = -bb_i[i]
                    * (mu_y - 0.5 * (1.0 - rho_xy * rho_xy) * sigma_y * sigma_y * bb_i[i]
                        + rho_xy * sigma_y * z);
                let h2_i = h1 + bb_i[i] * sigma_y * sqrt_1m_rho2;
                let prob = if is_payer {
                    norm_cdf(-h2_i)
                } else {
                    norm_cdf(h2_i)
                };
                sum_terms += lambda_i * kappa_i.exp() * prob;
            }

            let inner = if is_payer {
                norm_cdf(-h1) - sum_terms
            } else {
                sum_terms - norm_cdf(h1)
            };
            integral += pdf_z * inner.max(0.0) * dz;
        }

        Ok(notional * pm_t * integral)
    }

    /// Two-factor G2++ Bermudan swaption pricer via Longstaff-Schwartz Monte Carlo (LSMC)
    /// using 2D quadratic polynomial regression `[1, x, y, x^2, x*y, y^2]` on simulated `(x, y)` paths.
    #[allow(clippy::too_many_arguments)]
    pub fn bermudan_swaption_lsmc<C: Curve>(
        &self,
        curve: &C,
        is_payer: bool,
        notional: f64,
        strike: f64,
        exercise_times: &[f64],
        payment_times: &[f64],
        taus: &[f64],
        n_paths: usize,
        seed: u64,
    ) -> Result<f64, RatesError> {
        if exercise_times.is_empty()
            || payment_times.is_empty()
            || payment_times.len() != taus.len()
            || n_paths < 16
        {
            return Err(RatesError::BadGrid);
        }

        // Build simulation time grid starting at 0.0 and containing all exercise times.
        let mut grid = vec![0.0];
        for &te in exercise_times {
            if te > *grid.last().unwrap() + 1e-12 {
                grid.push(te);
            }
        }
        let n_ex = grid.len() - 1;
        let (xs, ys) = self.simulate_states(&grid, n_paths, seed)?;

        // Precompute swap intrinsic value and step discount factors along each path.
        // At exercise index k (time t_k = grid[k+1]), swap covers all payment_times > t_k.
        let swap_intrinsic = |t_ex: f64, x_t: f64, y_t: f64| -> f64 {
            let mut float_leg = 0.0;
            let mut fixed_leg = 0.0;
            let mut first = true;
            let mut last_t = t_ex;
            for (&ti, &tau) in payment_times.iter().zip(taus.iter()) {
                if ti > t_ex + 1e-10 {
                    let df = self.zcb(curve, t_ex, ti, x_t, y_t);
                    fixed_leg += strike * tau * df;
                    if first {
                        float_leg = 1.0;
                        first = false;
                    }
                    last_t = ti;
                }
            }
            if first {
                return 0.0;
            }
            let p_end = self.zcb(curve, t_ex, last_t, x_t, y_t);
            let swap_val = (float_leg - p_end) - fixed_leg;
            let signed = if is_payer { swap_val } else { -swap_val };
            (notional * signed).max(0.0)
        };

        // Backward induction from last exercise date to first.
        let t_last = grid[n_ex];
        let mut cf: Vec<f64> = (0..n_paths)
            .map(|p| swap_intrinsic(t_last, xs[p][n_ex], ys[p][n_ex]))
            .collect();

        for step in (1..n_ex).rev() {
            let t_curr = grid[step];
            let t_next = grid[step + 1];
            // Discount continuation values from t_next back to t_curr using exact ZCB P(t_curr, t_next; x, y).
            let mut disc_cont = vec![0.0; n_paths];
            let mut intr = vec![0.0; n_paths];
            let mut itm_indices = Vec::new();
            for p in 0..n_paths {
                let df_step = self.zcb(curve, t_curr, t_next, xs[p][step], ys[p][step]);
                disc_cont[p] = cf[p] * df_step;
                intr[p] = swap_intrinsic(t_curr, xs[p][step], ys[p][step]);
                if intr[p] > 0.0 {
                    itm_indices.push(p);
                }
            }

            if itm_indices.len() >= 8 {
                let beta = regress_2d_quadratic(&itm_indices, &xs, &ys, step, &disc_cont);
                for &p in &itm_indices {
                    let x = xs[p][step];
                    let y = ys[p][step];
                    let cont_est = beta[0]
                        + beta[1] * x
                        + beta[2] * y
                        + beta[3] * x * x
                        + beta[4] * x * y
                        + beta[5] * y * y;
                    if intr[p] >= cont_est {
                        cf[p] = intr[p];
                    } else {
                        cf[p] = disc_cont[p];
                    }
                }
                for p in 0..n_paths {
                    if intr[p] <= 0.0 {
                        cf[p] = disc_cont[p];
                    }
                }
            } else {
                for p in 0..n_paths {
                    cf[p] = disc_cont[p].max(intr[p]);
                }
            }
        }

        // Discount from first exercise date t_1 back to t = 0 using market DF P(0, t_1).
        let df0 = curve.discount_factor(grid[1]);
        let pv = df0 * cf.iter().sum::<f64>() / n_paths as f64;
        Ok(pv)
    }
}

/// 6-parameter OLS regression on `[1, x, y, x^2, x*y, y^2]` with ridge stabilization.
fn regress_2d_quadratic(
    indices: &[usize],
    xs: &[Vec<f64>],
    ys: &[Vec<f64>],
    step: usize,
    targets: &[f64],
) -> [f64; 6] {
    let mut ata = [[0.0_f64; 6]; 6];
    let mut aty = [0.0_f64; 6];
    for &p in indices {
        let x = xs[p][step];
        let y = ys[p][step];
        let phi = [1.0, x, y, x * x, x * y, y * y];
        let t = targets[p];
        for i in 0..6 {
            aty[i] += phi[i] * t;
            for j in 0..6 {
                ata[i][j] += phi[i] * phi[j];
            }
        }
    }
    for (i, row) in ata.iter_mut().enumerate() {
        row[i] += 1e-10;
    }
    solve_6x6(ata, aty)
}

fn solve_6x6(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> [f64; 6] {
    for col in 0..6 {
        let mut pivot = col;
        for row in (col + 1)..6 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let diag = a[col][col];
        if diag.abs() < 1e-15 {
            continue;
        }
        for row in (col + 1)..6 {
            let f = a[row][col] / diag;
            b[row] -= f * b[col];
            for k in col..6 {
                a[row][k] -= f * a[col][k];
            }
        }
    }
    let mut x = [0.0; 6];
    for i in (0..6).rev() {
        let mut sum = b[i];
        for j in (i + 1)..6 {
            sum -= a[i][j] * x[j];
        }
        x[i] = if a[i][i].abs() > 1e-15 {
            sum / a[i][i]
        } else {
            0.0
        };
    }
    x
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
            assert!(
                (p_model - p_curve).abs() < 1e-14,
                "t={t}: {p_model} vs {p_curve}"
            );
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

    #[test]
    fn g2pp_from_hw2f_valid_parameters() {
        let g2 = G2pp::from_hw2f(0.10, 0.012, 0.03, 0.005, -0.4).unwrap();
        assert!((g2.a - 0.10).abs() < 1e-12);
        assert!((g2.b - 0.03).abs() < 1e-12);
        assert!(g2.sigma > 0.0 && g2.eta > 0.0);
        assert!((-1.0..=1.0).contains(&g2.rho));
    }

    #[test]
    fn g2pp_swaption_single_period_matches_caplet_and_put_call_parity() {
        let g2 = G2pp::new(0.10, 0.015, 0.03, 0.010, -0.5).unwrap();
        let curve = FlatCurve::new(0.05);

        // Single-period payer swaption on [1.0, 1.5] must match caplet_price closely.
        let caplet = g2.caplet_price(&curve, 1.0, 1.5, 0.05, 1_000_000.0);
        let swaption_1p = g2
            .swaption_price(&curve, true, 1_000_000.0, 0.05, 1.0, &[1.5], &[0.5])
            .unwrap();
        assert!(
            (swaption_1p - caplet).abs() / caplet < 2e-3,
            "swaption_1p={swaption_1p} vs caplet={caplet}"
        );

        // Multi-period payer - receiver == forward swap PV.
        let pay_times = [2.0, 3.0, 4.0, 5.0];
        let taus = [1.0, 1.0, 1.0, 1.0];
        let k = 0.055;
        let notional = 1_000_000.0;
        let payer = g2
            .swaption_price(&curve, true, notional, k, 1.0, &pay_times, &taus)
            .unwrap();
        let receiver = g2
            .swaption_price(&curve, false, notional, k, 1.0, &pay_times, &taus)
            .unwrap();
        let annuity: f64 = pay_times
            .iter()
            .zip(taus.iter())
            .map(|(&ti, &tau)| tau * curve.discount_factor(ti))
            .sum();
        let fwd_swap_pv =
            notional * ((curve.discount_factor(1.0) - curve.discount_factor(5.0)) - k * annuity);
        assert!(
            ((payer - receiver) - fwd_swap_pv).abs() < 15.0,
            "parity diff: payer={payer}, receiver={receiver}, fwd_swap_pv={fwd_swap_pv}"
        );
    }

    #[test]
    fn g2pp_bermudan_lsmc_dominates_european() {
        let g2 = G2pp::new(0.10, 0.015, 0.03, 0.010, -0.5).unwrap();
        let curve = FlatCurve::new(0.05);
        let pay_times = [2.0, 3.0, 4.0, 5.0];
        let taus = [1.0, 1.0, 1.0, 1.0];
        let k = 0.05;
        let notional = 1_000_000.0;

        let euro_1y = g2
            .swaption_price(&curve, true, notional, k, 1.0, &pay_times, &taus)
            .unwrap();
        let berm = g2
            .bermudan_swaption_lsmc(
                &curve,
                true,
                notional,
                k,
                &[1.0, 2.0, 3.0],
                &pay_times,
                &taus,
                4000,
                42,
            )
            .unwrap();
        assert!(
            berm >= euro_1y * 0.95,
            "bermudan={berm} should be >= european 1y={euro_1y}"
        );
    }
}
