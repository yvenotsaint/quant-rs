# Chapter 4: Instruments & Pricing Engines

`quant-rs` adopts QuantLib's most influential architectural insight — separating **what a contract is** (`quant-instruments`) from **how it is valued** (`quant-engines`) — expressed idiomatically with Rust traits.

## The `Instrument` and `PricingEngine<I>` Traits

```rust
pub trait Instrument {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool;
    fn market_dependencies(&self) -> Vec<MarketDep>;
}

pub trait PricingEngine<I: Instrument> {
    fn price(&self, instrument: &I, ctx: &MarketContext) -> Result<PricingResult, EngineError>;
}
```

- `Instrument::market_dependencies()` lets portfolio schedulers and risk engines inspect every `SpotId`, `CurveId`, `VolSurfaceId`, `HazardCurveId`, and `IndexId` required before pricing.
- `PricingResult` returns `npv: f64`, optional analytic `greeks: Option<Greeks>`, and optional `diagnostics` (e.g., Monte Carlo standard error, clean/dirty price, fair swap rate).

## Implemented Instrument ↔ Engine Matrix

| Instrument (`quant-instruments`) | Available Engines (`quant-engines`) |
|---|---|
| `EuropeanOption` | `AnalyticBlackScholesEngine`, `AnalyticBachelierEngine`, `AnalyticBlack76Engine`, `AnalyticHestonEngine`, `AnalyticBatesEngine`, `BinomialTreeEngine` (CRR / JR / Tian), `Fd1dCrankNicolsonEngine`, `Fd2dHestonAdiEngine`, `McGbmEngine`, `McLocalVolEngine` |
| `AmericanOption` | `BjerksundStenslandEngine` (2002), `BinomialTreeEngine` (CRR / JR / Tian), `Fd1dCrankNicolsonEngine` (PSOR) |
| `BarrierOption` | `AnalyticBarrierEngine`, `Fd1dCrankNicolsonEngine`, `McGbmEngine` |
| `DoubleBarrierOption` | `AnalyticDoubleBarrierEngine` (Ikeda-Kunitomo 1992) |
| `QuantoVanillaOption` | `AnalyticQuantoEngine` (Reiner 1992) |
| `ForwardStartOption` | `AnalyticForwardStartEngine` (Rubinstein 1991) |
| `ChooserOption` | `AnalyticChooserEngine` (Rubinstein 1991) |
| `SpreadOption` | `KirkSpreadEngine` (Kirk 1995) |
| `VarianceSwap` | `AnalyticVarianceSwapEngine` (Carr-Madan log-contract replication) |
| `DigitalOption` | `AnalyticDigitalEngine`, `McGbmEngine` |
| `InverseOption` | `HestonInverseOptionEngine`, Inverse Black-76 (`quant_models::inverse_option`) |
| `InverseBarrierOption` | `AnalyticInverseBarrierEngine` (Reiner-Rubinstein numeraire change) |
| `FixedRateBond`, `ZeroCouponBond`, `FloatingRateBond` | `DiscountingBondEngine` |
| `CallableFixedRateBond` | `TreeCallableFixedRateBondEngine` (Hull-White 1F trinomial tree) |
| `ConvertibleFixedRateBond` | `TsiveriotisFernandesEngine` (split-credit CRR tree) |
| `VanillaSwap`, `OisSwap` | `DiscountingSwapEngine` |
| `CapFloor`, `ForwardRateAgreement` | `BlackCapFloorEngine`, `DiscountingFraEngine` |
| `Swaption` | `BlackSwaptionEngine`, `BachelierSwaptionEngine` |
| `CreditDefaultSwap` | `IsdaCdsEngine`, `MidpointCdsEngine` |
| `SyntheticCdo` | `GaussianLhpCdoEngine` (Vasicek 1-factor LHP) |
| `CdsOption` | `BlackCdsOptionEngine` (Black-76 on forward CDS spread) |
| `StructuredNote` | `PayoffDslMcEngine` |

## Comparing American Option Engines

For American options, `BjerksundStenslandEngine` provides microsecond closed-form pricing, while `BinomialTreeEngine::crr(500)` handles high-dividend or deep-ITM edge cases where the Bjerksund-Stensland \\(\beta\\) parameter becomes steep:

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

let put = AmericanOption {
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
    .with_vol_surface("EQ_VOL", Arc::new(FlatVol { sigma: 0.20 }));

let bs2002 = BjerksundStenslandEngine.price(&put, &ctx)?;
let crr    = BinomialTreeEngine::crr(500).price(&put, &ctx)?;
let pde    = Fd1dCrankNicolsonEngine::default().price(&put, &ctx)?;
```

## How This Differs from C++ QuantLib (`quantlibguide.com`)

In C++ QuantLib, `Instrument` inherits from `LazyObject`, caches `NPV_` and `additionalResults_` internally, and binds a single engine via `instrument.setPricingEngine(engine)`.

In `quant-rs`, instruments are immutable value types and engines are stateless (or carry only numerical configuration such as `steps`, `paths`, `seed`). You can benchmark four engines against the same `&option` and `&ctx` in parallel without cloning the instrument or invalidating caches.
