# Changelog

All notable changes to `quant-rs` are documented in this file.

## [Unreleased]

### Fixed
- **`payoff-dsl`:** `ProtectedPrincipalParticipation` redeems at `max(floor, K + alpha * (perf - K))`, up to the cap. **This changes the result for notes protected below the strike.** With protection at the strike nothing changes.
  - It paid `floor + alpha * max(0, perf - K)`. A note with a 70% floor, a 100% strike and full participation paid 70% when the basket ended at 100%, and now pays 100%.
- **`quant-credit`:** `bootstrap_hazard_from_cds` returns `CreditError::BootstrapFailed` when a tenor, spread, recovery or zero rate is NaN. It used to return a hazard rate of 5.0 (500%) for that tenor.
- **`quant-credit`:** missing input gives NaN instead of a panic. No other result changes.
  - This covers a `HazardCurve` with fewer hazard rates than tenors, a defaulted name without a notional, and default times without idiosyncratic factors.
- **`quant-market`:** two panics are gone. No other result changes.
  - A `TimeRoll` past the supported date range returns `MarketError::InvalidBump`.
  - `CorrelationMatrix::get` returns `None` when `values` lacks the entry.
- **`quant-payoffs`:** `Payoff::evaluate_path` discounts `DigitalCashOrNothing`, `Autocallable`, `Basket` and `WorstOf`. **This changes their results** unless the rate is 0.
  - It ignored the rate for these four. With a rate of 10% over the path, a digital paying 100 was worth 100 and is now worth 90.48.
  - If you discount the result yourself, remove that step or pass a rate of 0.

## [v0.5.0] - 2026-12-23

A correctness release for `quant-surfaces`. `calibrate_ssvi_surface` and `calibrate_svi` give different, more accurate results for the same inputs. No public item was added, removed or changed, and the other crates have no code changes.

v0.4.0 and earlier versions have both calibration problems, although the v0.4.0 notes do not mention them.

### Results that change for the same inputs

**`calibrate_ssvi_surface`: surfaces with skew.** Affects everyone who uses it, and local vols built from its surfaces with `ssvi_to_local_vol`. The at-the-money variance came from a wrong formula, and the correlation from a raw SVI fit that often got stuck. Exact SSVI surfaces are now recovered.

Quotes at strikes 70 to 130 from an exact surface with a 20% at-the-money vol, expiries 0.5 and 1 year. The vols are for 1 year:

| True correlation | Fitted correlation, v0.4.0 | v0.5.0 | At-the-money vol, v0.4.0 | v0.5.0 |
|---:|---:|---:|---:|---:|
| 0 | 0.057 | 0.000 | 20.04% | 20.00% |
| -0.3 | -0.356 | -0.300 | 19.63% | 20.00% |
| -0.5 | -0.999 | -0.500 | 19.65% | 20.00% |
| -0.7 | -0.997 | -0.700 | 17.52% | 20.00% |
| -0.9 | -0.999 | -0.900 | 57.93% | 20.00% |

Many surfaces that failed with a false calendar arbitrage or convergence error now calibrate. Some inputs with corrupted quotes, such as a vol 50 times too large, now return an error instead of a surface.

**`calibrate_svi`: poor fits.** Affects everyone who uses it. The search often stopped early, sometimes at a flat line. It now finds the best fit, and exact SVI smiles are recovered.

Quotes at strikes 70 to 130 from an exact smile with expiry 0.05 years, `a = 0.001`, `b = 0.0335`, `rho = -0.5`, `m = 0`, `sigma = 0.1`:

| Strike | Quote | Fit, v0.4.0 | Fit, v0.5.0 |
|---:|---:|---:|---:|
| 70 | 62.30% | 40.17% | 62.30% |
| 100 | 29.51% | 40.17% | 29.51% |
| 130 | 34.69% | 40.17% | 34.69% |

- **Wing limit.** The fit now keeps `b * (1 + |rho|)` at or below 2, Lee's moment bound. Steeper wings always allow arbitrage. A smile that needs steeper wings is fitted slightly less closely than before.
- **Outside the quoted strikes.** With noisy quotes the wings can be further off than in v0.4.0, because a closer fit also follows the noise. Do not rely on a raw SVI fit far outside its quotes.
- **Time.** A fit takes about twice as long, roughly 0.2 ms.

**Invalid inputs:**
- `calibrate_svi` returns `SurfaceError::CalibrationFailed` for NaN or infinite quotes, and for strikes or forwards that are not positive. It used to return NaN parameters, or a fit that included the meaningless quote.
- `VolSurfaceForStrp` gives NaN instead of panicking when it has no SABR or SVI slices, or when a NaN time in the SSVI term structure leaves no neighbouring points.
- `check_arbitrage` and `check_arbitrage_with_forward` skip strikes that have no quote instead of panicking. The calendar check already did.

### Upgrade steps
1. **Cargo version.** If your dependency has a `version` key, set it to `"0.5"`. If you depend on a git tag alone, change the tag.
2. **Source code.** Nothing needs to change to compile.
3. **Handle new errors.** Remove unusable quotes before calling `calibrate_svi`. One bad strike now fails the whole call.
4. **Refresh stored values.** Recalibrate saved SSVI and SVI parameters, and rebuild local vols and prices that came from them. Remove any workaround for the old fits.

### Known problems, not fixed
The known problems listed under v0.4.0 all still apply.

### Internal
- `quant-surfaces` now follows the stricter coding standard that is enforced by lints. Apart from the changes above, randomised comparisons with v0.4.0 found bit-identical results.

## [v0.4.0] - 2026-12-23

A correctness release. Several prices and rates change for the same inputs, so read the next section before upgrading. No public item was added, removed or changed.

The version is 0.4.0 rather than 0.3.1 because results change and some calls now return an error. In a 0.x library that calls for a new minor version.

### Results that change for the same inputs

**`quant-curves`: log-linear snapshot curves outside their pillars.** Affects you if you read a `RateCurveForStrp::PiecewiseLogLinear` curve before its first pillar or after its last one. `rate_curve_from_snapshot` builds one for a `PIECEWISE_LOG_LINEAR` snapshot with three or more pillars. The zero rate now stays flat there, as in `PiecewiseYieldCurve`. Previously the discount factor did. Zero rates, discount factors, forward rates and parallel shifts all change outside the pillars. Nothing changes between them.

| Flat 15% curve | Time (years) | v0.3.0 | v0.4.0 |
|---|---:|---:|---:|
| Pillars at 0.25, 1 and 5 years | 0.01 | 375% | 15% |
| | 10 | 7.5% | 15% |
| Last pillar at 0.25 years | 1 | 3.75% | 15% |

**`quant-curves`: curves with a single pillar.** Affects you if you build a curve from one quote. It now applies that pillar's rate at every tenor. Previously it returned 0%, so nothing was discounted. This covers `ZeroCurve`, the bootstraps that return one, snapshot curves, `XccyBasisCurve` and `bootstrap_tenor_projection`. `PiecewiseYieldCurve` was always right.

| Built from one quote | v0.3.0 | v0.4.0 |
|---|---:|---:|
| 1-year par swap at 5% | 0% | 4.88% |
| 1-year RUONIA OIS at 15% | 0% | 13.98% |
| 3-month deposit at 15% | 0% | 14.73% |
| Snapshot with one 15% pillar | 0% | 15% |
| Hand-built `PiecewiseLogLinear` with one 15% pillar | 5% | 15% |

**`quant-engines`: `FdBlackScholesBarrierEngine`.** Affects everyone who uses this engine. It priced on a grid far too coarse because of misplaced arguments, and it ignored rebates. It now agrees with the closed form within its grid and monitoring error, and pays the rebate: at the hit for a knock-out, at expiry for a knock-in that was never hit. With the spot at or beyond the barrier, a knock-out is worth its rebate and a knock-in is worth the vanilla option. Barrier prices from `AnalyticBlackScholesEngine` are unchanged.

Strike and spot 100, rate 5%, volatility 20%, one year, default grid. The dividend yield is 0 in the first two rows and 3% in the others.

| Option | Barrier | Rebate | v0.3.0 | v0.4.0 | Closed form |
|---|---:|---:|---:|---:|---:|
| Call, up-and-out | 130 | 0 | 0.00 | 3.67 | 3.33 |
| Call, up-and-out | 130 | 5 | 0.00 | 4.69 | 4.44 |
| Call, down-and-out | 85 | 0 | 38.18 | 8.25 | 8.20 |
| Put, down-and-in | 85 | 0 | 37.80 | 5.96 | 6.03 |

A gap to the closed form remains, about 10% in the first row. The engine checks the barrier once per time step and only at grid nodes, while the closed form checks it continuously. A finer grid narrows the gap.

**`quant-math`: `bisect` and `brent` when the function gives NaN.** Affects you if your function can give NaN inside the bracket. Both now return `MathError::Domain`. They could previously return a number that is not a root. A search that used to reach a real root by luck, although part of the bracket was NaN, is now an error too. `newton` is unchanged. `PiecewiseYieldCurve::bootstrap` uses these solvers, so it no longer accepts a false root.

| `f` is -1 up to 0.3 and NaN above, bracket `[0, 1]` | v0.3.0 | v0.4.0 |
|---|---|---|
| `bisect` | `Ok(0.99999...)` | `Err(Domain)` |
| `brent` | `Ok(0.49999...)` | `Err(Domain)` |

**`payoff-dsl`: memory counters near `u32::MAX`.** Affects release builds with an extreme `memory_counter`. The count now stops at the maximum. It used to wrap around and pay a wrong coupon, and debug builds panicked.

**Invalid inputs.** Many inputs that used to panic now return an error, NaN or a value:

- **`quant-calib`:** `differential_evolution` returns `CalibError::InvalidInput` for a bound with `lo > hi` or NaN. `finite_diff_jacobian` returns `CalibError::DimensionMismatch` when the function returns fewer residuals at a bumped point.
- **`pe-conventions`:** `generate_dated_schedule` and `generate_imm_schedule` return `ConventionError::InvalidSchedule` when a date leaves the supported range.
- **`quant-pde`:** American and Heston solvers return an error where the price was NaN. Other invalid grids return an error or NaN. Interpolating past the grid gives the last grid value.
- **`quant-curves`:** `PiecewiseYieldCurve` gives NaN at a NaN time, or when a pillar lacks its discount factor.

### Upgrade steps
1. **Cargo version.** The manifests of v0.1.0 to v0.3.0 all said `0.1.0`. They now say `0.4.0`. If you depend on a git tag alone, change the tag. If your dependency also has a `version` key, set it to `"0.4"`, or Cargo will not resolve it.
2. **Source code.** Nothing needs to change to compile. No signature, type or error variant changed.
3. **Handle new errors.** `bisect` and `brent` can fail where they returned a number. `FdBlackScholesBarrierEngine` now rejects a strike, spot or barrier that is not positive and finite, and a rebate that is negative or not finite.
4. **Refresh stored values.** Recompute any saved prices, rates or test snapshots that fall under the section above. Remove any workaround for the old curve or barrier results, or the correction will be applied twice.

### Known problems, not fixed
- **`quant-curves`:** a `CUBIC_SPLINE` snapshot with unsorted tenors is accepted and then reads as 0% between its first and last tenor. Sort the tenors before building it.
- **`quant-curves`:** a hand-built or deserialized `PiecewiseLogLinear` curve with no pillars, or with fewer rates than tenors, reads as 5%. A `PiecewiseLinear` or `ZeroCurve` value built that way reads as 0%. `rate_curve_from_snapshot` never builds such a curve.
- **`quant-curves`:** `with_parallel_shift_bps` turns a cubic, monotone convex or Nelson-Siegel-Svensson curve into a linear one with fixed pillars from 0.25 to 20 years, so its shape changes slightly as well as its level.
- **`quant-engines`, `quant-pde`:** American finite-difference prices with a NaN or infinite volatility, or a NaN rate, return the exercise value instead of an error.
- **`quant-credit`:** the CDS bootstrap has its own root search, which can still return a false root when the function gives NaN.
- **`payoff-dsl`:** a NaN price in a path can still give an ordinary-looking payoff. A call or a put on a NaN price pays 0.
- **`quant-engines`:** on the expiry date `FdBlackScholesBarrierEngine` returns an error for an option that is still alive, while `AnalyticBlackScholesEngine` returns the payoff. The analytic engine also still accepts a negative rebate.
- **`pe-conventions`:** functions that return a plain date, such as `adjust_date` and `shift_business_days`, can still panic at the very ends of the supported date range, or with a custom calendar that is never open.
- **`quant-models`:** clippy fails with the optional `simd` feature enabled.

### Internal
- `quant-math`, `quant-calib`, `quant-curves`, `payoff-dsl`, and most of `pe-conventions` and `quant-pde`, now follow a stricter coding standard that is enforced by lints. Apart from the changes above, randomised comparisons with the previous code found bit-identical results.
- `scripts/local-ci.sh` runs the CI commands locally, together with checks that stop lint counts from rising.

### Documentation
- The README and the guide cover the features of v0.3.0, with new chapters on stochastic local volatility and exotics, inverse crypto derivatives, and two-factor rates and XVA.
- The guide describes the CNBE and CHZU calendars, the 30E/360 and ACT/ACT ICMA day counts, and more delta conventions.
- The curves chapter states how curves behave outside their pillars.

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
