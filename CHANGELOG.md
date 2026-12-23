# Changelog

All notable changes to `quant-rs` are documented in this file.

## [Unreleased]

### Changed
- **`quant-math`:** `bisect` and `brent` return `MathError::Domain` when the function gives NaN. They could previously return a number that was not a root.

### Fixed
- **`quant-curves`:** the `PIECEWISE_LOG_LINEAR` snapshot curve holds the zero rate flat outside its pillars, as `PiecewiseYieldCurve` does. It held the discount factor instead, so a flat 15% curve starting at 0.25 years gave 375% at 0.01 years. Rates between pillars are unchanged.
- **`quant-curves`:** a curve with a single pillar applies that pillar's rate at every tenor. It returned 0% (5% for a hand-built log-linear curve), so nothing was discounted. This also covers cross-currency basis curves and tenor projections.
- **`quant-engines`:** `FdBlackScholesBarrierEngine` priced on a grid far too coarse because of misplaced arguments. It now agrees with the closed form within its monitoring and grid error.
- **`quant-engines`:** `FdBlackScholesBarrierEngine` includes the rebate, which it ignored before, and rejects a negative one.
- **`payoff-dsl`:** a memory counter near `u32::MAX` no longer overflows. It panicked in debug builds and wrapped to a wrong coupon in release builds.
- **`quant-curves`:** `PiecewiseYieldCurve` gives NaN instead of panicking at a NaN time, or when a pillar lacks its discount factor.

## [v0.3.0] — 2026-12-20

### Added
- **Two-Factor Rates (`quant-rates-models::g2pp`):**
  - `G2pp::from_hw2f`: exact Brigo & Mercurio (2006) Section 4.2.1 isomorphism from 2-factor Hull-White into G2++.
  - `G2pp::swaption_price`: Brigo & Mercurio Theorem 4.2.2 semi-analytical European swaption pricer (1D Gaussian quadrature over $x(T)$ with exact analytical integration over $y(T) \mid x(T)$), matching QuantLib's `G2SwaptionEngine`.
  - `G2pp::bermudan_swaption_lsmc`: Longstaff-Schwartz 2D Monte Carlo Bermudan swaption pricer with 6-term quadratic polynomial basis $[1, x, y, x^2, xy, y^2]$ and exact ZCB discounting.
- **Heston Stochastic Local Volatility (`quant-mc::heston_slv`):**
  - Guyon & Henry-Labordère (2012) particle method calibrating Gyöngy leverage $L(S, t) = \sigma_{\text{loc}}(S, t) / \sqrt{\mathbb{E}[v_t \mid S_t = S]}$ on the fly via $O(N)$ Gaussian-kernel-smoothed cross-sectional binning (Silverman bandwidth).
  - Configurable `mixing_eta` $\in [0, 1]$ smoothly interpolating pure Dupire local vol (`0.0`) ↔ full Heston-SLV (`1.0`).
  - Turnkey `heston_slv_paths`, `price_heston_slv_european`, and `price_heston_slv_knock_out`.
- **Monte Carlo XVA (`quant-risk::xva`):**
  - Bilateral **CVA**, **DVA**, **FCA**, **FBA**, **FVA**, and `total_xva = -CVA + DVA - FVA` on top of `quant-mc` + `quant-credit::HazardCurve`.
  - Exposure profiles: `EE(t)`, `ENE(t)`, `PFE(q)`, time-weighted `EPE`, Basel III `Effective EPE`, and `Max PFE`.
  - Optional bilateral CSA collateralization (`CsaConfig`: thresholds, MTA, collateral fraction).
  - Turnkey `compute_xva_from_mtm_paths` and `compute_forward_xva_mc`.

## [v0.2.0] — 2026-12-19

### Added
- **Wave 6 Exotics & Credit (`quant-models`, `quant-credit`, `quant-instruments`, `quant-engines`):**
  - Bates (1996) jump-diffusion (`AnalyticBatesEngine`), Quanto options (`AnalyticQuantoEngine`), Ikeda-Kunitomo continuous Double Barrier (`AnalyticDoubleBarrierEngine`), Forward-Start (`AnalyticForwardStartEngine`), Simple Chooser (`AnalyticChooserEngine`), Kirk Spread (`KirkSpreadEngine`), Carr-Madan Variance Swap (`AnalyticVarianceSwapEngine`), Synthetic CDO (`GaussianLhpCdoEngine`), and Black-76 CDS Option (`BlackCdsOptionEngine`).
- **Wave 7 Callable/Convertible Bonds & Inverse Crypto (`quant-instruments`, `quant-engines`, `quant-models`):**
  - `CallableFixedRateBond` (`TreeCallableFixedRateBondEngine`, HW1F trinomial tree) and `ConvertibleFixedRateBond` (`TsiveriotisFernandesEngine`, split-credit CRR tree).
  - Coin-margined inverse crypto suite: `InverseOption` (`HestonInverseOptionEngine` & Inverse Black-76) and `InverseBarrierOption` (`AnalyticInverseBarrierEngine` via Reiner-Rubinstein numeraire change).
- **QuantLib C++ v1.38 Parity Oracle (`ql-parity-tests`):**
  - Expanded from 9 suites / 68 cases to **11 suites / 84 cases** covering Wave 6 exotics/credit and Wave 7 bonds/inverse crypto.

## [v0.1.0] — 2026-12-10

### Added
- Initial pure-Rust workspace (`#![forbid(unsafe_code)]`) with `pe-conventions`, `quant-math`, `quant-calib`, `quant-curves`, `quant-surfaces`, `quant-credit`, `quant-market`, `quant-models`, `quant-rates-models`, `quant-mc`, `quant-pde`, `payoff-dsl`, `quant-payoffs`, `quant-instruments`, `quant-engines`, `quant-risk`, `quant-rs`, and the 9-suite QuantLib C++ v1.38 parity oracle.
