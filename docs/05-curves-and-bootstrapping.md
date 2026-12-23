# Chapter 5: Yield Curves & `PiecewiseYieldCurve` Bootstrapping

`quant-curves` (re-exported as `quant_rs::curves`) provides term-structure representations and multi-instrument curve bootstrapping.

## The `Curve` Trait

All yield curves implement `Curve`, supporting both continuous-time year fractions and date-aware queries:

- `discount_factor(&self, t: f64) -> f64` — discount factor \\(DF(t) = \exp(-r(t)\,t)\\)
- `zero_rate(&self, t: f64) -> f64` — continuously compounded zero rate \\(r(t) = -\frac{\ln DF(t)}{t}\\)
- `forward_rate(&self, t1: f64, t2: f64) -> f64` — continuously compounded forward rate \\(f(t_1, t_2) = -\frac{\ln(DF(t_2)/DF(t_1))}{t_2 - t_1}\\)
- Date-aware helpers: `discount_on(ref_date, target_date, dc)`, `zero_rate_on(...)`, `forward_rate_on(...)`

Available curve implementations include `FlatCurve`, `ZeroCurve`, `NelsonSiegelSvensson`, `MonotoneConvexCurve`, and `PiecewiseYieldCurve`.

Curves built from pillars hold the zero rate flat outside them: the first pillar's rate applies before it, and the last pillar's rate after it.

## Bootstrapping with `PiecewiseYieldCurve`

`PiecewiseYieldCurve::bootstrap` builds a piecewise log-linear discount-factor curve from an ordered set of `RateHelper` instruments (`Deposit`, `Ois`, `Swap`). Because discount factors are interpolated log-linearly between pillars, instantaneous forward rates are piecewise-constant and every calibration helper reprices to \\(< 10^{-10}\\) NPV residual:

```rust
use chrono::NaiveDate;
use quant_rs::prelude::*;

let ref_date = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
let helpers = vec![
    RateHelper::Deposit { tenor_years: 0.25, rate: 0.0450 },
    RateHelper::Deposit { tenor_years: 0.50, rate: 0.0460 },
    RateHelper::Ois     { tenor_years: 1.0,  par_rate: 0.0470, pay_freq: 1 },
    RateHelper::Swap    { tenor_years: 2.0,  par_rate: 0.0485, fixed_freq: 2 },
    RateHelper::Swap    { tenor_years: 5.0,  par_rate: 0.0500, fixed_freq: 2 },
    RateHelper::Swap    { tenor_years: 10.0, par_rate: 0.0515, fixed_freq: 2 },
];

let curve = PiecewiseYieldCurve::bootstrap(
    ref_date,
    DayCountConvention::Act365F,
    &helpers,
)?;

// Every calibration helper reprices to zero residual:
for h in &helpers {
    assert!(h.residual(&curve).abs() < 1e-10);
}
```

See the full runnable example:

```bash
cargo run -p quant-rs --example curve_bootstrap_and_swap
```

## How This Differs from C++ QuantLib (`quantlibguide.com`)

QuantLib's `PiecewiseYieldCurve<Discount, LogLinear>` bootstraps lazily on first query via `LazyObject::calculate()` and caches the result internally until an observed `Quote` changes.

In `quant-rs`, `PiecewiseYieldCurve::bootstrap(...)` is an eager, pure function returning `Result<PiecewiseYieldCurve, CurveError>`. Any invalid quote or non-monotone tenor fails immediately at construction time rather than halfway through a downstream portfolio valuation, and the resulting curve is immediately `Send + Sync` with no internal `RefCell` or lazy mutex.
