//! Discrete barrier monitoring for PDE.

use crate::grid::{neighbours, node_below};

/// Apply a discrete barrier condition to the value grid.
///
/// `v`: current option values on the price grid.
/// `grid`: price grid points.
/// `barrier`: barrier level.
/// `is_knockout`: true for knock-out, false for knock-in.
///
/// Sets values to 0 (knock-out) or intrinsic (knock-in) at grid
/// points that breach the barrier.
pub fn apply_barrier(
    v: &mut [f64],
    grid: &[f64],
    barrier: f64,
    is_knockout: bool,
    payoff: impl Fn(f64) -> f64,
) {
    for (value, &s) in v.iter_mut().zip(grid) {
        let breached = if barrier > 0.0 {
            s >= barrier
        } else {
            s <= barrier.abs()
        };
        if breached {
            *value = if is_knockout { 0.0 } else { payoff(s) };
        }
    }
}

/// Interpolate the barrier level on the grid and set the boundary
/// condition for continuous monitoring correction.
///
/// Returns 0 if `grid` has fewer than two points, and NaN if `v` is too short for `grid`.
pub fn barrier_boundary_value(v: &[f64], grid: &[f64], dx: f64, barrier: f64) -> f64 {
    let idx = node_below(barrier / dx, grid.len().saturating_sub(2));
    let Some((s_left, s_right)) = neighbours(grid, idx) else {
        return 0.0;
    };
    let Some((v_left, v_right)) = neighbours(v, idx) else {
        return f64::NAN;
    };
    let frac = (barrier - s_left) / (s_right - s_left);
    v_left * (1.0 - frac) + v_right * frac
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knockout_zeroes_above_barrier() {
        let mut v = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let grid = vec![80.0, 90.0, 100.0, 110.0, 120.0];
        apply_barrier(&mut v, &grid, 110.0, true, |_| 0.0);
        assert_eq!(v[0], 1.0);
        assert_eq!(v[1], 2.0);
        assert_eq!(v[2], 3.0);
        assert_eq!(v[3], 0.0); // 110 >= 110
        assert_eq!(v[4], 0.0); // 120 >= 110
    }

    #[test]
    fn knockin_sets_payoff_above_barrier() {
        let mut v = vec![0.0, 0.0, 0.0, 0.0, 0.0];
        let grid = vec![80.0, 90.0, 100.0, 110.0, 120.0];
        apply_barrier(&mut v, &grid, 110.0, false, |s| s - 100.0);
        assert_eq!(v[3], 10.0); // 110 - 100
        assert_eq!(v[4], 20.0); // 120 - 100
    }

    #[test]
    fn boundary_value_interpolates_and_reports_missing_values() {
        let grid = [0.0, 10.0, 20.0];
        assert_eq!(
            barrier_boundary_value(&[1.0, 2.0, 4.0], &grid, 10.0, 15.0),
            3.0
        );
        assert!(barrier_boundary_value(&[1.0], &grid, 10.0, 15.0).is_nan());
        assert_eq!(barrier_boundary_value(&[1.0], &[0.0], 10.0, 15.0), 0.0);
    }
}
