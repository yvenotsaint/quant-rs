use payoff_dsl::{BarrierStyle, BasketOp, Payoff, PricePath};

fn wof_payoff(american: bool, avg_obs: bool) -> Payoff {
    Payoff::WofNote {
        coupon_dates: vec![90, 180, 270],
        coupon_rate: 0.04,
        coupon_barrier_pct: 0.80,
        n_assets: 2,
        coupon_basket: BasketOp::WorstOf,
        final_t: 365,
        notional: 1000.0,
        eki_barrier_pct: Some(0.70),
        barrier_style: if american {
            BarrierStyle::American
        } else {
            BarrierStyle::European
        },
        downside_basket: BasketOp::WorstOf,
        gear_lambda: 1.0,
        floor_pct: 0.0,
        gear_strike_pct: 0.70,
        use_average_observation: avg_obs,
        avg_observation_dates: Some(vec![90, 180, 270, 365]),
        ccy: "USD".into(),
        custom_weights: None,
    }
}

fn two_asset_path(points: &[(u32, f64, f64)]) -> PricePath {
    let mut p = PricePath::new();
    p.insert("asset_1", 0, 100.0);
    p.insert("asset_2", 0, 100.0);
    for &(t, a1, a2) in points {
        p.insert("asset_1", t, 100.0 * a1);
        p.insert("asset_2", t, 100.0 * a2);
    }
    p
}

#[test]
fn test_wof_all_coupons_paid() {
    let path = two_asset_path(&[(90, 0.85, 0.90), (180, 0.85, 0.90), (270, 0.85, 0.90), (365, 0.85, 0.90)]);
    let cfs = wof_payoff(false, false).evaluate(&path).unwrap();
    assert_eq!(cfs.len(), 4);
    assert!(cfs[..3].iter().all(|c| (c.amount - 40.0).abs() < 1e-6));
}

#[test]
fn test_wof_some_coupons_missed() {
    let path = two_asset_path(&[(90, 0.75, 0.90), (180, 0.85, 0.90), (270, 0.85, 0.90), (365, 0.85, 0.90)]);
    let cfs = wof_payoff(false, false).evaluate(&path).unwrap();
    assert_eq!(cfs.len(), 3);
    assert!((cfs[0].amount - 40.0).abs() < 1e-6);
    assert_eq!(cfs[0].t, 180);
}

#[test]
fn test_wof_american_barrier_triggered_mid() {
    let path = two_asset_path(&[(90, 0.65, 0.90), (180, 0.85, 0.90), (270, 0.85, 0.90), (365, 0.85, 0.90)]);
    let cfs = wof_payoff(true, false).evaluate(&path).unwrap();
    // EKI at 90 with perf 0.65 -> loss 0.05 * 1000 = 50
    assert!((cfs.last().unwrap().amount - 950.0).abs() < 1e-6);
}

#[test]
fn test_wof_european_barrier_no_trigger_despite_intra() {
    let path = two_asset_path(&[(90, 0.65, 0.90), (180, 0.85, 0.90), (270, 0.85, 0.90), (365, 0.85, 0.90)]);
    let cfs = wof_payoff(false, false).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 1000.0).abs() < 1e-6);
}

#[test]
fn test_wof_avg_observation_vs_terminal() {
    let path = two_asset_path(&[(90, 0.65, 0.90), (180, 0.65, 0.90), (270, 0.85, 0.90), (365, 0.85, 0.90)]);
    let terminal = wof_payoff(false, false).evaluate(&path).unwrap();
    let avg = wof_payoff(false, true).evaluate(&path).unwrap();
    assert!(terminal.last().unwrap().amount >= avg.last().unwrap().amount);
}
