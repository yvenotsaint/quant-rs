# Chapter 10: The QuantLib C++ v1.38 Parity Oracle

To guarantee numerical accuracy as `quant-rs` evolves, the workspace includes a permanent, **CI-only** parity oracle (`quantlib-sys` + `ql-parity-tests`) pinned to **QuantLib C++ v1.38**.

> **Zero Production Coupling:** `quantlib-sys` and `ql-parity-tests` are strictly dev/CI verification crates (`publish = false`). Production crates in `quant-rs` never link `libQuantLib.a` and remain 100% pure Rust (`#![forbid(unsafe_code)]`).

## Architecture of the Parity Harness

1. **`quantlib-sys`**: minimal `cxx` C++17 bridge (`build-ql` feature-gated) exposing QuantLib v1.38 pricing functions for dates/calendars, yield curve bootstrapping, European/American options, fixed-rate bonds, vanilla swaps, and CDS.
2. **`ql-parity-tests`**: 7 numerical parity suites comparing `quant-rs` outputs directly against QuantLib C++ v1.38 under strict tolerances, emitting both machine-readable JSON (`parity-scorecard.json`) and a Markdown summary (`parity-scorecard.md`).

## The 7 Parity Suites

| Suite | QuantLib C++ v1.38 Reference | `quant-rs` Under Test | Target Tolerance |
|---|---|---|---|
| **1. Calendars & Day Counts** | `TARGET`, `UnitedStates`, `Actual365Fixed`, `Actual360`, `Thirty360` | `pe-conventions` | Exact date / `< 1e-12` yf |
| **2. European Black-Scholes** | `AnalyticEuropeanEngine` | `AnalyticBlackScholesEngine` | `< 1e-8` NPV & Greeks |
| **3. American Options** | `BjerksundStenslandApproximationEngine` & `BinomialVanillaEngine<CoxRossRubinstein>` | `BjerksundStenslandEngine` & `BinomialTreeEngine::crr` | `< 1e-4` (BS2002) / `< 1e-5` (CRR) |
| **4. Curve Bootstrapping** | `PiecewiseYieldCurve<Discount, LogLinear>` | `PiecewiseYieldCurve::bootstrap` | `< 1e-7` DF / `< 1e-10` helper residual |
| **5. Fixed-Rate Bonds** | `DiscountingBondEngine` | `DiscountingBondEngine` | `< 1e-6` clean/dirty price |
| **6. Vanilla Swaps** | `DiscountingSwapEngine` | `DiscountingSwapEngine` | `< 1e-5` NPV & fair rate |
| **7. Credit Default Swaps** | `MidPointCdsEngine` | `MidpointCdsEngine` | `< 1e-4` NPV |

## Running the Parity Oracle Locally

Install QuantLib 1.38 (via Homebrew on macOS or `scripts/install-quantlib-1.38.sh` on Linux), then run:

```bash
QUANTLIB_PREFIX=/opt/quantlib-1.38 \
  cargo test -p ql-parity-tests --features build-ql -- --nocapture
```

In GitHub Actions (`.github/workflows/ql-parity.yml`), the parity oracle builds against cached QuantLib 1.38 on every pull request and uploads the parity scorecard artifact automatically.
