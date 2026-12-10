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
                // Build 4x4 normal equations A * beta = b (with tiny ridge 1e-10 for stability)
                let mut a = [[0.0_f64; 4]; 4];
                let mut b = [0.0_f64; 4];
                for &(t, y) in points {
                    let t = t.max(1e-6);
                    let x1 = t / tau1;
                    let x2 = t / tau2;
                    let e1 = (-x1).exp();
                    let e2 = (-x2).exp();
                    let f1 = (1.0 - e1) / x1;
                    let f2 = (1.0 - e2) / x2;
                    let phi = [1.0, f1, f1 - e1, f2 - e2];
                    for r in 0..4 {
                        b[r] += phi[r] * y;
                        for c in 0..4 {
                            a[r][c] += phi[r] * phi[c];
                        }
                    }
                }
                for i in 0..4 {
                    a[i][i] += 1e-10;
                }
                let Some(beta) = solve_4x4(a, b) else {
                    continue;
                };
                let cand = Self::new(beta[0], beta[1], beta[2], beta[3], tau1, tau2);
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

fn solve_4x4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let mut piv = col;
        for row in (col + 1)..4 {
            if a[row][col].abs() > a[piv][col].abs() {
                piv = row;
            }
        }
        if a[piv][col].abs() < 1e-14 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        let diag = a[col][col];
        for row in (col + 1)..4 {
            let factor = a[row][col] / diag;
            for k in col..4 {
                a[row][k] -= factor * a[col][k];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0_f64; 4];
    for i in (0..4).rev() {
        let mut s = b[i];
        for j in (i + 1)..4 {
            s -= a[i][j] * x[j];
        }
        x[i] = s / a[i][i];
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
