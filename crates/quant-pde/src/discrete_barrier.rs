//! Discrete barrier monitoring for PDE.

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
    for i in 0..v.len().min(grid.len()) {
        let breached = if barrier > 0.0 {
            grid[i] >= barrier
        } else {
            grid[i] <= barrier.abs()
        };
        if breached {
            if is_knockout {
                v[i] = 0.0;
            } else {
                v[i] = payoff(grid[i]);
            }
        }
    }
}

/// Interpolate the barrier level on the grid and set the boundary
/// condition for continuous monitoring correction.
pub fn barrier_boundary_value(v: &[f64], grid: &[f64], dx: f64, barrier: f64) -> f64 {
    let idx = ((barrier / dx).floor() as usize).min(grid.len().saturating_sub(2));
    if idx + 1 >= grid.len() {
        return 0.0;
    }
    let frac = (barrier - grid[idx]) / (grid[idx + 1] - grid[idx]);
    v[idx] * (1.0 - frac) + v[idx + 1] * frac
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
}
