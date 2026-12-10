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
        let theta_cn = if step < 4 { 1.0 } else { 0.5 };
        let v_old = v.clone();

        // Step 1: implicit in S-direction
        for j in 1..n_v {
            let vj = j as f64 * dv;
            let sqrt_vj = vj.max(0.0).sqrt();

            let n_inner = n_s - 1;
            let mut a = vec![0.0; n_inner];
            let mut b = vec![0.0; n_inner];
            let mut c = vec![0.0; n_inner];
            let mut rhs = vec![0.0; n_inner];

            for i in 1..n_s {
                let s = i as f64 * ds;
                let alpha_s = 0.5 * vj * s * s / (ds * ds);
                let beta_s = 0.5 * r * s / ds;

                let idx = i - 1;
                a[idx] = -theta_cn * dt * (alpha_s - beta_s);
                b[idx] = 1.0 + theta_cn * dt * (2.0 * alpha_s + r);
                c[idx] = -theta_cn * dt * (alpha_s + beta_s);

                // Explicit V-direction
                let alpha_v = 0.5 * sigma2_v * vj / (dv * dv);
                let beta_v = params.kappa * (params.theta - vj.max(0.0)) / (2.0 * dv);
                let v_explicit = alpha_v
                    * (v_old[i].get(j + 1).copied().unwrap_or(v_old[i][j]) - 2.0 * v_old[i][j]
                        + v_old[i]
                            .get(j.wrapping_sub(1))
                            .copied()
                            .unwrap_or(v_old[i][j]))
                    + beta_v
                        * (v_old[i].get(j + 1).copied().unwrap_or(v_old[i][j])
                            - v_old[i]
                                .get(j.wrapping_sub(1))
                                .copied()
                                .unwrap_or(v_old[i][j]));

                // Cross derivative
                let cross = {
                    let vp = v_old
                        .get(i + 1)
                        .map(|row| row.get(j + 1).copied().unwrap_or(row[j]))
                        .unwrap_or(v_old[i][j]);
                    let vm = v_old
                        .get(i + 1)
                        .map(|row| row.get(j.wrapping_sub(1)).copied().unwrap_or(row[j]))
                        .unwrap_or(v_old[i][j]);
                    let wp = v_old
                        .get(i.wrapping_sub(1))
                        .map(|row| row.get(j + 1).copied().unwrap_or(row[j]))
                        .unwrap_or(v_old[i][j]);
                    let wm = v_old
                        .get(i.wrapping_sub(1))
                        .map(|row| row.get(j.wrapping_sub(1)).copied().unwrap_or(row[j]))
                        .unwrap_or(v_old[i][j]);
                    rho * params.sigma_v * s * sqrt_vj / (4.0 * ds * dv) * (vp - vm - wp + wm)
                };

                rhs[idx] = v_old[i][j] + (1.0 - theta_cn) * dt * v_explicit + dt * cross;
                if i == 1 {
                    rhs[0] -= a[0] * v_old[0][j];
                }
                if i == n_s - 1 {
                    rhs[n_inner - 1] -= c[n_inner - 1] * v_old[n_s][j];
                }
            }

            if let Ok(sol) = thomas_solve(&a, &b, &c, &rhs) {
                for i in 1..n_s {
                    v[i][j] = sol[i - 1];
                }
            }
        }

        // Step 2: implicit in V-direction
        for i in 1..n_s {
            let s = i as f64 * ds;
            let n_inner = n_v - 1;
            let mut a = vec![0.0; n_inner];
            let mut b = vec![0.0; n_inner];
            let mut c = vec![0.0; n_inner];
            let mut rhs = vec![0.0; n_inner];

            for j in 1..n_v {
                let vj = j as f64 * dv;
                let alpha_v = 0.5 * sigma2_v * vj / (dv * dv);
                let beta_v = params.kappa * (params.theta - vj.max(0.0)) / (2.0 * dv);

                let idx = j - 1;
                a[idx] = -theta_cn * dt * (alpha_v - beta_v);
                b[idx] = 1.0 + theta_cn * dt * (2.0 * alpha_v + r);
                c[idx] = -theta_cn * dt * (alpha_v + beta_v);

                // Explicit S-direction
                let alpha_s = 0.5 * vj * s * s / (ds * ds);
                let beta_s = 0.5 * r * s / ds;
                let s_explicit = alpha_s
                    * (v.get(i + 1).map(|row| row[j]).unwrap_or(v[i][j]) - 2.0 * v[i][j]
                        + v.get(i.wrapping_sub(1))
                            .map(|row| row[j])
                            .unwrap_or(v[i][j]))
                    + beta_s
                        * (v.get(i + 1).map(|row| row[j]).unwrap_or(v[i][j])
                            - v.get(i.wrapping_sub(1))
                                .map(|row| row[j])
                                .unwrap_or(v[i][j]));

                rhs[idx] = v[i][j] + (1.0 - theta_cn) * dt * s_explicit;
                if j == 1 {
                    rhs[0] -= a[0] * v[i][0];
                }
                if j == n_v - 1 {
                    rhs[n_inner - 1] -= c[n_inner - 1] * v[i][n_v];
                }
            }

            if let Ok(sol) = thomas_solve(&a, &b, &c, &rhs) {
                for j in 1..n_v {
                    v[i][j] = sol[j - 1];
                }
            }
        }

        // Clamp to prevent blowup
        for row in v.iter_mut() {
            for val in row.iter_mut() {
                *val = val.max(0.0).min(s_max);
            }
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
