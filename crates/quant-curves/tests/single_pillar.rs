//! A curve with one pillar applies that pillar's value at every tenor.

use quant_curves::bootstrap::{bootstrap_deposit_swap, bootstrap_ois, bootstrap_ruonia_ois};
use quant_curves::conventions::bootstrap_tenor_projection;
use quant_curves::{
    bootstrap_par_swap, rate_curve_from_snapshot, Curve, FlatCurve, RateCurveForStrp,
    XccyBasisCurve, XccyDiscountCurve, ZeroCurve,
};
use serde_json::json;

const TENORS: [f64; 6] = [0.0, 0.01, 0.25, 1.0, 5.0, 30.0];

#[test]
fn a_zero_curve_is_flat_at_its_only_pillar() {
    let curve = ZeroCurve::new(vec![1.0], vec![0.05]).unwrap();
    for t in TENORS {
        assert_eq!(curve.zero_rate(t), 0.05, "zero rate at {t}");
        assert_eq!(curve.discount_factor(t), (-0.05 * t).exp(), "discount factor at {t}");
    }
    assert!((curve.forward_rate(1.0, 2.0) - 0.05).abs() < 1e-12);
}

#[test]
fn a_nan_time_gives_nan_as_it_does_with_more_pillars() {
    let one = ZeroCurve::new(vec![1.0], vec![0.05]).unwrap();
    let two = ZeroCurve::new(vec![1.0, 2.0], vec![0.05, 0.05]).unwrap();
    assert!(one.zero_rate(f64::NAN).is_nan());
    assert!(two.zero_rate(f64::NAN).is_nan());
}

#[test]
fn a_bootstrap_from_one_quote_reprices_it() {
    // One payment at t: the discount factor is 1 / (1 + rate * t).
    let curves = [
        (1.0, 0.05, bootstrap_par_swap(&[1.0], &[0.05])),
        (1.0, 0.05, bootstrap_ois(&[1.0], &[0.05])),
        (1.0, 0.15, bootstrap_ruonia_ois(&[(1.0, 0.15)], 4)),
        (0.25, 0.15, bootstrap_deposit_swap(&[0.25], &[0.15], &[], &[])),
        (1.0, 0.05, bootstrap_deposit_swap(&[], &[], &[1.0], &[0.05])),
    ];
    for (i, (t, rate, curve)) in curves.into_iter().enumerate() {
        let df = curve.unwrap().discount_factor(t);
        assert!((df - 1.0 / (1.0 + rate * t)).abs() < 1e-14, "case {i}: {df}");
    }
}

#[test]
fn a_snapshot_with_one_pillar_uses_its_rate() {
    let params = json!({"pillars": [{"tenor_years": 1.0, "zero_rate": 0.15}]});
    for model in ["PIECEWISE_LINEAR", "PIECEWISE_LOG_LINEAR", "CUBIC_SPLINE"] {
        let curve = rate_curve_from_snapshot(model, &params).unwrap();
        for t in TENORS {
            assert_eq!(curve.zero_rate(t), 0.15, "{model} at {t}");
        }
    }
}

#[test]
fn a_log_linear_curve_is_flat_at_its_only_pillar() {
    let curve = RateCurveForStrp::PiecewiseLogLinear {
        tenors: vec![1.0],
        rates: vec![0.15],
    };
    for t in TENORS {
        assert_eq!(curve.zero_rate(t), 0.15, "zero rate at {t}");
    }
}

#[test]
fn one_basis_quote_applies_at_every_tenor() {
    let basis = XccyBasisCurve::new(vec![5.0], vec![50.0]).unwrap();
    let curve = XccyDiscountCurve::new(FlatCurve::new(0.03), basis);
    for t in TENORS {
        assert!((curve.zero_rate(t) - 0.035).abs() < 1e-15, "zero rate at {t}");
    }
}

#[test]
fn a_tenor_projection_uses_a_single_ois_quote() {
    let projected = bootstrap_tenor_projection(&[1.0], &[0.05], &[1.0, 5.0], &[0.002, 0.003]);
    assert_eq!(projected, [(1.0, 0.05 + 0.002), (5.0, 0.05 + 0.003)]);
}
