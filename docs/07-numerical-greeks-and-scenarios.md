# Chapter 7: Numerical Greeks, Key-Rate DV01 & Parallel Scenarios

Because `MarketContext` is immutable (`Clone + Send + Sync`) and `BumpSpec` is a pure value, generic finite-difference Greeks and parallel stress grids work identically across **every** instrument and engine — analytic, tree, PDE, or Monte Carlo.

## Central-Difference Numerical Greeks

`compute_numerical_greeks(base, targets, cfg, pricer)` evaluates:
- **Delta & Gamma**: central spot bump \\(\pm \Delta S\\),
  \\[\Delta = \frac{V(S+\Delta S) - V(S-\Delta S)}{2\,\Delta S}, \qquad \Gamma = \frac{V(S+\Delta S) - 2V(S) + V(S-\Delta S)}{(\Delta S)^2}\\]
- **Vega**: central parallel vol bump \\(\pm \Delta\sigma\\)
- **Parallel DV01**: central \\(\pm 1\text{ bp}\\) parallel curve shift
- **Key-Rate DV01**: localized triangular or boxcar bucket shifts across `cfg.key_rate_tenors` (whose sum reconciles to parallel DV01)
- **CS01**: central \\(\pm 1\text{ bp}\\) parallel hazard-curve shift
- **Theta**: forward `TimeRoll` by `cfg.theta_days`

```rust
use quant_rs::prelude::*;

let targets = RiskTargets {
    spot: Some(SpotId::from("EQ")),
    vol_surface: Some(VolSurfaceId::from("EQ_VOL")),
    discount_curve: Some(CurveId::from("USD")),
    hazard_curve: None,
    compute_theta: true,
};

let mut cfg = NumericalGreeksConfig::default();
cfg.key_rate_tenors = vec![0.5, 1.0, 2.0, 5.0];

let greeks = compute_numerical_greeks(&ctx, &targets, &cfg, |m| {
    Ok::<f64, EngineError>(AnalyticBlackScholesEngine.price(&option, m)?.npv)
})?;
```

## Higher-Order Greeks & Parametric Smile Sensitivities

Alongside generic finite-difference Greeks, option analytics follow the **calendar-time decay** sign convention (\\(\partial / \partial t = -\partial / \partial T\\) for Theta, Charm, Veta, and Color) and support:

- **2nd-order Greeks**: `Vanna` (\\(\partial\Delta/\partial\sigma\\)), `Volga` / `Vomma` (\\(\partial\mathcal{V}/\partial\sigma\\)), `Charm` (\\(-\partial\Delta/\partial T\\)), `Veta` (\\(-\partial\mathcal{V}/\partial T\\)).
- **3rd-order & Strike (Dual) Greeks**: `Speed` (\\(\partial\Gamma/\partial S\\)), `Zomma` (\\(\partial\Gamma/\partial\sigma\\)), `Color` (\\(-\partial\Gamma/\partial T\\)), `Ultima` (\\(\partial\text{Volga}/\partial\sigma\\)), `Dual Delta` (\\(\partial V/\partial K\\)), `Dual Gamma` (\\(\partial^2 V/\partial K^2\\)).
- **Parametric Smile Surface Sensitivities (`NΔ REGA` & `NΔ SEGA`)**: For any target wing delta pillar \\(\delta \in (0, 0.5)\\) (e.g. `25Δ` with \\(\Phi^{-1}(0.75) \approx 0.6745\\), or `10Δ` with \\(\Phi^{-1}(0.90) \approx 1.2816\\)):
  - **Lognormal (BSM / Black-76 / GK / SABR)**: \\(k = \ln(K/F)\\), \\(k_\delta = \Phi^{-1}(1-\delta)\,\sigma\sqrt{T}\\), with skew bump \\(\Delta\sigma_{\text{RR},\delta}(k) = \frac{k}{2\,k_\delta}\Delta v\\) (`REGA`) and butterfly bump \\(\Delta\sigma_{\text{BF},\delta}(k) = (k/k_\delta)^2 \Delta v\\) (`SEGA`).
  - **Normal (Bachelier)**: \\(m = K - F\\), \\(m_\delta = \Phi^{-1}(1-\delta)\,\sigma_N\sqrt{T}\\), with \\(\Delta\sigma_{\text{RR},\delta}(m) = \frac{m}{2\,m_\delta}\Delta v_N\\) and \\(\Delta\sigma_{\text{BF},\delta}(m) = (m/m_\delta)^2 \Delta v_N\\).

## Deterministic Parallel Scenario Grids

Enable `quant-market/parallel` (Rayon) to evaluate arbitrary `BumpSpec` grids (such as a 5×5 Spot × Vol surface) across CPU cores while preserving exact deterministic index ordering:

```rust
let scenarios: Vec<BumpSpec> = /* Spot x Vol BumpSpec::CompositeScenario entries */;
let grid_npvs: Vec<f64> = quant_rs::market::evaluate_scenarios_seq(&ctx, &scenarios, |m| {
    Ok::<f64, EngineError>(AnalyticBlackScholesEngine.price(&option, m)?.npv)
})?;
// With `--features quant-market/parallel`, swap `evaluate_scenarios_seq` for
// `evaluate_scenarios_par` for bit-identical multi-core execution.
```

Run the complete numerical Greeks and 2D scenario grid example:

```bash
cargo run -p quant-rs --example scenario_greeks_parallel
```

## How This Differs from C++ QuantLib (`quantlibguide.com`)

In C++ QuantLib, bump-and-reprice risk requires mutating `SimpleQuote` handles, evaluating, and carefully restoring every quote in `try`/`catch` blocks — making multi-threaded scenario grids error-prone without duplicating the entire object graph per thread.

In `quant-rs`, `evaluate_scenarios_par` borrows `&MarketContext` across all Rayon worker threads simultaneously with zero locking and bit-identical results to `evaluate_scenarios_seq`.
