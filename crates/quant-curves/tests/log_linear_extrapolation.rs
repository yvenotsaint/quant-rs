//! The log-linear snapshot curve holds the zero rate flat outside its pillars.

use quant_curves::{rate_curve_from_snapshot, RateCurveForStrp};
use serde_json::json;

fn log_linear(tenors: &[f64], rates: &[f64]) -> RateCurveForStrp {
    let params = json!({"tenors_years": tenors, "rates": rates});
    let curve = rate_curve_from_snapshot("PIECEWISE_LOG_LINEAR", &params).unwrap();
    assert!(matches!(curve, RateCurveForStrp::PiecewiseLogLinear { .. }));
    curve
}

fn sloped() -> RateCurveForStrp {
    log_linear(&[0.25, 1.0, 5.0], &[0.16, 0.15, 0.12])
}

#[track_caller]
fn assert_close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-13, "{actual} is not {expected}");
}

#[test]
fn a_flat_curve_is_flat_at_every_time() {
    let curve = log_linear(&[0.25, 1.0, 5.0], &[0.15; 3]);
    for t in [0.0, 1e-6, 0.01, 0.1, 0.25, 0.6, 1.0, 3.0, 5.0, 10.0, 50.0] {
        assert_close(curve.zero_rate(t), 0.15);
        assert_close(curve.discount_factor(t), (-0.15 * t).exp());
    }
}

#[test]
fn a_short_curve_keeps_its_last_rate() {
    let curve = log_linear(&[0.02, 0.08, 0.25], &[0.14, 0.145, 0.15]);
    assert_eq!(curve.zero_rate(1.0), 0.15);
    assert_eq!(curve.discount_factor(1.0), (-0.15_f64).exp());
}

#[test]
fn outside_the_pillars_the_nearest_rate_applies() {
    let curve = sloped();
    for t in [-1.0, 0.0, 1e-12, 0.01, 0.2499] {
        assert_eq!(curve.zero_rate(t), 0.16, "zero rate at {t}");
    }
    for t in [5.0001, 10.0, 100.0] {
        assert_eq!(curve.zero_rate(t), 0.12, "zero rate at {t}");
    }
    assert_eq!(curve.discount_factor(0.0), 1.0);
}

#[test]
fn the_rate_is_continuous_at_the_first_and_last_pillar() {
    let curve = sloped();
    for (t, rate) in [(0.25, 0.16), (5.0, 0.12)] {
        assert_close(curve.zero_rate(t), rate);
        for near in [t * (1.0 - 1e-15), t * (1.0 + 1e-15)] {
            assert_close(curve.zero_rate(near), rate);
        }
    }
}

#[test]
fn forward_rates_outside_the_pillars_equal_the_zero_rate() {
    let curve = sloped();
    assert_close(curve.forward_rate(0.05, 0.2), 0.16);
    assert_close(curve.forward_rate(6.0, 9.0), 0.12);
    assert_eq!(curve.forward_rate(9.0, 9.0), 0.12);
}

#[test]
fn a_parallel_shift_moves_every_rate_by_the_same_amount() {
    let curve = sloped();
    let shifted = curve.with_parallel_shift_bps(50.0);
    for t in [0.0, 0.01, 0.25, 0.6, 1.0, 3.0, 5.0, 10.0] {
        assert_close(shifted.zero_rate(t) - curve.zero_rate(t), 0.005);
    }
}

#[test]
fn a_curve_with_two_pillars_is_flat_outside_them() {
    let curve = RateCurveForStrp::PiecewiseLogLinear {
        tenors: vec![1.0, 2.0],
        rates: vec![0.10, 0.12],
    };
    assert_eq!(curve.zero_rate(0.5), 0.10);
    assert_eq!(curve.zero_rate(4.0), 0.12);
    assert_close(curve.zero_rate(1.5), (0.10 + 0.24) / 2.0 / 1.5);
}

#[test]
fn a_nan_time_gives_nan() {
    let curve = sloped();
    assert!(curve.zero_rate(f64::NAN).is_nan());
    assert!(curve.discount_factor(f64::NAN).is_nan());
}

#[test]
fn the_other_snapshot_curves_are_flat_outside_their_pillars_too() {
    let params = json!({"tenors_years": [0.25, 1.0, 5.0], "rates": [0.16, 0.15, 0.12]});
    for model in ["PIECEWISE_LINEAR", "CUBIC_SPLINE", "MONOTONE_CONVEX"] {
        let curve = rate_curve_from_snapshot(model, &params).unwrap();
        assert_eq!(curve.zero_rate(0.01), 0.16, "{model}");
        assert_eq!(curve.zero_rate(10.0), 0.12, "{model}");
    }
}
