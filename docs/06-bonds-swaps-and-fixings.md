# Chapter 6: Bonds, Swaps, OIS & Historical Fixings

`quant-instruments` models fixed-income and interest-rate derivatives as dated cashflow legs (`Leg = Vec<CashFlow>`) evaluated by `DiscountingBondEngine`, `DiscountingSwapEngine`, `BlackSwaptionEngine`, and `BachelierSwaptionEngine`.

## Fixed-Rate & Floating-Rate Bonds

Build a `FixedRateBond` directly from schedule conventions and value it with `DiscountingBondEngine`:

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
let issue = d0;
let maturity = NaiveDate::from_ymd_opt(2031, 1, 2).unwrap();

let bond = FixedRateBond::from_schedule(
    issue,
    maturity,
    100.0,
    0.05,
    Frequency::Semiannual,
    FinancialCalendar::Usny,
    RollConvention::ModifiedFollowing,
    DayCountConvention::ActActIsda,
    StubRule::ShortInitial,
    "USD_OIS",
)?;

let ctx = MarketContext::new(d0)
    .with_curve("USD_OIS", Arc::new(FlatCurve::new(0.05)));

let res = DiscountingBondEngine.price(&bond, &ctx)?;
```

## Dual-Curve Vanilla Swaps & Historical Fixings

`VanillaSwap` separates the **discount curve** (`discount_curve_id`, e.g., OIS/SOFR) from the **forwarding index curve** (`IndexSpec { id, forward_curve_id, day_count }`).

When pricing a seasoned swap whose current floating period already fixed before `valuation_date`, `DiscountingSwapEngine` automatically looks up the realized rate in `MarketContext`'s `FixingStore` (`ctx.with_fixings(index_id, store)`), falling back to the forward curve for future resets:

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();
let fixings = FixingStore::new()
    .with_fixing(NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(), 0.0485);

let index = IndexSpec {
    id: IndexId::from("USD_SOFR_3M"),
    forward_curve_id: CurveId::from("USD_FWD"),
    day_count: DayCountConvention::Act360,
    calendar: FinancialCalendar::Usny,
};

let swap = VanillaSwap::from_schedule(
    SwapSide::Payer,
    NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
    NaiveDate::from_ymd_opt(2031, 1, 2).unwrap(),
    1_000_000.0,
    0.0480,
    Frequency::Semiannual,
    Frequency::Quarterly,
    FinancialCalendar::Usny,
    RollConvention::ModifiedFollowing,
    DayCountConvention::Thirty360,
    DayCountConvention::Act360,
    index,
    "USD_OIS",
)?;

let ctx = MarketContext::new(d0)
    .with_curve("USD_OIS", Arc::new(FlatCurve::new(0.046)))
    .with_curve("USD_FWD", Arc::new(FlatCurve::new(0.049)))
    .with_fixings("USD_SOFR_3M", fixings);

let pv = DiscountingSwapEngine.price(&swap, &ctx)?;
```

See the full bootstrap + swap valuation example:

```bash
cargo run -p quant-rs --example curve_bootstrap_and_swap
```

## Callable & Convertible Bonds (`v0.2.0`)

- **`CallableFixedRateBond` (`TreeCallableFixedRateBondEngine`)**: wraps a `FixedRateBond` with a `Vec<CallabilityEntry>` (call and/or put exercise dates & clean strike prices) and values the embedded American/Bermudan option on a Hull-White 1F trinomial short-rate tree.
- **`ConvertibleFixedRateBond` (`TsiveriotisFernandesEngine`)**: splits the convertible bond value at every CRR binomial node into equity value (discounted at the risk-free rate `r`) and cash-only bond floor (discounted at `r + credit_spread`), accurately capturing credit-risky conversion optionality.

## How This Differs from C++ QuantLib (`quantlibguide.com`)

In C++ QuantLib, historical fixings live in the global `IndexManager::instance()` singleton, which means concurrent tests or multi-date backtests can pollute each other's fixing history.

In `quant-rs`, `FixingStore` is an immutable value attached directly to `MarketContext`. Different scenarios or historical replay dates each carry their own isolated fixing snapshots.
