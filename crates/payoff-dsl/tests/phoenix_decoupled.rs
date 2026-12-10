use payoff_dsl::{BasketOp, Payoff, PricePath};

fn two_asset_path(perfs: &[(u32, f64, f64)], final_t: u32, final_a1: f64, final_a2: f64) -> PricePath {
    let mut p = PricePath::new();
    p.insert("asset_1", 0, 100.0);
    p.insert("asset_2", 0, 100.0);
    for &(t, a1, a2) in perfs {
        p.insert("asset_1", t, 100.0 * a1);
        p.insert("asset_2", t, 100.0 * a2);
    }
    p.insert("asset_1", final_t, 100.0 * final_a1);
    p.insert("asset_2", final_t, 100.0 * final_a2);
    p
}

#[test]
fn test_phoenix_decoupled_autocall_pays_coupon_with_memory() {
    let path = two_asset_path(&[(90, 0.85, 0.85), (180, 1.05, 1.05)], 365, 1.0, 1.0);
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90, 180],
        coupon_triggers: vec![0.90, 0.90],
        autocall_triggers: vec![None, Some(1.0)],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "RUB".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::EqualWeightedBasketAverage,
        downside_barrier: 0.90,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: true,
        custom_weights: None,
        star_effect: false,
        star_barrier_pct: 1.0,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    assert_eq!(cfs.len(), 1);
    assert!((cfs[0].amount - (1000.0 + 1000.0 * 0.09 * 2.0)).abs() < 1e-6);
}

#[test]
fn test_phoenix_decoupled_coupon_continues_note() {
    let path = two_asset_path(
        &[(90, 0.95, 0.95), (180, 1.0, 1.0), (270, 0.95, 0.95)],
        365,
        1.0,
        1.0,
    );
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90, 180, 270],
        coupon_triggers: vec![0.90, 0.90, 0.90],
        autocall_triggers: vec![None, None, None],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "RUB".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::EqualWeightedBasketAverage,
        downside_barrier: 0.90,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: true,
        custom_weights: None,
        star_effect: false,
        star_barrier_pct: 1.0,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    assert!(cfs.len() >= 2);
    assert!(cfs.iter().any(|c| c.t == 180 && (c.amount - 90.0).abs() < 1e-6));
    assert!(cfs.last().unwrap().t == 365);
}

#[test]
fn test_phoenix_decoupled_worst_of_trigger_avg_downside() {
    let mut path = PricePath::new();
    path.insert("asset_1", 0, 100.0);
    path.insert("asset_2", 0, 100.0);
    path.insert("asset_1", 90, 85.0);
    path.insert("asset_2", 90, 85.0);
    path.insert("asset_1", 365, 80.0);
    path.insert("asset_2", 365, 80.0);
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90],
        coupon_triggers: vec![0.90],
        autocall_triggers: vec![None],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "RUB".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::EqualWeightedBasketAverage,
        downside_barrier: 0.90,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: false,
        custom_weights: None,
        star_effect: false,
        star_barrier_pct: 1.0,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    let mat = cfs.last().unwrap();
    assert!((mat.amount - 800.0).abs() < 1e-6);
}

#[test]
fn test_phoenix_decoupled_no_memory() {
    let path = two_asset_path(&[(90, 0.95, 0.95), (180, 1.0, 1.0)], 365, 1.0, 1.0);
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90, 180],
        coupon_triggers: vec![0.90, 0.90],
        autocall_triggers: vec![None, None],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "RUB".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::EqualWeightedBasketAverage,
        downside_barrier: 0.90,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: false,
        custom_weights: None,
        star_effect: false,
        star_barrier_pct: 1.0,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    let coupon = cfs.iter().find(|c| c.t == 180).unwrap();
    assert!((coupon.amount - 90.0).abs() < 1e-6);
}

#[test]
fn test_phoenix_decoupled_custom_weighted_downside() {
    let path = two_asset_path(&[(90, 0.85, 0.85)], 365, 0.80, 0.80);
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90],
        coupon_triggers: vec![0.90],
        autocall_triggers: vec![None],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "RUB".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::Custom,
        downside_barrier: 0.90,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: false,
        custom_weights: Some(vec![0.75, 0.25]),
        star_effect: false,
        star_barrier_pct: 1.0,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    let mat = cfs.last().unwrap();
    // worst-of final = 0.80 < 0.90; custom downside = 0.75*0.8 + 0.25*0.8 = 0.80
    assert!((mat.amount - 800.0).abs() < 1e-6);
}

#[test]
fn test_phoenix_star_triggers_par_redemption() {
    let path = two_asset_path(&[(90, 1.15, 0.85)], 365, 1.0, 1.0);
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90],
        coupon_triggers: vec![0.90],
        autocall_triggers: vec![Some(1.0)],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "USD".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::WorstOf,
        downside_barrier: 0.70,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: false,
        custom_weights: None,
        star_effect: true,
        star_barrier_pct: 1.10,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    assert_eq!(cfs.len(), 1);
    assert!((cfs[0].amount - 1000.0).abs() < 1e-6);
}

#[test]
fn test_phoenix_star_priority_over_autocall() {
    let path = two_asset_path(&[(90, 1.15, 1.05)], 365, 1.0, 1.0);
    let payoff = Payoff::PhoenixDecoupled {
        observation_dates: vec![90],
        coupon_triggers: vec![0.90],
        autocall_triggers: vec![Some(1.0)],
        coupon_rate: 0.09,
        notional: 1000.0,
        ccy: "USD".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::WorstOf,
        downside_barrier: 0.70,
        capital_floor: 0.0,
        final_maturity_t: 365,
        has_memory: true,
        custom_weights: None,
        star_effect: true,
        star_barrier_pct: 1.10,
        memory_counter: 0,
        had_payment: false,
    };
    let cfs = payoff.evaluate(&path).unwrap();
    assert!((cfs[0].amount - 1000.0).abs() < 1e-6);
}

