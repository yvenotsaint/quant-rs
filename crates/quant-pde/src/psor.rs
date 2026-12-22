//! Projected SOR for American exercise.

use crate::PdeError;

/// Projected SOR: solve the linear complementarity problem for
/// American options.
///
/// `a`, `b`, `c`: tridiagonal coefficients (sub, diag, super).
/// `rhs`: right-hand side.
/// `payoff`: early-exercise value at each interior grid point.
/// `omega`: SOR relaxation parameter (1.0 = Gauss-Seidel).
/// `tol`: convergence tolerance on max residual.
/// `max_iter`: iteration cap.
pub fn psor_solve(
    a: &[f64],
    b: &[f64],
    c: &[f64],
    rhs: &[f64],
    payoff: &[f64],
    omega: f64,
    tol: f64,
    max_iter: usize,
) -> Result<Vec<f64>, PdeError> {
    let n = b.len();
    if n == 0 || a.len() != n || c.len() != n || rhs.len() != n || payoff.len() != n {
        return Err(PdeError::TooSmall);
    }
    let mut x: Vec<f64> = payoff.to_vec();

    for _iter in 0..max_iter {
        let mut max_res = 0.0_f64;
        let mut prev: Option<f64> = None;
        let mut nodes = x.iter_mut().peekable();
        for ((((ai, bi), ci), di), floor) in a.iter().zip(b).zip(c).zip(rhs).zip(payoff) {
            let Some(xi) = nodes.next() else { break };
            let mut sum = *di;
            if let Some(below) = prev {
                sum -= ai * below;
            }
            if let Some(above) = nodes.peek() {
                sum -= ci * **above;
            }
            let new_val = sum / bi;
            let updated = *xi + omega * (new_val - *xi);
            let projected = updated.max(*floor);
            max_res = max_res.max((projected - *xi).abs());
            *xi = projected;
            prev = Some(projected);
        }
        if max_res < tol {
            return Ok(x);
        }
    }
    Err(PdeError::NoConvergence(format!(
        "PSOR did not converge in {max_iter} iterations"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn psor_solves_simple_lcp() {
        // Identity system: x = rhs, with constraint x >= 0.
        let n = 5;
        let a = vec![0.0; n];
        let b = vec![1.0; n];
        let c = vec![0.0; n];
        let rhs = vec![1.0, -0.5, 2.0, -1.0, 0.5];
        let payoff = vec![0.0; n];
        let x = psor_solve(&a, &b, &c, &rhs, &payoff, 1.0, 1e-10, 100).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-8);
        assert!((x[1]).abs() < 1e-8); // projected to 0
        assert!((x[2] - 2.0).abs() < 1e-8);
        assert!((x[3]).abs() < 1e-8); // projected to 0
        assert!((x[4] - 0.5).abs() < 1e-8);
    }
}
