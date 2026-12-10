# Chapter 9: Structured Products & Declarative Payoff DSL

One major area where `quant-rs` goes beyond standard C++ QuantLib is first-class, declarative structured-product pricing via `payoff-dsl` (re-exported as `quant_rs::payoffs_dsl`) and `PayoffDslMcEngine`.

## Declarative `Payoff` Intermediate Representation

Instead of writing a bespoke C++ `PathPricer` subclass for every new autocallable or worst-of note, `payoff-dsl` represents structured payoffs as a serializable AST (`Payoff` + `Condition`):

- **Vanilla & Composable Primitives**: `Fixed`, `Call`, `Put`, `IfThenElse`, `All`
- **Multi-Asset & Path-Dependent Templates**: `WorstOf`, `Basket`, `Autocall`, `Phoenix`, `PhoenixDecoupled`, `EkiGuaranteedCoupon`, `PrincipalProtectedNote`, `ParticipationAutocall`, `CreditLinkedNote`
- **Realized Memory State**: `PhoenixRealizedState { memory_counter, had_payment }` for accurate mid-life forward pricing of seasoned Phoenix notes

## Pricing a `StructuredNote` with `PayoffDslMcEngine`

Wrap any `payoff_dsl::Payoff` in a `StructuredNote` instrument and price it over correlated multi-asset GBM paths using `PayoffDslMcEngine`:

```rust
use chrono::NaiveDate;
use quant_rs::payoffs_dsl::Payoff;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
let maturity = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
let mat_days = (maturity - d0).num_days() as u32;

let payoff = Payoff::Call {
    t: mat_days,
    underlier: "EQ1".to_string(),
    notional: 1.0,
    strike: 100.0,
    ccy: "USD".to_string(),
};

let note = StructuredNote {
    payoff,
    underlyings: vec![SpotId::from("EQ1")],
    vol_surfaces: vec![VolSurfaceId::from("EQ1_VOL")],
    discount_curve_id: CurveId::from("USD"),
    correlation_id: None,
    observation_dates: vec![maturity],
    day_count: DayCountConvention::Act365F,
};

let ctx = MarketContext::new(d0)
    .with_spot("EQ1", 100.0)
    .with_curve("USD", Arc::new(FlatCurve::new(0.05)))
    .with_vol_surface("EQ1_VOL", Arc::new(FlatVol { sigma: 0.20 }));

let engine = PayoffDslMcEngine { paths: 40_000, seed: 42 };
let res = engine.price(&note, &ctx)?;
```

Run the complete structured payoff DSL example (including a Worst-Of basket with explicit `CorrelationMatrix`):

```bash
cargo run -p quant-rs --example structured_payoff_dsl
```

## How This Differs from C++ QuantLib (`quantlibguide.com`)

C++ QuantLib does not ship a declarative structured-product payoff DSL; desks typically maintain custom C++ `PathPricer` subclasses or external scripting engines (such as ORE's scripted trade engine). `quant-rs` ships `payoff-dsl` directly in the workspace as `#![forbid(unsafe_code)]`, serde-serializable IR with zero runtime service dependencies.
