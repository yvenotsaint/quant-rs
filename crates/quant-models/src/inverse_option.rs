//! Coin-margined, coin-settled European option pricing, Greeks, and implied volatility.
//!
//! Follows the OKX `BTC-USD` / `ETH-USD` inverse options convention:
//! - Underlying is the expiry forward `F` (USD per base coin); spot/index is `S`.
//! - Premium is paid upfront in base coin (`r = 0` discounting in Black-76):
//!   - `v_coin = BS76(F, K, σ, T, r = 0) / F`
//!   - `V_coin = Q · C_base · v_coin`
//!   - `V_USD  = S · V_coin`
//! - Coin Put-Call Parity: `C_coin − P_coin = 1 − K / F` (per unit base coin).
//! - Coin Delta: `Δ_coin = ∂V_coin/∂F = Q · C_base · (Δ_BS76 − v_coin) / F`
//! - Premium-adjusted hedge delta (in base coins):
//!   `Δ_adj = F · Δ_coin = Q · C_base · (Δ_BS76 − v_coin)`
//! - Inverse Coin Gamma:
//!   `Γ_coin = ∂²V_coin/∂F² = Q · C_base · (Γ_BS76 / F − 2 · Δ_coin,unit / F)`
//!   (can turn **negative** for deep ITM calls because of coin-settlement convexity!).
//! - Coin Vega & Theta:
//!   `V_coin = Q · C_base · (V_BS76 / F)`, `Θ_coin = Q · C_base · (Θ_BS76 / F)`
//! - USD equivalents via spot `S` (holding `F/S` constant for `Δ_USD`, `Γ_USD`):
//!   `V_USD = S · V_coin`, `Δ_USD = Q · C_base · Δ_BS76`,
//!   `Γ_USD = Q · C_base · (F / S) · Γ_BS76`, `Vega_USD = S · Vega_coin`, `Θ_USD = S · Θ_coin`.

use serde::{Deserialize, Serialize};

use crate::{black_76, norm_cdf, norm_pdf, ModelError, OptionKind};

/// Full dual-numeraire valuation and Greeks for a coin-settled inverse option.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InverseOptionGreeks {
    /// Position value in base coin (`Q · C_base · BS76(F, K, σ, T, 0) / F`).
    pub price_coin: f64,
    /// Position value in USD (`S · price_coin`).
    pub price_usd: f64,
    /// Unadjusted Black-76 delta scaled by position (`Q · C_base · Δ_BS76`, in base coins).
    pub delta_bs76: f64,
    /// Premium-adjusted coin hedge delta (`Q · C_base · (Δ_BS76 − v_coin)`, in base coins).
    pub delta_adj: f64,
    /// Coin delta wrt forward `F` (`∂V_coin/∂F = delta_adj / F`, coin per $1 move in `F`).
    pub delta_coin: f64,
    /// USD mark delta wrt spot `S` holding `F/S` constant (`Q · C_base · Δ_BS76`).
    pub delta_usd: f64,
    /// Coin gamma wrt forward `F` (`∂²V_coin/∂F² = Q · C_base · (Γ_BS76/F − 2·Δ_coin,unit/F)`).
    pub gamma_coin: f64,
    /// USD mark gamma wrt spot `S` holding `F/S` constant (`Q · C_base · (F/S) · Γ_BS76`).
    pub gamma_usd: f64,
    /// Coin vega (`∂V_coin/∂σ = Q · C_base · V_BS76 / F`, per +1.00 = +100 vol pts).
    pub vega_coin: f64,
    /// USD vega (`S · vega_coin`, per +1.00 = +100 vol pts).
    pub vega_usd: f64,
    /// Coin theta (`−∂V_coin/∂T = Q · C_base · Θ_BS76 / F`, annualized).
    pub theta_coin: f64,
    /// USD theta (`S · theta_coin`, annualized).
    pub theta_usd: f64,
    /// Coin vanna (`∂Δ_coin/∂σ = ∂Vega_coin/∂F = −Q · C_base · n(d1) · d1 / (F · σ)`).
    pub vanna_coin: f64,
    /// Coin volga (`∂Vega_coin/∂σ = Q · C_base · n(d1) · √T · d1 · d2 / σ`).
    pub volga_coin: f64,
}

/// Price and compute exact dual-numeraire Greeks for a coin-margined, coin-settled
/// European option (OKX `BTC-USD` / `ETH-USD` convention, `r = 0`).
///
/// - `quantity`: signed contract count `Q` (`> 0` long, `< 0` short).
/// - `contract_size_base`: base coin per contract `C_base` (e.g. `0.01` BTC on OKX `BTC-USD`, `1.0` for unit).
/// - `forward`: expiry forward price `F` (USD per coin).
/// - `spot`: current spot / index price `S` (USD per coin).
/// - `strike`: strike price `K` (USD per coin).
/// - `sigma`: annualized lognormal implied volatility (e.g. `0.60` for 60%).
/// - `tenor_years`: time to expiry `T` in years.
#[allow(clippy::too_many_arguments)]
pub fn inverse_option_price_and_greeks(
    kind: OptionKind,
    quantity: f64,
    contract_size_base: f64,
    forward: f64,
    spot: f64,
    strike: f64,
    sigma: f64,
    tenor_years: f64,
) -> Result<InverseOptionGreeks, ModelError> {
    if !quantity.is_finite()
        || !contract_size_base.is_finite()
        || !forward.is_finite()
        || !spot.is_finite()
        || !strike.is_finite()
        || !sigma.is_finite()
        || !tenor_years.is_finite()
        || contract_size_base <= 0.0
        || forward <= 0.0
        || spot <= 0.0
        || strike <= 0.0
    {
        return Err(ModelError::BadInput);
    }
    if sigma < 0.0 || tenor_years < 0.0 {
        return Err(ModelError::BadVariance);
    }

    let scale = quantity * contract_size_base;
    if tenor_years == 0.0 || sigma == 0.0 {
        let (v_coin_unit, delta_bs76_unit) = match kind {
            OptionKind::Call => {
                if forward > strike {
                    (1.0 - strike / forward, 1.0)
                } else {
                    (0.0, 0.0)
                }
            }
            OptionKind::Put => {
                if strike > forward {
                    (strike / forward - 1.0, -1.0)
                } else {
                    (0.0, 0.0)
                }
            }
        };
        let delta_adj_unit = delta_bs76_unit - v_coin_unit;
        let delta_coin_unit = delta_adj_unit / forward;
        let price_coin = scale * v_coin_unit;
        return Ok(InverseOptionGreeks {
            price_coin,
            price_usd: spot * price_coin,
            delta_bs76: scale * delta_bs76_unit,
            delta_adj: scale * delta_adj_unit,
            delta_coin: scale * delta_coin_unit,
            delta_usd: scale * delta_bs76_unit,
            gamma_coin: 0.0,
            gamma_usd: 0.0,
            vega_coin: 0.0,
            vega_usd: 0.0,
            theta_coin: 0.0,
            theta_usd: 0.0,
            vanna_coin: 0.0,
            volga_coin: 0.0,
        });
    }

    let sqrt_t = tenor_years.sqrt();
    let vol_sqrt_t = sigma * sqrt_t;
    let d1 = ((forward / strike).ln() + 0.5 * sigma * sigma * tenor_years) / vol_sqrt_t;
    let d2 = d1 - vol_sqrt_t;
    let nd1_pdf = norm_pdf(d1);

    let bs = black_76(kind, forward, strike, 0.0, sigma, tenor_years)?;
    let v_coin_unit = bs.price / forward;
    let delta_bs76_unit = bs.delta;
    let delta_adj_unit = delta_bs76_unit - v_coin_unit;
    let delta_coin_unit = delta_adj_unit / forward;
    let gamma_coin_unit = (bs.gamma - 2.0 * delta_coin_unit) / forward;
    let vega_coin_unit = bs.vega / forward;
    let theta_coin_unit = bs.theta / forward;
    let vanna_coin_unit = -nd1_pdf * d1 / (forward * sigma);
    let volga_coin_unit = vega_coin_unit * d1 * d2 / sigma;

    let price_coin = scale * v_coin_unit;
    let price_usd = spot * price_coin;
    let vega_coin = scale * vega_coin_unit;
    let theta_coin = scale * theta_coin_unit;

    Ok(InverseOptionGreeks {
        price_coin,
        price_usd,
        delta_bs76: scale * delta_bs76_unit,
        delta_adj: scale * delta_adj_unit,
        delta_coin: scale * delta_coin_unit,
        delta_usd: scale * delta_bs76_unit,
        gamma_coin: scale * gamma_coin_unit,
        gamma_usd: scale * (forward / spot) * bs.gamma,
        vega_coin,
        vega_usd: spot * vega_coin,
        theta_coin,
        theta_usd: spot * theta_coin,
        vanna_coin: scale * vanna_coin_unit,
        volga_coin: scale * volga_coin_unit,
    })
}

/// Coin-margined, coin-settled European option with non-zero coin discounting rate `r_coin`
/// (e.g. staking / coin borrow yield). Collapses identically to [`inverse_option_price_and_greeks`] when `r_coin == 0.0`.
///
/// Under the coin risk-neutral measure with discount factor `df_coin = exp(-r_coin * T)`:
/// `V_coin = df_coin * V_coin(r=0)`, with exact `theta_coin` adjusted by `+r_coin * price_coin`.
#[allow(clippy::too_many_arguments)]
pub fn inverse_option_with_rates(
    kind: OptionKind,
    spot: f64,
    forward: f64,
    strike: f64,
    r_coin: f64,
    sigma: f64,
    tenor_years: f64,
    contract_size: f64,
    quantity: f64,
) -> Result<InverseOptionGreeks, ModelError> {
    let mut g = inverse_option_price_and_greeks(
        kind,
        quantity,
        contract_size,
        forward,
        spot,
        strike,
        sigma,
        tenor_years,
    )?;
    if r_coin == 0.0 || tenor_years <= 0.0 {
        return Ok(g);
    }
    let df = (-r_coin * tenor_years).exp();
    g.price_coin *= df;
    g.price_usd *= df;
    g.delta_bs76 *= df;
    g.delta_adj *= df;
    g.delta_coin *= df;
    g.delta_usd *= df;
    g.gamma_coin *= df;
    g.gamma_usd *= df;
    g.vega_coin *= df;
    g.vega_usd *= df;
    g.theta_coin = g.theta_coin * df + r_coin * g.price_coin;
    g.theta_usd = spot * g.theta_coin;
    g.vanna_coin *= df;
    g.volga_coin *= df;
    Ok(g)
}

/// Exact Black-76 option price (scalar helper avoiding extra Greek work inside Brent).
#[inline]
fn black_76_price_only(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    df: f64,
    sigma: f64,
    sqrt_t: f64,
) -> f64 {
    let vol_sqrt_t = sigma * sqrt_t;
    if vol_sqrt_t <= 0.0 {
        return df
            * match kind {
                OptionKind::Call => (forward - strike).max(0.0),
                OptionKind::Put => (strike - forward).max(0.0),
            };
    }
    let d1 = ((forward / strike).ln() + 0.5 * vol_sqrt_t * vol_sqrt_t) / vol_sqrt_t;
    let d2 = d1 - vol_sqrt_t;
    match kind {
        OptionKind::Call => df * (forward * norm_cdf(d1) - strike * norm_cdf(d2)),
        OptionKind::Put => df * (strike * norm_cdf(-d2) - forward * norm_cdf(-d1)),
    }
}

/// Solve Black-76 implied volatility using safeguarded Newton-Raphson with Brent's method fallback.
///
/// Works reliably across ATM, deep ITM, and deep OTM crypto options (vol range `[1e-6, 10.0]`).
pub fn implied_vol_black_76(
    kind: OptionKind,
    target_price: f64,
    forward: f64,
    strike: f64,
    r: f64,
    tenor_years: f64,
) -> Option<f64> {
    if !target_price.is_finite()
        || !forward.is_finite()
        || !strike.is_finite()
        || !r.is_finite()
        || !tenor_years.is_finite()
        || target_price <= 0.0
        || forward <= 0.0
        || strike <= 0.0
        || tenor_years <= 0.0
    {
        return None;
    }

    let df = (-r * tenor_years).exp();
    let sqrt_t = tenor_years.sqrt();
    let (intrinsic, upper_bound) = match kind {
        OptionKind::Call => (df * (forward - strike).max(0.0), df * forward),
        OptionKind::Put => (df * (strike - forward).max(0.0), df * strike),
    };
    if target_price <= intrinsic + 1e-14 * upper_bound || target_price >= upper_bound {
        return None;
    }

    let mut lo = 1e-6_f64;
    let mut hi = 10.0_f64;
    let f_lo = black_76_price_only(kind, forward, strike, df, lo, sqrt_t) - target_price;
    let mut f_hi = black_76_price_only(kind, forward, strike, df, hi, sqrt_t) - target_price;
    while f_hi < 0.0 && hi < 50.0 {
        hi *= 2.0;
        f_hi = black_76_price_only(kind, forward, strike, df, hi, sqrt_t) - target_price;
    }
    if f_lo > 0.0 || f_hi < 0.0 {
        return None;
    }

    // Brenner-Subrahmanyam / Manaster-Koehler initial guess, clamped inside bracket.
    let time_val = (target_price - intrinsic).max(1e-12);
    let bs_guess =
        ((2.0 * std::f64::consts::PI).sqrt() * time_val / (df * forward * sqrt_t)).clamp(0.05, 3.0);
    let mk_guess = (2.0 * (forward / strike).ln().abs() / tenor_years)
        .sqrt()
        .clamp(0.05, 3.0);
    let mut sigma = bs_guess.max(mk_guess).clamp(lo * 2.0, hi * 0.5);

    let price_tol = 1e-12 * forward.max(strike);

    // Phase 1: Safeguarded Newton-Raphson (maintains strict bracket [lo, hi]).
    for _ in 0..40 {
        let vol_sqrt_t = sigma * sqrt_t;
        let d1 = ((forward / strike).ln() + 0.5 * vol_sqrt_t * vol_sqrt_t) / vol_sqrt_t;
        let d2 = d1 - vol_sqrt_t;
        let price = match kind {
            OptionKind::Call => df * (forward * norm_cdf(d1) - strike * norm_cdf(d2)),
            OptionKind::Put => df * (strike * norm_cdf(-d2) - forward * norm_cdf(-d1)),
        };
        let diff = price - target_price;
        if diff.abs() <= price_tol || (hi - lo) <= 1e-12 {
            return Some(sigma);
        }
        if diff < 0.0 {
            lo = sigma;
        } else {
            hi = sigma;
        }
        let vega = forward * df * norm_pdf(d1) * sqrt_t;
        if vega > 1e-14 * forward {
            let next = sigma - diff / vega;
            if next > lo && next < hi {
                sigma = next;
                continue;
            }
        }
        // Vega collapsed or Newton jumped outside bracket -> switch to Brent.
        break;
    }

    // Phase 2: Brent's method on [lo, hi] (guaranteed superlinear convergence).
    brent_root(
        |s| black_76_price_only(kind, forward, strike, df, s, sqrt_t) - target_price,
        lo,
        hi,
        price_tol,
        1e-12,
        100,
    )
}

/// Exact implied volatility solver for coin-margined, coin-settled options (`r = 0`).
///
/// Converts `price_coin` (in base coins per 1 base coin notional) to USD via
/// `V_USD = price_coin · forward` and solves Black-76 (`r = 0`) using
/// safeguarded Newton-Raphson with Brent's method fallback.
pub fn implied_vol_inverse_option(
    kind: OptionKind,
    price_coin: f64,
    forward: f64,
    strike: f64,
    tenor_years: f64,
) -> Option<f64> {
    if !price_coin.is_finite() || !forward.is_finite() || price_coin <= 0.0 || forward <= 0.0 {
        return None;
    }
    let price_usd = price_coin * forward;
    implied_vol_black_76(kind, price_usd, forward, strike, 0.0, tenor_years)
}

/// Standard Brent root finder on a bracket `[a, b]` with `f(a) * f(b) <= 0`.
fn brent_root<F: Fn(f64) -> f64>(
    f: F,
    mut a: f64,
    mut b: f64,
    f_tol: f64,
    x_tol: f64,
    max_iter: usize,
) -> Option<f64> {
    let mut fa = f(a);
    let mut fb = f(b);
    if fa.abs() <= f_tol {
        return Some(a);
    }
    if fb.abs() <= f_tol {
        return Some(b);
    }
    if fa * fb > 0.0 {
        return None;
    }

    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;

    for _ in 0..max_iter {
        if fb * fc > 0.0 {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol = 2.0 * f64::EPSILON * b.abs() + 0.5 * x_tol;
        let m = 0.5 * (c - b);
        if m.abs() <= tol || fb.abs() <= f_tol {
            return Some(b);
        }
        if e.abs() >= tol && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (p, q) = if (a - c).abs() < f64::EPSILON {
                (2.0 * m * s, 1.0 - s)
            } else {
                let q1 = fa / fc;
                let r1 = fb / fc;
                (
                    s * (2.0 * m * q1 * (q1 - r1) - (b - a) * (r1 - 1.0)),
                    (q1 - 1.0) * (r1 - 1.0) * (s - 1.0),
                )
            };
            let (p, q) = if p > 0.0 { (p, -q) } else { (-p, q) };
            let min1 = 3.0 * m * q - (tol * q).abs();
            let min2 = (e * q).abs();
            if 2.0 * p < min1.min(min2) {
                e = d;
                d = p / q;
            } else {
                d = m;
                e = m;
            }
        } else {
            d = m;
            e = m;
        }
        a = b;
        fa = fb;
        if d.abs() > tol {
            b += d;
        } else {
            b += tol.copysign(m);
        }
        fb = f(b);
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coin_put_call_parity_holds_across_moneyness() {
        let forward = 90_000.0;
        let spot = 89_500.0;
        let sigma = 0.65;
        let t = 0.25;

        for strike in [65_000.0, 80_000.0, 90_000.0, 105_000.0, 130_000.0] {
            let call = inverse_option_price_and_greeks(
                OptionKind::Call,
                1.0,
                1.0,
                forward,
                spot,
                strike,
                sigma,
                t,
            )
            .unwrap();
            let put = inverse_option_price_and_greeks(
                OptionKind::Put,
                1.0,
                1.0,
                forward,
                spot,
                strike,
                sigma,
                t,
            )
            .unwrap();
            let lhs = call.price_coin - put.price_coin;
            let rhs = 1.0 - strike / forward;
            assert!(
                (lhs - rhs).abs() < 1e-12,
                "K={strike}: C_coin - P_coin = {lhs} != 1 - K/F = {rhs}"
            );
        }
    }

    #[test]
    fn analytic_greeks_match_central_finite_differences_itm_atm_otm() {
        let forward = 90_000.0;
        let spot = 89_000.0;
        let sigma = 0.60;
        let t = 0.25;
        let qty = 15.0;
        let c_base = 0.01; // OKX BTC-USD option contract multiplier

        for kind in [OptionKind::Call, OptionKind::Put] {
            for strike in [70_000.0, 90_000.0, 115_000.0] {
                let g = inverse_option_price_and_greeks(
                    kind, qty, c_base, forward, spot, strike, sigma, t,
                )
                .unwrap();

                // Forward bumps for delta_coin (h1) and gamma_coin (h2).
                let hf1 = 0.5;
                let f1_up = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward + hf1,
                    spot,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let f1_dn = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward - hf1,
                    spot,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let fd_delta_coin = (f1_up.price_coin - f1_dn.price_coin) / (2.0 * hf1);
                let fd_gamma_coin_from_delta = (f1_up.delta_coin - f1_dn.delta_coin) / (2.0 * hf1);

                let hf2 = 10.0;
                let f2_up = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward + hf2,
                    spot,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let f2_dn = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward - hf2,
                    spot,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let fd_gamma_coin =
                    (f2_up.price_coin - 2.0 * g.price_coin + f2_dn.price_coin) / (hf2 * hf2);

                assert!(
                    (fd_delta_coin - g.delta_coin).abs() <= 1e-8 * g.delta_coin.abs().max(1e-12),
                    "{kind:?} K={strike} delta_coin fd={fd_delta_coin} analytic={}",
                    g.delta_coin
                );
                assert!(
                    (fd_gamma_coin - g.gamma_coin).abs() <= 1e-7 * g.gamma_coin.abs().max(1e-14),
                    "{kind:?} K={strike} gamma_coin fd={fd_gamma_coin} analytic={}",
                    g.gamma_coin
                );
                assert!(
                    (fd_gamma_coin_from_delta - g.gamma_coin).abs()
                        <= 1e-8 * g.gamma_coin.abs().max(1e-14),
                    "{kind:?} K={strike} gamma_coin(from delta) fd={fd_gamma_coin_from_delta} analytic={}",
                    g.gamma_coin
                );
                assert!(
                    (g.delta_adj - forward * g.delta_coin).abs() < 1e-12,
                    "delta_adj must equal F * delta_coin"
                );

                // Vol bumps for vega_coin, vanna_coin, volga_coin.
                let hv = 1e-5;
                let v_up = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward,
                    spot,
                    strike,
                    sigma + hv,
                    t,
                )
                .unwrap();
                let v_dn = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward,
                    spot,
                    strike,
                    sigma - hv,
                    t,
                )
                .unwrap();
                let fd_vega_coin = (v_up.price_coin - v_dn.price_coin) / (2.0 * hv);
                let fd_vanna_coin = (v_up.delta_coin - v_dn.delta_coin) / (2.0 * hv);
                let fd_volga_coin = (v_up.vega_coin - v_dn.vega_coin) / (2.0 * hv);
                assert!(
                    (fd_vega_coin - g.vega_coin).abs() <= 1e-8 * g.vega_coin.abs().max(1e-12),
                    "{kind:?} K={strike} vega_coin fd={fd_vega_coin} analytic={}",
                    g.vega_coin
                );
                assert!(
                    (fd_vanna_coin - g.vanna_coin).abs() <= 1e-7 * g.vanna_coin.abs().max(1e-12),
                    "{kind:?} K={strike} vanna_coin fd={fd_vanna_coin} analytic={}",
                    g.vanna_coin
                );
                assert!(
                    (fd_volga_coin - g.volga_coin).abs() <= 1e-7 * g.volga_coin.abs().max(1e-12),
                    "{kind:?} K={strike} volga_coin fd={fd_volga_coin} analytic={}",
                    g.volga_coin
                );

                // Time bump for theta_coin = -dV_coin/dT.
                let ht = 1e-6;
                let t_up = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward,
                    spot,
                    strike,
                    sigma,
                    t + ht,
                )
                .unwrap();
                let t_dn = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    forward,
                    spot,
                    strike,
                    sigma,
                    t - ht,
                )
                .unwrap();
                let fd_theta_coin = -(t_up.price_coin - t_dn.price_coin) / (2.0 * ht);
                assert!(
                    (fd_theta_coin - g.theta_coin).abs() <= 1e-8 * g.theta_coin.abs().max(1e-12),
                    "{kind:?} K={strike} theta_coin fd={fd_theta_coin} analytic={}",
                    g.theta_coin
                );

                // Spot bump holding F/S ratio constant for delta_usd and gamma_usd.
                let ratio = forward / spot;
                let hs1 = 1.0;
                let s1_up = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    ratio * (spot + hs1),
                    spot + hs1,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let s1_dn = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    ratio * (spot - hs1),
                    spot - hs1,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let fd_delta_usd = (s1_up.price_usd - s1_dn.price_usd) / (2.0 * hs1);

                let hs2 = 10.0;
                let s2_up = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    ratio * (spot + hs2),
                    spot + hs2,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let s2_dn = inverse_option_price_and_greeks(
                    kind,
                    qty,
                    c_base,
                    ratio * (spot - hs2),
                    spot - hs2,
                    strike,
                    sigma,
                    t,
                )
                .unwrap();
                let fd_gamma_usd =
                    (s2_up.price_usd - 2.0 * g.price_usd + s2_dn.price_usd) / (hs2 * hs2);
                assert!(
                    (fd_delta_usd - g.delta_usd).abs() <= 1e-8 * g.delta_usd.abs().max(1e-12),
                    "{kind:?} K={strike} delta_usd fd={fd_delta_usd} analytic={}",
                    g.delta_usd
                );
                let fd_gamma_usd_from_delta = (s1_up.delta_usd - s1_dn.delta_usd) / (2.0 * hs1);
                assert!(
                    (fd_gamma_usd - g.gamma_usd).abs() <= 5e-8 * g.gamma_usd.abs().max(1e-12),
                    "{kind:?} K={strike} gamma_usd fd={fd_gamma_usd} analytic={}",
                    g.gamma_usd
                );
                assert!(
                    (fd_gamma_usd_from_delta - g.gamma_usd).abs()
                        <= 1e-9 * g.gamma_usd.abs().max(1e-12),
                    "{kind:?} K={strike} gamma_usd(from delta) fd={fd_gamma_usd_from_delta} analytic={}",
                    g.gamma_usd
                );
            }
        }
    }

    #[test]
    fn deep_itm_inverse_call_has_negative_coin_gamma() {
        // Deep ITM coin-settled call behaves like 1 - K/F, which has negative coin gamma (-2K/F^3).
        let g = inverse_option_price_and_greeks(
            OptionKind::Call,
            1.0,
            1.0,
            90_000.0,
            90_000.0,
            40_000.0,
            0.50,
            0.10,
        )
        .unwrap();
        assert!(
            g.gamma_coin < 0.0,
            "deep ITM inverse call should have negative coin gamma, got {}",
            g.gamma_coin
        );
    }

    #[test]
    fn okx_btc_usd_iv_roundtrip_and_realistic_quote() {
        // Realistic OKX BTC-USD ATM call quoted at 0.045 BTC with F = 90,000, K = 90,000, T = 30d.
        let forward = 90_000.0;
        let strike = 90_000.0;
        let t = 30.0 / 365.25;
        let price_coin = 0.045;

        let iv = implied_vol_inverse_option(OptionKind::Call, price_coin, forward, strike, t)
            .expect("IV should converge for 0.045 BTC ATM call");
        assert!(
            iv > 0.30 && iv < 0.60,
            "30d ATM BTC call at 0.045 BTC implies ~39.4% vol, got {iv}"
        );
        let repriced = inverse_option_price_and_greeks(
            OptionKind::Call,
            1.0,
            1.0,
            forward,
            forward,
            strike,
            iv,
            t,
        )
        .unwrap();
        assert!(
            (repriced.price_coin - price_coin).abs() < 1e-12,
            "repriced={} target={price_coin}",
            repriced.price_coin
        );

        // Full grid round-trip across calls/puts, deep OTM/ATM/deep ITM, low/high vols.
        for kind in [OptionKind::Call, OptionKind::Put] {
            for strike in [50_000.0, 75_000.0, 90_000.0, 110_000.0, 150_000.0] {
                for true_sigma in [0.15, 0.55, 1.25] {
                    let g = inverse_option_price_and_greeks(
                        kind, 1.0, 1.0, forward, forward, strike, true_sigma, 0.25,
                    )
                    .unwrap();
                    let intrinsic_coin = match kind {
                        OptionKind::Call => (1.0 - strike / forward).max(0.0),
                        OptionKind::Put => (strike / forward - 1.0).max(0.0),
                    };
                    if g.price_coin - intrinsic_coin <= 1e-10 {
                        continue;
                    }
                    let recovered =
                        implied_vol_inverse_option(kind, g.price_coin, forward, strike, 0.25)
                            .unwrap_or_else(|| {
                                panic!("IV failed for {kind:?} K={strike} sigma={true_sigma}")
                            });
                    assert!(
                        (recovered - true_sigma).abs() < 1e-8,
                        "{kind:?} K={strike} true={true_sigma} recovered={recovered}"
                    );
                }
            }
        }
    }
}
