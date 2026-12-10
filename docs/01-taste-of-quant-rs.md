# Chapter 1: A Taste of `quant-rs`

Unlike C++ QuantLib—which relies on a global mutable `Settings::instance().evaluationDate` singleton and a mutable `Observer`/`Observable` pointer graph—`quant-rs` separates:

1. **Pure Contracts (`Instrument`)**: `EuropeanOption`, `AmericanOption`, `FixedRateBond`, `VanillaSwap`, `OisSwap`, `CreditDefaultSwap`, `StructuredNote`.
2. **Immutable Market Snapshots (`MarketContext`)**: explicit `valuation_date`, `Arc`-shared curves, surfaces, spots, hazard curves, and `FixingStore`s.
3. **Composable Engines (`PricingEngine<I>`)**: analytic, binomial trees, 1D finite-difference PDE, Monte Carlo, discounting, and `payoff-dsl` structured MC.

## Multi-Engine Valuation on a Single Contract

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

let option = EuropeanOption {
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

let bs   = AnalyticBlackScholesEngine.price(&option, &ctx)?;
let tree = BinomialTreeEngine::crr(500).price(&option, &ctx)?;
let pde  = Fd1dCrankNicolsonEngine::default().price(&option, &ctx)?;
let mc   = McGbmEngine::default().price(&option, &ctx)?;
```

## Immutable Scenarios & Bump Greeks (No Global State)

```rust
let bumped = ctx.apply_bump(&BumpSpec::CurveParallelBump {
    id: CurveId::from("USD"),
    bp: 1.0,
})?;
// Unaffected Arc handles (vol surface, other curves) are shared without copying.
```
