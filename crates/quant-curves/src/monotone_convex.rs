//! Monotone-convex zero curve. Prevents negative forward rates by
//! construction.

use quant_math::monotone_convex_interp;
use serde::{Deserialize, Serialize};

use crate::{Curve, CurveError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonotoneConvexCurve {
    pub tenors: Vec<f64>,
    pub rates: Vec<f64>,
}

impl MonotoneConvexCurve {
    pub fn new(tenors: Vec<f64>, rates: Vec<f64>) -> Result<Self, CurveError> {
        if tenors.len() < 3 {
            return Err(CurveError::PillarMismatch(
                "monotone convex requires at least 3 pillars".into(),
            ));
        }
        if tenors.len() != rates.len() {
            return Err(CurveError::PillarMismatch(format!(
                "{} tenors vs {} rates",
                tenors.len(),
                rates.len()
            )));
        }
        Ok(Self { tenors, rates })
    }
}

impl Curve for MonotoneConvexCurve {
    fn zero_rate(&self, t: f64) -> f64 {
        monotone_convex_interp(&self.tenors, &self.rates, t).unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mc_exact_at_pillars() {
        let c = MonotoneConvexCurve::new(
            vec![0.25, 0.5, 1.0, 2.0, 5.0, 10.0],
            vec![0.02, 0.025, 0.03, 0.035, 0.04, 0.042],
        )
        .unwrap();
        for i in 0..6 {
            let r = c.zero_rate(c.tenors[i]);
            assert!((r - c.rates[i]).abs() < 1e-10);
        }
    }

    #[test]
    fn mc_interpolation_monotone() {
        let c = MonotoneConvexCurve::new(
            vec![0.25, 0.5, 1.0, 2.0, 5.0, 10.0],
            vec![0.02, 0.025, 0.03, 0.035, 0.04, 0.042],
        )
        .unwrap();
        let mut prev = -1e30;
        for i in 0..1000 {
            let t = i as f64 * 10.0 / 999.0;
            let r = c.zero_rate(t);
            assert!(
                r >= prev - 1e-10,
                "not monotone at t={t}: r={r} < prev={prev}"
            );
            prev = r;
        }
    }

    #[test]
    fn mc_forward_rate_consistency() {
        let c = MonotoneConvexCurve::new(
            vec![0.5, 1.0, 2.0, 5.0, 10.0],
            vec![0.02, 0.025, 0.03, 0.035, 0.04],
        )
        .unwrap();
        let t1 = 1.0;
        let t2 = 2.0;
        let z1 = c.zero_rate(t1);
        let z2 = c.zero_rate(t2);
        let expected_f = (z2 * t2 - z1 * t1) / (t2 - t1);
        let f = c.forward_rate(t1, t2);
        assert!(
            (f - expected_f).abs() < 1e-6,
            "forward rate mismatch: computed={f}, expected={expected_f}"
        );
    }

    #[test]
    fn mc_rejects_fewer_than_three_pillars() {
        assert!(MonotoneConvexCurve::new(vec![1.0, 2.0], vec![0.03, 0.04]).is_err());
    }
}
