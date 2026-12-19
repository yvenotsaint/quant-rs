# Chapter 13: Two-Factor Rates (G2++ / HW2F) & Monte Carlo XVA

`quant-rs` `v0.3.0` adds full two-factor Gaussian short-rate modeling (`G2pp` / 2-factor Hull-White) and a bilateral Monte Carlo XVA engine (`CVA`, `DVA`, `FCA`, `FBA`, `FVA`).

## Two-Factor Gaussian Rates (`quant_rates_models::g2pp`)

Under G2++ (Brigo & Mercurio 2006, Chapter 4):

$$r(t) = x(t) + y(t) + \varphi(t), \quad dx = -a x\,dt + \sigma\,dW_1, \quad dy = -b y\,dt + \eta\,dW_2, \quad dW_1 dW_2 = \rho\,dt$$

Key capabilities on `G2pp`:
- **`G2pp::from_hw2f(a, sigma1, b, sigma2, rho_hw)`**: exact Brigo & Mercurio Section 4.2.1 isomorphism from 2-factor Hull-White parameters.
- **`G2pp::zcb(curve, t, T, x_t, y_t)`**: exact initial-curve-fitted zero-coupon bond price ($P(0, T; 0, 0) = P^{\text{mkt}}(0, T)$ identically).
- **`G2pp::caplet_price`**: exact closed-form caplet via ZCB put duality.
- **`G2pp::swaption_price`**: Brigo & Mercurio Theorem 4.2.2 semi-analytical European swaption (1D quadrature over $x(T)$ with exact analytical integration over $y(T) \mid x(T)$).
- **`G2pp::bermudan_swaption_lsmc`**: Longstaff-Schwartz 2D Monte Carlo Bermudan swaption using a 6-term quadratic basis $[1, x, y, x^2, xy, y^2]$ and exact ZCB discounting.

## Monte Carlo XVA (`quant_risk::xva`)

Built on `quant-mc` + `quant-credit::HazardCurve`, `quant_risk::xva` computes counterparty credit exposure profiles and bilateral valuation adjustments for any netting set of simulated MtM paths:

- **Exposure Profiles (`ExposureProfile`):** `EE(t)`, `ENE(t)`, `PFE(q)` at configurable confidence (e.g. 97.5%), time-averaged `EPE`, Basel III `Effective EPE`, and `Max PFE`.
- **CSA Collateralization (`CsaConfig`):** bilateral thresholds (`threshold_pos`, `threshold_neg`), minimum transfer amount (`mta`), and `collateral_fraction`.
- **Adjustments (`XvaResult`):**
  - `cva`: bilateral survival-weighted counterparty default cost
  - `dva`: bilateral survival-weighted own-default benefit
  - `fca`, `fba`, `fva = fca - fba`: unsecured funding cost/benefit adjustments over OIS
  - `total_xva = -cva + dva - fva`

```rust
use quant_credit::HazardCurve;
use quant_curves::FlatCurve;
use quant_risk::xva::{compute_forward_xva_mc, CsaConfig, XvaConfig};

let disc = FlatCurve::new(0.04);
let hc = HazardCurve::new(vec![1.0, 5.0], vec![0.02, 0.02])?;
let cfg = XvaConfig {
    counterparty_hazard: hc.clone(),
    recovery_cpty: 0.40,
    own_hazard: Some(hc),
    recovery_own: 0.40,
    funding_spread_borrow: 0.005,
    funding_spread_lend: 0.005,
    pfe_confidence: 0.975,
    csa: Some(CsaConfig { threshold_pos: 0.0, threshold_neg: 0.0, mta: 0.0, collateral_fraction: 0.90 }),
};

let xva = compute_forward_xva_mc(true, 1_000.0, 100.0, 104.08, 0.04, 0.25, 2.0, 24, 4_000, 42, &disc, &cfg)?;
```
