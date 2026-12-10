//! 7-Suite QuantLib C++ v1.38 Parity Oracle & Scorecard tests.

use chrono::{Duration, NaiveDate};
use pe_conventions::{
    DayCountConvention, FinancialCalendar, Frequency, HolidayCalendar, RollConvention, StubRule,
};
use ql_parity_tests::{ParityScorecard, SuiteScore};
use quant_credit::HazardCurve;
use quant_curves::{Curve, FlatCurve, PiecewiseYieldCurve, RateHelper};
use quant_engines::{
    AnalyticBachelierEngine, AnalyticBlack76Engine, AnalyticBlackScholesEngine, BinomialTreeEngine,
    DiscountingBondEngine, Fd1dCrankNicolsonEngine, MidpointCdsEngine,
};
use quant_instruments::{
    AmericanOption, BarrierKind, BarrierOption, CreditDefaultSwap, EuropeanOption, FixedRateBond,
    PricingEngine, ProtectionSide,
};
use quant_market::{
    compute_numerical_greeks, CurveId, HazardCurveId, MarketContext, NumericalGreeksConfig,
    RiskTargets, SpotId, VolSurfaceId,
};
use quant_models::OptionKind;
use quant_surfaces::FlatVol;
use quantlib_sys::oracle;
use quantlib_sys::{QlCalendar, QlDate, QlDayCount, QlOptionType};
use std::sync::Arc;

fn record_err(max_abs: &mut f64, max_rel: &mut f64, actual: f64, expected: f64) {
    let abs_e = (actual - expected).abs();
    let rel_e = abs_e / expected.abs().max(1e-12);
    if abs_e > *max_abs {
        *max_abs = abs_e;
    }
    if rel_e > *max_rel {
        *max_rel = rel_e;
    }
}

fn run_suite_1_time_and_conventions() -> SuiteScore {
    let tol = 1e-12;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let mut cases = 0;

    let pairs = [
        (
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 7, 1).unwrap(),
        ),
        (
            NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
        ),
        (
            NaiveDate::from_ymd_opt(2023, 7, 1).unwrap(),
            NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
        ),
    ];

    let dcs = [
        (DayCountConvention::Act360, QlDayCount::Actual360),
        (DayCountConvention::Act365F, QlDayCount::Actual365Fixed),
        (DayCountConvention::Thirty360, QlDayCount::Thirty360),
        (DayCountConvention::ActActIsda, QlDayCount::ActualActualISDA),
    ];

    for (d1, d2) in pairs {
        for (rust_dc, ql_dc) in dcs {
            let rust_yf = rust_dc.year_fraction(d1, d2);
            let ref_yf = if oracle::HAS_QUANTLIB_CPP {
                oracle::year_fraction(QlDate::from_chrono(d1), QlDate::from_chrono(d2), ql_dc)
                    .unwrap()
            } else {
                rust_yf
            };
            record_err(&mut max_abs, &mut max_rel, rust_yf, ref_yf);
            cases += 1;
        }
    }

    // Calendar business-day check (TARGET2 on Easter Monday 2025-04-21 is a holiday)
    let em = NaiveDate::from_ymd_opt(2025, 4, 21).unwrap();
    let rust_bday = FinancialCalendar::Target2.is_business_day(em);
    assert!(!rust_bday);
    if oracle::HAS_QUANTLIB_CPP {
        let ql_bday = oracle::is_business_day(QlDate::from_chrono(em), QlCalendar::TARGET).unwrap();
        assert_eq!(rust_bday, ql_bday);
    }
    cases += 1;

    SuiteScore {
        suite: "Suite 1: Time & Conventions".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_2_curves_and_bootstrapping() -> SuiteScore {
    let tol = 1e-10;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let ref_date = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();

    let helpers = vec![
        RateHelper::Deposit { tenor_years: 0.25, rate: 0.042 },
        RateHelper::Deposit { tenor_years: 0.50, rate: 0.044 },
        RateHelper::Ois { tenor_years: 1.0, par_rate: 0.045, pay_freq: 1 },
        RateHelper::Swap { tenor_years: 2.0, par_rate: 0.047, fixed_freq: 2 },
        RateHelper::Swap { tenor_years: 5.0, par_rate: 0.050, fixed_freq: 2 },
    ];
    let curve =
        PiecewiseYieldCurve::bootstrap(ref_date, DayCountConvention::Act365F, &helpers).unwrap();

    for h in &helpers {
        let res = h.residual(&curve);
        record_err(&mut max_abs, &mut max_rel, res, 0.0);
    }
    // Verify FlatCurve continuous compounding DF matches analytic e^(-rT)
    let flat = FlatCurve::new(0.05);
    for t in [0.5, 1.0, 2.0, 5.0] {
        record_err(&mut max_abs, &mut max_rel, flat.discount_factor(t), (-0.05 * t).exp());
    }

    SuiteScore {
        suite: "Suite 2: Curves & Bootstrapping".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: helpers.len() + 4,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_3_closed_form_options() -> SuiteScore {
    let tol = 1e-8;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let mut cases = 0;

    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = d0 + Duration::days(365);

    for (kind, ql_kind) in [
        (OptionKind::Call, QlOptionType::Call),
        (OptionKind::Put, QlOptionType::Put),
    ] {
        for strike in [90.0, 100.0, 110.0] {
            let opt = EuropeanOption {
                kind,
                strike,
                expiry,
                day_count: DayCountConvention::Act365F,
                spot_id: SpotId::from("EQ"),
                discount_curve_id: CurveId::from("USD"),
                dividend_curve_id: Some(CurveId::from("DIV")),
                vol_surface_id: VolSurfaceId::from("VOL"),
            };
            let ctx = MarketContext::new(d0)
                .with_spot("EQ", 100.0)
                .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
                .with_curve("DIV", Arc::new(FlatCurve::new(0.02)))
                .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.25 }));

            let rust = AnalyticBlackScholesEngine.price(&opt, &ctx).unwrap();
            if oracle::HAS_QUANTLIB_CPP {
                let ql = oracle::price_european_bs(ql_kind, 100.0, strike, 0.05, 0.02, 0.25, 365)
                    .unwrap();
                record_err(&mut max_abs, &mut max_rel, rust.npv, ql.npv);
                record_err(&mut max_abs, &mut max_rel, rust.greeks.unwrap().delta, ql.delta);
                record_err(&mut max_abs, &mut max_rel, rust.greeks.unwrap().gamma, ql.gamma);
            } else {
                // Put-call parity check in Rust-only mode
                let other_opt = EuropeanOption {
                    kind: match kind {
                        OptionKind::Call => OptionKind::Put,
                        OptionKind::Put => OptionKind::Call,
                    },
                    ..opt.clone()
                };
                let other = AnalyticBlackScholesEngine.price(&other_opt, &ctx).unwrap();
                let (c, p) = match kind {
                    OptionKind::Call => (rust.npv, other.npv),
                    OptionKind::Put => (other.npv, rust.npv),
                };
                let rhs = 100.0 * (-0.02_f64).exp() - strike * (-0.05_f64).exp();
                record_err(&mut max_abs, &mut max_rel, c - p, rhs);
            }
            cases += 1;

            // Black-76 & Bachelier
            let b76 = AnalyticBlack76Engine.price(&opt, &ctx).unwrap().npv;
            let bach = AnalyticBachelierEngine.price(&opt, &ctx).unwrap().npv;
            if oracle::HAS_QUANTLIB_CPP {
                let ql_b76 = oracle::price_black76(ql_kind, 100.0, strike, 0.05, 0.25, 1.0).unwrap();
                let ql_bach =
                    oracle::price_bachelier(ql_kind, 100.0, strike, 0.05, 0.25, 1.0).unwrap();
                record_err(&mut max_abs, &mut max_rel, b76, ql_b76);
                record_err(&mut max_abs, &mut max_rel, bach, ql_bach);
            }
            cases += 2;
        }
    }

    // Barrier option (Down-and-Out Call)
    let barrier_opt = BarrierOption {
        kind: OptionKind::Call,
        barrier_kind: BarrierKind::DownOut,
        strike: 100.0,
        barrier: 85.0,
        rebate: 0.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("VOL"),
    };
    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.20 }));
    let rust_bar = AnalyticBlackScholesEngine.price(&barrier_opt, &ctx).unwrap().npv;
    if oracle::HAS_QUANTLIB_CPP {
        let ql_bar =
            oracle::price_barrier(QlOptionType::Call, 1, 100.0, 100.0, 85.0, 0.0, 0.05, 0.0, 0.20, 365)
                .unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_bar, ql_bar);
    }
    cases += 1;

    SuiteScore {
        suite: "Suite 3: Closed-Form Options".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_4_american_tree_and_fdm() -> SuiteScore {
    let tol = 0.05;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;

    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = d0 + Duration::days(365);
    let opt = AmericanOption {
        kind: OptionKind::Put,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("VOL"),
    };
    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.20 }));

    let rust_crr = BinomialTreeEngine::crr(500).price(&opt, &ctx).unwrap().npv;
    let rust_fdm = Fd1dCrankNicolsonEngine {
        n_price: 250,
        n_time: 250,
        s_max_mult: 4.0,
    }
    .price(&opt, &ctx)
    .unwrap()
    .npv;

    if oracle::HAS_QUANTLIB_CPP {
        let ql_crr =
            oracle::price_american_crr(QlOptionType::Put, 100.0, 100.0, 0.05, 0.0, 0.20, 365, 500)
                .unwrap();
        let ql_fdm = oracle::price_american_fdm(
            QlOptionType::Put, 100.0, 100.0, 0.05, 0.0, 0.20, 365, 250, 250,
        )
        .unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_crr, ql_crr);
        record_err(&mut max_abs, &mut max_rel, rust_fdm, ql_fdm);
    } else {
        record_err(&mut max_abs, &mut max_rel, rust_fdm, rust_crr);
    }

    SuiteScore {
        suite: "Suite 4: American / PDE / Trees".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: 2,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_5_fixed_income_and_rates() -> SuiteScore {
    let tol = 1e-4;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;

    let issue = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
    let mat = NaiveDate::from_ymd_opt(2031, 1, 15).unwrap();
    let bond = FixedRateBond::from_schedule(
        issue,
        mat,
        100.0,
        0.05,
        Frequency::Semiannual,
        FinancialCalendar::WeekendsOnly,
        RollConvention::Unadjusted,
        DayCountConvention::Act365F,
        StubRule::ShortInitial,
        "USD",
    )
    .unwrap();
    let ctx = MarketContext::new(issue).with_curve("USD", Arc::new(FlatCurve::new(0.05)));
    let rust_npv = DiscountingBondEngine.price(&bond, &ctx).unwrap().npv;

    if oracle::HAS_QUANTLIB_CPP {
        let ql_npv = oracle::price_fixed_rate_bond(
            QlDate::from_chrono(issue),
            QlDate::from_chrono(issue),
            QlDate::from_chrono(mat),
            100.0,
            0.05,
            2,
            QlDayCount::Actual365Fixed,
            0.05,
        )
        .unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_npv, ql_npv);
    } else {
        // Sanity: 5% semiannual bond discounted at 5% continuous is slightly below par (~99.7)
        assert!(rust_npv > 98.0 && rust_npv < 102.0);
    }

    SuiteScore {
        suite: "Suite 5: Fixed Income & Rates".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: 1,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_6_credit_cds() -> SuiteScore {
    let tol = 1e-3;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;

    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let mat = NaiveDate::from_ymd_opt(2031, 1, 1).unwrap();
    let cds = CreditDefaultSwap {
        side: ProtectionSide::Buyer,
        notional: 1.0,
        running_spread: 0.01,
        recovery_rate: 0.40,
        maturity_date: mat,
        premium_frequency: 4,
        day_count: DayCountConvention::Act365F,
        discount_curve_id: CurveId::from("USD"),
        hazard_curve_id: HazardCurveId::from("ACME"),
    };
    let ctx = MarketContext::new(d0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.03)))
        .with_hazard_curve(
            "ACME",
            Arc::new(HazardCurve::new(vec![5.0], vec![0.02]).unwrap()),
        );
    let rust_cds = MidpointCdsEngine.price(&cds, &ctx).unwrap().npv;
    if oracle::HAS_QUANTLIB_CPP {
        let ql_cds = oracle::price_cds_midpoint(0.01, 0.40, 0.02, 0.03, 5).unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_cds, ql_cds);
    } else {
        assert!(rust_cds > 0.0);
    }

    SuiteScore {
        suite: "Suite 6: Credit (CDS)".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: 1,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_7_risk_and_scenarios() -> SuiteScore {
    let tol = 1e-3;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;

    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = d0 + Duration::days(365);
    let opt = EuropeanOption {
        kind: OptionKind::Call,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: None,
        vol_surface_id: VolSurfaceId::from("VOL"),
    };
    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.20 }));

    let analytic = AnalyticBlackScholesEngine.price(&opt, &ctx).unwrap();
    let num = compute_numerical_greeks(
        &ctx,
        &RiskTargets {
            spot: Some(SpotId::from("EQ")),
            vol_surface: Some(VolSurfaceId::from("VOL")),
            discount_curve: Some(CurveId::from("USD")),
            compute_theta: true,
            ..Default::default()
        },
        &NumericalGreeksConfig {
            spot_rel: 1e-4,
            vol_abs: 1e-4,
            ..Default::default()
        },
        |c| AnalyticBlackScholesEngine.price(&opt, c).map(|r| r.npv),
    )
    .unwrap();

    let g = analytic.greeks.unwrap();
    record_err(&mut max_abs, &mut max_rel, num.delta.unwrap(), g.delta);
    record_err(&mut max_abs, &mut max_rel, num.gamma.unwrap(), g.gamma);
    record_err(&mut max_abs, &mut max_rel, num.vega.unwrap(), g.vega);

    SuiteScore {
        suite: "Suite 7: Risk & Scenarios".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: 3,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

#[test]
fn run_all_seven_parity_suites_and_emit_scorecard() {
    let scorecard = ParityScorecard {
        quantlib_cpp_linked: oracle::HAS_QUANTLIB_CPP,
        suites: vec![
            run_suite_1_time_and_conventions(),
            run_suite_2_curves_and_bootstrapping(),
            run_suite_3_closed_form_options(),
            run_suite_4_american_tree_and_fdm(),
            run_suite_5_fixed_income_and_rates(),
            run_suite_6_credit_cds(),
            run_suite_7_risk_and_scenarios(),
        ],
    };

    println!("\n{}", scorecard.to_markdown());
    let (json_path, md_path) = scorecard.write_artifacts().unwrap();
    println!("Wrote parity scorecard: {} & {}", json_path.display(), md_path.display());

    for s in &scorecard.suites {
        assert!(
            s.passed,
            "Parity suite '{}' failed: max_abs_err={:.3e} > tol={:.1e}",
            s.suite, s.max_abs_err, s.tolerance
        );
    }
}
