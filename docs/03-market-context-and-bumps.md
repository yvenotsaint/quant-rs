# Chapter 3: Immutable `MarketContext`, `BumpSpec` & `MarketGraph`

In production pricing engines, risk calculation means evaluating the same portfolio across hundreds of shifted market states simultaneously (Delta/Gamma bumps, 10-tenor Key-Rate DV01, 2D Spot × Vol stress grids, and forward Theta rolls). `quant-market` models market state as an **immutable, `Arc`-shared value**.

## `MarketContext`

`MarketContext` holds:
- `valuation_date: NaiveDate`
- Typed maps keyed by strongly-typed IDs (`SpotId`, `FxPair`, `CurveId`, `VolSurfaceId`, `HazardCurveId`, `InflationCurveId`, `CorrelationId`, `IndexId`)
- `FixingStore` for historical index fixings (required for seasoned floating-rate notes and swaps)

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
let base = MarketContext::new(d0)
    .with_spot("SPX", 5000.0)
    .with_curve("USD_OIS", Arc::new(FlatCurve::new(0.045)))
    .with_vol_surface("SPX_VOL", Arc::new(FlatVol { sigma: 0.18 }));
```

Because every curve, surface, and matrix is stored behind `Arc<dyn Trait>`, cloning `MarketContext` copies only the outer map handles.

## Explicit `BumpSpec` Decorators

`base.apply_bump(&spec)` returns a **new** `MarketContext` while sharing all unaffected `Arc` pointers (`Arc::ptr_eq` remains `true` for untouched curves and surfaces):

| `BumpSpec` Variant | Effect |
|---|---|
| `SpotBump { id, shift }` | Relative (`Shift::Relative(0.01)`) or absolute (`Shift::Absolute(1.0)`) spot shock |
| `FxBump { pair, shift }` | Shock an FX spot rate |
| `CurveParallelBump { id, bp }` | Wraps the curve in `ParallelShiftedCurve` (\\(r'(t) = r(t) + \Delta r\\), zero re-allocation of pillars) |
| `CurveKeyRateBump { id, tenor, prev_tenor, next_tenor, bp, kernel }` | Localized triangular/boxcar key-rate shift via `KeyRateShiftedCurve` |
| `VolParallelBump { id, abs_vol }` | Wraps the surface in `ParallelShiftedVolSurface` |
| `VolBucketBump { ... }` | Localized tenor/strike vol bucket shift |
| `HazardParallelBump { id, bp }` | Parallel hazard-rate shift for CS01 |
| `TimeRoll { days, roll_mode }` | Advances `valuation_date` with `RollMode::ConstantSpotAndCurve`, `RollMode::RollDownForward`, or `RollMode::ThetaOnly` |
| `CompositeScenario(Vec<BumpSpec>)` | Multi-factor joint stress scenario |

## Acyclic `MarketGraph`

When a quote change must **re-bootstrap** dependent curves or recalibrate volatility surfaces (e.g., bumping a 5Y par swap quote and re-solving `PiecewiseYieldCurve`), use `MarketGraph`. `MarketGraph` models dependencies as an explicit directed acyclic graph (DAG):

1. Register raw market quotes (`QuoteKey -> f64`).
2. Register pure builder closures (`CurveBuilderFn`, `SurfaceBuilderFn`) with their explicit upstream quote dependencies.
3. Call `graph.build(valuation_date, &quotes)` or `graph.rebuild_for_bump(...)` — only nodes transitively affected by the bumped quotes are recomputed, with zero mutable back-pointers and zero possibility of observer cycles.

## How This Differs from C++ QuantLib (`quantlibguide.com`)

In C++ QuantLib, `Settings::instance().evaluationDate()` is a process-wide mutable singleton, and `Quote` → `YieldTermStructure` → `Instrument` updates propagate through a mutable `Observer`/`Observable` pointer graph. That design forces global locking or thread-local hacks for parallel risk grids and can suffer from dangling observer notifications or subtle caching bugs.

`quant-rs` eliminates both patterns:
- Every `MarketContext` is an immutable snapshot (`Clone + Send + Sync`).
- Every shock is a first-class, serializable `BumpSpec` value.
- Re-bootstrapping happens via an explicit, deterministic `MarketGraph` DAG.
