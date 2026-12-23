//! Nelson-Siegel-Svensson parametric yield curve model.

use serde::{Deserialize, Serialize};

use crate::Curve;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NelsonSiegelSvensson {
    pub beta0: f64,
    pub beta1: f64,
    pub beta2: f64,
    pub beta3: f64,
    pub tau1: f64,
    pub tau2: f64,
}

impl NelsonSiegelSvensson {
    pub fn new(beta0: f64, beta1: f64, beta2: f64, beta3: f64, tau1: f64, tau2: f64) -> Self {
        Self {
            beta0,
            beta1,
            beta2,
            beta3,
            tau1,
            tau2,
        }
    }

    /// Calibrate NSS parameters `(beta0, beta1, beta2, beta3, tau1, tau2)` to
    /// observed zero yields `(tenor_years, zero_rate_decimal)` (e.g. MOEX KBD / OFZ)
    /// using grid search over `(tau1, tau2)` and exact 4x4 OLS normal equations
    /// for the linear beta parameters.
    pub fn calibrate_from_zeros(points: &[(f64, f64)]) -> Option<Self> {
        if points.len() < 4 {
            return None;
        }
        let tau1_grid: [f64; 6] = [0.35, 0.7, 1.2, 2.0, 3.5, 5.0];
        let tau2_grid: [f64; 5] = [1.5, 3.0, 5.0, 8.0, 12.0];
        let mut best: Option<(f64, Self)> = None;

        for &tau1 in &tau1_grid {
            for &tau2 in &tau2_grid {
                if (tau2 - tau1).abs() < 0.25 {
                    continue;
                }
                let Some([beta0, beta1, beta2, beta3]) =
                    solve_4x4(normal_equations(points, tau1, tau2))
                else {
                    continue;
                };
                let cand = Self::new(beta0, beta1, beta2, beta3, tau1, tau2);
                let sse: f64 = points
                    .iter()
                    .map(|&(t, y)| {
                        let d = cand.zero_rate(t) - y;
                        d * d
                    })
                    .sum();
                if best.as_ref().is_none_or(|(best_sse, _)| sse < *best_sse) {
                    best = Some((sse, cand));
                }
            }
        }
        best.map(|(_, nss)| nss)
    }
}

/// Four linear equations, each row holding its coefficients and then the right-hand side.
type Equations = [[f64; 5]; 4];

/// Normal equations for the betas, with a tiny ridge (1e-10) for stability.
fn normal_equations(points: &[(f64, f64)], tau1: f64, tau2: f64) -> Equations {
    let mut rows = [[0.0_f64; 5]; 4];
    for &(tenor, y) in points {
        let t = tenor.max(1e-6);
        let x1 = t / tau1;
        let x2 = t / tau2;
        let e1 = (-x1).exp();
        let e2 = (-x2).exp();
        let f1 = (1.0 - e1) / x1;
        let f2 = (1.0 - e2) / x2;
        let [p0, p1, p2, p3] = [1.0, f1, f1 - e1, f2 - e2];
        for (row, p) in rows.iter_mut().zip([p0, p1, p2, p3]) {
            for (cell, q) in row.iter_mut().zip([p0, p1, p2, p3, y]) {
                *cell += p * q;
            }
        }
    }
    for (i, row) in rows.iter_mut().enumerate() {
        if let Some(diagonal) = row.get_mut(i) {
            *diagonal += 1e-10;
        }
    }
    rows
}

/// Gaussian elimination with partial pivoting; `None` if the system is singular.
fn solve_4x4(mut rows: Equations) -> Option<[f64; 4]> {
    for col in 0..4 {
        let active = rows.get_mut(col..)?;
        let mut pivot = 0;
        let mut largest = active.first()?.get(col)?.abs();
        for (i, row) in active.iter().enumerate() {
            let size = row.get(col)?.abs();
            if size > largest {
                (pivot, largest) = (i, size);
            }
        }
        if largest < 1e-14 {
            return None;
        }
        active.swap(0, pivot);
        let (pivot_row, below) = active.split_first_mut()?;
        let diag = *pivot_row.get(col)?;
        for row in below {
            let factor = *row.get(col)? / diag;
            for (cell, p) in row.iter_mut().zip(pivot_row.iter()).skip(col) {
                *cell -= factor * p;
            }
        }
    }
    let mut x = [0.0_f64; 4];
    for (i, row) in rows.iter().enumerate().rev() {
        let (coefficients, rhs) = row.split_at_checked(4)?;
        let mut s = *rhs.first()?;
        for (c, solved) in coefficients.iter().zip(&x).skip(i.saturating_add(1)) {
            s -= c * solved;
        }
        *x.get_mut(i)? = s / coefficients.get(i)?;
    }
    Some(x)
}

impl Curve for NelsonSiegelSvensson {
    fn zero_rate(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return self.beta0 + self.beta1;
        }
        let x1 = t / self.tau1;
        let x2 = t / self.tau2;
        let exp1 = (-x1).exp();
        let exp2 = (-x2).exp();
        let factor1 = if x1.abs() < 1e-12 {
            1.0
        } else {
            (1.0 - exp1) / x1
        };
        let factor2 = if x2.abs() < 1e-12 {
            1.0
        } else {
            (1.0 - exp2) / x2
        };
        self.beta0
            + self.beta1 * factor1
            + self.beta2 * (factor1 - exp1)
            + self.beta3 * (factor2 - exp2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_nss() -> NelsonSiegelSvensson {
        NelsonSiegelSvensson::new(0.04, -0.02, 0.01, -0.005, 2.0, 5.0)
    }

    #[test]
    fn nss_short_rate_equals_beta0_plus_beta1() {
        let nss = sample_nss();
        let r = nss.zero_rate(1e-10);
        let expected = nss.beta0 + nss.beta1;
        assert!(
            (r - expected).abs() < 1e-4,
            "short rate {r} != beta0+beta1 {expected}"
        );
    }

    #[test]
    fn nss_long_rate_converges_to_beta0() {
        let nss = sample_nss();
        let r = nss.zero_rate(1000.0);
        assert!(
            (r - nss.beta0).abs() < 1e-3,
            "long rate {r} should converge to beta0={}",
            nss.beta0
        );
    }

    #[test]
    fn nss_discount_factor_positive() {
        let nss = sample_nss();
        for i in 1..=50 {
            let t = i as f64 * 0.5;
            let df = nss.discount_factor(t);
            assert!(df > 0.0 && df <= 1.0, "DF={df} at t={t} out of range");
        }
    }

    #[test]
    fn nss_forward_rate_consistency() {
        let nss = sample_nss();
        let t1 = 1.0;
        let t2 = 5.0;
        let z1 = nss.zero_rate(t1);
        let z2 = nss.zero_rate(t2);
        let expected_f = (z2 * t2 - z1 * t1) / (t2 - t1);
        let f = nss.forward_rate(t1, t2);
        assert!(
            (f - expected_f).abs() < 1e-10,
            "forward rate mismatch: computed={f}, expected={expected_f}"
        );
    }
}
