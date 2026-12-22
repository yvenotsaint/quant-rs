//! quant-pde: finite-difference PDE primitives.
//!
//! 1D Crank-Nicolson, PSOR for American exercise, Rannacher smoothing,
//! discrete barrier monitoring, and 2D Heston ADI solver.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Not locked yet: too_many_arguments, which needs new public signatures.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

pub mod american;
pub mod crank_nicolson;
pub mod discrete_barrier;
mod grid;
pub mod heston_2d;
pub mod psor;
pub mod rannacher;
mod tridiagonal;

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
pub fn thomas_solve(a: &[f64], b: &[f64], c: &[f64], d: &[f64]) -> Result<Vec<f64>, PdeError> {
    let n = b.len();
    if n < 2 || a.len() != n || c.len() != n || d.len() != n {
        return Err(PdeError::TooSmall);
    }
    // Forward sweep: each row becomes `x[i] = dp - cp * x[i + 1]`.
    let mut swept: Vec<(f64, f64)> = Vec::with_capacity(n);
    for (((ai, bi), ci), di) in a.iter().zip(b).zip(c).zip(d) {
        let row = match swept.last() {
            None => (ci / bi, di / bi),
            Some((cp, dp)) => {
                let m = bi - ai * cp;
                if m.abs() < 1e-14 {
                    return Err(PdeError::Singular);
                }
                (ci / m, (di - ai * dp) / m)
            }
        };
        swept.push(row);
    }
    // Back substitution, last row first.
    let mut x: Vec<f64> = Vec::with_capacity(n);
    for (cp, dp) in swept.iter().rev() {
        x.push(x.last().map_or(*dp, |next| dp - cp * next));
    }
    x.reverse();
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
