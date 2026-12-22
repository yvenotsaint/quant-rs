//! Tridiagonal system for the interior nodes of a grid line.

use crate::{thomas_solve, PdeError};

/// Rows `a[i] * x[i - 1] + b[i] * x[i] + c[i] * x[i + 1] = rhs[i]`.
pub(crate) struct TridiagonalSystem {
    pub(crate) a: Vec<f64>,
    pub(crate) b: Vec<f64>,
    pub(crate) c: Vec<f64>,
    pub(crate) rhs: Vec<f64>,
}

impl TridiagonalSystem {
    pub(crate) fn with_capacity(n: usize) -> Self {
        Self {
            a: Vec::with_capacity(n),
            b: Vec::with_capacity(n),
            c: Vec::with_capacity(n),
            rhs: Vec::with_capacity(n),
        }
    }

    pub(crate) fn push(&mut self, (a, b, c): (f64, f64, f64), rhs: f64) {
        self.a.push(a);
        self.b.push(b);
        self.c.push(c);
        self.rhs.push(rhs);
    }

    /// Moves known boundary values to the right-hand side.
    pub(crate) fn apply_dirichlet(&mut self, lower: f64, upper: f64) {
        if let (Some(rhs), Some(a)) = (self.rhs.first_mut(), self.a.first()) {
            *rhs -= a * lower;
        }
        if let (Some(rhs), Some(c)) = (self.rhs.last_mut(), self.c.last()) {
            *rhs -= c * upper;
        }
    }

    /// Zero-gradient (Neumann) boundaries: each boundary value equals its neighbour.
    pub(crate) fn apply_zero_gradient(&mut self) {
        if let (Some(b), Some(a)) = (self.b.first_mut(), self.a.first_mut()) {
            *b += *a;
            *a = 0.0;
        }
        if let (Some(b), Some(c)) = (self.b.last_mut(), self.c.last_mut()) {
            *b += *c;
            *c = 0.0;
        }
    }

    pub(crate) fn solve(&self) -> Result<Vec<f64>, PdeError> {
        thomas_solve(&self.a, &self.b, &self.c, &self.rhs)
    }
}
