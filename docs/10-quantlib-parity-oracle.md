# Chapter 10: The QuantLib C++ v1.38 Parity Oracle

To guarantee numerical accuracy as `quant-rs` evolves, the workspace includes a permanent, **CI-only** parity oracle (`quantlib-sys` + `ql-parity-tests`) pinned to **QuantLib C++ v1.38**.

> **Zero Production Coupling:** `quantlib-sys` and `ql-parity-tests` are strictly dev/CI verification crates (`publish = false`). Production crates in `quant-rs` never link `libQuantLib.a` and remain 100% pure Rust (`#![forbid(unsafe_code)]`).

## Architecture of the Parity Harness

1. **`quantlib-sys`**: minimal `cxx` C++17 bridge (`build-ql` feature-gated) exposing QuantLib v1.38 pricing functions for dates/calendars, yield curve bootstrapping, European/American options, fixed-rate bonds, vanilla swaps, and CDS.
2. **`ql-parity-tests`**: 11 numerical parity suites (84 cases) comparing `quant-rs` outputs directly against QuantLib C++ v1.38 under strict tolerances, emitting both machine-readable JSON (`parity-scorecard.json`) and a Markdown summary (`parity-scorecard.md`).

## The 11 Parity Suites (84 Cases)

| Suite | QuantLib C++ Reference | `quant-rs` Under Test | Target Tolerance |
|---|---|---|---|
| **1. Time & Conventions** | `TARGET`, `UnitedStates`, `Actual365Fixed`, `Actual360`, `Thirty360`, `ActualActual::ISDA` | `pe-conventions` | Exact date / `< 1e-12` yf |
| **2. Curves & Bootstrapping** | `PiecewiseYieldCurve<Discount, LogLinear>` | `PiecewiseYieldCurve::bootstrap` (Brent) | `< 1e-10` residual (`3.8e-15` actual) |
| **3. Closed-Form Options** | `AnalyticEuropeanEngine`, `blackFormula`, `bachelierBlackFormula`, `AnalyticBarrierEngine` | `AnalyticBlackScholesEngine`, `AnalyticBlack76Engine`, `AnalyticBachelierEngine` | `< 1e-8` (`1.8e-14` actual) |
| **4. American / PDE / Trees / BS2002** | `BinomialVanillaEngine<CoxRossRubinstein>` & `FdBlackScholesVanillaEngine` | `BinomialTreeEngine::crr`, `Fd1dCrankNicolsonEngine`, `BjerksundStenslandEngine` | `< 5e-2` |
| **5. Fixed Income & Rates** | `DiscountingBondEngine`, `DiscountingSwapEngine`, `BlackSwaptionEngine`, `BachelierSwaptionEngine` | `DiscountingBondEngine`, `DiscountingSwapEngine`, `BlackSwaptionEngine`, `BachelierSwaptionEngine` | `< 1e-4` (`2.8e-14` actual) |
| **6. Credit (ISDA CDS)** | `MidPointCdsEngine` (`DateGeneration::TwentiethIMM`) | `IsdaCdsEngine` | `< 1e-6` (`3.6e-7` actual) |
| **7. Risk & Scenarios** | Finite-difference vs analytic Greeks | `quant-market::compute_numerical_greeks` | `< 1e-3` (`3.0e-7` actual) |
| **8. Exotics** | `AnalyticBarrierEngine` (Put+Rebate), `AnalyticContinuousGeometricAveragePriceAsianEngine`, `AnalyticContinuous{Floating,Fixed}LookbackEngine` | `barrier_full`, `asian`, `lookback` | `< 1e-8` (`2.0e-14` actual) |
| **9. Heston & Cap/Floor** | `AnalyticHestonEngine`, `BlackCapFloorEngine` | `AnalyticHestonEngine`, `BlackCapFloorEngine` | `< 1e-6` (`5.7e-14` actual) |
| **10. Wave 6 Exotics & Credit** | `BatesEngine`, `QuantoEngine`, `AnalyticDoubleBarrierEngine`, `ForwardVanillaEngine`, `AnalyticSimpleChooserEngine`, `KirkEngine`, `ReplicatingVarianceSwapEngine`, `GaussianLHP`, `BlackCdsOptionEngine` | `AnalyticBatesEngine`, `AnalyticQuantoEngine`, `AnalyticDoubleBarrierEngine`, `AnalyticForwardStartEngine`, `AnalyticChooserEngine`, `KirkSpreadEngine`, `AnalyticVarianceSwapEngine`, `GaussianLhpCdoEngine`, `BlackCdsOptionEngine` | `< 1e-4` |
| **11. Wave 7 Bonds & Inverse Crypto** | `TreeCallableFixedRateBondEngine`, `BinomialConvertibleEngine<CRR>`, plus inverse numeraire parity checks | `TreeCallableFixedRateBondEngine`, `TsiveriotisFernandesEngine`, `HestonInverseOptionEngine`, `AnalyticInverseBarrierEngine` | `< 1e-3` |

## Running the Parity Oracle Locally

Install QuantLib 1.38 (via Homebrew on macOS or `scripts/install-quantlib-1.38.sh` on Linux), then run:

```bash
QUANTLIB_PREFIX=/opt/quantlib-1.38 \
  cargo test -p ql-parity-tests --features build-ql -- --nocapture
```

In GitHub Actions (`.github/workflows/ql-parity.yml`), the parity oracle builds against cached QuantLib 1.38 on every pull request and uploads the parity scorecard artifact automatically.
