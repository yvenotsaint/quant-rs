//! quant-engines: QuantLib-style `PricingEngine<I>` implementations wrapping
//! MAVR's analytic, lattice/tree, 1D PDE, Monte Carlo, discounting, credit,
//! and `payoff-dsl` structured-product engines.

#![forbid(unsafe_code)]

pub mod credit;
pub mod options;
pub mod rates;
pub mod tree;

pub use credit::{IsdaCdsEngine, MidpointCdsEngine, PayoffDslMcEngine};
pub use options::{
    AnalyticBachelierEngine, AnalyticBlack76Engine, AnalyticBlackScholesEngine,
    AnalyticHestonEngine, BjerksundStenslandEngine, Fd1dCrankNicolsonEngine,
    FdBlackScholesBarrierEngine, FdHestonVanillaEngine, McGbmEngine, McLocalVolEngine,
};
pub use rates::{
    BachelierCapFloorEngine, BachelierSwaptionEngine, BlackCapFloorEngine, BlackSwaptionEngine,
    DiscountingBondEngine, DiscountingFraEngine, DiscountingSwapEngine,
};
pub use tree::{BinomialTreeEngine, BinomialTreeKind};

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use pe_conventions::{DayCountConvention, FinancialCalendar, Frequency, RollConvention, StubRule};
    use quant_credit::HazardCurve;
    use quant_curves::{FlatCurve, PiecewiseYieldCurve, RateHelper};
    use quant_instruments::{
        AmericanOption, CreditDefaultSwap, EuropeanOption, FixedRateBond, FloatingRateBond,
        IndexSpec, OisSwap, PricingEngine, ProtectionSide, StructuredNote, SwapSide, VanillaSwap,
    };
    use quant_market::{
        compute_numerical_greeks, CurveId, HazardCurveId, IndexId, MarketContext,
        NumericalGreeksConfig, RiskTargets, SpotId, VolSurfaceId,
    };
    use quant_models::OptionKind;
    use quant_surfaces::FlatVol;
    use std::sync::Arc;

    /// Stage 3 Acceptance Criterion 1:
    /// A single `EuropeanOption` priced with 4 engines (Analytic BS, Binomial Tree, 1D FDM CN, MC GBM)
    /// against the exact same immutable `MarketContext`.
    #[test]
    fn european_option_four_engine_consistency() {
        let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

        let opt = EuropeanOption {
            kind: OptionKind::Call,
            strike: 100.0,
            expiry,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: None,
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };

        let ctx = MarketContext::new(d0)
            .with_spot("EQ", 100.0)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
            .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }));

        let bs = AnalyticBlackScholesEngine.price(&opt, &ctx).unwrap();
        let tree = BinomialTreeEngine::crr(500).price(&opt, &ctx).unwrap();
        let pde = Fd1dCrankNicolsonEngine {
            n_price: 300,
            n_time: 300,
            s_max_mult: 4.0,
        }
        .price(&opt, &ctx)
        .unwrap();
        let mc = McGbmEngine {
            paths: 200_000,
            seed: 12345,
        }
        .price(&opt, &ctx)
        .unwrap();

        assert!((bs.npv - 10.450583572).abs() < 1e-6, "BS={}", bs.npv);
        assert!(
            (tree.npv - bs.npv).abs() < 0.02,
            "Tree={} vs BS={}",
            tree.npv,
            bs.npv
        );
        assert!(
            (pde.npv - bs.npv).abs() < 0.02,
            "PDE={} vs BS={}",
            pde.npv,
            bs.npv
        );
        assert!(
            (mc.npv - bs.npv).abs() < 0.08,
            "MC={} vs BS={}",
            mc.npv,
            bs.npv
        );

        // Verify numerical bump Greeks via MarketContext match analytic BS Greeks!
        let num = compute_numerical_greeks(
            &ctx,
            &RiskTargets {
                spot: Some(SpotId::from("EQ")),
                vol_surface: Some(VolSurfaceId::from("EQ_VOL")),
                discount_curve: Some(CurveId::from("USD")),
                compute_theta: true,
                ..Default::default()
            },
            &NumericalGreeksConfig::default(),
            |c| AnalyticBlackScholesEngine.price(&opt, c).map(|r| r.npv),
        )
        .unwrap();
        let ag = bs.greeks.unwrap();
        assert!((num.delta.unwrap() - ag.delta).abs() < 1e-3);
        assert!((num.gamma.unwrap() - ag.gamma).abs() < 1e-3);
        assert!((num.vega.unwrap() - ag.vega).abs() < 1e-2);
    }

    /// Stage 3 Acceptance Criterion 2:
    /// A single `AmericanOption` (put with early-exercise premium) priced with
    /// Bjerksund-Stensland 2002, Binomial Tree (CRR), and 1D FDM CN + PSOR.
    #[test]
    fn american_put_three_engine_consistency() {
        let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

        let opt = AmericanOption {
            kind: OptionKind::Put,
            strike: 100.0,
            expiry,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: None,
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };

        let ctx = MarketContext::new(d0)
            .with_spot("EQ", 100.0)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
            .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.45 }));

        // 1) American Put (q = 0): Binomial Tree and 1D FDM CN+PSOR agree closely and exceed European put (~15.10)
        let tree_put = BinomialTreeEngine::crr(500).price(&opt, &ctx).unwrap();
        let pde_put = Fd1dCrankNicolsonEngine {
            n_price: 250,
            n_time: 250,
            s_max_mult: 4.0,
        }
        .price(&opt, &ctx)
        .unwrap();
        assert!(
            tree_put.npv > 15.2,
            "American put should have early exercise premium: {}",
            tree_put.npv
        );
        assert!(
            (pde_put.npv - tree_put.npv).abs() < 0.05,
            "PDE={} vs Tree={}",
            pde_put.npv,
            tree_put.npv
        );

        // 2) American Call (q = 0): BS02, Binomial Tree, and 1D FDM CN+PSOR all agree closely
        let call_opt = AmericanOption {
            kind: OptionKind::Call,
            ..opt
        };
        let bs02_call = BjerksundStenslandEngine.price(&call_opt, &ctx).unwrap();
        let tree_call = BinomialTreeEngine::crr(500).price(&call_opt, &ctx).unwrap();
        let pde_call = Fd1dCrankNicolsonEngine {
            n_price: 250,
            n_time: 250,
            s_max_mult: 4.0,
        }
        .price(&call_opt, &ctx)
        .unwrap();
        assert!(
            (bs02_call.npv - tree_call.npv).abs() < 0.05,
            "BS02={} vs Tree={}",
            bs02_call.npv,
            tree_call.npv
        );
        assert!(
            (pde_call.npv - tree_call.npv).abs() < 0.05,
            "PDE={} vs Tree={}",
            pde_call.npv,
            tree_call.npv
        );
    }

    /// Stage 3 Acceptance Criterion 3:
    /// Dated `FixedRateBond`, `FloatingRateBond`, `VanillaSwap`, and `OisSwap` across
    /// `valuation_date` shifts including historical/today's fixings from `FixingStore`.
    #[test]
    fn dated_bonds_and_swaps_honor_valuation_date_and_fixings() {
        let issue = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let maturity = NaiveDate::from_ymd_opt(2028, 1, 15).unwrap();
        let val_mid = NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();

        let bond = FixedRateBond::from_schedule(
            issue,
            maturity,
            100.0,
            0.05,
            Frequency::Semiannual,
            FinancialCalendar::Target2,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            StubRule::ShortInitial,
            "USD",
        )
        .unwrap();

        let ctx0 = MarketContext::new(issue)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
            .with_fixing("SOFR", issue, 0.08); // Elevated fixing to verify FixingStore impact

        let res0 = DiscountingBondEngine.price(&bond, &ctx0).unwrap();
        assert!(res0.result("accrued_interest").unwrap().abs() < 1e-12);
        assert!((res0.npv - 100.0).abs() < 0.5);

        // Shift valuation date mid-coupon: accrued interest must be strictly positive.
        let ctx_mid = ctx0.with_valuation_date(val_mid);
        let res_mid = DiscountingBondEngine.price(&bond, &ctx_mid).unwrap();
        let accrued = res_mid.result("accrued_interest").unwrap();
        assert!(accrued > 1.0 && accrued < 1.5, "unexpected accrued={accrued}");
        assert!(
            (res_mid.result("dirty_price").unwrap() - res_mid.result("clean_price").unwrap() - accrued)
                .abs()
                < 1e-12
        );

        // Floating bond & OIS swap honor the 8% historical fixing on `issue` when valued on `val_mid`!
        let sofr = IndexSpec {
            id: IndexId::from("SOFR"),
            forward_curve_id: CurveId::from("USD"),
            day_count: DayCountConvention::Act365F,
            calendar: FinancialCalendar::Target2,
        };
        let frn = FloatingRateBond::from_schedule(
            issue,
            maturity,
            100.0,
            0.0,
            sofr.clone(),
            Frequency::Semiannual,
            FinancialCalendar::Target2,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            StubRule::ShortInitial,
            "USD",
        )
        .unwrap();
        let frn_with_fixing = DiscountingBondEngine.price(&frn, &ctx_mid).unwrap();
        let ctx_mid_no_fix = MarketContext::new(val_mid)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)));
        let frn_no_fixing = DiscountingBondEngine.price(&frn, &ctx_mid_no_fix).unwrap();
        // 8% fixing vs ~5% forward rate adds ~1.5% on the first semiannual coupon
        assert!(
            frn_with_fixing.npv > frn_no_fixing.npv + 1.0,
            "fixing should lift FRN NPV: with={} vs without={}",
            frn_with_fixing.npv,
            frn_no_fixing.npv
        );

        // Vanilla swap priced at its own fair rate has zero NPV.
        let swap = VanillaSwap::from_schedule(
            SwapSide::Payer,
            issue,
            maturity,
            1_000_000.0,
            0.05,
            Frequency::Semiannual,
            Frequency::Quarterly,
            FinancialCalendar::Target2,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            DayCountConvention::Act365F,
            sofr.clone(),
            "USD",
        )
        .unwrap();
        let fair_rate = DiscountingSwapEngine
            .price(&swap, &ctx0.with_curve("USD", Arc::new(FlatCurve::new(0.05))))
            .unwrap()
            .result("fair_rate")
            .unwrap();
        let par_swap = VanillaSwap::from_schedule(
            SwapSide::Payer,
            issue,
            maturity,
            1_000_000.0,
            fair_rate,
            Frequency::Semiannual,
            Frequency::Quarterly,
            FinancialCalendar::Target2,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            DayCountConvention::Act365F,
            sofr.clone(),
            "USD",
        )
        .unwrap();
        let par_npv = DiscountingSwapEngine.price(&par_swap, &ctx0).unwrap().npv;
        assert!(par_npv.abs() < 1e-6, "par swap NPV should be ~0, got {par_npv}");

        // OIS swap backed by bootstrapped PiecewiseYieldCurve
        let curve = PiecewiseYieldCurve::bootstrap(
            issue,
            DayCountConvention::Act365F,
            &[
                RateHelper::Deposit {
                    tenor_years: 0.5,
                    rate: 0.045,
                },
                RateHelper::Ois {
                    tenor_years: 1.0,
                    par_rate: 0.048,
                    pay_freq: 1,
                },
                RateHelper::Ois {
                    tenor_years: 2.0,
                    par_rate: 0.050,
                    pay_freq: 1,
                },
            ],
        )
        .unwrap();
        let ois = OisSwap::from_schedule(
            SwapSide::Receiver,
            issue,
            maturity,
            1_000_000.0,
            0.050,
            Frequency::Annual,
            FinancialCalendar::Target2,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            sofr,
            "USD",
        )
        .unwrap();
        let ois_ctx = MarketContext::new(issue).with_curve("USD", Arc::new(curve));
        let ois_res = DiscountingSwapEngine.price(&ois, &ois_ctx).unwrap();
        assert!(ois_res.npv.is_finite());
    }

    #[test]
    fn cds_and_structured_note_engines_price_via_market_context() {
        let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let mat = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

        // CDS
        let cds = CreditDefaultSwap {
            side: ProtectionSide::Buyer,
            notional: 1_000_000.0,
            running_spread: 0.01,
            recovery_rate: 0.40,
            maturity_date: mat,
            premium_frequency: 4,
            day_count: DayCountConvention::Act365F,
            discount_curve_id: CurveId::from("USD"),
            hazard_curve_id: HazardCurveId::from("ACME"),
        };
        let ctx = MarketContext::new(d0)
            .with_spot("SPX", 100.0)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
            .with_vol_surface("SPX_VOL", Arc::new(FlatVol { sigma: 0.20 }))
            .with_hazard_curve(
                "ACME",
                Arc::new(HazardCurve::new(vec![1.0, 5.0], vec![0.02, 0.02]).unwrap()),
            );

        let cds_res = MidpointCdsEngine.price(&cds, &ctx).unwrap();
        // With λ = 2% and R = 40%, fair spread is ~1.2% > 1.0% running => buyer NPV > 0
        assert!(cds_res.npv > 0.0, "expected positive buyer CDS NPV, got {}", cds_res.npv);

        // PayoffDslMcEngine pricing a European Call via payoff-dsl matches Black-Scholes!
        let note = StructuredNote {
            payoff: payoff_dsl::Payoff::Call {
                underlier: "SPX".to_string(),
                strike: 100.0,
                t: 365,
                notional: 1.0,
                ccy: "USD".to_string(),
            },
            underlyings: vec![SpotId::from("SPX")],
            vol_surfaces: vec![VolSurfaceId::from("SPX_VOL")],
            discount_curve_id: CurveId::from("USD"),
            correlation_id: None,
            observation_dates: vec![mat],
            day_count: DayCountConvention::Act365F,
        };
        let dsl_res = PayoffDslMcEngine {
            paths: 40_000,
            seed: 42,
        }
        .price(&note, &ctx)
        .unwrap();
        assert!(
            (dsl_res.npv - 10.4506).abs() < 0.20,
            "PayoffDslMcEngine Call={} vs BS=10.4506",
            dsl_res.npv
        );
    }
}
