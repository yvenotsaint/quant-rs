//! `quant-rs`: pure-Rust, lock-free quantitative finance library inspired by QuantLib.
//!
//! Re-exports all modular crates under ergonomic namespaces plus a [`prelude`] for
//! quick scripting and application integration.
//!
//! # Quick Start
//!
//! ```
//! use chrono::NaiveDate;
//! use quant_rs::prelude::*;
//! use std::sync::Arc;
//!
//! let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
//! let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
//!
//! let option = EuropeanOption {
//!     kind: OptionKind::Call,
//!     strike: 100.0,
//!     expiry,
//!     day_count: DayCountConvention::Act365F,
//!     spot_id: SpotId::from("EQ"),
//!     discount_curve_id: CurveId::from("USD"),
//!     dividend_curve_id: None,
//!     vol_surface_id: VolSurfaceId::from("EQ_VOL"),
//! };
//!
//! let ctx = MarketContext::new(d0)
//!     .with_spot("EQ", 100.0)
//!     .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
//!     .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }));
//!
//! let bs = AnalyticBlackScholesEngine.price(&option, &ctx).unwrap();
//! let tree = BinomialTreeEngine::crr(500).price(&option, &ctx).unwrap();
//! assert!((bs.npv - tree.npv).abs() < 0.02);
//!
//! // Immutable parallel curve bump without mutating `ctx`:
//! let bumped = ctx
//!     .apply_bump(&BumpSpec::CurveParallelBump {
//!         id: CurveId::from("USD"),
//!         bp: 1.0,
//!     })
//!     .unwrap();
//! let bs_up = AnalyticBlackScholesEngine.price(&option, &bumped).unwrap();
//! assert!(bs_up.npv > bs.npv);
//! ```

#![forbid(unsafe_code)]

pub use payoff_dsl as payoffs_dsl;
pub use pe_conventions as time;
pub use quant_calib as calib;
pub use quant_credit as credit;
pub use quant_curves as curves;
pub use quant_engines as engines;
pub use quant_instruments as instruments;
pub use quant_market as market;
pub use quant_math as math;
pub use quant_mc as mc;
pub use quant_models as models;
pub use quant_payoffs as payoffs;
pub use quant_pde as pde;
pub use quant_rates_models as rates_models;
pub use quant_risk as risk;
pub use quant_surfaces as surfaces;

/// Commonly used types and traits for ergonomic imports (`use quant_rs::prelude::*;`).
pub mod prelude {
    pub use pe_conventions::{
        DayCountConvention, FinancialCalendar, Frequency, HolidayCalendar, RollConvention, StubRule,
    };
    pub use quant_credit::HazardCurve;
    pub use quant_curves::{Curve, FlatCurve, PiecewiseYieldCurve, RateHelper, ZeroCurve};
    pub use quant_engines::{
        AnalyticAsianEngine, AnalyticBachelierEngine, AnalyticBatesEngine, AnalyticBlack76Engine,
        AnalyticBlackScholesEngine, AnalyticChooserEngine, AnalyticDoubleBarrierEngine,
        AnalyticForwardStartEngine, AnalyticHestonEngine, AnalyticInverseBarrierEngine,
        AnalyticInverseFutureEngine, AnalyticInverseOptionEngine, AnalyticInversePerpetualEngine,
        AnalyticLookbackEngine, AnalyticQuantoEngine, AnalyticVarianceSwapEngine,
        BachelierCapFloorEngine, BachelierSwaptionEngine, BinomialTreeEngine, BinomialTreeKind,
        BjerksundStenslandEngine, BlackCapFloorEngine, BlackCdsOptionEngine, BlackSwaptionEngine,
        ConvexityOvernightFutureEngine, DiscountingBondEngine, DiscountingFraEngine,
        DiscountingInflationSwapEngine, DiscountingSwapEngine, DiscountingXccySwapEngine,
        Fd1dCrankNicolsonEngine, FdBlackScholesBarrierEngine, FdDividendAmericanEngine,
        FdHestonVanillaEngine, GaussianCopulaNthToDefaultEngine, GaussianLhpCdoEngine,
        HaganCmsEngine, HestonInverseOptionEngine, Hw1fBermudanSwaptionEngine, IsdaCdsEngine,
        KirkSpreadEngine, McAmericanEngine, McGbmEngine, McLocalVolEngine, MidpointCdsEngine,
        PayoffDslMcEngine, RiskyBondEngine, TreeCallableFixedRateBondEngine,
        TsiveriotisFernandesEngine,
    };
    pub use quant_instruments::{
        AmericanOption, AsianAveragingKind, AsianOption, BarrierKind, BarrierOption,
        BermudanSwaption, CallabilityEntry, CallableFixedRateBond, CapFloor, CapFloorKind,
        CashFlow, CdsOption, ChooserOption, CmsCoupon, ConvertibleFixedRateBond,
        CreditDefaultSwap, CrossCurrencySwap, DigitalOption, DividendAmericanOption,
        DoubleBarrierOption, EngineError, EuropeanOption, FixedRateBond, FloatingRateBond,
        ForwardRateAgreement, ForwardStartOption, IndexSpec, Instrument, InverseBarrierOption,
        InverseFuture, InverseOption, InversePerpetual, Leg, LookbackOption, LookbackStrikeKind,
        MarketDep, NthToDefaultBasket, OisSwap, OvernightIndexFuture, PricingEngine, PricingResult,
        ProtectionSide, QuantoVanillaOption, SpreadOption, StructuredNote, SwapSide, Swaption,
        SyntheticCdo, VanillaSwap, VarianceSwap, ZeroCouponBond, ZeroCouponInflationSwap,
    };
    pub use quant_models::bates::{bates_analytic_price, BatesParams};
    pub use quant_models::double_barrier::DoubleBarrierKind;
    pub use quant_models::quanto::{quanto_black_scholes, QuantoGreeks};
    pub use quant_market::{
        compute_numerical_greeks, BucketKernel, BumpSpec, CorrelationId, CorrelationMatrix,
        CurveId, FixingStore, FxPair, HazardCurveId, IndexId, MarketContext, MarketError,
        MarketGraph, NumericalGreeks, NumericalGreeksConfig, QuoteKey, RiskTargets, RollMode,
        Shift, SpotId, VolSurfaceId,
    };
    pub use quant_models::heston_analytic::{
        calibrate_heston_analytic, heston_analytic_price, HestonAnalyticCalibResult,
        HestonAnalyticParams,
    };
    pub use quant_models::{Greeks, OptionKind};
    pub use quant_rates_models::G2pp;
    pub use quant_surfaces::{FlatVol, Sabr, VolSurface};
}
