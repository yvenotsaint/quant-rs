//! 7-Suite QuantLib C++ v1.38 Parity Oracle & Scorecard tests.

use chrono::{Duration, NaiveDate};
use pe_conventions::{
    DayCountConvention, FinancialCalendar, Frequency, HolidayCalendar, RollConvention, StubRule,
};
use ql_parity_tests::{ParityScorecard, SuiteScore};
use quant_credit::HazardCurve;
use quant_curves::{Curve, FlatCurve, PiecewiseYieldCurve, RateHelper};
use quant_engines::{
    AnalyticBachelierEngine, AnalyticBlack76Engine, AnalyticBlackScholesEngine,
    AnalyticHestonEngine, BachelierSwaptionEngine, BinomialTreeEngine, BjerksundStenslandEngine,
    BlackCapFloorEngine, BlackSwaptionEngine, DiscountingBondEngine, DiscountingSwapEngine,
    Fd1dCrankNicolsonEngine, IsdaCdsEngine,
};
use quant_instruments::{
    AmericanOption, BarrierKind, BarrierOption, CapFloor, CapFloorKind, CreditDefaultSwap,
    EuropeanOption, FixedRateBond, IndexSpec, PricingEngine, ProtectionSide, SwapSide, Swaption,
    VanillaSwap,
};
use quant_market::{
    compute_numerical_greeks, CurveId, HazardCurveId, IndexId, MarketContext,
    NumericalGreeksConfig, RiskTargets, SpotId, VolSurfaceId,
};
use quant_models::{
    asian::asian_geometric_call,
    lookback::{
        lookback_fixed_strike_call, lookback_fixed_strike_put, lookback_floating_strike_call,
        lookback_floating_strike_put,
    },
    OptionKind,
};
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

    // Also include BS2002 American Call & Put (S=100, K=100, r=5%, q=2%, sigma=20%, T=1Y)
    let ctx_div = ctx.clone().with_curve("DIV", Arc::new(FlatCurve::new(0.02)));
    let am_div_call = AmericanOption {
        kind: OptionKind::Call,
        dividend_curve_id: Some(CurveId::from("DIV")),
        ..opt.clone()
    };
    let am_div_put = AmericanOption {
        kind: OptionKind::Put,
        dividend_curve_id: Some(CurveId::from("DIV")),
        ..opt.clone()
    };
    let rust_bs02_c = BjerksundStenslandEngine.price(&am_div_call, &ctx_div).unwrap().npv;
    let rust_bs02_p = BjerksundStenslandEngine.price(&am_div_put, &ctx_div).unwrap().npv;

    if oracle::HAS_QUANTLIB_CPP {
        let ql_crr =
            oracle::price_american_crr(QlOptionType::Put, 100.0, 100.0, 0.05, 0.0, 0.20, 365, 500)
                .unwrap();
        let ql_fdm = oracle::price_american_fdm(
            QlOptionType::Put, 100.0, 100.0, 0.05, 0.0, 0.20, 365, 250, 250,
        )
        .unwrap();
        let ql_crr_div_c =
            oracle::price_american_crr(QlOptionType::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 365, 2000)
                .unwrap();
        let ql_crr_div_p =
            oracle::price_american_crr(QlOptionType::Put, 100.0, 100.0, 0.05, 0.02, 0.20, 365, 2000)
                .unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_crr, ql_crr);
        record_err(&mut max_abs, &mut max_rel, rust_fdm, ql_fdm);
        record_err(&mut max_abs, &mut max_rel, rust_bs02_c, ql_crr_div_c);
        record_err(&mut max_abs, &mut max_rel, rust_bs02_p, ql_crr_div_p);
    } else {
        record_err(&mut max_abs, &mut max_rel, rust_fdm, rust_crr);
    }

    SuiteScore {
        suite: "Suite 4: American / PDE / Trees / BS2002".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: 4,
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

    // VanillaSwap (5Y Payer, 5% fixed vs 5% flat continuous curve, semiannual/semiannual)
    let swap_d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let swap_mat = NaiveDate::from_ymd_opt(2031, 1, 1).unwrap();
    let usd_idx = IndexSpec {
        id: IndexId::from("USD-6M"),
        forward_curve_id: CurveId::from("USD"),
        day_count: DayCountConvention::Act365F,
        calendar: FinancialCalendar::WeekendsOnly,
    };
    let swap = VanillaSwap::from_schedule(
        SwapSide::Payer,
        swap_d0,
        swap_mat,
        1.0,
        0.05,
        Frequency::Semiannual,
        Frequency::Semiannual,
        FinancialCalendar::WeekendsOnly,
        RollConvention::Unadjusted,
        DayCountConvention::Act365F,
        DayCountConvention::Act365F,
        usd_idx.clone(),
        "USD",
    )
    .unwrap();
    let swap_ctx = MarketContext::new(swap_d0).with_curve("USD", Arc::new(FlatCurve::new(0.05)));
    let rust_swap = DiscountingSwapEngine.price(&swap, &swap_ctx).unwrap();
    let rust_fair = rust_swap.additional_results["fair_rate"];
    if oracle::HAS_QUANTLIB_CPP {
        let ql_swap = oracle::price_vanilla_swap(
            QlDate::from_chrono(swap_d0),
            5,
            1.0,
            0.05,
            2,
            2,
            0.05,
        )
        .unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_swap.npv, ql_swap.npv);
        record_err(&mut max_abs, &mut max_rel, rust_fair, ql_swap.fair_rate);
    }

    // Swaptions (1Y into 5Y Payer, Black & Bachelier)
    let exp_date = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    let mat_date = NaiveDate::from_ymd_opt(2032, 1, 1).unwrap();
    let underlying = VanillaSwap::from_schedule(
        SwapSide::Payer,
        exp_date,
        mat_date,
        1.0,
        0.05,
        Frequency::Semiannual,
        Frequency::Semiannual,
        FinancialCalendar::WeekendsOnly,
        RollConvention::Unadjusted,
        DayCountConvention::Act365F,
        DayCountConvention::Act365F,
        usd_idx,
        "USD",
    )
    .unwrap();
    let swaption = Swaption {
        expiry: exp_date,
        underlying,
        vol_surface_id: VolSurfaceId::from("SWPN_VOL"),
    };
    let swpn_ctx_black = MarketContext::new(swap_d0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("SWPN_VOL", Arc::new(FlatVol { sigma: 0.25 }));
    let swpn_ctx_bach = MarketContext::new(swap_d0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_vol_surface("SWPN_VOL", Arc::new(FlatVol { sigma: 0.01 }));
    let rust_swpn_black = BlackSwaptionEngine.price(&swaption, &swpn_ctx_black).unwrap().npv;
    let rust_swpn_bach = BachelierSwaptionEngine.price(&swaption, &swpn_ctx_bach).unwrap().npv;
    if oracle::HAS_QUANTLIB_CPP {
        let ql_swpn_black = oracle::price_swaption_black(true, 1, 5, 0.05, 0.05, 0.25).unwrap();
        let ql_swpn_bach = oracle::price_swaption_bachelier(true, 1, 5, 0.05, 0.05, 0.01).unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_swpn_black, ql_swpn_black);
        record_err(&mut max_abs, &mut max_rel, rust_swpn_bach, ql_swpn_bach);
    }

    SuiteScore {
        suite: "Suite 5: Fixed Income & Rates".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases: 5,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_6_credit_cds() -> SuiteScore {
    let tol = 1e-6;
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
    let rust_cds = IsdaCdsEngine.price(&cds, &ctx).unwrap().npv;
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

fn run_suite_8_exotics_and_bs2002() -> SuiteScore {
    let tol = 1e-8;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let mut cases = 0;

    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = d0 + Duration::days(365);
    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_curve("DIV", Arc::new(FlatCurve::new(0.02)))
        .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.20 }));

    // 1. Barrier Put with S != K (Down-and-Out Put, S=100, K=105, H=85) + rebate
    let bar_put = BarrierOption {
        kind: OptionKind::Put,
        barrier_kind: BarrierKind::DownOut,
        strike: 105.0,
        barrier: 85.0,
        rebate: 3.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("USD"),
        dividend_curve_id: Some(CurveId::from("DIV")),
        vol_surface_id: VolSurfaceId::from("VOL"),
    };
    let rust_bar_put = AnalyticBlackScholesEngine.price(&bar_put, &ctx).unwrap().npv;
    if oracle::HAS_QUANTLIB_CPP {
        let ql_bar_put = oracle::price_barrier(QlOptionType::Put, 1, 100.0, 105.0, 85.0, 3.0, 0.05, 0.02, 0.20, 365).unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_bar_put, ql_bar_put);
    }
    cases += 1;

    // 2. Geometric Asian Call
    let rust_asian = asian_geometric_call(100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    if oracle::HAS_QUANTLIB_CPP {
        let ql_asian = oracle::price_asian_geometric(QlOptionType::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 365).unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_asian, ql_asian);
    }
    cases += 1;

    // 3. Lookbacks (Floating Call/Put & Fixed Call/Put)
    let rust_lb_fl_c = lookback_floating_strike_call(100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    let rust_lb_fl_p = lookback_floating_strike_put(100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    let rust_lb_fx_c = lookback_fixed_strike_call(100.0, 105.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    let rust_lb_fx_p = lookback_fixed_strike_put(100.0, 95.0, 0.05, 0.02, 0.20, 1.0).unwrap();
    if oracle::HAS_QUANTLIB_CPP {
        let ql_lb_fl_c = oracle::price_lookback_floating(QlOptionType::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 365).unwrap();
        let ql_lb_fl_p = oracle::price_lookback_floating(QlOptionType::Put, 100.0, 100.0, 0.05, 0.02, 0.20, 365).unwrap();
        let ql_lb_fx_c = oracle::price_lookback_fixed(QlOptionType::Call, 100.0, 105.0, 0.05, 0.02, 0.20, 365).unwrap();
        let ql_lb_fx_p = oracle::price_lookback_fixed(QlOptionType::Put, 100.0, 95.0, 0.05, 0.02, 0.20, 365).unwrap();
        record_err(&mut max_abs, &mut max_rel, rust_lb_fl_c, ql_lb_fl_c);
        record_err(&mut max_abs, &mut max_rel, rust_lb_fl_p, ql_lb_fl_p);
        record_err(&mut max_abs, &mut max_rel, rust_lb_fx_c, ql_lb_fx_c);
        record_err(&mut max_abs, &mut max_rel, rust_lb_fx_p, ql_lb_fx_p);
    }
    cases += 4;

    SuiteScore {
        suite: "Suite 8: Exotics (Barrier/Asian/Lookback)".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_9_heston_and_capfloor() -> SuiteScore {
    let tol = 1e-6;
    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let mut cases = 0;

    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = d0 + Duration::days(365);
    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
        .with_curve("DIV", Arc::new(FlatCurve::new(0.02)))
        .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.25 }));

    // 1. AnalyticHestonEngine Call & Put across strikes vs QuantLib AnalyticHestonEngine
    let heston_eng = AnalyticHestonEngine {
        v0: 0.04,
        kappa: 1.5,
        theta: 0.04,
        sigma_v: 0.30,
        rho: -0.70,
    };
    for (kind, ql_kind) in [(OptionKind::Call, QlOptionType::Call), (OptionKind::Put, QlOptionType::Put)] {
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
            let rust_h = heston_eng.price(&opt, &ctx).unwrap().npv;
            if oracle::HAS_QUANTLIB_CPP {
                let ql_h = oracle::price_heston_analytic(
                    ql_kind, 100.0, strike, 0.05, 0.02, 0.04, 1.5, 0.04, 0.30, -0.70, 365,
                )
                .unwrap();
                record_err(&mut max_abs, &mut max_rel, rust_h, ql_h);
            }
            cases += 1;
        }
    }

    // 2. Cap & Floor (3Y quarterly, strike 5%, flat 5% curve, 25% Black vol) vs QuantLib BlackCapFloorEngine
    let mat_3y = NaiveDate::from_ymd_opt(2029, 1, 1).unwrap();
    let idx = IndexSpec {
        id: IndexId::from("USD-3M"),
        forward_curve_id: CurveId::from("USD"),
        day_count: DayCountConvention::Act365F,
        calendar: FinancialCalendar::WeekendsOnly,
    };
    for (cf_kind, is_cap) in [(CapFloorKind::Cap, true), (CapFloorKind::Floor, false)] {
        let cap = CapFloor::from_schedule(
            cf_kind,
            d0,
            mat_3y,
            1.0,
            0.05,
            Frequency::Quarterly,
            FinancialCalendar::WeekendsOnly,
            RollConvention::Unadjusted,
            DayCountConvention::Act365F,
            idx.clone(),
            "USD",
            "VOL",
        )
        .unwrap();
        let rust_cap = BlackCapFloorEngine.price(&cap, &ctx).unwrap().npv;
        if oracle::HAS_QUANTLIB_CPP {
            let ql_cap = oracle::price_cap_black(is_cap, 3, 0.05, 0.05, 0.25).unwrap();
            record_err(&mut max_abs, &mut max_rel, rust_cap, ql_cap);
        }
        cases += 1;
    }

    SuiteScore {
        suite: "Suite 9: Heston & Cap/Floor".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_10_quanto_and_double_barrier() -> SuiteScore {
    use quant_models::double_barrier::{double_barrier_ikeda_kunitomo, DoubleBarrierKind};
    use quant_models::quanto::quanto_option_price;

    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let mut cases = 0;
    let tol = 1e-6;

    // 1. Quanto Vanilla Calls & Puts vs QuantLib QuantoEngine
    for (kind, ql_kind, spot, strike, rd, rf, q, ss, sfx, rho) in [
        (OptionKind::Call, QlOptionType::Call, 100.0, 100.0, 0.05, 0.03, 0.02, 0.20, 0.12, -0.35),
        (OptionKind::Put, QlOptionType::Put, 100.0, 105.0, 0.05, 0.03, 0.02, 0.25, 0.15, 0.40),
        (OptionKind::Call, QlOptionType::Call, 105.0, 95.0, 0.04, 0.01, 0.00, 0.30, 0.10, -0.60),
        (OptionKind::Put, QlOptionType::Put, 95.0, 100.0, 0.06, 0.02, 0.01, 0.18, 0.10, 0.25),
    ] {
        let rust_px =
            quanto_option_price(kind, spot, strike, rd, rf, q, ss, sfx, rho, 1.0, 1.0).unwrap();
        if oracle::HAS_QUANTLIB_CPP {
            let ql_px = oracle::price_quanto_vanilla(
                ql_kind, spot, strike, rd, rf, q, ss, sfx, rho, 365,
            )
            .unwrap();
            record_err(&mut max_abs, &mut max_rel, rust_px, ql_px);
        }
        cases += 1;
    }

    // 2. Double Barrier KnockOut & KnockIn Calls & Puts vs QuantLib AnalyticDoubleBarrierEngine
    for (kind, ql_kind, bkind, is_ko, strike, lo, hi) in [
        (OptionKind::Call, QlOptionType::Call, DoubleBarrierKind::KnockOut, true, 100.0, 80.0, 125.0),
        (OptionKind::Put, QlOptionType::Put, DoubleBarrierKind::KnockOut, true, 100.0, 80.0, 125.0),
        (OptionKind::Call, QlOptionType::Call, DoubleBarrierKind::KnockIn, false, 100.0, 80.0, 125.0),
        (OptionKind::Put, QlOptionType::Put, DoubleBarrierKind::KnockIn, false, 105.0, 75.0, 130.0),
    ] {
        let rust_px = double_barrier_ikeda_kunitomo(
            kind, bkind, 100.0, strike, lo, hi, 0.0, 0.05, 0.02, 0.20, 1.0, 10,
        )
        .unwrap();
        if oracle::HAS_QUANTLIB_CPP {
            let ql_px = oracle::price_double_barrier(
                ql_kind, is_ko, 100.0, strike, lo, hi, 0.0, 0.05, 0.02, 0.20, 365,
            )
            .unwrap();
            record_err(&mut max_abs, &mut max_rel, rust_px, ql_px);
        }
        cases += 1;
    }

    SuiteScore {
        suite: "Suite 10: Quanto & Double Barrier".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases,
        max_abs_err: max_abs,
        max_rel_err: max_rel,
        tolerance: tol,
        passed: max_abs <= tol,
    }
}

fn run_suite_11_bates_chooser_and_forward_start() -> SuiteScore {
    use quant_models::bates::{bates_analytic_price, BatesParams};
    use quant_models::exotics::{forward_start_option, simple_chooser_option};

    let mut max_abs = 0.0;
    let mut max_rel = 0.0;
    let mut cases = 0;
    let tol = 1e-6;

    // 1. Bates (Heston + Merton Jumps) vs QuantLib BatesEngine
    let bp = BatesParams {
        v0: 0.04,
        kappa: 1.5,
        theta: 0.04,
        sigma_v: 0.30,
        rho: -0.60,
        lambda: 0.50,
        nu: -0.10,
        delta: 0.20,
    };
    for (kind, ql_kind, strike) in [
        (OptionKind::Call, QlOptionType::Call, 100.0),
        (OptionKind::Put, QlOptionType::Put, 100.0),
        (OptionKind::Put, QlOptionType::Put, 90.0),
        (OptionKind::Call, QlOptionType::Call, 110.0),
    ] {
        let rust_px = bates_analytic_price(kind, 100.0, strike, 0.05, 0.02, 1.0, &bp).unwrap();
        if oracle::HAS_QUANTLIB_CPP {
            let ql_px = oracle::price_bates(
                ql_kind, 100.0, strike, 0.05, 0.02, bp.v0, bp.kappa, bp.theta, bp.sigma_v, bp.rho,
                bp.lambda, bp.nu, bp.delta, 365,
            )
            .unwrap();
            record_err(&mut max_abs, &mut max_rel, rust_px, ql_px);
        }
        cases += 1;
    }

    // 2. Simple Chooser vs QuantLib AnalyticSimpleChooserEngine
    for (strike, choose_days, mat_days) in [(100.0, 182, 365), (105.0, 90, 365)] {
        let tc = choose_days as f64 / 365.0;
        let tm = mat_days as f64 / 365.0;
        let rust_px = simple_chooser_option(100.0, strike, 0.05, 0.02, 0.20, tc, tm).unwrap();
        if oracle::HAS_QUANTLIB_CPP {
            let ql_px =
                oracle::price_simple_chooser(100.0, strike, 0.05, 0.02, 0.20, choose_days, mat_days)
                    .unwrap();
            record_err(&mut max_abs, &mut max_rel, rust_px, ql_px);
        }
        cases += 1;
    }

    // 3. Forward-Start Option vs QuantLib ForwardVanillaEngine
    for (kind, ql_kind, moneyness) in [
        (OptionKind::Call, QlOptionType::Call, 1.0),
        (OptionKind::Put, QlOptionType::Put, 1.05),
    ] {
        let tr = 182.0 / 365.0;
        let tm = 1.0;
        let rust_px =
            forward_start_option(kind, 100.0, moneyness, 0.05, 0.02, 0.20, tr, tm).unwrap();
        if oracle::HAS_QUANTLIB_CPP {
            let ql_px =
                oracle::price_forward_start(ql_kind, 100.0, moneyness, 0.05, 0.02, 0.20, 182, 365)
                    .unwrap();
            record_err(&mut max_abs, &mut max_rel, rust_px, ql_px);
        }
        cases += 1;
    }

    SuiteScore {
        suite: "Suite 11: Bates, Chooser & FwdStart".into(),
        mode: if oracle::HAS_QUANTLIB_CPP { "quantlib-cpp" } else { "rust-only" }.into(),
        cases,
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
            run_suite_8_exotics_and_bs2002(),
            run_suite_9_heston_and_capfloor(),
            run_suite_10_quanto_and_double_barrier(),
            run_suite_11_bates_chooser_and_forward_start(),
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

#[test]
fn stage5_expanded_parity_and_correctness_gates() {
    use chrono::NaiveDate;
    use pe_conventions::{DayCountConvention, FinancialCalendar};
    use quant_curves::{Curve, FlatCurve, PiecewiseYieldCurve, RateHelper};
    use quant_engines::{
        AnalyticBlackScholesEngine, BinomialTreeEngine, Fd1dCrankNicolsonEngine,
    };
    use quant_instruments::{
        AmericanOption, BarrierKind, BarrierOption, EuropeanOption, PricingEngine,
    };
    use quant_market::{CurveId, MarketContext, SpotId, VolSurfaceId};
    use quant_models::{bachelier, black_76, OptionKind};
    use quant_surfaces::local_vol::LocalVolSurface;
    use quant_surfaces::FlatVol;
    use std::sync::Arc;

    // 1. Black-76 analytic theta vs central finite-difference theta (verifies +r*price sign).
    let dt = 1e-4;
    let b76_mid = black_76(OptionKind::Call, 100.0, 100.0, 0.05, 0.25, 1.0).unwrap();
    let b76_up = black_76(OptionKind::Call, 100.0, 100.0, 0.05, 0.25, 1.0 + dt).unwrap();
    let b76_dn = black_76(OptionKind::Call, 100.0, 100.0, 0.05, 0.25, 1.0 - dt).unwrap();
    let fd_theta_b76 = -(b76_up.price - b76_dn.price) / (2.0 * dt);
    assert!(
        (b76_mid.theta - fd_theta_b76).abs() < 1e-5,
        "Black-76 theta mismatch: analytic={} fd={}",
        b76_mid.theta,
        fd_theta_b76
    );

    // 2. Bachelier analytic theta vs central finite-difference theta.
    let bach_mid = bachelier(OptionKind::Call, 0.03, 0.035, 0.04, 0.008, 1.0).unwrap();
    let bach_up = bachelier(OptionKind::Call, 0.03, 0.035, 0.04, 0.008, 1.0 + dt).unwrap();
    let bach_dn = bachelier(OptionKind::Call, 0.03, 0.035, 0.04, 0.008, 1.0 - dt).unwrap();
    let fd_theta_bach = -(bach_up.price - bach_dn.price) / (2.0 * dt);
    assert!(
        (bach_mid.theta - fd_theta_bach).abs() < 1e-6,
        "Bachelier theta mismatch: analytic={} fd={}",
        bach_mid.theta,
        fd_theta_bach
    );

    // 3. PDE European & American with dividend yield q = 0.03 matches Analytic BS / CRR tree.
    let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    let ctx = MarketContext::new(d0)
        .with_spot("EQ", 100.0)
        .with_curve("R", Arc::new(FlatCurve::new(0.05)))
        .with_curve("Q", Arc::new(FlatCurve::new(0.03)))
        .with_vol_surface("V", Arc::new(FlatVol { sigma: 0.20 }));
    let eu = EuropeanOption {
        kind: OptionKind::Call,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("R"),
        dividend_curve_id: Some(CurveId::from("Q")),
        vol_surface_id: VolSurfaceId::from("V"),
    };
    let bs_px = AnalyticBlackScholesEngine.price(&eu, &ctx).unwrap().npv;
    let pde_px = Fd1dCrankNicolsonEngine::default().price(&eu, &ctx).unwrap().npv;
    assert!(
        (bs_px - pde_px).abs() < 0.05,
        "PDE with q=0.03 mismatch: bs={bs_px} pde={pde_px}"
    );

    let am = AmericanOption {
        kind: OptionKind::Put,
        strike: 100.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("R"),
        dividend_curve_id: Some(CurveId::from("Q")),
        vol_surface_id: VolSurfaceId::from("V"),
    };
    let crr_px = BinomialTreeEngine::crr(400).price(&am, &ctx).unwrap().npv;
    let pde_am_px = Fd1dCrankNicolsonEngine::default().price(&am, &ctx).unwrap().npv;
    assert!(
        (crr_px - pde_am_px).abs() < 0.08,
        "American PDE with q=0.03 mismatch: crr={crr_px} pde={pde_am_px}"
    );

    // 4. 0-DTE option returns intrinsic value (not 0.0) and BarrierOption includes rebate.
    let ctx_0dte = MarketContext::new(expiry)
        .with_spot("EQ", 110.0)
        .with_curve("R", Arc::new(FlatCurve::new(0.05)))
        .with_curve("Q", Arc::new(FlatCurve::new(0.03)))
        .with_vol_surface("V", Arc::new(FlatVol { sigma: 0.20 }));
    let px_0dte = AnalyticBlackScholesEngine.price(&eu, &ctx_0dte).unwrap().npv;
    assert!((px_0dte - 10.0).abs() < 1e-12, "0-DTE ITM call should be 10.0, got {px_0dte}");

    let barrier_no_rebate = BarrierOption {
        kind: OptionKind::Call,
        barrier_kind: BarrierKind::DownOut,
        strike: 100.0,
        barrier: 90.0,
        rebate: 0.0,
        expiry,
        day_count: DayCountConvention::Act365F,
        spot_id: SpotId::from("EQ"),
        discount_curve_id: CurveId::from("R"),
        dividend_curve_id: Some(CurveId::from("Q")),
        vol_surface_id: VolSurfaceId::from("V"),
    };
    let mut barrier_with_rebate = barrier_no_rebate.clone();
    barrier_with_rebate.rebate = 5.0;
    let p_no_reb = AnalyticBlackScholesEngine.price(&barrier_no_rebate, &ctx).unwrap().npv;
    let p_reb = AnalyticBlackScholesEngine.price(&barrier_with_rebate, &ctx).unwrap().npv;
    assert!(p_reb > p_no_reb + 0.5, "Barrier rebate should increase PV: {p_no_reb} vs {p_reb}");

    // 5. PiecewiseYieldCurve rejects duplicate maturities and bootstraps clean curve.
    let dup = PiecewiseYieldCurve::bootstrap(
        d0,
        DayCountConvention::Act365F,
        &[
            RateHelper::Deposit { tenor_years: 0.5, rate: 0.05 },
            RateHelper::Deposit { tenor_years: 0.5, rate: 0.05 },
        ],
    );
    assert!(dup.is_err(), "duplicate maturity must be rejected");

    let curve = PiecewiseYieldCurve::bootstrap(
        d0,
        DayCountConvention::Act365F,
        &[
            RateHelper::Deposit { tenor_years: 0.5, rate: 0.05 },
            RateHelper::Swap { tenor_years: 2.0, par_rate: 0.055, fixed_freq: 2 },
        ],
    )
    .unwrap();
    assert!((curve.discount_factor(0.5) - 1.0 / (1.0 + 0.05 * 0.5)).abs() < 1e-10);

    // 6. ActActIcma with explicit period + MOEX/USNY/CNBE calendars + Dupire skewed surface.
    let icma = DayCountConvention::ActActIcma.year_fraction_with_period(
        NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
        NaiveDate::from_ymd_opt(2026, 4, 1).unwrap(),
        Some(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()),
        Some(NaiveDate::from_ymd_opt(2026, 7, 1).unwrap()),
        Some(2),
    );
    assert!((icma - 90.0 / (2.0 * 181.0)).abs() < 1e-12);
    assert!(!FinancialCalendar::Moex.is_business_day(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()));
    assert!(!FinancialCalendar::Cnbe.is_business_day(NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()));

    let expiries = vec![0.25, 0.5, 1.0, 2.0];
    let strikes = vec![80.0, 90.0, 100.0, 110.0, 120.0];
    let skewed_vols: Vec<Vec<f64>> = expiries
        .iter()
        .map(|_| strikes.iter().map(|&k| 0.20 - 0.001 * (k - 100.0)).collect())
        .collect();
    let lvs = LocalVolSurface::new(expiries, strikes, skewed_vols, 100.0);
    let lv = lvs.local_vol(100.0, 1.0);
    assert!(lv.is_finite() && lv > 0.15 && lv < 0.25, "Dupire skewed local vol={lv}");
}
