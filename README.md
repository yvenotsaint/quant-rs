# quant-rs

A pure-Rust, `#![forbid(unsafe_code)]`, lock-free quantitative finance library inspired by **QuantLib**, designed for production throughput, parallel scenario risk, and machine-verified numerical parity against QuantLib C++ v1.38.

## Key Architectural Principles

- **QuantLib's `Instrument ↔ PricingEngine` Separation:** Contracts (`quant-instruments`) carry only legal/economic terms and market dependency declarations; models and numerical methods live cleanly in `quant-engines`.
- **Immutable `MarketContext` & Explicit `MarketGraph` DAG (`quant-market`):** Replaces QuantLib's global mutable `Settings::evaluationDate` singleton and `Observer`/`Observable` pointer graph with `Clone + Send + Sync` `Arc`-shared snapshots and explicit acyclic bump propagation.
- **Declarative Structured-Product Payoff DSL (`payoff-dsl`):** First-class IR for Phoenix, Autocallable, Worst-Of, EKI, PPN, and CLN payoffs evaluated directly over correlated Monte Carlo paths.
- **Permanent QuantLib C++ Parity Oracle (`ql-parity-tests`):** CI-only 9-suite numerical verification harness (68 cases) with JSON/Markdown parity scorecards (`libQuantLib.a` is never linked in production crates).

## Workspace Crates

| Crate | Scope |
|---|---|
| `quant-rs` | Umbrella facade crate with `prelude` |
| `pe-conventions` | Financial calendars, day-count conventions, roll rules, dated schedules |
| `quant-math` | Interpolators (linear, log-linear, cubic spline, monotone convex) & 1D root finders |
| `quant-calib` | Levenberg-Marquardt & Differential Evolution optimizers |
| `quant-curves` | Discount/zero curves, Nelson-Siegel-Svensson, monotone convex, single- & multi-curve `PiecewiseYieldCurve` (Deposit, OIS, Swap, FRA, Futures, Bond helpers) |
| `quant-surfaces` | SVI, SSVI, SABR, Shifted-SABR, Dupire local vol, arbitrage checks |
| `quant-credit` | Hazard curves, CDS bootstrapping & pricing, CDO Gaussian copula MC & semi-analytic LHP, base correlation |
| `quant-market` | Immutable `MarketContext`, `BumpSpec`, acyclic `MarketGraph`, numerical Greeks, Rayon scenarios |
| `quant-models` | Black-Scholes, Bachelier, Black-76, Barrier, Asian, Lookback, Bjerksund-Stensland 2002, Analytic Heston (+ fast calibration), Swaptions, SIMD |
| `quant-rates-models` | Hull-White 1F, G2++ (2-factor Hull-White), LGM, Bermudan LSM, CMS, range accruals |
| `quant-mc` | Correlated multi-asset GBM, Sobol QMC, Brownian bridge, Heston (Euler & Andersen QE), local vol |
| `quant-pde` | 1D Crank-Nicolson, PSOR American, Rannacher smoothing, discrete barrier, 2D Heston Douglas ADI |
| `payoff-dsl` | Declarative structured-product payoff IR |
| `quant-payoffs` | Unified payoff evaluator |
| `quant-instruments` | Pure contracts (`EuropeanOption`, `AmericanOption`, `BarrierOption`, `FixedRateBond`, `VanillaSwap`, `OisSwap`, `CapFloor`, `ForwardRateAgreement`, `CreditDefaultSwap`, `StructuredNote`) |
| `quant-engines` | Analytic BS/B76/Bachelier/Heston, Binomial Tree (CRR/JR/Tian), 1D/2D FDM (Vanilla/American/Barrier/Heston), MC (GBM/LocalVol/Payoff-DSL), Bond/Swap/OIS/FRA, Swaption, Cap/Floor, ISDA & Midpoint CDS engines |
| `quant-risk` | Historical & Parametric VaR / Expected Shortfall, evaluatable `StressScenario`s |
| `ql-parity-tests` | Dev/CI-only 9-suite QuantLib C++ parity oracle (not published) |

## Quick Start

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
let expiry = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();

let opt = EuropeanOption {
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

let bs   = AnalyticBlackScholesEngine.price(&opt, &ctx).unwrap();
let tree = BinomialTreeEngine::crr(500).price(&opt, &ctx).unwrap();
let pde  = Fd1dCrankNicolsonEngine::default().price(&opt, &ctx).unwrap();
let mc   = McGbmEngine::default().price(&opt, &ctx).unwrap();
```

## Running Tests & QuantLib C++ Parity Oracle

```bash
# Pure-Rust workspace tests
cargo test --workspace

# With QuantLib C++ v1.38 parity oracle (macOS Homebrew or Linux /opt/quantlib-1.38)
QUANTLIB_PREFIX=/opt/quantlib-1.38 cargo test -p ql-parity-tests --features build-ql -- --nocapture
```

## Documentation

- **Online Guide (mdBook):** [`yvenotsaint.github.io/quant-rs`](https://yvenotsaint.github.io/quant-rs/) — 10-chapter **A Rust QuantLib Guide**, structured alongside `quantlibguide.com` (source in [`docs/SUMMARY.md`](docs/SUMMARY.md)).
- **API Reference (`rustdoc`):** [`yvenotsaint.github.io/quant-rs/api/quant_rs/`](https://yvenotsaint.github.io/quant-rs/api/quant_rs/).
- **Runnable Examples:**
  ```bash
  cargo run -p quant-rs --example quickstart_multi_engine
  cargo run -p quant-rs --example curve_bootstrap_and_swap
  cargo run -p quant-rs --example scenario_greeks_parallel
  cargo run -p quant-rs --example structured_payoff_dsl
  ```

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
