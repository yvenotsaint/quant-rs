use payoff_dsl::{BarrierStyle, BasketOp, Payoff, PricePath};

fn part_ac_payoff(star: bool) -> Payoff {
    Payoff::ParticipationAutocall {
        observation_dates: vec![90, 180],
        coupon_triggers: vec![0.85, 0.85],
        autocall_triggers: vec![Some(1.0), None],
        coupon_rate: 0.07,
        notional: 1000.0,
        ccy: "USD".into(),
        n_assets: 2,
        basket_op_coupon: BasketOp::WorstOf,
        basket_op_autocall: BasketOp::WorstOf,
        basket_op_downside: BasketOp::WorstOf,
        has_memory: false,
        star_effect: star,
        star_barrier_pct: 1.0,
        star_participation_coeff: 0.5,
        eki_barrier_pct: 0.70,
        barrier_style: BarrierStyle::European,
        participation_coeff: 1.0,
        participation_strike: 1.0,
        participation_cap_pct: None,
        participation_basket: BasketOp::BestOf,
        gear_lambda: 1.2,
        floor_pct: 0.0,
        gear_strike_pct: 0.70,
        final_maturity_t: 365,
        custom_weights: None,
        memory_counter: 0,
        had_payment: false,
    }
}

fn two_asset_path(perfs: &[(u32, f64, f64)], final_t: u32, f1: f64, f2: f64) -> PricePath {
    let mut p = PricePath::new();
    p.insert("asset_1", 0, 100.0);
    p.insert("asset_2", 0, 100.0);
    for &(t, a1, a2) in perfs {
        p.insert("asset_1", t, 100.0 * a1);
        p.insert("asset_2", t, 100.0 * a2);
    }
    p.insert("asset_1", final_t, 100.0 * f1);
    p.insert("asset_2", final_t, 100.0 * f2);
    p
}

#[test]
fn test_participation_autocall_star_adds_kicker() {
    let path = two_asset_path(&[(90, 1.0, 1.15)], 365, 1.0, 1.0);
    let cfs = part_ac_payoff(true).evaluate(&path).unwrap();
    // notional + coupon + star 0.5 * (1.15-1.0) * 1000 + best-of participation
    assert!(cfs[0].amount > 1070.0);
}

#[test]
fn test_participation_autocall_star_zero_when_at_barrier() {
    let path = two_asset_path(&[(90, 1.0, 1.0)], 365, 1.0, 1.0);
    let cfs = part_ac_payoff(true).evaluate(&path).unwrap();
    assert!((cfs[0].amount - 1070.0).abs() < 1e-6);
}

#[test]
fn test_participation_autocall_downside_geared() {
    let path = two_asset_path(&[(90, 0.85, 0.85), (180, 0.85, 0.85)], 365, 0.60, 0.65);
    let cfs = part_ac_payoff(false).evaluate(&path).unwrap();
    assert!(cfs.last().unwrap().amount < 1000.0);
}

#[test]
fn test_participation_autocall_no_autocall_participates_at_maturity() {
    let path = two_asset_path(&[(90, 0.90, 0.90), (180, 0.90, 0.90)], 365, 1.0, 1.0);
    let cfs = part_ac_payoff(false).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 1000.0).abs() < 1e-6);
}
