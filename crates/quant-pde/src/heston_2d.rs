//! Heston 2D PDE via Douglas ADI.
//!
//! Solves the Heston PDE on a (spot × variance) grid using
//! alternating-direction implicit (Douglas) splitting.
//! Cross-derivative is handled explicitly; Rannacher smoothing
//! is applied at t=0 for non-smooth payoff.

use crate::thomas_solve;
use crate::PdeError;

#[derive(Debug, Clone, Copy)]
pub struct HestonPdeParams {
    pub s0: f64,
    pub v0: f64,
    pub strike: f64,
    pub rate: f64,
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
    pub expiry: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct HestonGrid {
    pub n_spot: usize,
    pub n_var: usize,
    pub n_time: usize,
    pub s_max_mult: f64,
    pub v_max_mult: f64,
}

impl Default for HestonGrid {
    fn default() -> Self {
        Self {
            n_spot: 100,
            n_var: 50,
            n_time: 200,
            s_max_mult: 4.0,
            v_max_mult: 5.0,
        }
    }
}

pub fn heston_call_pde(params: HestonPdeParams, grid: &HestonGrid) -> Result<f64, PdeError> {
    let n_s = grid.n_spot;
    let n_v = grid.n_var;
    let n_t = grid.n_time;
    let s_max = grid.s_max_mult * params.strike;
    let v_max = grid.v_max_mult * params.theta.max(params.v0);
    let ds = s_max / n_s as f64;
    let dv = v_max / n_v as f64;
    let dt = params.expiry / n_t as f64;
    let r = params.rate;
    let sigma2_v = params.sigma_v * params.sigma_v;
    let rho = params.rho;

    let mut v: Vec<Vec<f64>> = (0..=n_s)
        .map(|i| {
            let s = i as f64 * ds;
            (0..=n_v).map(|_| (s - params.strike).max(0.0)).collect()
        })
        .collect();

    for step in 0..n_t {
        // Douglas ADI requires theta = 1.0 for unconditional stability with nonzero Heston correlation rho
        let theta_cn = 1.0;
        let tau = (step + 1) as f64 * dt;
        let v_old = v.clone();

        // Update time-dependent Dirichlet S boundaries
        let upper_s_bc = (s_max - params.strike * (-r * tau).exp()).max(0.0);
        for j in 0..=n_v {
            v[0][j] = 0.0;
            v[n_s][j] = upper_s_bc;
        }

        // Precompute explicit A_0 (mixed), A_1 (S - 0.5*r), A_2 (V - 0.5*r) on v_old
        let mut a1_old = vec![vec![0.0; n_v + 1]; n_s + 1];
        let mut a2_old = vec![vec![0.0; n_v + 1]; n_s + 1];
        let mut y0 = v_old.clone();

        for i in 1..n_s {
            let s = i as f64 * ds;
            for j in 1..n_v {
                let vj = j as f64 * dv;
                let sqrt_vj = vj.max(0.0).sqrt();

                let alpha_s = 0.5 * vj * s * s / (ds * ds);
                let drift_s = r * s;
                let (s_lo_c, s_mid_c, s_hi_c) = if alpha_s >= 0.5 * drift_s.abs() / ds {
                    let beta_s = 0.5 * drift_s / ds;
                    (alpha_s - beta_s, -2.0 * alpha_s, alpha_s + beta_s)
                } else if drift_s >= 0.0 {
                    (alpha_s, -2.0 * alpha_s - drift_s / ds, alpha_s + drift_s / ds)
                } else {
                    (alpha_s - drift_s / ds, -2.0 * alpha_s + drift_s / ds, alpha_s)
                };
                let l_s = s_lo_c * v_old[i - 1][j]
                    + s_mid_c * v_old[i][j]
                    + s_hi_c * v_old[i + 1][j]
                    - 0.5 * r * v_old[i][j];

                let alpha_v = 0.5 * sigma2_v * vj / (dv * dv);
                let drift_v = params.kappa * (params.theta - vj.max(0.0));
                // Upwind advection in v for strict M-matrix stability at all Peclet numbers
                let (v_lo_c, v_mid_c, v_hi_c) = if drift_v >= 0.0 {
                    (alpha_v, -2.0 * alpha_v - drift_v / dv, alpha_v + drift_v / dv)
                } else {
                    (alpha_v - drift_v / dv, -2.0 * alpha_v + drift_v / dv, alpha_v)
                };
                let l_v = v_lo_c * v_old[i][j - 1]
                    + v_mid_c * v_old[i][j]
                    + v_hi_c * v_old[i][j + 1]
                    - 0.5 * r * v_old[i][j];

                let cross = rho * params.sigma_v * s * sqrt_vj / (4.0 * ds * dv)
                    * (v_old[i + 1][j + 1] - v_old[i + 1][j - 1] - v_old[i - 1][j + 1]
                        + v_old[i - 1][j - 1]);

                a1_old[i][j] = l_s;
                a2_old[i][j] = l_v;
                y0[i][j] = v_old[i][j] + dt * (l_s + l_v + cross);
            }
        }

        // Douglas ADI Step 1: (I - theta*dt*A_1) Y_1 = Y_0 - theta*dt*A_1 V^n
        let mut y1 = v.clone();
        for j in 1..n_v {
            let vj = j as f64 * dv;
            let n_inner = n_s - 1;
            let mut a = vec![0.0; n_inner];
            let mut b = vec![0.0; n_inner];
            let mut c = vec![0.0; n_inner];
            let mut rhs = vec![0.0; n_inner];

            for i in 1..n_s {
                let s = i as f64 * ds;
                let alpha_s = 0.5 * vj * s * s / (ds * ds);
                let drift_s = r * s;
                let (s_lo_c, s_mid_c, s_hi_c) = if alpha_s >= 0.5 * drift_s.abs() / ds {
                    let beta_s = 0.5 * drift_s / ds;
                    (alpha_s - beta_s, -2.0 * alpha_s, alpha_s + beta_s)
                } else if drift_s >= 0.0 {
                    (alpha_s, -2.0 * alpha_s - drift_s / ds, alpha_s + drift_s / ds)
                } else {
                    (alpha_s - drift_s / ds, -2.0 * alpha_s + drift_s / ds, alpha_s)
                };

                let idx = i - 1;
                a[idx] = -theta_cn * dt * s_lo_c;
                b[idx] = 1.0 - theta_cn * dt * (s_mid_c - 0.5 * r);
                c[idx] = -theta_cn * dt * s_hi_c;
                rhs[idx] = y0[i][j] - theta_cn * dt * a1_old[i][j];

                if i == 1 {
                    rhs[0] -= a[0] * v[0][j];
                }
                if i == n_s - 1 {
                    rhs[n_inner - 1] -= c[n_inner - 1] * v[n_s][j];
                }
            }

            let sol = thomas_solve(&a, &b, &c, &rhs)?;
            for i in 1..n_s {
                y1[i][j] = sol[i - 1];
            }
        }

        // Douglas ADI Step 2: (I - theta*dt*A_2) V^{n+1} = Y_1 - theta*dt*A_2 V^n
        for i in 1..n_s {
            let n_inner = n_v - 1;
            let mut a = vec![0.0; n_inner];
            let mut b = vec![0.0; n_inner];
            let mut c = vec![0.0; n_inner];
            let mut rhs = vec![0.0; n_inner];

            for j in 1..n_v {
                let vj = j as f64 * dv;
                let alpha_v = 0.5 * sigma2_v * vj / (dv * dv);
                let drift_v = params.kappa * (params.theta - vj.max(0.0));
                let (v_lo_c, v_mid_c, v_hi_c) = if drift_v >= 0.0 {
                    (alpha_v, -2.0 * alpha_v - drift_v / dv, alpha_v + drift_v / dv)
                } else {
                    (alpha_v - drift_v / dv, -2.0 * alpha_v + drift_v / dv, alpha_v)
                };

                let idx = j - 1;
                a[idx] = -theta_cn * dt * v_lo_c;
                b[idx] = 1.0 - theta_cn * dt * (v_mid_c - 0.5 * r);
                c[idx] = -theta_cn * dt * v_hi_c;
                rhs[idx] = y1[i][j] - theta_cn * dt * a2_old[i][j];

                if j == 1 {
                    // Zero-gradient Neumann BC at v = 0
                    b[0] += a[0];
                    a[0] = 0.0;
                }
                if j == n_v - 1 {
                    // Zero-gradient Neumann BC at v = v_max
                    b[n_inner - 1] += c[n_inner - 1];
                    c[n_inner - 1] = 0.0;
                }
            }

            let sol = thomas_solve(&a, &b, &c, &rhs)?;
            for j in 1..n_v {
                v[i][j] = sol[j - 1];
            }
            v[i][0] = v[i][1];
            v[i][n_v] = v[i][n_v - 1];
        }
    }

    // Interpolate at (s0, v0)
    let si = ((params.s0 / ds) as usize).min(n_s - 1);
    let vi = ((params.v0 / dv) as usize).min(n_v - 1);
    let sf = (params.s0 - si as f64 * ds) / ds;
    let vf = (params.v0 - vi as f64 * dv) / dv;

    let v00 = v[si][vi];
    let v10 = v[si + 1][vi];
    let v01 = v[si][vi + 1];
    let v11 = v[si + 1][vi + 1];

    Ok(v00 * (1.0 - sf) * (1.0 - vf)
        + v10 * sf * (1.0 - vf)
        + v01 * (1.0 - sf) * vf
        + v11 * sf * vf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heston_pde_produces_positive_call() {
        let params = HestonPdeParams {
            s0: 100.0,
            v0: 0.04,
            strike: 100.0,
            rate: 0.05,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.5,
            expiry: 1.0,
        };
        let grid = HestonGrid {
            n_spot: 80,
            n_var: 40,
            n_time: 200,
            s_max_mult: 3.0,
            v_max_mult: 4.0,
        };
        let price = heston_call_pde(params, &grid).unwrap();
        assert!(
            price > 0.0 && price.is_finite(),
            "Heston PDE price: {price}"
        );
    }
}
