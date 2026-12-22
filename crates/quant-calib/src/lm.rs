//! Levenberg-Marquardt optimizer for nonlinear least-squares.
//!
//! Minimises `∑ r_i(x)²` where `r_i` are residuals. Uses the
//! trust-region LM update: `(JᵀJ + λ·diag(JᵀJ)) δ = −Jᵀ r`.
//! Suitable for SABR and SVI calibration where analytical Jacobians
//! are available or finite-difference approximations suffice.

use crate::CalibError;

/// Configuration for the Levenberg-Marquardt optimizer.
#[derive(Debug, Clone)]
pub struct LmConfig {
    pub max_iter: usize,
    pub tol_residual: f64,
    pub tol_step: f64,
    pub lambda_init: f64,
    pub lambda_up: f64,
    pub lambda_down: f64,
    pub min_lambda: f64,
}

impl Default for LmConfig {
    fn default() -> Self {
        Self {
            max_iter: 200,
            tol_residual: 1e-10,
            tol_step: 1e-10,
            lambda_init: 1e-3,
            lambda_up: 10.0,
            lambda_down: 0.1,
            min_lambda: 1e-12,
        }
    }
}

/// Result of LM optimisation.
#[derive(Debug, Clone)]
pub struct LmResult {
    pub params: Vec<f64>,
    pub cost: f64,
    pub iterations: usize,
    pub converged: bool,
}

/// Sum of squared residuals.
fn sum_of_squares(residuals: &[f64]) -> f64 {
    residuals.iter().map(|ri| ri * ri).sum()
}

/// Checks the Jacobian's shape and that it is not all zeros.
fn check_jacobian(jac: &[f64], n_res: usize, n_params: usize) -> Result<(), CalibError> {
    let expected = n_res.saturating_mul(n_params);
    if jac.len() != expected {
        return Err(CalibError::DimensionMismatch {
            expected,
            actual: jac.len(),
        });
    }
    if n_params == 0 || jac.iter().all(|&v| v == 0.0) {
        return Err(CalibError::DegenerateJacobian);
    }
    Ok(())
}

/// The normal equations as `(JᵀJ, Jᵀr)`, with `JᵀJ` stored as rows.
fn normal_equations(jac: &[f64], r: &[f64], n_params: usize) -> (Vec<Vec<f64>>, Vec<f64>) {
    let mut jtj = vec![vec![0.0_f64; n_params]; n_params];
    let mut jtr = vec![0.0_f64; n_params];
    for (row, ri) in jac.chunks_exact(n_params).zip(r) {
        for ((jk, jtj_row), jtr_k) in row.iter().zip(&mut jtj).zip(&mut jtr) {
            *jtr_k += jk * ri;
            for (entry, jl) in jtj_row.iter_mut().zip(row) {
                *entry += jk * jl;
            }
        }
    }
    (jtj, jtr)
}

/// Marquardt damping: scales up the diagonal, `JᵀJ + λ·diag(JᵀJ)`.
fn damp_diagonal(jtj: &mut [Vec<f64>], lambda: f64) {
    for (k, row) in jtj.iter_mut().enumerate() {
        if let Some(diagonal) = row.get_mut(k) {
            *diagonal += lambda * diagonal.max(1e-12);
        }
    }
}

/// Solves `(JᵀJ + λ·diag(JᵀJ)) δ = Jᵀ r` for `δ`; `Ok(None)` if the system is singular.
fn damped_step(
    jac: &[f64],
    r: &[f64],
    n_params: usize,
    lambda: f64,
) -> Result<Option<Vec<f64>>, CalibError> {
    check_jacobian(jac, r.len(), n_params)?;
    let (mut damped, jtr) = normal_equations(jac, r, n_params);
    damp_diagonal(&mut damped, lambda);
    Ok(solve_linear(damped, jtr))
}

/// Levenberg-Marquardt for general nonlinear least-squares.
///
/// `residuals(x)` returns the vector of residuals `r(x)`.
/// `jacobian(x)` returns the Jacobian matrix `J` (n_residuals × n_params),
/// stored row-major: `J[i * n_params + j] = ∂r_i / ∂x_j`.
pub fn levenberg_marquardt<R, J>(
    initial: &[f64],
    residuals: R,
    jacobian: J,
    config: &LmConfig,
) -> Result<LmResult, CalibError>
where
    R: Fn(&[f64]) -> Vec<f64>,
    J: Fn(&[f64]) -> Vec<f64>,
{
    let n_params = initial.len();
    let mut x = initial.to_vec();
    let mut lambda = config.lambda_init;
    let mut cost = f64::INFINITY;

    for iter in 0..config.max_iter {
        let r = residuals(&x);
        if r.is_empty() {
            return Err(CalibError::Empty);
        }
        cost = sum_of_squares(&r);
        if !cost.is_finite() {
            return Err(CalibError::NonFinite);
        }
        if cost < config.tol_residual {
            return Ok(LmResult {
                params: x,
                cost,
                iterations: iter,
                converged: true,
            });
        }

        let jac = jacobian(&x);
        let Some(delta) = damped_step(&jac, &r, n_params, lambda)? else {
            lambda *= config.lambda_up;
            continue;
        };

        let trial: Vec<f64> = x.iter().zip(&delta).map(|(xi, di)| xi - di).collect();
        let trial_cost = sum_of_squares(&residuals(&trial));
        if trial_cost < cost {
            x = trial;
            lambda = (lambda * config.lambda_down).max(config.min_lambda);
            if sum_of_squares(&delta).sqrt() < config.tol_step {
                let iterations = iter.saturating_add(1);
                return Ok(LmResult {
                    params: x,
                    cost: trial_cost,
                    iterations,
                    converged: true,
                });
            }
        } else {
            lambda *= config.lambda_up;
        }
    }

    Ok(LmResult {
        params: x,
        cost,
        iterations: config.max_iter,
        converged: false,
    })
}

/// Finite-difference Jacobian approximation (forward differences).
///
/// Returns `Err(CalibError::InvalidInput)` if `eps` is zero or non-finite.
/// A negative `eps` is a valid backward difference and is allowed; choosing
/// an `eps` suited to the parameter scale remains the caller's job.
/// Returns `Err(CalibError::DimensionMismatch)` if `f` returns fewer residuals
/// at a bumped point than at `x`.
pub fn finite_diff_jacobian<F>(f: F, x: &[f64], eps: f64) -> Result<Vec<f64>, CalibError>
where
    F: Fn(&[f64]) -> Vec<f64>,
{
    if !eps.is_finite() || eps == 0.0 {
        return Err(CalibError::InvalidInput("eps must be finite and non-zero"));
    }
    let r0 = f(x);
    let n_res = r0.len();
    let mut jac = vec![0.0_f64; n_res.saturating_mul(x.len())];

    for j in 0..x.len() {
        let mut x_plus = x.to_vec();
        if let Some(bumped) = x_plus.get_mut(j) {
            *bumped += eps;
        }
        let r_plus = f(&x_plus);
        if r_plus.len() < n_res {
            return Err(CalibError::DimensionMismatch {
                expected: n_res,
                actual: r_plus.len(),
            });
        }
        let column = jac.iter_mut().skip(j).step_by(x.len());
        for ((entry, after), before) in column.zip(&r_plus).zip(&r0) {
            *entry = (after - before) / eps;
        }
    }

    Ok(jac)
}

/// Solve Ax = b via Gauss elimination with partial pivoting; `rows` holds A by row.
/// Returns None if the matrix is singular.
fn solve_linear(rows: Vec<Vec<f64>>, rhs: Vec<f64>) -> Option<Vec<f64>> {
    let mut system: Vec<(Vec<f64>, f64)> = rows.into_iter().zip(rhs).collect();
    for col in 0..system.len() {
        let pivot_row = largest_pivot(&system, col)?;
        system.swap(col, pivot_row);
        eliminate_below(&mut system, col)?;
    }
    back_substitute(&system)
}

/// The row at or below `col` with the largest entry in that column, or `None` if all are ~0.
fn largest_pivot(system: &[(Vec<f64>, f64)], col: usize) -> Option<usize> {
    let mut candidates = system.iter().enumerate().skip(col);
    let (mut max_row, (first, _)) = candidates.next()?;
    let mut max_val = first.get(col)?.abs();
    for (row, (coefficients, _)) in candidates {
        let v = coefficients.get(col)?.abs();
        if v > max_val {
            max_val = v;
            max_row = row;
        }
    }
    if max_val < 1e-20 {
        return None;
    }
    Some(max_row)
}

/// Subtracts multiples of row `col` from the rows below it, clearing that column.
fn eliminate_below(system: &mut [(Vec<f64>, f64)], col: usize) -> Option<()> {
    let (done, below) = system.split_at_mut_checked(col.checked_add(1)?)?;
    let (pivot_row, pivot_rhs) = done.last()?;
    let pivot = pivot_row.get(col)?;
    for (row, rhs) in below {
        let factor = row.get(col)? / pivot;
        for (entry, above) in row.iter_mut().zip(pivot_row).skip(col) {
            *entry -= factor * above;
        }
        *rhs -= factor * pivot_rhs;
    }
    Some(())
}

/// Solves an upper-triangular system from the last row up.
fn back_substitute(system: &[(Vec<f64>, f64)]) -> Option<Vec<f64>> {
    let mut x = vec![0.0_f64; system.len()];
    for (i, (row, rhs)) in system.iter().enumerate().rev() {
        let mut sum = *rhs;
        for (coefficient, solved) in row.iter().zip(&x).skip(i.checked_add(1)?) {
            sum -= coefficient * solved;
        }
        *x.get_mut(i)? = sum / row.get(i)?;
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lm_solves_quadratic() {
        let config = LmConfig {
            max_iter: 100,
            tol_residual: 1e-16,
            ..Default::default()
        };
        // Minimize (x - 3)^2 + (y + 2)^2 → residuals = [x-3, y+2]
        let result = levenberg_marquardt(
            &[0.0, 0.0],
            |x| vec![x[0] - 3.0, x[1] + 2.0],
            |_| vec![1.0, 0.0, 0.0, 1.0], // identity Jacobian
            &config,
        )
        .unwrap();
        assert!(result.converged);
        assert!((result.params[0] - 3.0).abs() < 1e-6);
        assert!((result.params[1] + 2.0).abs() < 1e-6);
    }

    #[test]
    fn lm_solves_rosenbrock_near_minimum() {
        let config = LmConfig {
            max_iter: 500,
            tol_residual: 1e-14,
            lambda_init: 1e-4,
            ..Default::default()
        };
        // Rosenbrock: f(x,y) = (1-x)^2 + 100(y-x^2)^2
        // Residuals: r0 = 1-x, r1 = 10*(y - x^2)
        let result = levenberg_marquardt(
            &[0.5, 0.5],
            |x| vec![1.0 - x[0], 10.0 * (x[1] - x[0] * x[0])],
            |x| vec![-1.0, 0.0, -20.0 * x[0], 10.0],
            &config,
        )
        .unwrap();
        assert!((result.params[0] - 1.0).abs() < 0.01);
        assert!((result.params[1] - 1.0).abs() < 0.01);
    }

    #[test]
    fn finite_diff_jacobian_matches_analytical() {
        // f(x) = [x0^2 + x1, x0 * x1]
        let f = |x: &[f64]| vec![x[0] * x[0] + x[1], x[0] * x[1]];
        let x = vec![2.0, 3.0];
        let jac = finite_diff_jacobian(f, &x, 1e-7).unwrap();
        // Analytical: [[2x0, 1], [x1, x0]] = [[4, 1], [3, 2]]
        assert!((jac[0] - 4.0).abs() < 1e-4);
        assert!((jac[1] - 1.0).abs() < 1e-4);
        assert!((jac[2] - 3.0).abs() < 1e-4);
        assert!((jac[3] - 2.0).abs() < 1e-4);
    }

    #[test]
    fn mismatched_jacobian_length_returns_error() {
        let result = levenberg_marquardt(
            &[0.0],
            |x| vec![x[0] - 1.0, x[0] + 1.0],
            |_| vec![1.0],
            &LmConfig::default(),
        );
        assert!(matches!(
            result,
            Err(CalibError::DimensionMismatch {
                expected: 2,
                actual: 1
            })
        ));
    }

    #[test]
    fn nan_residual_returns_non_finite_error() {
        let result = levenberg_marquardt(
            &[0.0],
            |x| vec![f64::NAN - x[0]],
            |_| vec![1.0],
            &LmConfig::default(),
        );
        assert!(matches!(result, Err(CalibError::NonFinite)));
    }

    #[test]
    fn infinite_cost_returns_non_finite_error() {
        let result = levenberg_marquardt(
            &[0.0],
            |x| vec![f64::INFINITY - x[0]],
            |_| vec![1.0],
            &LmConfig::default(),
        );
        assert!(matches!(result, Err(CalibError::NonFinite)));
    }

    #[test]
    fn zero_jacobian_returns_degenerate_error() {
        let result = levenberg_marquardt(
            &[0.5],
            |x| vec![x[0] - 3.0],
            |_| vec![0.0],
            &LmConfig::default(),
        );
        assert!(matches!(result, Err(CalibError::DegenerateJacobian)));
    }

    #[test]
    fn finite_diff_jacobian_rejects_zero_eps() {
        let f = |x: &[f64]| vec![x[0] * x[0]];
        let err = finite_diff_jacobian(f, &[1.0], 0.0).unwrap_err();
        assert!(matches!(err, CalibError::InvalidInput(_)));
        assert!(finite_diff_jacobian(f, &[1.0], f64::NAN).is_err());
    }

    #[test]
    fn finite_diff_jacobian_rejects_a_shrinking_residual() {
        let f = |x: &[f64]| {
            if x[0] > 1.0 {
                vec![x[0]]
            } else {
                vec![x[0], 2.0 * x[0]]
            }
        };
        assert!(matches!(
            finite_diff_jacobian(f, &[1.0], 0.5),
            Err(CalibError::DimensionMismatch {
                expected: 2,
                actual: 1
            })
        ));
    }

    #[test]
    fn solve_linear_2x2() {
        let a = vec![vec![2.0, 1.0], vec![1.0, 3.0]];
        let b = vec![5.0, 7.0];
        let x = solve_linear(a, b).unwrap();
        // Solution: x = [8/5, 9/5] = [1.6, 1.8]
        assert!((x[0] - 1.6).abs() < 1e-10);
        assert!((x[1] - 1.8).abs() < 1e-10);
    }
}
