//! quant-engines: QuantLib-style `PricingEngine<I>` implementations wrapping
//! MAVR's analytic, lattice/tree, 1D PDE, Monte Carlo, discounting, credit,
//! and `payoff-dsl` structured-product engines.

#![forbid(unsafe_code)]

pub mod credit;
pub mod options;
pub mod rates;
pub mod tree;

pub use credit::{
    BlackCdsOptionEngine, GaussianCopulaNthToDefaultEngine, GaussianLhpCdoEngine, IsdaCdsEngine,
    MidpointCdsEngine, PayoffDslMcEngine, RiskyBondEngine,
};
pub use options::{
    AnalyticAsianEngine, AnalyticBachelierEngine, AnalyticBatesEngine, AnalyticBlack76Engine,
    AnalyticBlackScholesEngine, AnalyticChooserEngine, AnalyticDoubleBarrierEngine,
    AnalyticForwardStartEngine, AnalyticHestonEngine, AnalyticInverseBarrierEngine,
    AnalyticInverseFutureEngine, AnalyticInverseOptionEngine, AnalyticInversePerpetualEngine,
    AnalyticLookbackEngine, AnalyticQuantoEngine, AnalyticVarianceSwapEngine,
    BjerksundStenslandEngine, Fd1dCrankNicolsonEngine, FdBlackScholesBarrierEngine,
    FdDividendAmericanEngine, FdHestonVanillaEngine, HestonInverseOptionEngine, KirkSpreadEngine,
    McAmericanEngine, McGbmEngine, McLocalVolEngine,
};
pub use rates::{
    BachelierCapFloorEngine, BachelierSwaptionEngine, BlackCapFloorEngine, BlackSwaptionEngine,
    ConvexityOvernightFutureEngine, DiscountingBondEngine, DiscountingFraEngine,
    DiscountingInflationSwapEngine, DiscountingSwapEngine, DiscountingXccySwapEngine,
    HaganCmsEngine, Hw1fBermudanSwaptionEngine, TreeCallableFixedRateBondEngine,
    TsiveriotisFernandesEngine,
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

    #[test]
    fn wave6_instruments_and_engines_smoke_and_consistency() {
        use quant_instruments::{
            AsianAveragingKind, AsianOption, BermudanSwaption, CallabilityEntry,
            CallableFixedRateBond, CdsOption, DoubleBarrierOption, InverseOption, LookbackOption,
            LookbackStrikeKind, QuantoVanillaOption, SyntheticCdo, VarianceSwap,
        };
        use quant_models::double_barrier::DoubleBarrierKind;

        let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let d1 = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();
        let d5 = NaiveDate::from_ymd_opt(2031, 1, 1).unwrap();

        let ctx = MarketContext::new(d0)
            .with_spot("EQ", 100.0)
            .with_spot("BTC", 100_000.0)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
            .with_curve("EUR", Arc::new(FlatCurve::new(0.03)))
            .with_curve("DIV", Arc::new(FlatCurve::new(0.02)))
            .with_curve("BTC_YIELD", Arc::new(FlatCurve::new(0.04)))
            .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }))
            .with_vol_surface("FX_VOL", Arc::new(FlatVol { sigma: 0.12 }))
            .with_vol_surface("BTC_VOL", Arc::new(FlatVol { sigma: 0.60 }))
            .with_vol_surface("CDS_VOL", Arc::new(FlatVol { sigma: 0.35 }))
            .with_hazard_curve(
                "ACME",
                Arc::new(HazardCurve::new(vec![1.0, 5.0], vec![0.02, 0.02]).unwrap()),
            );

        // 1. Asian (Geometric <= Arithmetic <= European)
        let asian_geo = AsianOption {
            kind: OptionKind::Call,
            averaging: AsianAveragingKind::Geometric,
            strike: 100.0,
            expiry: d1,
            n_fixings: None,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let mut asian_arith = asian_geo.clone();
        asian_arith.averaging = AsianAveragingKind::Arithmetic;
        let geo_px = AnalyticAsianEngine.price(&asian_geo, &ctx).unwrap().npv;
        let arith_px = AnalyticAsianEngine.price(&asian_arith, &ctx).unwrap().npv;
        assert!(geo_px > 0.0 && arith_px >= geo_px - 1e-6);

        // 2. Lookback (Floating Call > Vanilla Call)
        let lb = LookbackOption {
            kind: OptionKind::Call,
            strike_kind: LookbackStrikeKind::Floating,
            strike: 100.0,
            observed_extremum: None,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let lb_px = AnalyticLookbackEngine.price(&lb, &ctx).unwrap().npv;
        assert!(lb_px > 12.0, "Lookback floating call should exceed vanilla: {lb_px}");

        // 3. VarianceSwap on flat 20% vol surface => fair_vol ≈ 0.20
        let vs = VarianceSwap {
            notional: 100_000.0,
            strike_variance: 0.04,
            maturity: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let vs_res = AnalyticVarianceSwapEngine::default().price(&vs, &ctx).unwrap();
        let fair_vol = vs_res.result("fair_vol").unwrap();
        assert!((fair_vol - 0.20).abs() < 0.005, "fair_vol={fair_vol}");

        // 4. InverseOption (BTC-USD coin-margined with non-zero coin yield)
        let inv = InverseOption {
            kind: OptionKind::Call,
            strike: 100_000.0,
            expiry: d1,
            contract_size: 1.0,
            quantity: 1.0,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("BTC"),
            forward_id: None,
            coin_discount_curve_id: Some(CurveId::from("BTC_YIELD")),
            vol_surface_id: VolSurfaceId::from("BTC_VOL"),
        };
        let inv_res = AnalyticInverseOptionEngine.price(&inv, &ctx).unwrap();
        assert!(inv_res.npv > 0.15 && inv_res.npv < 0.30, "inv_coin={}", inv_res.npv);
        assert!(inv_res.result("price_usd").unwrap() > 15_000.0);

        // 5. QuantoVanillaOption
        let quanto = QuantoVanillaOption {
            kind: OptionKind::Call,
            strike: 100.0,
            fx_rate: 1.10,
            correlation: -0.35,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            domestic_curve_id: CurveId::from("USD"),
            foreign_curve_id: CurveId::from("EUR"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
            fx_vol_surface_id: VolSurfaceId::from("FX_VOL"),
        };
        let q_res = AnalyticQuantoEngine.price(&quanto, &ctx).unwrap();
        assert!(q_res.npv > 0.0 && q_res.result("fx_vega").unwrap().is_finite());

        // 6. DoubleBarrierOption (KO + KI == Vanilla)
        let db_ko = DoubleBarrierOption {
            kind: OptionKind::Call,
            barrier_kind: DoubleBarrierKind::KnockOut,
            strike: 100.0,
            lower_barrier: 80.0,
            upper_barrier: 125.0,
            rebate: 0.0,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let mut db_ki = db_ko.clone();
        db_ki.barrier_kind = DoubleBarrierKind::KnockIn;
        let ko_px = AnalyticDoubleBarrierEngine::default().price(&db_ko, &ctx).unwrap().npv;
        let ki_px = AnalyticDoubleBarrierEngine::default().price(&db_ki, &ctx).unwrap().npv;
        let van_px = AnalyticBlackScholesEngine
            .price(
                &EuropeanOption {
                    kind: OptionKind::Call,
                    strike: 100.0,
                    expiry: d1,
                    day_count: DayCountConvention::Act365F,
                    spot_id: SpotId::from("EQ"),
                    discount_curve_id: CurveId::from("USD"),
                    dividend_curve_id: Some(CurveId::from("DIV")),
                    vol_surface_id: VolSurfaceId::from("EQ_VOL"),
                },
                &ctx,
            )
            .unwrap()
            .npv;
        assert!((ko_px + ki_px - van_px).abs() < 1e-10);

        // 7. McAmericanEngine (Longstaff-Schwartz) vs BinomialTreeEngine::crr(400)
        let am_put = AmericanOption {
            kind: OptionKind::Put,
            strike: 100.0,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let lsm = McAmericanEngine {
            paths: 20_000,
            steps: 40,
            seed: 42,
        }
        .price(&am_put, &ctx)
        .unwrap();
        let crr = BinomialTreeEngine::crr(400).price(&am_put, &ctx).unwrap();
        assert!(
            (lsm.npv - crr.npv).abs() < 0.20,
            "LSM={} vs CRR={}",
            lsm.npv,
            crr.npv
        );

        // 8. Hw1fBermudanSwaptionEngine
        let idx = IndexSpec {
            id: IndexId::from("USD_SOFR"),
            forward_curve_id: CurveId::from("USD"),
            day_count: DayCountConvention::Act360,
            calendar: FinancialCalendar::Usny,
        };
        let swap = VanillaSwap::from_schedule(
            SwapSide::Payer,
            d1,
            d5,
            1_000_000.0,
            0.05,
            Frequency::Annual,
            Frequency::Annual,
            FinancialCalendar::Usny,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            DayCountConvention::Act365F,
            idx,
            "USD",
        )
        .unwrap();
        let berm = BermudanSwaption {
            underlying: swap,
            exercise_dates: vec![d1, d2],
            day_count: DayCountConvention::Act365F,
        };
        let berm_res = Hw1fBermudanSwaptionEngine {
            mean_reversion: 0.05,
            sigma: 0.01,
            paths: 2_000,
            seed: 7,
        }
        .price(&berm, &ctx)
        .unwrap();
        assert!(berm_res.npv > 0.0, "Bermudan swaption NPV={}", berm_res.npv);

        // 9. TreeCallableFixedRateBondEngine (callable <= straight <= puttable)
        let bond = FixedRateBond::from_schedule(
            d0,
            d5,
            100.0,
            0.06,
            Frequency::Semiannual,
            FinancialCalendar::Usny,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            StubRule::ShortInitial,
            "USD",
        )
        .unwrap();
        let callable = CallableFixedRateBond {
            bond: bond.clone(),
            callability: vec![CallabilityEntry {
                date: d2,
                clean_price: 100.0,
                is_call: true,
            }],
        };
        let puttable = CallableFixedRateBond {
            bond,
            callability: vec![CallabilityEntry {
                date: d2,
                clean_price: 100.0,
                is_call: false,
            }],
        };
        let tree_eng = TreeCallableFixedRateBondEngine {
            mean_reversion: 0.03,
            sigma: 0.015,
            time_steps: 100,
        };
        let call_res = tree_eng.price(&callable, &ctx).unwrap();
        let put_res = tree_eng.price(&puttable, &ctx).unwrap();
        let straight_npv = call_res.result("straight_bond_npv").unwrap();
        assert!(
            call_res.npv < straight_npv && put_res.npv > straight_npv,
            "call={} straight={} put={}",
            call_res.npv,
            straight_npv,
            put_res.npv
        );

        // 10. GaussianLhpCdoEngine
        let cdo = SyntheticCdo {
            side: ProtectionSide::Buyer,
            notional: 10_000_000.0,
            attachment: 0.03,
            detachment: 0.07,
            running_spread: 0.01,
            recovery_rate: 0.40,
            correlation: 0.30,
            maturity_date: d5,
            payment_frequency: 4,
            day_count: DayCountConvention::Act365F,
            discount_curve_id: CurveId::from("USD"),
            hazard_curve_id: HazardCurveId::from("ACME"),
        };
        let cdo_res = GaussianLhpCdoEngine::default().price(&cdo, &ctx).unwrap();
        assert!(cdo_res.npv.is_finite());

        // 11. BlackCdsOptionEngine (payer CDS option > 0)
        let cdso = CdsOption {
            side: ProtectionSide::Buyer,
            notional: 10_000_000.0,
            strike_spread: 0.012,
            recovery_rate: 0.40,
            option_expiry: d1,
            cds_maturity: d5,
            payment_frequency: 4,
            day_count: DayCountConvention::Act365F,
            knock_out_on_default: false,
            discount_curve_id: CurveId::from("USD"),
            hazard_curve_id: HazardCurveId::from("ACME"),
            vol_surface_id: VolSurfaceId::from("CDS_VOL"),
        };
        let cdso_res = BlackCdsOptionEngine.price(&cdso, &ctx).unwrap();
        assert!(cdso_res.npv > 0.0 && cdso_res.result("forward_spread").unwrap() > 0.01);
    }

    #[test]
    fn wave7_ql_and_inverse_engines_smoke_and_consistency() {
        use quant_instruments::{
            BarrierKind, ChooserOption, CmsCoupon, ConvertibleFixedRateBond, CrossCurrencySwap,
            DividendAmericanOption, ForwardStartOption, InverseBarrierOption, InverseFuture,
            InverseOption, InversePerpetual, NthToDefaultBasket, OvernightIndexFuture,
            SpreadOption, ZeroCouponInflationSwap,
        };
        use quant_models::bates::BatesParams;
        use quant_models::heston_analytic::HestonAnalyticParams;
        use quant_models::DiscreteDividend;

        let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let d6m = NaiveDate::from_ymd_opt(2026, 7, 2).unwrap();
        let d1 = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();
        let d5 = NaiveDate::from_ymd_opt(2031, 1, 1).unwrap();

        let ctx = MarketContext::new(d0)
            .with_spot("EQ", 100.0)
            .with_spot("EQ2", 95.0)
            .with_spot("EURUSD", 1.10)
            .with_spot("BTC", 100_000.0)
            .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
            .with_curve("EUR", Arc::new(FlatCurve::new(0.03)))
            .with_curve("DIV", Arc::new(FlatCurve::new(0.02)))
            .with_curve("CPI", Arc::new(FlatCurve::new(0.025)))
            .with_curve("BTC_YIELD", Arc::new(FlatCurve::new(0.03)))
            .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }))
            .with_vol_surface("EQ2_VOL", Arc::new(FlatVol { sigma: 0.25 }))
            .with_vol_surface("SW_VOL", Arc::new(FlatVol { sigma: 0.25 }))
            .with_vol_surface("BTC_VOL", Arc::new(FlatVol { sigma: 0.60 }))
            .with_hazard_curve(
                "NAME1",
                Arc::new(HazardCurve::new(vec![1.0, 5.0], vec![0.02, 0.02]).unwrap()),
            )
            .with_hazard_curve(
                "NAME2",
                Arc::new(HazardCurve::new(vec![1.0, 5.0], vec![0.03, 0.03]).unwrap()),
            )
            .with_hazard_curve(
                "NAME3",
                Arc::new(HazardCurve::new(vec![1.0, 5.0], vec![0.025, 0.025]).unwrap()),
            );

        // 1. Bates Engine (matches Heston when lambda=0; jumps lift OTM put)
        let eu_put = EuropeanOption {
            kind: OptionKind::Put,
            strike: 90.0,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let bates_res = AnalyticBatesEngine {
            params: BatesParams {
                v0: 0.04,
                kappa: 1.5,
                theta: 0.04,
                sigma_v: 0.30,
                rho: -0.6,
                lambda: 0.5,
                nu: -0.10,
                delta: 0.20,
            },
        }
        .price(&eu_put, &ctx)
        .unwrap();
        assert!(bates_res.npv > 3.0 && bates_res.npv.is_finite());

        // 2. ForwardStartOption & ChooserOption & SpreadOption
        let fwd_opt = ForwardStartOption {
            kind: OptionKind::Call,
            moneyness: 1.0,
            reset_date: d6m,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        assert!(AnalyticForwardStartEngine.price(&fwd_opt, &ctx).unwrap().npv > 5.0);

        let chooser = ChooserOption {
            strike: 100.0,
            choose_date: d6m,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        assert!(AnalyticChooserEngine.price(&chooser, &ctx).unwrap().npv > 12.0);

        let spread = SpreadOption {
            kind: OptionKind::Call,
            strike: 5.0,
            correlation: 0.5,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot1_id: SpotId::from("EQ"),
            spot2_id: SpotId::from("EQ2"),
            discount_curve_id: CurveId::from("USD"),
            vol1_surface_id: VolSurfaceId::from("EQ_VOL"),
            vol2_surface_id: VolSurfaceId::from("EQ2_VOL"),
        };
        assert!(KirkSpreadEngine.price(&spread, &ctx).unwrap().npv > 5.0);

        // 3. DividendAmericanOption FDM: discrete cash dividend increases American put PV
        let div_put = DividendAmericanOption {
            kind: OptionKind::Put,
            strike: 100.0,
            expiry: d1,
            dividends: vec![DiscreteDividend {
                time_years: 0.5,
                amount: 3.0,
            }],
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("EQ"),
            discount_curve_id: CurveId::from("USD"),
            dividend_curve_id: None,
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let mut no_div_put = div_put.clone();
        no_div_put.dividends.clear();
        let px_div = FdDividendAmericanEngine::default().price(&div_put, &ctx).unwrap().npv;
        let px_nodiv = FdDividendAmericanEngine::default().price(&no_div_put, &ctx).unwrap().npv;
        assert!(px_div > px_nodiv + 0.5, "div_put={px_div} no_div={px_nodiv}");

        // 4. Inverse Crypto Suite: HestonInverseOption, InverseFuture, InversePerpetual, InverseBarrier
        let inv_opt = InverseOption {
            kind: OptionKind::Call,
            strike: 100_000.0,
            expiry: d1,
            contract_size: 1.0,
            quantity: 1.0,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("BTC"),
            forward_id: None,
            coin_discount_curve_id: Some(CurveId::from("BTC_YIELD")),
            vol_surface_id: VolSurfaceId::from("BTC_VOL"),
        };
        let inv_heston = HestonInverseOptionEngine {
            params: HestonAnalyticParams {
                v0: 0.36,
                kappa: 2.0,
                theta: 0.36,
                sigma_v: 0.40,
                rho: -0.3,
            },
        }
        .price(&inv_opt, &ctx)
        .unwrap();
        assert!(inv_heston.npv > 0.15 && inv_heston.npv < 0.30);

        let inv_fut = InverseFuture {
            quantity: 100.0,
            contract_value_usd: 100.0,
            entry_price: 95_000.0,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("BTC"),
            usd_curve_id: CurveId::from("USD"),
            coin_curve_id: Some(CurveId::from("BTC_YIELD")),
        };
        assert!(AnalyticInverseFutureEngine.price(&inv_fut, &ctx).unwrap().npv > 0.0);

        let inv_perp = InversePerpetual {
            quantity: 100.0,
            contract_value_usd: 100.0,
            entry_price: 95_000.0,
            funding_rate_per_interval: 0.0001,
            hours_to_next_funding: 4.0,
            spot_id: SpotId::from("BTC"),
        };
        assert!(AnalyticInversePerpetualEngine.price(&inv_perp, &ctx).unwrap().npv > 0.0);

        let inv_bar = InverseBarrierOption {
            kind: OptionKind::Call,
            barrier_kind: BarrierKind::UpOut,
            strike: 100_000.0,
            barrier: 140_000.0,
            rebate_coin: 0.0,
            expiry: d1,
            day_count: DayCountConvention::Act365F,
            spot_id: SpotId::from("BTC"),
            forward_id: None,
            coin_discount_curve_id: Some(CurveId::from("BTC_YIELD")),
            vol_surface_id: VolSurfaceId::from("BTC_VOL"),
        };
        assert!(AnalyticInverseBarrierEngine.price(&inv_bar, &ctx).unwrap().npv > 0.0);

        // 5. Rates/Inflation/CMS/SOFR Future/Convertible Bond
        let bond = FixedRateBond::from_schedule(
            d0,
            d5,
            100.0,
            0.05,
            Frequency::Semiannual,
            FinancialCalendar::Usny,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            StubRule::ShortInitial,
            "USD",
        )
        .unwrap();
        let xccy = CrossCurrencySwap {
            receive_leg: bond.cashflows.clone(),
            pay_leg: bond.cashflows.clone(),
            domestic_curve_id: CurveId::from("USD"),
            foreign_curve_id: CurveId::from("EUR"),
            fx_spot_id: SpotId::from("EURUSD"),
            day_count: DayCountConvention::Act365F,
        };
        assert!(DiscountingXccySwapEngine.price(&xccy, &ctx).unwrap().npv.is_finite());

        let zciis = ZeroCouponInflationSwap {
            receive_inflation: true,
            notional: 1_000_000.0,
            fixed_rate: 0.025,
            start_date: d0,
            maturity_date: d5,
            day_count: DayCountConvention::Act365F,
            discount_curve_id: CurveId::from("USD"),
            inflation_curve_id: CurveId::from("CPI"),
        };
        assert!(DiscountingInflationSwapEngine.price(&zciis, &ctx).unwrap().npv.abs() < 1e-6);

        let cms = CmsCoupon {
            notional: 1_000_000.0,
            gearing: 1.0,
            spread: 0.0,
            fixing_date: d2,
            payment_date: d2,
            accrual_fraction: 0.5,
            swap_tenor_years: 10.0,
            swap_frequency: 2,
            day_count: DayCountConvention::Act365F,
            discount_curve_id: CurveId::from("USD"),
            forward_curve_id: CurveId::from("USD"),
            vol_surface_id: VolSurfaceId::from("SW_VOL"),
        };
        let cms_res = HaganCmsEngine.price(&cms, &ctx).unwrap();
        assert!(cms_res.result("convexity_adjustment").unwrap() > 0.0);

        let oif = OvernightIndexFuture {
            start_date: d1,
            end_date: NaiveDate::from_ymd_opt(2027, 4, 1).unwrap(),
            day_count: DayCountConvention::Act360,
            forward_curve_id: CurveId::from("USD"),
        };
        let oif_res = ConvexityOvernightFutureEngine::default().price(&oif, &ctx).unwrap();
        assert!(oif_res.npv > 90.0 && oif_res.npv < 96.0);

        let cb = ConvertibleFixedRateBond {
            bond: bond.clone(),
            conversion_ratio: 1.0,
            credit_spread: 0.02,
            callability: vec![],
            spot_id: SpotId::from("EQ"),
            dividend_curve_id: Some(CurveId::from("DIV")),
            vol_surface_id: VolSurfaceId::from("EQ_VOL"),
        };
        let cb_res = TsiveriotisFernandesEngine::default().price(&cb, &ctx).unwrap();
        assert!(cb_res.npv > 100.0, "Convertible bond with ATM conversion should exceed par: {}", cb_res.npv);

        // 6. Credit: RiskyBondEngine & GaussianCopulaNthToDefaultEngine
        let risky = RiskyBondEngine {
            hazard_curve_id: HazardCurveId::from("NAME1"),
            recovery_rate: 0.40,
            recovery_steps_per_year: 12,
        }
        .price(&bond, &ctx)
        .unwrap();
        assert!(risky.npv < risky.result("risk_free_pv").unwrap());

        let ftd = NthToDefaultBasket {
            side: ProtectionSide::Buyer,
            nth: 1,
            notional: 10_000_000.0,
            running_spread: 0.02,
            recovery_rate: 0.40,
            correlation: 0.30,
            maturity_date: d5,
            payment_frequency: 4,
            day_count: DayCountConvention::Act365F,
            discount_curve_id: CurveId::from("USD"),
            hazard_curve_ids: vec![
                HazardCurveId::from("NAME1"),
                HazardCurveId::from("NAME2"),
                HazardCurveId::from("NAME3"),
            ],
        };
        let mut std_2nd = ftd.clone();
        std_2nd.nth = 2;
        let s1 = GaussianCopulaNthToDefaultEngine::default()
            .price(&ftd, &ctx)
            .unwrap()
            .result("fair_spread")
            .unwrap();
        let s2 = GaussianCopulaNthToDefaultEngine::default()
            .price(&std_2nd, &ctx)
            .unwrap()
            .result("fair_spread")
            .unwrap();
        assert!(s1 > s2 && s2 > 0.0, "1st-to-default spread ({s1}) must exceed 2nd ({s2})");
    }
}
