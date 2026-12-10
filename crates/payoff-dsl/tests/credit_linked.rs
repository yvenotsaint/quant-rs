use payoff_dsl::{Payoff, PricePath};

fn cln_payoff(is_ftd: bool) -> Payoff {
    let keys = if is_ftd {
        vec!["hazard_entity_0".into(), "hazard_entity_1".into()]
    } else {
        vec!["hazard_entity_0".into()]
    };
    Payoff::CreditLinkedNote {
        coupon_dates: vec![365, 730, 1095],
        coupon_rate: 0.06,
        notional: 1000.0,
        hazard_path_keys: keys,
        recovery_rates: vec![0.40, 0.30],
        notional_weights: vec![1.0, 0.5],
        is_first_to_default: is_ftd,
        final_t: 1825,
        ccy: "USD".into(),
    }
}

#[test]
fn test_cln_single_no_default() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", f64::INFINITY);
    let cfs = cln_payoff(false).evaluate(&path).unwrap();
    assert_eq!(cfs.len(), 4);
    assert!((cfs.last().unwrap().amount - 1000.0).abs() < 1e-6);
}

#[test]
fn test_cln_single_early_default() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", 400.0);
    let cfs = cln_payoff(false).evaluate(&path).unwrap();
    let redemption = cfs.last().unwrap().amount;
    assert!((redemption - 400.0).abs() < 1e-6);
}

#[test]
fn test_cln_single_recovery_zero() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", 400.0);
    let payoff = Payoff::CreditLinkedNote {
        coupon_dates: vec![365, 730, 1095],
        coupon_rate: 0.06,
        notional: 1000.0,
        hazard_path_keys: vec!["hazard_entity_0".into()],
        recovery_rates: vec![0.0],
        notional_weights: vec![1.0],
        is_first_to_default: false,
        final_t: 1825,
        ccy: "USD".into(),
    };
    let cfs = payoff.evaluate(&path).unwrap();
    assert!(cfs.last().unwrap().amount.abs() < 1e-6);
}

#[test]
fn test_ftd_two_names_first_fires() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", 500.0);
    path.set_hazard_time("hazard_entity_1", 800.0);
    let cfs = cln_payoff(true).evaluate(&path).unwrap();
    // entity 0: weight 1.0, recovery 0.4 -> loss 600, redeem 400
    assert!((cfs.last().unwrap().amount - 400.0).abs() < 1e-6);
}

#[test]
fn test_ftd_corr_zero_independent_defaults() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", f64::INFINITY);
    path.set_hazard_time("hazard_entity_1", f64::INFINITY);
    let cfs = cln_payoff(true).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 1000.0).abs() < 1e-6);
}

#[test]
fn test_ftd_corr_one_simultaneous_defaults() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", 365.0);
    path.set_hazard_time("hazard_entity_1", 365.0);
    let cfs = cln_payoff(true).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 400.0).abs() < 1e-6);
}

#[test]
fn test_ftd_no_default_both_survive() {
    let mut path = PricePath::new();
    path.set_hazard_time("hazard_entity_0", 2000.0);
    path.set_hazard_time("hazard_entity_1", 2000.0);
    let cfs = cln_payoff(true).evaluate(&path).unwrap();
    assert!((cfs.last().unwrap().amount - 1000.0).abs() < 1e-6);
}
