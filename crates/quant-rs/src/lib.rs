//! `quant-rs`: pure-Rust, lock-free quantitative finance library inspired by QuantLib.
//!
//! Re-exports all modular crates under ergonomic namespaces plus a [`prelude`] for
//! quick scripting and application integration.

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
        AnalyticBachelierEngine, AnalyticBlack76Engine, AnalyticBlackScholesEngine,
        BachelierSwaptionEngine, BinomialTreeEngine, BinomialTreeKind, BjerksundStenslandEngine,
        BlackSwaptionEngine, DiscountingBondEngine, DiscountingSwapEngine, Fd1dCrankNicolsonEngine,
        McGbmEngine, MidpointCdsEngine, PayoffDslMcEngine,
    };
    pub use quant_instruments::{
        AmericanOption, BarrierKind, BarrierOption, CashFlow, CreditDefaultSwap, DigitalOption,
        EngineError, EuropeanOption, FixedRateBond, FloatingRateBond, IndexSpec, Instrument, Leg,
        MarketDep, OisSwap, PricingEngine, PricingResult, ProtectionSide, StructuredNote, SwapSide,
        Swaption, VanillaSwap, ZeroCouponBond,
    };
    pub use quant_market::{
        compute_numerical_greeks, BucketKernel, BumpSpec, CorrelationId, CorrelationMatrix,
        CurveId, FixingStore, FxPair, HazardCurveId, IndexId, MarketContext, MarketError,
        MarketGraph, NumericalGreeks, NumericalGreeksConfig, QuoteKey, RiskTargets, RollMode,
        Shift, SpotId, VolSurfaceId,
    };
    pub use quant_models::{Greeks, OptionKind};
    pub use quant_surfaces::{FlatVol, Sabr, VolSurface};
}
