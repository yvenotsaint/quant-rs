# Chapter 12: Inverse Crypto Derivatives

Crypto options exchanges (Deribit, OKX, Bybit) settle coin-margined BTC/ETH contracts in the **underlying coin** rather than USD. For a coin-settled call with USD strike $K$ and expiry price $S_T$, the coin payoff is:

$$\text{Payoff}_{\text{coin}} = \frac{\max(S_T - K, 0)}{S_T} = \max\!\left(1 - \frac{K}{S_T}, 0\right)$$

Because the numeraire is the risky asset $S_t$ itself, the coin-measure dynamics invert the spot ($X_t = 1 / S_t$), producing non-linear convexity and a coin-denominated delta distinct from linear Black-76.

## Supported Inverse Crypto Instruments & Engines

| Instrument / Model | Engine / Function | Notes |
|---|---|---|
| Inverse European Option (Black-76) | `quant_models::inverse_option::inverse_option_price_and_greeks` | Coin-settled price, adjusted coin delta (`delta_adj`), gamma, vega, theta |
| Inverse European Option (Heston SV) | `InverseOption` + `HestonInverseOptionEngine` | Exact coin-measure Heston parameter transform ($X_t = 1/S_t$, sign-flipped $\rho$, adjusted drift) |
| Inverse Single-Barrier Option | `InverseBarrierOption` + `AnalyticInverseBarrierEngine` | Reiner-Rubinstein continuous barrier under the coin numeraire (`UpOut`, `UpIn`, `DownOut`, `DownIn` + `rebate_coin`) |
| Linear & Inverse Crypto Perpetuals | `quant_models::perp::crypto_perp_price_and_greeks` | Dual-numeraire PnL (USD & coin), inverse convexity (`gamma_coin`), funding accrual |

## Example: Heston Inverse Option

```rust
use chrono::NaiveDate;
use quant_engines::HestonInverseOptionEngine;
use quant_instruments::InverseOption;
use quant_market::{CurveId, MarketContext, SpotId, VolSurfaceId};
use quant_models::heston_analytic::HestonAnalyticParams;
use quant_models::OptionKind;
use quant_curves::FlatCurve;
use quant_surfaces::FlatVol;
use pe_conventions::DayCountConvention;
use std::sync::Arc;

let d0 = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
let ctx = MarketContext::new(d0)
    .with_spot("SPOT", 60_000.0)
    .with_spot("FWD", 60_000.0)
    .with_curve("COIN", Arc::new(FlatCurve::new(0.0)))
    .with_vol_surface("VOL", Arc::new(FlatVol { sigma: 0.60 }));

let opt = InverseOption {
    kind: OptionKind::Call,
    strike: 60_000.0,
    expiry: NaiveDate::from_ymd_opt(2026, 7, 2).unwrap(),
    contract_size: 1.0,
    quantity: 1.0,
    day_count: DayCountConvention::Act365F,
    spot_id: SpotId::from("SPOT"),
    forward_id: Some(SpotId::from("FWD")),
    coin_discount_curve_id: Some(CurveId::from("COIN")),
    vol_surface_id: VolSurfaceId::from("VOL"),
};

let eng = HestonInverseOptionEngine {
    params: HestonAnalyticParams { v0: 0.36, kappa: 2.0, theta: 0.36, sigma_v: 0.5, rho: -0.4 },
};
let res = eng.price(&opt, &ctx)?; // res.npv is in BTC
```
