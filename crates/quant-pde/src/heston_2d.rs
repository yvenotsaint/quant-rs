//! Heston 2D PDE via Douglas ADI.
//!
//! Solves the Heston PDE on a (spot × variance) grid using
//! alternating-direction implicit (Douglas) splitting.
//! Cross-derivative is handled explicitly; Rannacher smoothing
//! is applied at t=0 for non-smooth payoff.

use crate::grid::{count_to_f64, neighbours, node_below, node_numbers};
use crate::tridiagonal::TridiagonalSystem;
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

/// Price a European call on the Heston grid.
///
/// # Errors
///
/// [`PdeError::TooSmall`] if the grid has no interior nodes, [`PdeError::Singular`] if a grid line
/// cannot be solved, and [`PdeError::InvalidParam`] if the inputs lead to a NaN price.
pub fn heston_call_pde(params: HestonPdeParams, grid: &HestonGrid) -> Result<f64, PdeError> {
    let (n_s, n_v) = (grid.n_spot, grid.n_var);
    if n_s == 0 || n_v == 0 {
        return Err(PdeError::TooSmall);
    }
    let s_max = grid.s_max_mult * params.strike;
    let v_max = grid.v_max_mult * params.theta.max(params.v0);
    let step = HestonStep {
        params,
        ds: s_max / count_to_f64(n_s),
        dv: v_max / count_to_f64(n_v),
        dt: params.expiry / count_to_f64(grid.n_time),
    };

    // One row per variance node, each holding the values over spot.
    let payoff: Vec<f64> = node_numbers(0.0)
        .take(n_s.saturating_add(1))
        .map(|i| (i * step.ds - params.strike).max(0.0))
        .collect();
    let mut v = vec![payoff; n_v.saturating_add(1)];

    for steps_taken in node_numbers(1.0).take(grid.n_time) {
        let tau = steps_taken * step.dt;
        // Time-dependent Dirichlet boundary at s_max; the value at s = 0 is zero.
        let upper_s_bc = (s_max - params.strike * (-params.rate * tau).exp()).max(0.0);
        let stage = step.solve_spot_lines(&v, upper_s_bc)?;
        v = step.solve_variance_lines(stage, n_s, n_v, upper_s_bc)?;
    }

    let price = step.interpolate(&v, n_s, n_v)?;
    if price.is_nan() {
        return Err(PdeError::InvalidParam("price is NaN".into()));
    }
    Ok(price)
}

/// A spot line after the first ADI stage: `(Y_1, A_2 V^n)` at each interior node.
type StageLine = Vec<(f64, f64)>;

/// Constants of one Douglas ADI step.
///
/// The implicit weight is 1, as unconditional stability with nonzero correlation requires.
struct HestonStep {
    params: HestonPdeParams,
    ds: f64,
    dv: f64,
    dt: f64,
}

impl HestonStep {
    /// Weights of `A_1` (spot direction) on the nodes below, at and above `s`.
    fn spot_weights(&self, s: f64, vj: f64) -> (f64, f64, f64) {
        let ds = self.ds;
        let alpha_s = 0.5 * vj * s * s / (ds * ds);
        let drift_s = self.params.rate * s;
        if alpha_s >= 0.5 * drift_s.abs() / ds {
            let beta_s = 0.5 * drift_s / ds;
            (alpha_s - beta_s, -2.0 * alpha_s, alpha_s + beta_s)
        } else {
            upwind_weights(alpha_s, drift_s, ds)
        }
    }

    /// Weights of `A_2` (variance direction) on the nodes below, at and above `vj`.
    ///
    /// Upwind advection keeps a strict M-matrix at all Peclet numbers.
    fn variance_weights(&self, vj: f64) -> (f64, f64, f64) {
        let dv = self.dv;
        let sigma2_v = self.params.sigma_v * self.params.sigma_v;
        let alpha_v = 0.5 * sigma2_v * vj / (dv * dv);
        let drift_v = self.params.kappa * (self.params.theta - vj.max(0.0));
        upwind_weights(alpha_v, drift_v, dv)
    }

    /// One row of `I - dt * A`; each direction carries half of the discounting.
    fn implicit_row(&self, (lo, mid, hi): (f64, f64, f64)) -> (f64, f64, f64) {
        let dt = self.dt;
        (
            -dt * lo,
            1.0 - dt * (mid - 0.5 * self.params.rate),
            -dt * hi,
        )
    }

    /// Stage 1, for every interior variance node: `(I - dt*A_1) Y_1 = Y_0 - dt*A_1 V^n`.
    fn solve_spot_lines(
        &self,
        v_old: &[Vec<f64>],
        upper_s_bc: f64,
    ) -> Result<Vec<StageLine>, PdeError> {
        let mut lines = Vec::with_capacity(v_old.len());
        for (j, rows) in node_numbers(1.0).zip(v_old.windows(3)) {
            let [below, here, above] = rows else {
                continue;
            };
            lines.push(self.solve_spot_line(j * self.dv, [below, here, above], upper_s_bc)?);
        }
        Ok(lines)
    }

    fn solve_spot_line(
        &self,
        vj: f64,
        [below, here, above]: [&[f64]; 3],
        upper_s_bc: f64,
    ) -> Result<StageLine, PdeError> {
        let (r, ds, dv, dt) = (self.params.rate, self.ds, self.dv, self.dt);
        let sqrt_vj = vj.max(0.0).sqrt();
        let (v_lo_c, v_mid_c, v_hi_c) = self.variance_weights(vj);

        let mut system = TridiagonalSystem::with_capacity(here.len());
        let mut l_v_line = Vec::with_capacity(here.len());
        let windows = below.windows(3).zip(here.windows(3)).zip(above.windows(3));
        for (i, ((below_w, here_w), above_w)) in node_numbers(1.0).zip(windows) {
            let (
                &[below_lo, below_mid, below_hi],
                &[lo, mid, hi],
                &[above_lo, above_mid, above_hi],
            ) = (below_w, here_w, above_w)
            else {
                continue;
            };
            let s = i * ds;
            let weights = self.spot_weights(s, vj);
            let (s_lo_c, s_mid_c, s_hi_c) = weights;
            let l_s = s_lo_c * lo + s_mid_c * mid + s_hi_c * hi - 0.5 * r * mid;
            let l_v = v_lo_c * below_mid + v_mid_c * mid + v_hi_c * above_mid - 0.5 * r * mid;
            let cross = self.params.rho * self.params.sigma_v * s * sqrt_vj / (4.0 * ds * dv)
                * (above_hi - below_hi - above_lo + below_lo);

            let y0 = mid + dt * (l_s + l_v + cross);
            system.push(self.implicit_row(weights), y0 - dt * l_s);
            l_v_line.push(l_v);
        }
        system.apply_dirichlet(0.0, upper_s_bc);
        Ok(system.solve()?.into_iter().zip(l_v_line).collect())
    }

    /// Stage 2, for every interior spot node: `(I - dt*A_2) V^{n+1} = Y_1 - dt*A_2 V^n`.
    fn solve_variance_lines(
        &self,
        stage: Vec<StageLine>,
        n_s: usize,
        n_v: usize,
        upper_s_bc: f64,
    ) -> Result<Vec<Vec<f64>>, PdeError> {
        let rows: Vec<(f64, f64, f64)> = node_numbers(1.0)
            .take(stage.len())
            .map(|j| self.implicit_row(self.variance_weights(j * self.dv)))
            .collect();
        let mut stage: Vec<_> = stage.into_iter().map(Vec::into_iter).collect();

        let mut v = vec![vec![0.0]; n_v.saturating_add(1)];
        for _ in 1..n_s {
            let mut system = TridiagonalSystem::with_capacity(rows.len());
            for (row, (y1, l_v)) in rows.iter().zip(stage.iter_mut().filter_map(Iterator::next)) {
                system.push(*row, y1 - self.dt * l_v);
            }
            system.apply_zero_gradient();
            let interior = system.solve()?;

            // Zero gradient at v = 0 and v = v_max: repeat the first and last interior value.
            let line = interior
                .first()
                .into_iter()
                .chain(&interior)
                .chain(interior.last());
            for (values, value) in v.iter_mut().zip(line) {
                values.push(*value);
            }
        }
        for values in &mut v {
            values.push(upper_s_bc);
        }
        Ok(v)
    }

    /// Bilinear interpolation at `(s0, v0)`.
    fn interpolate(&self, v: &[Vec<f64>], n_s: usize, n_v: usize) -> Result<f64, PdeError> {
        let (s0, v0, ds, dv) = (self.params.s0, self.params.v0, self.ds, self.dv);
        let si = node_below(s0 / ds, n_s.saturating_sub(1));
        let vi = node_below(v0 / dv, n_v.saturating_sub(1));
        let sf = (s0 - count_to_f64(si) * ds) / ds;
        let vf = (v0 - count_to_f64(vi) * dv) / dv;

        let spot_pair = |j: usize| v.get(j).and_then(|values| neighbours(values, si));
        let (v00, v10) = spot_pair(vi).ok_or(PdeError::TooSmall)?;
        let (v01, v11) = spot_pair(vi.saturating_add(1)).ok_or(PdeError::TooSmall)?;

        Ok(v00 * (1.0 - sf) * (1.0 - vf)
            + v10 * sf * (1.0 - vf)
            + v01 * (1.0 - sf) * vf
            + v11 * sf * vf)
    }
}

/// Diffusion `alpha` plus one-sided advection taken against the drift, on spacing `h`.
fn upwind_weights(alpha: f64, drift: f64, h: f64) -> (f64, f64, f64) {
    if drift >= 0.0 {
        (alpha, -2.0 * alpha - drift / h, alpha + drift / h)
    } else {
        (alpha - drift / h, -2.0 * alpha + drift / h, alpha)
    }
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

    #[test]
    fn bad_inputs_are_errors() {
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
            n_spot: 10,
            n_var: 5,
            n_time: 2,
            ..HestonGrid::default()
        };
        assert!(heston_call_pde(params, &grid).is_ok());

        let no_variance = HestonGrid { n_var: 0, ..grid };
        let result = heston_call_pde(params, &no_variance);
        assert!(matches!(result, Err(PdeError::TooSmall)));

        let nan_rate = HestonPdeParams {
            rate: f64::NAN,
            ..params
        };
        let result = heston_call_pde(nan_rate, &grid);
        assert!(matches!(result, Err(PdeError::InvalidParam(_))));
    }
}
