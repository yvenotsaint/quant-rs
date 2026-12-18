//! Bermudan swaption pricing via Longstaff-Schwartz MC under Hull-White 1F.
//!
//! Uses exact HW1F state-factor simulation (`x_t`), exact analytical ZCB bond
//! reconstruction `P(t, T; x_t)` for co-terminal swap rates and annuities, and
//! stochastic money-market discounting along each path.

use crate::{HullWhite1F, RatesError};
use quant_curves::Curve;

/// Compute exact HW1F co-terminal par swap rate and annuity at time `t` given state `x_t`
/// for a swap maturing at `maturity` with semi-annual (0.5Y) fixed payments.
fn hw1f_swap_rate_and_annuity<C: Curve>(
    hw: &HullWhite1F,
    curve: &C,
    t: f64,
    maturity: f64,
    x_t: f64,
) -> (f64, f64) {
    if maturity <= t + 1e-9 {
        return (hw.inst_forward(curve, t) + hw.phi(t) + x_t, 0.0);
    }
    let dt = 0.5;
    let n_periods = ((maturity - t) / dt).round().max(1.0) as usize;
    let step = (maturity - t) / n_periods as f64;
    let mut annuity = 0.0;
    let mut p_end = 1.0;
    for k in 1..=n_periods {
        let tk = t + k as f64 * step;
        let p = hw.zcb_given_x(curve, t, tk, x_t);
        annuity += step * p;
        p_end = p;
    }
    let swap_rate = if annuity > 1e-12 {
        (1.0 - p_end) / annuity
    } else {
        0.0
    };
    (swap_rate, annuity)
}

/// Price a Bermudan payer swaption via Longstaff-Schwartz MC under Hull-White 1F.
///
/// Co-terminal swap maturity is `exercise_dates.last() + 1.0` (standard 1Y tail after final exercise).
pub fn bermudan_swaption_lsm<C: Curve>(
    hw: &HullWhite1F,
    curve: &C,
    strike: f64,
    exercise_dates: &[f64],
    n_paths: usize,
    seed: u64,
) -> Result<f64, RatesError> {
    if exercise_dates.is_empty() || n_paths == 0 {
        return Ok(0.0);
    }
    let mut grid = exercise_dates.to_vec();
    let has_t0 = grid[0] <= 1e-12;
    if !has_t0 {
        grid.insert(0, 0.0);
    }
    let swap_maturity = *grid.last().unwrap() + 1.0;

    // Simulate exact zero-mean HW1F state paths x_t
    let x_paths = hw.simulate_state(&grid, n_paths, seed)?;
    let shifts: Vec<f64> = grid
        .iter()
        .map(|&t| hw.inst_forward(curve, t) + hw.phi(t))
        .collect();

    let n_steps = grid.len();
    // Precompute stochastic step discount factors exp(-0.5*(r_{i-1} + r_i)*dt)
    let mut step_df = vec![vec![1.0; n_steps]; n_paths];
    for p in 0..n_paths {
        for i in 1..n_steps {
            let dt = (grid[i] - grid[i - 1]).max(0.0);
            let r_prev = shifts[i - 1] + x_paths[p][i - 1];
            let r_curr = shifts[i] + x_paths[p][i];
            step_df[p][i] = (-0.5 * (r_prev + r_curr) * dt).exp();
        }
    }

    // Terminal exercise payoff at final date
    let t_last = grid[n_steps - 1];
    let mut cashflows: Vec<f64> = (0..n_paths)
        .map(|p| {
            let (s, ann) = hw1f_swap_rate_and_annuity(hw, curve, t_last, swap_maturity, x_paths[p][n_steps - 1]);
            (s - strike).max(0.0) * ann
        })
        .collect();

    let first_ex_idx = if has_t0 { 0 } else { 1 };
    for step in (first_ex_idx..n_steps - 1).rev() {
        let t = grid[step];
        // Discount continuation cashflows back one step using pathwise stochastic DF
        for p in 0..n_paths {
            cashflows[p] *= step_df[p][step + 1];
        }

        let mut itm_idx = Vec::new();
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut intrinsics = Vec::new();

        for p in 0..n_paths {
            let x_val = x_paths[p][step];
            let (s, ann) = hw1f_swap_rate_and_annuity(hw, curve, t, swap_maturity, x_val);
            let intr = (s - strike).max(0.0) * ann;
            if intr > 0.0 {
                itm_idx.push(p);
                xs.push(x_val);
                ys.push(cashflows[p]);
                intrinsics.push(intr);
            }
        }

        if itm_idx.len() < 4 {
            continue;
        }

        // Regress continuation value on Laguerre-like quadratic basis (1, x, x^2)
        if let Some([c0, c1, c2]) = fit_quadratic(&xs, &ys) {
            for (k, &p) in itm_idx.iter().enumerate() {
                let x = xs[k];
                let cont = c0 + c1 * x + c2 * x * x;
                if intrinsics[k] > cont {
                    cashflows[p] = intrinsics[k];
                }
            }
        }
    }

    // Discount from first_ex_idx back to t=0 if first_ex_idx == 1
    if !has_t0 {
        for p in 0..n_paths {
            cashflows[p] *= step_df[p][1];
        }
    }

    Ok((cashflows.iter().sum::<f64>() / n_paths as f64).max(0.0))
}

fn fit_quadratic(xs: &[f64], ys: &[f64]) -> Option<[f64; 3]> {
    let mut s = [0.0_f64; 5];
    let mut b = [0.0_f64; 3];
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let x2 = x * x;
        s[0] += 1.0;
        s[1] += x;
        s[2] += x2;
        s[3] += x2 * x;
        s[4] += x2 * x2;
        b[0] += y;
        b[1] += x * y;
        b[2] += x2 * y;
    }
    let a = [
        [s[0], s[1], s[2]],
        [s[1], s[2], s[3]],
        [s[2], s[3], s[4]],
    ];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-18 {
        return None;
    }
    let det0 = b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
        + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]);
    let det1 = a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
        - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]);
    let det2 = a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
        - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
        + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    Some([det0 / det, det1 / det, det2 / det])
}

/// Generate exact HW1F co-terminal par swap-rate paths on `grid` (maturing at `grid.last() + 1.0`).
pub fn swap_rate_paths_hw1f<C: Curve>(
    hw: &HullWhite1F,
    curve: &C,
    grid: &[f64],
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<f64>>, RatesError> {
    let x_paths = hw.simulate_state(grid, n_paths, seed)?;
    let maturity = grid.last().copied().unwrap_or(1.0) + 1.0;
    Ok(x_paths
        .iter()
        .map(|path| {
            path.iter()
                .enumerate()
                .map(|(i, &x_t)| hw1f_swap_rate_and_annuity(hw, curve, grid[i], maturity, x_t).0)
                .collect()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::FlatCurve;

    #[test]
    fn bermudan_swaption_is_positive() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        let curve = FlatCurve::new(0.04);
        let exercise_dates = vec![0.25, 0.5, 0.75, 1.0];
        let pv = bermudan_swaption_lsm(&hw, &curve, 0.035, &exercise_dates, 1000, 42).unwrap();
        assert!(pv > 0.0, "Bermudan swaption PV should be positive: {pv}");
    }

    #[test]
    fn bermudan_no_exercise_is_zero() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        let curve = FlatCurve::new(0.04);
        let pv = bermudan_swaption_lsm(&hw, &curve, 0.035, &[], 100, 42).unwrap();
        assert!(pv.abs() < 1e-12);
    }

    #[test]
    fn swap_rate_paths_have_correct_shape_and_t0_matches_par() {
        let hw = HullWhite1F::new(0.05, 0.005).unwrap();
        let curve = FlatCurve::new(0.04);
        let grid = vec![0.0, 0.25, 0.5, 1.0];
        let paths = swap_rate_paths_hw1f(&hw, &curve, &grid, 50, 42).unwrap();
        assert_eq!(paths.len(), 50);
        // At t=0, flat continuous 4% corresponds to ~4.04% semiannual par swap rate
        assert!((paths[0][0] - 0.0404).abs() < 1e-3, "got {}", paths[0][0]);
        for p in paths {
            assert_eq!(p.len(), 4);
        }
    }
}
