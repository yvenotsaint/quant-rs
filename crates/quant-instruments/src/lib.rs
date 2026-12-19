//! quant-instruments: pure financial contract definitions and QuantLib-style
//! `Instrument` / `PricingEngine` trait abstractions.
//!
//! Instruments contain zero pricing or numerical logic; valuation is delegated to
//! [`PricingEngine`] implementations in `quant-engines`.

#![forbid(unsafe_code)]

pub mod cashflows;
pub mod credit;
pub mod options;
pub mod rates;
pub mod traits;

pub use cashflows::{generate_fixed_leg, generate_floating_leg, CashFlow, IndexSpec, Leg};
pub use credit::{CdsOption, CreditDefaultSwap, ProtectionSide, StructuredNote, SyntheticCdo};
pub use options::{
    AmericanOption, AsianAveragingKind, AsianOption, BarrierKind, BarrierOption, DigitalOption,
    DoubleBarrierOption, EuropeanOption, InverseOption, LookbackOption, LookbackStrikeKind,
    QuantoVanillaOption, VarianceSwap,
};
pub use rates::{
    BermudanSwaption, CallabilityEntry, CallableFixedRateBond, CapFloor, CapFloorKind,
    FixedRateBond, FloatingRateBond, ForwardRateAgreement, OisSwap, SwapSide, Swaption,
    VanillaSwap, ZeroCouponBond,
};
pub use traits::{EngineError, Instrument, MarketDep, PricingEngine, PricingResult};
