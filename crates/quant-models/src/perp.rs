//! Crypto perpetual swap valuation, MTM PnL, accrued funding, and dual-numeraire Greeks.
//!
//! Supports both:
//! - **Linear** (USD/USDT/USDC-margined, e.g. OKX `BTC-USDT-SWAP`, Bybit `BTCUSDT`, Binance `BTCUSDT`):
//!   - `PnL_USD = Q · C_base · (F − F_0) + funding_accrued`
//!   - `Δ_base = Δ_USD = Q · C_base`, `Γ_coin = Γ_USD = 0`
//!   - Collateral is in USD/stablecoin, so `equity_delta_usd = Δ_USD`.
//! - **Inverse** (coin-margined, e.g. OKX `BTC-USD-SWAP`, Bybit `BTCUSD`, Binance `BTCUSD_PERP`):
//!   - `PnL_coin = Q · C_USD · (1/F_0 − 1/F) + funding_accrued`
//!   - `PnL_USD  = S · PnL_coin`
//!   - `Δ_coin   = ∂PnL_coin/∂F = +Q · C_USD / F²` (coin per $1 move in `F`)
//!   - `Δ_base   = F · Δ_coin = Q · C_USD / F` (base coins)
//!   - `Γ_coin   = ∂²PnL_coin/∂F² = −2 · Q · C_USD / F³` (non-zero negative coin convexity)
//!   - `equity_delta_usd = collateral_coin + PnL_coin + Δ_base` (for 1 BTC collateral +
//!     short `$S` inverse perp at `F = S`, `equity_delta_usd = 0`: synthetic USD!).

use serde::{Deserialize, Serialize};

use crate::ModelError;

/// Perpetual swap settlement/margin convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PerpContractKind {
    /// USD / USDT / USDC-margined linear perpetual swap.
    #[default]
    Linear,
    /// Coin-margined inverse perpetual swap (e.g. OKX `BTC-USD-SWAP`).
    Inverse,
}

/// Inputs for full perpetual swap pricing, PnL, and dual-numeraire Greeks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CryptoPerpInput {
    pub kind: PerpContractKind,
    /// Signed contract count `Q` (`> 0` long, `< 0` short).
    pub quantity: f64,
    /// Contract multiplier:
    /// - `Linear`: base coin per contract `C_base` (e.g. `0.01` BTC on OKX `BTC-USDT-SWAP`).
    /// - `Inverse`: USD face value per contract `C_USD` (e.g. `100.0` USD on OKX `BTC-USD-SWAP`).
    pub contract_size: f64,
    /// Current perpetual mark price `F` (USD per base coin).
    pub mark_price: f64,
    /// Current spot / index price `S` (USD per base coin).
    pub index_price: f64,
    /// Position average entry price `F_0` (USD per base coin). If `<= 0.0`, treated as `mark_price`.
    pub entry_price: f64,
    /// Cumulative accrued funding in settlement/margin currency (USD for `Linear`, base coin for `Inverse`).
    pub funding_accrued: f64,
    /// Margin / collateral balance held in the margin currency (USD for `Linear`, base coin for `Inverse`).
    #[serde(default)]
    pub collateral_balance: f64,
}

/// Full dual-numeraire perpetual swap valuation & risk output.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CryptoPerpAnalytics {
    pub kind: PerpContractKind,
    /// Signed USD notional (`Q · C_base · F` for linear, `Q · C_USD` for inverse).
    pub notional_usd: f64,
    /// Signed base-coin notional (`Q · C_base` for linear, `Q · C_USD / F` for inverse).
    pub notional_base: f64,
    /// Mark-to-index basis (`mark_price − index_price`).
    pub basis: f64,
    /// PnL in the contract's settlement/margin currency (including `funding_accrued`).
    pub pnl_settlement: f64,
    /// PnL expressed in base coin.
    pub pnl_coin: f64,
    /// PnL expressed in USD.
    pub pnl_usd: f64,
    /// Coin PnL delta wrt mark price `F`: `∂PnL_coin/∂F` (`+Q · C_USD / F²` for inverse; `0` for linear in USD settlement).
    pub delta_coin: f64,
    /// Base-coin equivalent hedge delta (`Q · C_base` for linear, `Q · C_USD / F` for inverse).
    pub delta_base: f64,
    /// USD PnL delta wrt spot/index `S` (holding `F/S` constant):
    /// - Linear: `Q · C_base · (F / S)` (equals `Q · C_base` when `F = S`).
    /// - Inverse: `pnl_coin + delta_base` (equals `delta_base` when freshly marked with zero funding).
    pub delta_usd: f64,
    /// Coin gamma wrt mark price `F`: `∂²PnL_coin/∂F² = −2 · Q · C_USD / F³` for inverse, `0` for linear.
    pub gamma_coin: f64,
    /// USD gamma wrt spot `S` (holding `F/S` constant): `0` for both linear and inverse perps.
    pub gamma_usd: f64,
    /// Total collateral-account USD equity delta wrt spot `S`:
    /// - Linear (USD collateral): `delta_usd`.
    /// - Inverse (coin collateral): `collateral_balance + pnl_coin + delta_base`.
    pub equity_delta_usd: f64,
    /// Total collateral-account coin equity delta wrt mark `F`: `delta_coin` for inverse, `0` for linear.
    pub equity_delta_coin: f64,
}

/// Linear perp MTM plus optional funding accrual (USD P&L).
///
/// Preserved for backwards compatibility with callers that pass `notional_base = Q · C_base`.
pub fn crypto_perp_pv(
    notional_base: f64,
    spot: f64,
    entry_price: f64,
    funding_accrued: f64,
) -> Result<f64, ModelError> {
    if !notional_base.is_finite()
        || !spot.is_finite()
        || !entry_price.is_finite()
        || !funding_accrued.is_finite()
    {
        return Err(ModelError::BadInput);
    }
    if entry_price <= 0.0 {
        return Ok(funding_accrued);
    }
    Ok(notional_base * (spot - entry_price) + funding_accrued)
}

/// Full valuation, PnL, and dual-numeraire Greeks for linear and inverse crypto perpetual swaps.
pub fn crypto_perp_price_and_greeks(
    input: &CryptoPerpInput,
) -> Result<CryptoPerpAnalytics, ModelError> {
    if !input.quantity.is_finite()
        || !input.contract_size.is_finite()
        || !input.mark_price.is_finite()
        || !input.index_price.is_finite()
        || !input.entry_price.is_finite()
        || !input.funding_accrued.is_finite()
        || !input.collateral_balance.is_finite()
        || input.contract_size <= 0.0
        || input.mark_price <= 0.0
        || input.index_price <= 0.0
    {
        return Err(ModelError::BadInput);
    }

    let f = input.mark_price;
    let s = input.index_price;
    let f0 = if input.entry_price > 0.0 {
        input.entry_price
    } else {
        f
    };
    let basis = f - s;

    match input.kind {
        PerpContractKind::Linear => {
            let notional_base = input.quantity * input.contract_size;
            let notional_usd = notional_base * f;
            let pnl_usd = notional_base * (f - f0) + input.funding_accrued;
            let pnl_coin = pnl_usd / s;
            let delta_base = notional_base;
            // Holding carry ratio g = F/S constant: d/dS [N_base * (g*S - F0) + funding] = N_base * (F/S).
            let delta_usd = notional_base * (f / s);
            Ok(CryptoPerpAnalytics {
                kind: PerpContractKind::Linear,
                notional_usd,
                notional_base,
                basis,
                pnl_settlement: pnl_usd,
                pnl_coin,
                pnl_usd,
                delta_coin: 0.0,
                delta_base,
                delta_usd,
                gamma_coin: 0.0,
                gamma_usd: 0.0,
                equity_delta_usd: delta_usd,
                equity_delta_coin: 0.0,
            })
        }
        PerpContractKind::Inverse => {
            let notional_usd = input.quantity * input.contract_size;
            let inv_f = 1.0 / f;
            let inv_f0 = 1.0 / f0;
            let notional_base = notional_usd * inv_f;
            let pnl_coin = notional_usd * (inv_f0 - inv_f) + input.funding_accrued;
            let pnl_usd = s * pnl_coin;
            let delta_coin = notional_usd * inv_f * inv_f;
            let delta_base = notional_base;
            // Holding F/S = g constant:
            //   pnl_usd(S) = S * [N_usd * (1/F0 - 1/(g*S)) + funding_coin]
            //              = S * (N_usd/F0 + funding_coin) - N_usd/g
            //   d(pnl_usd)/dS = N_usd/F0 + funding_coin = pnl_coin + N_usd/F = pnl_coin + delta_base.
            let delta_usd = pnl_coin + delta_base;
            let gamma_coin = -2.0 * notional_usd * inv_f * inv_f * inv_f;
            // Total USD equity = S * (collateral_coin + pnl_coin)
            // d(equity_usd)/dS = collateral_coin + pnl_coin + delta_base.
            let equity_delta_usd = input.collateral_balance + delta_usd;
            Ok(CryptoPerpAnalytics {
                kind: PerpContractKind::Inverse,
                notional_usd,
                notional_base,
                basis,
                pnl_settlement: pnl_coin,
                pnl_coin,
                pnl_usd,
                delta_coin,
                delta_base,
                delta_usd,
                gamma_coin,
                gamma_usd: 0.0,
                equity_delta_usd,
                equity_delta_coin: delta_coin,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_crypto_perp_pv_preserved() {
        let pv = crypto_perp_pv(2.0, 91_000.0, 90_000.0, -15.0).unwrap();
        assert!((pv - 1_985.0).abs() < 1e-12);
        let pv_no_entry = crypto_perp_pv(2.0, 91_000.0, 0.0, 12.5).unwrap();
        assert!((pv_no_entry - 12.5).abs() < 1e-12);
    }

    #[test]
    fn linear_perp_matches_okx_btc_usdt_and_fd() {
        // OKX BTC-USDT-SWAP: 100 contracts × 0.01 BTC = 1.0 BTC.
        let inp = CryptoPerpInput {
            kind: PerpContractKind::Linear,
            quantity: 100.0,
            contract_size: 0.01,
            mark_price: 90_100.0,
            index_price: 90_000.0,
            entry_price: 88_000.0,
            funding_accrued: -25.0,
            collateral_balance: 20_000.0,
        };
        let r = crypto_perp_price_and_greeks(&inp).unwrap();
        assert!((r.notional_base - 1.0).abs() < 1e-12);
        assert!((r.pnl_usd - 2_075.0).abs() < 1e-9);
        assert!((r.basis - 100.0).abs() < 1e-12);
        assert_eq!(r.gamma_coin, 0.0);

        // Central FD wrt spot S holding F/S ratio constant.
        let g = inp.mark_price / inp.index_price;
        let hs = 1.0;
        let mut up = inp;
        up.index_price += hs;
        up.mark_price = g * up.index_price;
        let mut dn = inp;
        dn.index_price -= hs;
        dn.mark_price = g * dn.index_price;
        let r_up = crypto_perp_price_and_greeks(&up).unwrap();
        let r_dn = crypto_perp_price_and_greeks(&dn).unwrap();
        let fd_delta_usd = (r_up.pnl_usd - r_dn.pnl_usd) / (2.0 * hs);
        assert!((fd_delta_usd - r.delta_usd).abs() < 1e-9);
        assert!((fd_delta_usd - r.equity_delta_usd).abs() < 1e-9);
    }

    #[test]
    fn inverse_perp_matches_okx_btc_usd_and_central_fd() {
        // OKX BTC-USD-SWAP: 900 contracts × $100 = $90,000 face.
        let inp = CryptoPerpInput {
            kind: PerpContractKind::Inverse,
            quantity: 900.0,
            contract_size: 100.0,
            mark_price: 92_000.0,
            index_price: 91_800.0,
            entry_price: 90_000.0,
            funding_accrued: 0.002,
            collateral_balance: 1.0,
        };
        let r = crypto_perp_price_and_greeks(&inp).unwrap();

        let expected_pnl_coin = 90_000.0 * (1.0 / 90_000.0 - 1.0 / 92_000.0) + 0.002;
        assert!((r.pnl_coin - expected_pnl_coin).abs() < 1e-12);
        assert!((r.pnl_usd - 91_800.0 * expected_pnl_coin).abs() < 1e-9);
        assert!(r.gamma_coin < 0.0);

        // Central FD wrt mark F for delta_coin and gamma_coin (< 1e-8).
        let h1 = 0.5;
        let mut f1_up = inp;
        f1_up.mark_price += h1;
        let mut f1_dn = inp;
        f1_dn.mark_price -= h1;
        let r1_up = crypto_perp_price_and_greeks(&f1_up).unwrap();
        let r1_dn = crypto_perp_price_and_greeks(&f1_dn).unwrap();
        let fd_delta_coin = (r1_up.pnl_coin - r1_dn.pnl_coin) / (2.0 * h1);

        let h2 = 10.0;
        let mut f2_up = inp;
        f2_up.mark_price += h2;
        let mut f2_dn = inp;
        f2_dn.mark_price -= h2;
        let r2_up = crypto_perp_price_and_greeks(&f2_up).unwrap();
        let r2_dn = crypto_perp_price_and_greeks(&f2_dn).unwrap();
        let fd_gamma_coin = (r2_up.pnl_coin - 2.0 * r.pnl_coin + r2_dn.pnl_coin) / (h2 * h2);
        assert!(
            ((fd_delta_coin - r.delta_coin) / r.delta_coin).abs() < 1e-9,
            "fd={fd_delta_coin} analytic={}",
            r.delta_coin
        );
        assert!(
            ((fd_gamma_coin - r.gamma_coin) / r.gamma_coin).abs() < 1e-8,
            "fd={fd_gamma_coin} analytic={}",
            r.gamma_coin
        );

        // Central FD wrt spot S holding F/S constant for equity_delta_usd.
        let g = inp.mark_price / inp.index_price;
        let hs = 1.0;
        let mut s_up = inp;
        s_up.index_price += hs;
        s_up.mark_price = g * s_up.index_price;
        let mut s_dn = inp;
        s_dn.index_price -= hs;
        s_dn.mark_price = g * s_dn.index_price;
        let eq_up = s_up.index_price
            * (s_up.collateral_balance + crypto_perp_price_and_greeks(&s_up).unwrap().pnl_coin);
        let eq_dn = s_dn.index_price
            * (s_dn.collateral_balance + crypto_perp_price_and_greeks(&s_dn).unwrap().pnl_coin);
        let fd_eq_delta = (eq_up - eq_dn) / (2.0 * hs);
        assert!(
            ((fd_eq_delta - r.equity_delta_usd) / r.equity_delta_usd).abs() < 1e-9,
            "fd={fd_eq_delta} analytic={}",
            r.equity_delta_usd
        );
    }

    #[test]
    fn inverse_perp_synthetic_usd_has_zero_equity_delta() {
        // 1.0 BTC collateral + short 900 contracts ($100 face = -$90,000) at F0 = F = S = 90,000.
        let inp = CryptoPerpInput {
            kind: PerpContractKind::Inverse,
            quantity: -900.0,
            contract_size: 100.0,
            mark_price: 90_000.0,
            index_price: 90_000.0,
            entry_price: 90_000.0,
            funding_accrued: 0.0,
            collateral_balance: 1.0,
        };
        let r = crypto_perp_price_and_greeks(&inp).unwrap();
        assert!(
            r.equity_delta_usd.abs() < 1e-12,
            "synthetic USD must have 0 USD equity delta, got {}",
            r.equity_delta_usd
        );
        assert!((r.delta_base + 1.0).abs() < 1e-12);
    }
}
