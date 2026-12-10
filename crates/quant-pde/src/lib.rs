//! quant-pde: finite-difference PDE primitives.
//!
//! 1D Crank-Nicolson, PSOR for American exercise, Rannacher smoothing,
//! discrete barrier monitoring, and 2D Heston ADI solver.

#![forbid(unsafe_code)]

pub mod crank_nicolson;
pub mod psor;
pub mod discrete_barrier;
pub mod rannacher;
pub mod heston_2d;
pub mod american;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PdeError {
    #[error("grid too small")]
    TooSmall,
    #[error("tridiagonal matrix is singular")]
    Singular,
    #[error("PDE solver did not converge: {0}")]
    NoConvergence(String),
    #[error("invalid parameter: {0}")]
    InvalidParam(String),
}

/// Solve Ax = d for a tridiagonal matrix A with subdiagonal `a`, diagonal
/// `b`, superdiagonal `c`. Length invariants: `a.len() == b.len() ==
/// c.len() == d.len()`; `a[0]` and `c[n-1]` are ignored.
pub fn thomas_solve(
    a: &[f64],
    b: &[f64],
    c: &[f64],
    d: &[f64],
) -> Result<Vec<f64>, PdeError> {
    let n = b.len();
    if n < 2 || a.len() != n || c.len() != n || d.len() != n {
        return Err(PdeError::TooSmall);
    }
    let mut cp = vec![0.0; n];
    let mut dp = vec![0.0; n];
    cp[0] = c[0] / b[0];
    dp[0] = d[0] / b[0];
    for i in 1..n {
        let m = b[i] - a[i] * cp[i - 1];
        if m.abs() < 1e-14 {
            return Err(PdeError::Singular);
        }
        cp[i] = c[i] / m;
        dp[i] = (d[i] - a[i] * dp[i - 1]) / m;
    }
    let mut x = vec![0.0; n];
    x[n - 1] = dp[n - 1];
    for i in (0..n - 1).rev() {
        x[i] = dp[i] - cp[i] * x[i + 1];
    }
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thomas_solves_identity() {
        let a = vec![0.0, 0.0, 0.0];
        let b = vec![1.0, 1.0, 1.0];
        let c = vec![0.0, 0.0, 0.0];
        let d = vec![3.0, 4.0, 5.0];
        let x = thomas_solve(&a, &b, &c, &d).unwrap();
        assert_eq!(x, d);
    }
}
