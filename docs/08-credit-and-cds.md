# Chapter 8: Credit Curves, CDS, CDO & CDS Options

`quant-credit` (re-exported as `quant_rs::credit`) implements the ISDA Standard Model hazard-rate framework for single-name credit default swaps, CDX indices, Gaussian-copula CDO tranches, and Black-76 CDS options.

## Piecewise-Constant Hazard Curves

A `HazardCurve` stores piecewise-constant default intensities \\(\lambda_i\\) on tenor pillars \\(T_i\\), giving survival probability:

\\[
Q(t) = \exp\!\left(-\int_0^t \lambda(u)\,du\right), \qquad PD(t) = 1 - Q(t)
\\]

`bootstrap_hazard_from_cds` solves sequentially for each pillar \\(\lambda_i\\) so every quoted par CDS spread reprices to zero upfront NPV:

```rust
use chrono::NaiveDate;
use quant_rs::credit::bootstrap_hazard_from_cds;
use quant_rs::prelude::*;
use std::sync::Arc;

let disc = FlatCurve::new(0.04);
let quotes = vec![(1.0, 0.0080), (3.0, 0.0110), (5.0, 0.0135)];
let hazard = bootstrap_hazard_from_cds(&quotes, |t| disc.discount_factor(t), 0.40, 4)?;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
let cds = CreditDefaultSwap {
    side: ProtectionSide::Buyer,
    notional: 10_000_000.0,
    running_spread: 0.0100, // 100 bp running coupon
    recovery_rate: 0.40,
    maturity_date: NaiveDate::from_ymd_opt(2031, 1, 2).unwrap(),
    premium_frequency: 4,
    day_count: DayCountConvention::Act360,
    discount_curve_id: CurveId::from("USD_OIS"),
    hazard_curve_id: HazardCurveId::from("ACME_5Y"),
};

let ctx = MarketContext::new(d0)
    .with_curve("USD_OIS", Arc::new(disc))
    .with_hazard_curve("ACME_5Y", Arc::new(hazard));

let pv = MidpointCdsEngine.price(&cds, &ctx)?;
```

## Computing CS01 via `MarketContext`

Attach `hazard_curve: Some(HazardCurveId::from("ACME_5Y"))` in `RiskTargets` and call `compute_numerical_greeks` to obtain exact central-difference CS01 via `BumpSpec::HazardParallelBump`.

## Synthetic CDO Tranches & CDS Options (`v0.2.0`)

- **`SyntheticCdo` (`GaussianLhpCdoEngine`)**: prices attachment/detachment tranches `[K_1, K_2]` on a homogeneous credit portfolio using the 1-factor Vasicek Gaussian Large Homogeneous Portfolio (LHP) copula with quadrature over the systematic factor.
- **`CdsOption` (`BlackCdsOptionEngine`)**: prices payer/receiver Credit Default Swaptions using Black-76 on the forward par CDS spread, supporting both knock-out-on-default and front-end protection conventions.

## How This Differs from C++ QuantLib (`quantlibguide.com`)

QuantLib splits default-probability term structures across multiple template specializations (`PiecewiseDefaultCurve<HazardRate, BackwardFlat>`) coupled to `DefaultProbabilityHelper` observers. `quant-rs` consolidates `HazardCurve` in `quant-credit` as a single serializable value type shared seamlessly across `quant-market`, `quant-instruments`, and `quant-engines`.
