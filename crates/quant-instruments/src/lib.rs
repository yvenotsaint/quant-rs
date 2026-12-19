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
pub use credit::{
    CdsOption, CreditDefaultSwap, NthToDefaultBasket, ProtectionSide, StructuredNote, SyntheticCdo,
};
pub use options::{
    AmericanOption, AsianAveragingKind, AsianOption, BarrierKind, BarrierOption, ChooserOption,
    DigitalOption, DividendAmericanOption, DoubleBarrierOption, EuropeanOption,
    ForwardStartOption, InverseBarrierOption, InverseFuture, InverseOption, InversePerpetual,
    LookbackOption, LookbackStrikeKind, QuantoVanillaOption, SpreadOption, VarianceSwap,
};
pub use rates::{
    BermudanSwaption, CallabilityEntry, CallableFixedRateBond, CapFloor, CapFloorKind, CmsCoupon,
    ConvertibleFixedRateBond, CrossCurrencySwap, FixedRateBond, FloatingRateBond,
    ForwardRateAgreement, OisSwap, OvernightIndexFuture, SwapSide, Swaption, VanillaSwap,
    ZeroCouponBond, ZeroCouponInflationSwap,
};
pub use traits::{EngineError, Instrument, MarketDep, PricingEngine, PricingResult};
