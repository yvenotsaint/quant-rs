use payoff_dsl::{BasketOp, Payoff, PricePath};

fn two_asset_path(t: u32, a1: f64, a2: f64) -> PricePath {
    let mut p = PricePath::new();
    p.insert("asset_1", 0, 100.0);
    p.insert("asset_2", 0, 100.0);
    p.insert("asset_1", t, 100.0 * a1);
    p.insert("asset_2", t, 100.0 * a2);
    p
}

fn ppn_payoff(basket: BasketOp, coeff: f64, cap: Option<f64>, floor: f64, n: usize) -> Payoff {
    Payoff::ProtectedPrincipalParticipation {
        final_t: 365,
        notional: 1000.0,
        protection_pct: floor,
        participation_coeff: coeff,
        participation_strike: 1.0,
        cap_pct: cap,
        basket_op: basket,
        n_assets: n,
        ccy: "USD".into(),
        custom_weights: if n == 2 {
            None
        } else {
            Some(vec![0.2; n])
        },
    }
}

#[test]
fn test_ppn_2asset_bestof_above_strike() {
    let path = two_asset_path(365, 1.2, 1.1);
    let cfs = ppn_payoff(BasketOp::BestOf, 1.2, None, 1.0, 2)
        .evaluate(&path)
        .unwrap();
    // 1000 * (1 + 1.2 * 0.2) = 1240
    assert!((cfs[0].amount - 1240.0).abs() < 1e-6);
}

#[test]
fn test_ppn_2asset_worstof_below_strike() {
    let path = two_asset_path(365, 0.9, 0.95);
    let cfs = ppn_payoff(BasketOp::WorstOf, 1.2, None, 1.0, 2)
        .evaluate(&path)
        .unwrap();
    assert!((cfs[0].amount - 1000.0).abs() < 1e-6);
}

#[test]
fn test_ppn_5asset_avg_with_cap() {
    let mut p = PricePath::new();
    for i in 1..=5 {
        let key = format!("asset_{i}");
        p.insert(&key, 0, 100.0);
        p.insert(&key, 365, 130.0);
    }
    let cfs = ppn_payoff(BasketOp::EqualWeightedBasketAverage, 1.0, Some(1.25), 1.0, 5)
        .evaluate(&p)
        .unwrap();
    assert!((cfs[0].amount - 1250.0).abs() < 1e-6);
}

#[test]
fn test_ppn_7asset_custom_weight_participation() {
    let mut p = PricePath::new();
    let weights: Vec<f64> = (0..7).map(|i| if i == 0 { 0.4 } else { 0.1 }).collect();
    for i in 1..=7 {
        let key = format!("asset_{i}");
        p.insert(&key, 0, 100.0);
        p.insert(&key, 365, 120.0);
    }
    let payoff = Payoff::ProtectedPrincipalParticipation {
        final_t: 365,
        notional: 1000.0,
        protection_pct: 1.0,
        participation_coeff: 1.0,
        participation_strike: 1.0,
        cap_pct: None,
        basket_op: BasketOp::Custom,
        n_assets: 7,
        ccy: "USD".into(),
        custom_weights: Some(weights),
    };
    let cfs = payoff.evaluate(&p).unwrap();
    assert!((cfs[0].amount - 1200.0).abs() < 1e-6);
}

#[test]
fn test_ppn_floor_binds_when_all_negative() {
    let path = two_asset_path(365, 0.5, 0.6);
    let payoff = Payoff::ProtectedPrincipalParticipation {
        final_t: 365,
        notional: 1000.0,
        protection_pct: 0.8,
        participation_coeff: 1.5,
        participation_strike: 0.5,
        cap_pct: None,
        basket_op: BasketOp::WorstOf,
        n_assets: 2,
        ccy: "USD".into(),
        custom_weights: None,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    // raw = 1000 * (0.5 + 0) = 500; floor 80% -> 800
    assert!((cfs[0].amount - 800.0).abs() < 1e-6);
}

#[test]
fn test_ppn_uncapped_high_performance() {
    let path = two_asset_path(365, 2.0, 1.5);
    let cfs = ppn_payoff(BasketOp::BestOf, 2.0, None, 1.0, 2)
        .evaluate(&path)
        .unwrap();
    assert!((cfs[0].amount - 3000.0).abs() < 1e-6);
}

/// Redemption is `max(floor, K + alpha * (perf - K))`: it follows the basket below the strike
/// until the floor binds.
#[test]
fn redemption_follows_the_basket_between_floor_and_strike() {
    for (perf, expected) in [(0.5, 700.0), (0.8, 800.0), (1.0, 1000.0), (1.3, 1300.0)] {
        let cfs = ppn_payoff(BasketOp::EqualWeightedBasketAverage, 1.0, None, 0.7, 2)
            .evaluate(&two_asset_path(365, perf, perf))
            .unwrap();
        assert!((cfs[0].amount - expected).abs() < 1e-6, "{perf}");
    }
}

/// With full protection the participation below the strike never shows.
#[test]
fn full_protection_pays_par_below_the_strike() {
    for perf in [0.2, 0.9, 1.0] {
        let cfs = ppn_payoff(BasketOp::BestOf, 1.2, Some(1.5), 1.0, 2)
            .evaluate(&two_asset_path(365, perf, perf))
            .unwrap();
        assert!((cfs[0].amount - 1000.0).abs() < 1e-6, "{perf}");
    }
}
