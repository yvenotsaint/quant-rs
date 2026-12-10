use payoff_dsl::{BasketOp, Payoff, PricePath};

fn three_asset_path(final_t: u32, finals: [f64; 3]) -> PricePath {
    let mut p = PricePath::new();
    for (i, s0) in [100.0, 200.0, 300.0].iter().enumerate() {
        let key = format!("asset_{}", i + 1);
        p.insert(&key, 0, *s0);
        p.insert(&key, final_t, s0 * finals[i]);
    }
    p
}

fn eki_payoff(gear_lambda: f64, floor_pct: f64) -> Payoff {
    Payoff::EkiGuaranteedCoupon {
        coupon_dates: vec![90, 180, 270],
        coupon_rate: 0.05,
        notional: 1000.0,
        n_assets: 3,
        eki_barrier_pct: 0.90,
        barrier_basket: BasketOp::WorstOf,
        downside_basket: BasketOp::WorstOf,
        gear_lambda,
        floor_pct,
        gear_strike_pct: 0.90,
        final_t: 365,
        ccy: "EUR".into(),
        custom_weights: None,
    }
}

#[test]
fn test_eki_no_trigger() {
    let path = three_asset_path(365, [0.95, 0.96, 0.97]);
    let cfs = eki_payoff(1.0, 0.0).evaluate(&path).unwrap();
    assert_eq!(cfs.len(), 4);
    assert!((cfs.last().unwrap().amount - 1000.0).abs() < 1e-6);
}

#[test]
fn test_eki_triggered_no_gear() {
    let path = three_asset_path(365, [0.70, 0.75, 0.80]);
    let cfs = eki_payoff(1.0, 0.0).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 800.0).abs() < 1e-6);
}

#[test]
fn test_eki_triggered_geared() {
    let path = three_asset_path(365, [0.70, 0.75, 0.80]);
    let cfs = eki_payoff(1.5, 0.0).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 700.0).abs() < 1e-6);
}

#[test]
fn test_eki_floor_protection() {
    let path = three_asset_path(365, [0.50, 0.55, 0.60]);
    let cfs = eki_payoff(2.0, 0.60).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 600.0).abs() < 1e-6);
}

#[test]
fn test_eki_coupon_paid_regardless() {
    let path = three_asset_path(365, [0.50, 0.55, 0.60]);
    let cfs = eki_payoff(1.0, 0.0).evaluate(&path).unwrap();
    let coupon_sum: f64 = cfs[..3].iter().map(|c| c.amount).sum();
    assert!((coupon_sum - 150.0).abs() < 1e-6);
}
