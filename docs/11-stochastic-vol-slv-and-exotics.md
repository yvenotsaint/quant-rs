# Chapter 11: Stochastic Volatility, Heston-SLV & Exotics

Beyond Black-Scholes, `quant-rs` provides full stochastic volatility (Heston, Bates), stochastic-local volatility (**Heston-SLV** particle method), and closed-form exotic option engines.

## Analytic Heston & Bates Jump-Diffusion

- **`AnalyticHestonEngine`**: characteristic-function Fourier integration (Albrecher et al. "little Heston trap" formulation) for European options.
- **`AnalyticBatesEngine`**: extends Heston with log-normal Merton spot jumps (`lambda`, `nu`, `delta`), capturing short-dated crash skew alongside long-dated stochastic volatility.

## Heston-SLV Particle Method (`quant_mc::heston_slv`)

Stochastic volatility alone rarely fits the entire vanilla implied-volatility surface exactly, while pure Dupire local volatility misprices forward-starting and barrier payoffs. **Heston-SLV** combines both via Gyöngy's theorem:

$$L(S, t) = \frac{\sigma_{\text{loc}}(S, t)}{\sqrt{\mathbb{E}[v_t \mid S_t = S]}}$$

`quant_mc::heston_slv` implements the Guyon & Henry-Labordère (2012) particle method with $O(N)$ Gaussian-kernel-smoothed cross-sectional binning (Silverman bandwidth) and a mixing factor `mixing_eta` $\in [0, 1]$:

```rust
use quant_mc::heston_slv::{
    price_heston_slv_european, price_heston_slv_knock_out, HestonSlvConfig, HestonSlvParams,
};
use quant_mc::local_vol::LocalVolSurface;

struct FlatLv(f64);
impl LocalVolSurface for FlatLv {
    fn local_vol(&self, _strike: f64, _expiry: f64) -> f64 { self.0 }
}

let params = HestonSlvParams {
    v0: 0.04, kappa: 2.0, theta: 0.04, sigma_v: 0.35, rho: -0.7,
    mixing_eta: 0.8, // 0.0 = pure local vol, 1.0 = full Heston-SLV
};
let cfg = HestonSlvConfig { n_particles: 12_000, n_steps: 48, n_grid: 32, seed: 42 };

let vanilla = price_heston_slv_european(&FlatLv(0.20), true, 100.0, 100.0, 0.05, 0.01, 1.0, params, cfg)?;
let ko      = price_heston_slv_knock_out(&FlatLv(0.20), true, true, 100.0, 100.0, 125.0, 0.05, 0.01, 1.0, params, cfg)?;
```

## Closed-Form Exotic Suite (`v0.2.0`)

| Instrument | Engine | Model / Reference |
|---|---|---|
| `QuantoVanillaOption` | `AnalyticQuantoEngine` | Reiner (1992) covariance-adjusted drift $r_f - q - \rho \sigma_S \sigma_{\text{FX}}$ |
| `DoubleBarrierOption` | `AnalyticDoubleBarrierEngine` | Ikeda & Kunitomo (1992) series expansion (`KnockOut` + `KnockIn` = vanilla) |
| `ForwardStartOption` | `AnalyticForwardStartEngine` | Rubinstein (1991) forward-setting strike $K = \alpha S_{t_1}$ |
| `ChooserOption` | `AnalyticChooserEngine` | Rubinstein (1991) simple chooser |
| `SpreadOption` | `KirkSpreadEngine` | Kirk (1995) two-asset spread approximation |
| `VarianceSwap` | `AnalyticVarianceSwapEngine` | Carr-Madan log-contract replication returning fair variance & `fair_vol` |
