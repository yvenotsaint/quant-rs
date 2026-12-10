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
        let n_res = r.len();
        if n_res == 0 {
            return Err(CalibError::Empty);
        }

        let new_cost: f64 = r.iter().map(|ri| ri * ri).sum();
        cost = new_cost;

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

        let j = jacobian(&x);
        let expected_len = n_res * n_params;
        if j.len() != expected_len {
            return Err(CalibError::DimensionMismatch {
                expected: expected_len,
                actual: j.len(),
            });
        }
        if n_params == 0 || j.iter().all(|&v| v == 0.0) {
            return Err(CalibError::DegenerateJacobian);
        }

        // JᵀJ and Jᵀr
        let mut jtj = vec![0.0_f64; n_params * n_params];
        let mut jtr = vec![0.0_f64; n_params];

        for i in 0..n_res {
            for k in 0..n_params {
                jtr[k] += j[i * n_params + k] * r[i];
                for l in 0..n_params {
                    jtj[k * n_params + l] += j[i * n_params + k] * j[i * n_params + l];
                }
            }
        }

        // Damping: (JᵀJ + λ · I)
        let mut a = jtj.clone();
        for k in 0..n_params {
            a[k * n_params + k] += lambda * a[k * n_params + k].max(1e-12);
        }

        // Solve via Gauss elimination
        let delta = solve_linear(&a, &jtr, n_params);

        if delta.is_none() {
            lambda *= config.lambda_up;
            continue;
        }
        let delta = delta.unwrap();

        let x_new: Vec<f64> = x.iter().zip(delta.iter()).map(|(xi, di)| xi - di).collect();
        let r_new = residuals(&x_new);
        let new_cost_trial: f64 = r_new.iter().map(|ri| ri * ri).sum();

        if new_cost_trial < cost {
            let step_norm: f64 = delta.iter().map(|d| d * d).sum::<f64>().sqrt();
            x = x_new;
            lambda *= config.lambda_down;
            lambda = lambda.max(config.min_lambda);

            if step_norm < config.tol_step {
                return Ok(LmResult {
                    params: x,
                    cost: new_cost_trial,
                    iterations: iter + 1,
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
pub fn finite_diff_jacobian<F>(f: F, x: &[f64], eps: f64) -> Result<Vec<f64>, CalibError>
where
    F: Fn(&[f64]) -> Vec<f64>,
{
    if !eps.is_finite() || eps == 0.0 {
        return Err(CalibError::InvalidInput("eps must be finite and non-zero"));
    }
    let n_params = x.len();
    let r0 = f(x);
    let n_res = r0.len();
    let mut jac = vec![0.0_f64; n_res * n_params];

    for j in 0..n_params {
        let mut x_plus = x.to_vec();
        x_plus[j] += eps;
        let r_plus = f(&x_plus);
        for i in 0..n_res {
            jac[i * n_params + j] = (r_plus[i] - r0[i]) / eps;
        }
    }

    Ok(jac)
}

/// Solve Ax = b via Gauss elimination with partial pivoting.
/// Returns None if the matrix is singular.
fn solve_linear(a: &[f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut aug = a.to_vec();
    let mut rhs = b.to_vec();

    for col in 0..n {
        // Partial pivoting
        let mut max_val = aug[col * n + col].abs();
        let mut max_row = col;
        for row in (col + 1)..n {
            let v = aug[row * n + col].abs();
            if v > max_val {
                max_val = v;
                max_row = row;
            }
        }
        if max_val < 1e-20 {
            return None;
        }
        if max_row != col {
            for j in 0..n {
                let tmp = aug[col * n + j];
                aug[col * n + j] = aug[max_row * n + j];
                aug[max_row * n + j] = tmp;
            }
            let tmp = rhs[col];
            rhs[col] = rhs[max_row];
            rhs[max_row] = tmp;
        }

        let pivot = aug[col * n + col];
        for row in (col + 1)..n {
            let factor = aug[row * n + col] / pivot;
            for j in col..n {
                aug[row * n + j] -= factor * aug[col * n + j];
            }
            rhs[row] -= factor * rhs[col];
        }
    }

    // Back substitution
    let mut x = vec![0.0_f64; n];
    for i in (0..n).rev() {
        let mut sum = rhs[i];
        for j in (i + 1)..n {
            sum -= aug[i * n + j] * x[j];
        }
        x[i] = sum / aug[i * n + i];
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
            Err(CalibError::DimensionMismatch { expected: 2, actual: 1 })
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
    fn solve_linear_2x2() {
        let a = vec![2.0, 1.0, 1.0, 3.0];
        let b = vec![5.0, 7.0];
        let x = solve_linear(&a, &b, 2).unwrap();
        // Solution: x = [8/5, 9/5] = [1.6, 1.8]
        assert!((x[0] - 1.6).abs() < 1e-10);
        assert!((x[1] - 1.8).abs() < 1e-10);
    }
}
