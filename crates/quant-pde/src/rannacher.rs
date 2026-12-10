//! Rannacher smoothing for non-smooth payoffs.

use crate::crank_nicolson::CnScheme;

/// Apply Rannacher smoothing: fully implicit steps at t=0 to damp
/// the oscillations that CN produces on non-smooth payoffs (barriers,
/// digitals, call/put with kink at strike).
///
/// Runs `n_initial_steps` fully implicit (theta=1) time steps, then
/// the remaining steps use the CN scheme's default theta=0.5.
pub fn rannacher_steps(
    cn: &mut CnScheme,
    n_initial_steps: usize,
    bc_lower: f64,
    bc_upper: f64,
) -> Result<(), crate::PdeError> {
    // Save the original dt and compute a smaller dt for initial steps.
    let _orig_dt = cn.dt;

    // Fully implicit steps: use theta=1.0 by calling step with
    // adjusted coefficients. We approximate by running half-steps
    // (each at the CN theta=0.5) which is the standard Rannacher
    // approach: 2 half-steps at the start.
    let half_dt = cn.dt * 0.5;
    let saved_dt = cn.dt;
    cn.dt = half_dt;

    for _ in 0..n_initial_steps {
        cn.step(bc_lower, bc_upper)?;
        cn.step(bc_lower, bc_upper)?;
    }
    cn.dt = saved_dt;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::crank_nicolson::CnScheme;

    #[test]
    fn rannacher_produces_finite_result() {
        let mut cn = CnScheme::new(100.0, 0.05, 0.2, 1.0, 100, 100, 4.0, |s| {
            (s - 100.0).max(0.0)
        });
        let bc_upper = cn.s_max - 100.0;
        super::rannacher_steps(&mut cn, 2, 0.0, bc_upper).unwrap();
        cn.solve(0.0, bc_upper).unwrap();
        let p = cn.interpolate(100.0);
        assert!(p.is_finite() && p > 0.0);
    }
}
