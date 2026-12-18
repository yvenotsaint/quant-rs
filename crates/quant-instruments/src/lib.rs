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
pub use credit::{CreditDefaultSwap, ProtectionSide, StructuredNote};
pub use options::{AmericanOption, BarrierKind, BarrierOption, DigitalOption, EuropeanOption};
pub use rates::{
    CapFloor, CapFloorKind, FixedRateBond, FloatingRateBond, ForwardRateAgreement, OisSwap,
    SwapSide, Swaption, VanillaSwap, ZeroCouponBond,
};
pub use traits::{EngineError, Instrument, MarketDep, PricingEngine, PricingResult};
