# Chapter 1: A Taste of `quant-rs`

`quant-rs` is a pure-Rust (`#![forbid(unsafe_code)]`), lock-free quantitative finance library structured around the core domain concepts of [QuantLib](https://www.quantlibguide.com/), while replacing C++ global singletons and mutable observer graphs with immutable `Arc`-shared market snapshots and explicit bump propagation.

## Three Pillars of the Architecture

1. **Pure Contracts (`quant-instruments`)**: `EuropeanOption`, `AmericanOption`, `BarrierOption`, `DigitalOption`, `FixedRateBond`, `FloatingRateBond`, `VanillaSwap`, `OisSwap`, `Swaption`, `CreditDefaultSwap`, and `StructuredNote`. Every contract is plain, serializable data (`Serialize + Deserialize`) with zero pricing state.
2. **Immutable Market Snapshots (`quant-market`)**: `MarketContext` carries an explicit `valuation_date`, `Arc`-shared curves, volatility surfaces, spots, FX rates, hazard curves, correlation matrices, and `FixingStore`s. It is `Clone + Send + Sync` and safe to share across Rayon threads.
3. **Composable Pricing Engines (`quant-engines`)**: `PricingEngine<I>` implementations — analytic closed-form, binomial trees (CRR/JR/Tian), 1D Crank-Nicolson FDM, Monte Carlo, discounting bond/swap engines, Black/Bachelier swaptions, midpoint CDS, and `payoff-dsl` structured Monte Carlo.

## Multi-Engine Valuation on a Single Contract

Price the same `EuropeanOption` contract across four independent engines without mutating the contract or any global setting:

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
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

    println!("BS   = {:.6}", bs.npv);
    println!("Tree = {:.6}", tree.npv);
    println!("PDE  = {:.6}", pde.npv);
    println!("MC   = {:.6}", mc.npv);
    Ok(())
}
```

Run this complete example directly from the repository:

```bash
cargo run -p quant-rs --example quickstart_multi_engine
```

## Immutable Scenarios & Bump Greeks

Instead of mutating a `SimpleQuote` and relying on lazy observer notifications, derive a bumped `MarketContext` via `BumpSpec`. Every unaffected `Arc` handle is shared in \\(O(1)\\) without cloning curve pillars or volatility grids:

```rust
let bumped = ctx.apply_bump(&BumpSpec::CurveParallelBump {
    id: CurveId::from("USD"),
    bp: 1.0,
})?;
let dv01 = AnalyticBlackScholesEngine.price(&option, &bumped)?.npv - bs.npv;
```

## How This Differs from C++ QuantLib (`quantlibguide.com`)

| Concern | C++ QuantLib | `quant-rs` |
|---|---|---|
| Valuation date | Global mutable singleton `Settings::instance().evaluationDate()` | Explicit `valuation_date: NaiveDate` field inside every `MarketContext` |
| Engine attachment | `option.setPricingEngine(engine)` mutates instrument state | Stateless `engine.price(&instrument, &ctx)` — same contract priced by many engines concurrently |
| Market shock propagation | Mutable `SimpleQuote::setValue()` + `Observer`/`Observable` callbacks | Immutable `ctx.apply_bump(&BumpSpec)` + explicit acyclic `MarketGraph` |
| Thread safety | Thread-local settings workaround; shared handles require locks | `MarketContext` is `Clone + Send + Sync`; zero locks during scenario grids |
| Memory & safety | Raw pointers / `ext::shared_ptr` | `#![forbid(unsafe_code)]` across all production crates |
