//! Futures / forward fair value via **cost-of-carry** on the adjusted spot
//! **B = S + storage − convenience**, plus exact coin-margined **inverse**
//! futures valuation, PnL, and convexity Greeks.
//!
//! ## Compounding (default: daily 365)
//!
//! By default we **do not** use continuous compounding `e^{rT}` for the
//! financing leg. The nominal rate **r** is accrued on a **fixed number of
//! equal-length accrual steps per year** (industry-style discrete accrual):
//!
//! - **`Daily365` (default):** growth factor `g = (1 + r/365)^{365·T}` with `T` in years.
//! - **`Daily252`:** `g = (1 + r/252)^{252·T}` (business-day style).
//! - **`Continuous`:** `g = e^{rT}` (legacy / advanced setting).
//!
//! Fair quoted forward price is **`F = B · g`** (USD per base coin for both
//! linear and coin-margined inverse contracts).
//!
//! ## Greeks (same `Greeks` struct as options)
//!
//! **Linear / quanto-style index** (default): let `g` be the carry growth factor, `B = S + storage − convenience`, `F = B·g`.
//! - **`price`** = `F = B·g`
//! - **`delta`** = ∂F/∂S = `g`
//! - **`gamma` / `vega`** = 0 in this closed form
//! - **`theta`** = −∂F/∂T (T = time to expiry, calendar time passing)
//! - **`rho`** = ∂F/∂r (decimal rate, not per 1 bp)
//!
//! **Inverse (coin-margined)** (e.g. OKX `BTC-USD-YYMMDD`, Bybit `BTCUSD`):
//! The quoted forward price is still `F = B·g` (USD per coin), while coin PnL
//! for `Q` contracts of USD face value `C_USD` entered at `F_0` is hyperbolic:
//! - `PnL_coin = Q · C_USD · (1/F_0 − 1/F)`
//! - `PnL_USD  = S · PnL_coin`
//! - `Δ_coin   = ∂PnL_coin/∂F = +Q · C_USD / F²` (coin per $1 move in `F`)
//! - `Δ_base   = F · Δ_coin = Q · C_USD / F` (base-coin equivalent delta)
//! - `Γ_coin   = ∂²PnL_coin/∂F² = −2 · Q · C_USD / F³` (negative coin convexity for long)
//!
//! In [`futures_fair_value_greeks_with_kind`] for [`FuturesContractKind::Inverse`],
//! `price` is the quoted fair forward `F = B·g` and sensitivities are per `$1`
//! face notional (`Q·C_USD = 1`) of coin PnL `V_coin(S) = const − 1/F(S)`:
//! - `delta = ∂V_coin/∂S = g / F²` (equals `+1/F²` when `g = 1`)
//! - `gamma = ∂²V_coin/∂S² = −2·g² / F³` (equals `−2/F³` when `g = 1`)
//! - `rho   = ∂V_coin/∂r = (B · ∂g/∂r) / F²`
//! - `theta = −∂V_coin/∂T = −(B · ∂g/∂T) / F²`
//!
//! Discrete (`Daily*`):
//! - ∂g/∂r = `g · T / (1 + r/m)`
//! - ∂g/∂T = `g · m · ln(1 + r/m)`
//!
//! Continuous:
//! - ∂g/∂r = `T · g`
//! - ∂g/∂T = `r · g`
//!
//! ## Not modeled here
//!
//! Perp funding belongs in [`crate::perp`]; curve-based discounting is out of
//! scope for this module.

use serde::{Deserialize, Serialize};

use crate::{Greeks, ModelError};

/// How the risk-free carry accrues between spot and delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FuturesCarryCompounding {
    /// `(1 + r/365)^{365 T}`: **default** (daily accrual, calendar year).
    #[default]
    Daily365,
    /// `(1 + r/252)^{252 T}`: business-day style accrual.
    Daily252,
    /// `e^{r T}`: continuous compounding (advanced / legacy).
    Continuous,
}

/// Delivery / quoting style for cost-of-carry fair value on a spot level `S`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FuturesContractKind {
    /// Linear USD/stablecoin-margined future: `F = (S + storage − convenience) · g`.
    #[default]
    Linear,
    /// Coin-margined inverse future: quoted forward `F = (S + storage − convenience) · g`,
    /// coin payoff `PnL_coin = Q · C_USD · (1/F_0 − 1/F)` with non-zero negative coin gamma.
    Inverse,
    /// Treated like linear for this closed form (quanto adjustments belong upstream).
    Quanto,
}

/// Exact coin-margined inverse future valuation, PnL, and dual-numeraire Greeks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InverseFutureResult {
    /// Current forward / mark price `F` (USD per base coin).
    pub forward_price: f64,
    /// Signed USD face notional `Q · C_USD`.
    pub notional_usd: f64,
    /// Signed base-coin notional at current forward `Q · C_USD / F`.
    pub notional_coin: f64,
    /// Unrealized PnL in base coin: `Q · C_USD · (1/F_0 − 1/F)`.
    pub pnl_coin: f64,
    /// Unrealized PnL in USD: `S · pnl_coin`.
    pub pnl_usd: f64,
    /// Coin delta wrt forward `F`: `∂PnL_coin/∂F = +Q · C_USD / F²` (coin per $1 move in `F`).
    pub delta_coin: f64,
    /// Base-coin equivalent delta: `F · delta_coin = Q · C_USD / F` (base coins).
    pub delta_base: f64,
    /// USD-equity delta wrt spot `S` holding carry ratio `F/S` constant:
    /// `∂PnL_USD/∂S = pnl_coin + delta_base` (= `Q · C_USD / F_0`, equals `delta_base` when `F = F_0`).
    pub delta_usd: f64,
    /// Coin gamma wrt forward `F`: `∂²PnL_coin/∂F² = −2 · Q · C_USD / F³` (coin per $1² move in `F`).
    pub gamma_coin: f64,
}

/// Compute exact coin-margined inverse future valuation, PnL, and Greeks.
///
/// - `quantity`: signed contract count `Q` (`> 0` long, `< 0` short).
/// - `contract_size_usd`: USD face value per contract `C_USD` (e.g. `100.0` for OKX BTC-USD, `10.0` for ETH-USD).
/// - `entry_forward`: entry forward price `F_0` (USD per coin). If `<= 0.0`, treated as freshly marked (`F_0 = forward`).
/// - `forward`: current forward / mark price `F` (USD per coin).
/// - `spot`: current spot / index price `S` (USD per coin).
pub fn inverse_future_valuation(
    quantity: f64,
    contract_size_usd: f64,
    entry_forward: f64,
    forward: f64,
    spot: f64,
) -> Result<InverseFutureResult, ModelError> {
    if !quantity.is_finite()
        || !contract_size_usd.is_finite()
        || !entry_forward.is_finite()
        || !forward.is_finite()
        || !spot.is_finite()
        || contract_size_usd <= 0.0
        || forward <= 0.0
        || spot <= 0.0
    {
        return Err(ModelError::BadInput);
    }

    let f0 = if entry_forward > 0.0 {
        entry_forward
    } else {
        forward
    };
    let notional_usd = quantity * contract_size_usd;
    let inv_f = 1.0 / forward;
    let inv_f0 = 1.0 / f0;
    let notional_coin = notional_usd * inv_f;
    let pnl_coin = notional_usd * (inv_f0 - inv_f);
    let pnl_usd = spot * pnl_coin;
    let delta_coin = notional_usd * inv_f * inv_f;
    let delta_base = notional_coin;
    let delta_usd = pnl_coin + delta_base;
    let gamma_coin = -2.0 * notional_usd * inv_f * inv_f * inv_f;

    Ok(InverseFutureResult {
        forward_price: forward,
        notional_usd,
        notional_coin,
        pnl_coin,
        pnl_usd,
        delta_coin,
        delta_base,
        delta_usd,
        gamma_coin,
    })
}

fn periods_per_year(c: FuturesCarryCompounding) -> f64 {
    match c {
        FuturesCarryCompounding::Daily365 => 365.0,
        FuturesCarryCompounding::Daily252 => 252.0,
        FuturesCarryCompounding::Continuous => f64::NAN,
    }
}

/// Carry growth factor `g` with `T` in years. For `T == 0`, returns `1`.
pub fn carry_growth_factor(
    r: f64,
    t: f64,
    compounding: FuturesCarryCompounding,
) -> Result<f64, ModelError> {
    if t < 0.0 {
        return Err(ModelError::BadVariance);
    }
    if t == 0.0 {
        return Ok(1.0);
    }
    match compounding {
        FuturesCarryCompounding::Continuous => Ok((r * t).exp()),
        FuturesCarryCompounding::Daily365 | FuturesCarryCompounding::Daily252 => {
            let m = periods_per_year(compounding);
            let u = 1.0 + r / m;
            if u <= 0.0 {
                return Err(ModelError::BadInput);
            }
            Ok(u.powf(m * t))
        }
    }
}

/// ∂g/∂r and ∂g/∂T for the carry factor (T in years). For `T == 0`, returns zeros.
fn carry_growth_partials(
    r: f64,
    t: f64,
    compounding: FuturesCarryCompounding,
    g: f64,
) -> Result<(f64, f64), ModelError> {
    if t < 0.0 {
        return Err(ModelError::BadVariance);
    }
    if t == 0.0 {
        return Ok((0.0, 0.0));
    }
    match compounding {
        FuturesCarryCompounding::Continuous => Ok((t * g, r * g)),
        FuturesCarryCompounding::Daily365 | FuturesCarryCompounding::Daily252 => {
            let m = periods_per_year(compounding);
            let u = 1.0 + r / m;
            if u <= 0.0 {
                return Err(ModelError::BadInput);
            }
            let dg_dr = g * t / u;
            let dg_dt = g * m * u.ln();
            Ok((dg_dr, dg_dt))
        }
    }
}

/// Fair value of a futures contract.
///
/// `storage` is the cost of storing the commodity (positive), and
/// `convenience` is the convenience yield (positive benefit of holding
/// the physical).
pub fn futures_fair_value(
    spot: f64,
    r: f64,
    storage: f64,
    convenience: f64,
    t: f64,
    compounding: FuturesCarryCompounding,
) -> Result<f64, ModelError> {
    futures_fair_value_with_kind(
        spot,
        r,
        storage,
        convenience,
        t,
        compounding,
        FuturesContractKind::Linear,
    )
}

/// Fair value only, with explicit linear / inverse / quanto handling.
pub fn futures_fair_value_with_kind(
    spot: f64,
    r: f64,
    storage: f64,
    convenience: f64,
    t: f64,
    compounding: FuturesCarryCompounding,
    kind: FuturesContractKind,
) -> Result<f64, ModelError> {
    Ok(
        futures_fair_value_greeks_with_kind(spot, r, storage, convenience, t, compounding, kind)?
            .price,
    )
}

/// Fair value plus analytic sensitivities for the same cost-of-carry future.
pub fn futures_fair_value_greeks(
    spot: f64,
    r: f64,
    storage: f64,
    convenience: f64,
    t: f64,
    compounding: FuturesCarryCompounding,
) -> Result<Greeks, ModelError> {
    futures_fair_value_greeks_with_kind(
        spot,
        r,
        storage,
        convenience,
        t,
        compounding,
        FuturesContractKind::Linear,
    )
}

/// Fair value plus analytic sensitivities.
///
/// For [`FuturesContractKind::Inverse`], `price` is the quoted fair forward
/// `F = B · g` (USD/coin) and `delta`, `gamma`, `rho`, `theta` are the exact
/// coin-numeraire sensitivities of `V_coin(S, r, T) = const − 1 / F(S, r, T)`
/// per `$1` USD face notional (with non-zero negative coin gamma `−2 g² / F³`).
pub fn futures_fair_value_greeks_with_kind(
    spot: f64,
    r: f64,
    storage: f64,
    convenience: f64,
    t: f64,
    compounding: FuturesCarryCompounding,
    kind: FuturesContractKind,
) -> Result<Greeks, ModelError> {
    if !spot.is_finite() || spot <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let base = spot + storage - convenience;
    let g = carry_growth_factor(r, t, compounding)?;
    let (dg_dr, dg_dt) = carry_growth_partials(r, t, compounding, g)?;
    match kind {
        FuturesContractKind::Linear | FuturesContractKind::Quanto => {
            let price = base * g;
            let delta = g;
            let rho = base * dg_dr;
            let theta = -base * dg_dt;
            // Shifting continuous dividend yield `q` by +1 bp shifts net carry `(r - q)` by -1 bp.
            let epsilon_q = -rho * 1e-4;
            Ok(Greeks {
                price,
                delta,
                gamma: 0.0,
                vega: 0.0,
                theta,
                rho,
                epsilon_q,
                epsilon_discrete: 0.0,
            })
        }
        FuturesContractKind::Inverse => {
            if base <= 0.0 {
                return Err(ModelError::BadInput);
            }
            let forward = base * g;
            let inv_f = 1.0 / forward;
            let inv_f2 = inv_f * inv_f;
            let inv_f3 = inv_f2 * inv_f;
            // For V_coin(S, r, T) = 1/F_0 - 1/F(S, r, T) per $1 face notional:
            //   ∂V_coin/∂S     = +g / F²
            //   ∂²V_coin/∂S²   = -2 g² / F³
            //   ∂V_coin/∂r     = +(B · ∂g/∂r) / F²
            //   -∂V_coin/∂T    = -(B · ∂g/∂T) / F²
            let delta = g * inv_f2;
            let gamma = -2.0 * g * g * inv_f3;
            let rho = (base * dg_dr) * inv_f2;
            let theta = -(base * dg_dt) * inv_f2;
            let epsilon_q = -rho * 1e-4;
            Ok(Greeks {
                price: forward,
                delta,
                gamma,
                vega: 0.0,
                theta,
                rho,
                epsilon_q,
                epsilon_discrete: 0.0,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epsilon_q_matches_1bp_dividend_yield_finite_difference() {
        let spot = 100.0;
        let r = 0.14;
        let t = 0.25;
        let g = futures_fair_value_greeks_with_kind(
            spot,
            r,
            0.0,
            0.0,
            t,
            FuturesCarryCompounding::Continuous,
            FuturesContractKind::Linear,
        )
        .unwrap();
        let dq = 1e-4;
        let f_up =
            futures_fair_value(spot, r - dq, 0.0, 0.0, t, FuturesCarryCompounding::Continuous)
                .unwrap();
        let f_dn =
            futures_fair_value(spot, r + dq, 0.0, 0.0, t, FuturesCarryCompounding::Continuous)
                .unwrap();
        let fd_1bp = (f_up - f_dn) / 2.0;
        assert!(
            (g.epsilon_q - fd_1bp).abs() < 1e-8,
            "epsilon_q={} fd_1bp={}",
            g.epsilon_q,
            fd_1bp
        );
        assert!(g.epsilon_q < 0.0);
    }

    #[test]
    fn daily365_default_differs_slightly_from_continuous_one_year() {
        let spot = 100.0;
        let r = 0.05;
        let t = 1.0;
        let f_d =
            futures_fair_value(spot, r, 0.0, 0.0, t, FuturesCarryCompounding::Daily365).unwrap();
        let f_c =
            futures_fair_value(spot, r, 0.0, 0.0, t, FuturesCarryCompounding::Continuous).unwrap();
        assert!((f_c - 100.0 * (r * t).exp()).abs() < 1e-9);
        assert!(f_d > 0.0);
        assert!(
            (f_d - f_c).abs() < 5e-4,
            "daily vs cont should be close at 5% 1Y"
        );
    }

    #[test]
    fn fair_value_greeks_match_finite_diff_daily365() {
        let spot = 100.0;
        let r = 0.05;
        let t = 1.0;
        let c = FuturesCarryCompounding::Daily365;
        let g = futures_fair_value_greeks(spot, r, 0.0, 0.0, t, c).unwrap();
        let f = futures_fair_value(spot, r, 0.0, 0.0, t, c).unwrap();
        assert!((g.price - f).abs() < 1e-9);
        let h = 1e-6;
        let dr = futures_fair_value(spot, r + h, 0.0, 0.0, t, c).unwrap();
        let rho_fd = (dr - f) / h;
        assert!((g.rho - rho_fd).abs() < 2e-4);
        let dt = 1e-5;
        let ft = futures_fair_value(spot, r, 0.0, 0.0, t + dt, c).unwrap();
        let dfdt = (ft - f) / dt;
        assert!((g.theta + dfdt).abs() < 5e-3);
    }

    #[test]
    fn continuous_matches_prior_exponential_formula() {
        let f = futures_fair_value(
            100.0,
            0.05,
            0.0,
            0.0,
            1.0,
            FuturesCarryCompounding::Continuous,
        )
        .unwrap();
        let expected = 100.0 * 0.05_f64.exp();
        assert!((f - expected).abs() < 1e-10);
    }

    #[test]
    fn storage_increases_fair_value() {
        let c = FuturesCarryCompounding::Daily365;
        let f_no_storage = futures_fair_value(100.0, 0.05, 0.0, 0.0, 1.0, c).unwrap();
        let f_storage = futures_fair_value(100.0, 0.05, 2.0, 0.0, 1.0, c).unwrap();
        assert!(f_storage > f_no_storage);
    }

    #[test]
    fn convenience_decreases_fair_value() {
        let c = FuturesCarryCompounding::Daily365;
        let f_no_conv = futures_fair_value(100.0, 0.05, 0.0, 0.0, 1.0, c).unwrap();
        let f_conv = futures_fair_value(100.0, 0.05, 0.0, 3.0, 1.0, c).unwrap();
        assert!(f_conv < f_no_conv);
    }

    #[test]
    fn quanto_matches_linear_closed_form() {
        let c = FuturesCarryCompounding::Daily365;
        let lin = futures_fair_value_greeks_with_kind(
            100.0,
            0.05,
            0.5,
            0.2,
            0.5,
            c,
            FuturesContractKind::Linear,
        )
        .unwrap();
        let qnt = futures_fair_value_greeks_with_kind(
            100.0,
            0.05,
            0.5,
            0.2,
            0.5,
            c,
            FuturesContractKind::Quanto,
        )
        .unwrap();
        assert!((lin.price - qnt.price).abs() < 1e-12);
        assert!((lin.delta - qnt.delta).abs() < 1e-12);
        assert_eq!(qnt.gamma, 0.0);
    }

    #[test]
    fn inverse_fair_value_and_greeks_match_central_finite_diff() {
        let spot = 90_000.0;
        let r = 0.08;
        let t = 0.25;
        let c = FuturesCarryCompounding::Continuous;
        let g = futures_fair_value_greeks_with_kind(
            spot,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();

        // Quoted forward price is F = S * exp(r*T), NOT g/S.
        let expected_f = spot * (r * t).exp();
        assert!((g.price - expected_f).abs() < 1e-9);
        assert!(g.delta > 0.0);
        assert!(
            g.gamma < 0.0,
            "inverse future must have negative coin gamma"
        );

        // Central finite differences on coin PnL V_coin(S, r, T) = -1/F(S, r, T).
        // Optimal step sizes: h1 ~ S * eps^(1/3) for 1st deriv, h2 ~ S * eps^(1/4) for 2nd deriv.
        let h1 = 0.5;
        let f1_up = futures_fair_value_with_kind(
            spot + h1,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let f1_dn = futures_fair_value_with_kind(
            spot - h1,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let delta_fd = ((-1.0 / f1_up) - (-1.0 / f1_dn)) / (2.0 * h1);

        let h2 = 10.0;
        let f2_up = futures_fair_value_with_kind(
            spot + h2,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let f2_dn = futures_fair_value_with_kind(
            spot - h2,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let v0 = -1.0 / g.price;
        let gamma_fd = ((-1.0 / f2_up) - 2.0 * v0 + (-1.0 / f2_dn)) / (h2 * h2);

        assert!(
            ((delta_fd - g.delta) / g.delta).abs() < 1e-9,
            "delta fd={delta_fd} analytic={}",
            g.delta
        );
        // 2nd-order price FD hits IEEE-754 sqrt(eps) ~ 1.5e-8 floor; verify both price FD and delta FD.
        assert!(
            ((gamma_fd - g.gamma) / g.gamma).abs() < 5e-8,
            "gamma fd={gamma_fd} analytic={}",
            g.gamma
        );
        let g_up = futures_fair_value_greeks_with_kind(
            spot + h1,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let g_dn = futures_fair_value_greeks_with_kind(
            spot - h1,
            r,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let gamma_from_delta_fd = (g_up.delta - g_dn.delta) / (2.0 * h1);
        assert!(
            ((gamma_from_delta_fd - g.gamma) / g.gamma).abs() < 1e-9,
            "gamma_from_delta fd={gamma_from_delta_fd} analytic={}",
            g.gamma
        );

        // Rho & theta FD checks.
        let hr = 1e-6;
        let fr_up = futures_fair_value_with_kind(
            spot,
            r + hr,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let fr_dn = futures_fair_value_with_kind(
            spot,
            r - hr,
            0.0,
            0.0,
            t,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let rho_fd = ((-1.0 / fr_up) - (-1.0 / fr_dn)) / (2.0 * hr);
        assert!(
            ((rho_fd - g.rho) / g.rho).abs() < 1e-8,
            "rho fd={rho_fd} analytic={}",
            g.rho
        );

        let ht = 1e-6;
        let ft_up = futures_fair_value_with_kind(
            spot,
            r,
            0.0,
            0.0,
            t + ht,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let ft_dn = futures_fair_value_with_kind(
            spot,
            r,
            0.0,
            0.0,
            t - ht,
            c,
            FuturesContractKind::Inverse,
        )
        .unwrap();
        let theta_fd = -((-1.0 / ft_up) - (-1.0 / ft_dn)) / (2.0 * ht);
        assert!(
            ((theta_fd - g.theta) / g.theta).abs() < 1e-8,
            "theta fd={theta_fd} analytic={}",
            g.theta
        );
    }

    #[test]
    fn inverse_future_position_valuation_matches_okx_btc_usd_and_fd() {
        // OKX BTC-USD inverse future: Q = 900 contracts, C_USD = $100 -> $90,000 face.
        let q = 900.0;
        let c_usd = 100.0;
        let f0 = 90_000.0;
        let f = 95_000.0;
        let s = 94_000.0;

        let res = inverse_future_valuation(q, c_usd, f0, f, s).unwrap();
        let expected_pnl_coin = q * c_usd * (1.0 / f0 - 1.0 / f);
        assert!((res.pnl_coin - expected_pnl_coin).abs() < 1e-12);
        assert!((res.pnl_usd - s * expected_pnl_coin).abs() < 1e-9);
        assert!((res.delta_base - (q * c_usd / f)).abs() < 1e-12);

        // Central FD wrt forward F for delta_coin and gamma_coin (< 1e-8 relative error).
        let h1 = 0.5;
        let up1 = inverse_future_valuation(q, c_usd, f0, f + h1, s).unwrap();
        let dn1 = inverse_future_valuation(q, c_usd, f0, f - h1, s).unwrap();
        let delta_coin_fd = (up1.pnl_coin - dn1.pnl_coin) / (2.0 * h1);

        let h2 = 10.0;
        let up2 = inverse_future_valuation(q, c_usd, f0, f + h2, s).unwrap();
        let dn2 = inverse_future_valuation(q, c_usd, f0, f - h2, s).unwrap();
        let gamma_coin_fd = (up2.pnl_coin - 2.0 * res.pnl_coin + dn2.pnl_coin) / (h2 * h2);

        assert!(
            ((delta_coin_fd - res.delta_coin) / res.delta_coin).abs() < 1e-9,
            "delta_coin fd={delta_coin_fd} analytic={}",
            res.delta_coin
        );
        assert!(
            ((gamma_coin_fd - res.gamma_coin) / res.gamma_coin).abs() < 1e-8,
            "gamma_coin fd={gamma_coin_fd} analytic={}",
            res.gamma_coin
        );

        // Central FD wrt spot S holding carry ratio F/S constant for delta_usd.
        let g_ratio = f / s;
        let hs = 1.0;
        let s_up = inverse_future_valuation(q, c_usd, f0, g_ratio * (s + hs), s + hs).unwrap();
        let s_dn = inverse_future_valuation(q, c_usd, f0, g_ratio * (s - hs), s - hs).unwrap();
        let delta_usd_fd = (s_up.pnl_usd - s_dn.pnl_usd) / (2.0 * hs);
        assert!(
            ((delta_usd_fd - res.delta_usd) / res.delta_usd).abs() < 1e-9,
            "delta_usd fd={delta_usd_fd} analytic={}",
            res.delta_usd
        );
    }
}
