# Chapter 2: Dates, Calendars, Day Counts & Schedules

Accurate fixed-income and derivatives valuation starts with exact date arithmetic. `pe-conventions` (re-exported as `quant_rs::time`) provides business-day calendars, day-count conventions, business-day roll rules, and coupon schedule generation using `chrono::NaiveDate`.

## Day-Count Conventions

Every accrual factor \\(\tau(d_1, d_2)\\) is computed via `DayCountConvention::year_fraction(start, end)`:

| Variant | Formula | Typical Market Usage |
|---|---|---|
| `Act365F` | \\(\frac{d_2 - d_1}{365}\\) | Equity options, GBP/RUB money markets, Black-Scholes time to expiry |
| `Act360` | \\(\frac{d_2 - d_1}{360}\\) | USD/EUR money market deposits, SOFR/EURIBOR floating legs, CDS |
| `ActActIsda` | \\(\frac{n_{\text{leap}}}{366} + \frac{n_{\text{non-leap}}}{365}\\) | Government bonds, ISDA swaps |
| `ActActIcma` | \\(\frac{d_2 - d_1}{f \cdot d_{\text{period}}}\\) | Fixed-coupon sovereign bonds (UST, Bund, Gilt) |
| `Thirty360` | \\(\frac{360(Y_2-Y_1) + 30(M_2-M_1) + (D_2-D_1)}{360}\\) | US corporate bonds, USD swap fixed legs |
| `ThirtyE360` | \\(\frac{360(Y_2-Y_1) + 30(M_2-M_1) + (\min(D_2,30) - \min(D_1,30))}{360}\\) | Eurobonds, substitution bonds, EUR/CHF fixed legs |
| `Bus252` | \\(\frac{n_{\text{bus}}}{252}\\) | Brazilian / business-day-basis money markets |

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;

let d1 = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
let d2 = NaiveDate::from_ymd_opt(2026, 7, 15).unwrap();

let tau_act365 = DayCountConvention::Act365F.year_fraction(d1, d2);
let tau_act360 = DayCountConvention::Act360.year_fraction(d1, d2);
let tau_30_360 = DayCountConvention::Thirty360.year_fraction(d1, d2);
```

## Financial Calendars & Business-Day Rolling

`FinancialCalendar` models regional holiday schedules (`Moex`, `Usny`, `Nyse`, `Gblo`, `Target2`, `Cnbe`, `Chzu`, `WeekendsOnly`, `Crypto`) and implements the `HolidayCalendar` trait (`is_business_day`, `adjust`, `advance_business_days`).

- `Cnbe` covers China Interbank / Beijing (CNY bonds & RUSFARCNY OIS)
- `Chzu` covers Zurich / SIX (CHF bonds & swaps)

Supported `RollConvention` variants:
- `Following` — roll forward to the next business day
- `ModifiedFollowing` — roll forward unless it crosses a month boundary, in which case roll backward
- `Preceding` / `ModifiedPreceding`
- `Unadjusted`

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;

let cal = FinancialCalendar::Target2;
let sat = NaiveDate::from_ymd_opt(2026, 5, 2).unwrap(); // Saturday
let adj = cal.adjust(sat, RollConvention::ModifiedFollowing);
assert!(cal.is_business_day(adj));
```

## Schedule Generation

Coupons for `FixedRateBond`, `FloatingRateBond`, `VanillaSwap`, and `OisSwap` are built deterministically from `(effective, termination, Frequency, FinancialCalendar, RollConvention, DayCountConvention, StubRule)` with support for `ShortInitial`, `LongInitial`, `ShortFinal`, and `LongFinal` stubs.

## How This Differs from C++ QuantLib (`quantlibguide.com`)

- **Standard Date Type:** QuantLib defines its own Excel-serial `QuantLib::Date` class. `quant-rs` builds directly on `chrono::NaiveDate`, giving seamless interoperability with Rust ecosystems, databases, and JSON/Protobuf serialization.
- **Value-Type Calendars:** `FinancialCalendar` is a lightweight `Copy` enum rather than a polymorphic heap-allocated `Calendar` wrapper, eliminating virtual dispatch overhead in tight schedule loops.
