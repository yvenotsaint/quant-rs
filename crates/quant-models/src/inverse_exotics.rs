//! Coin-margined, coin-settled crypto exotic option pricing:
//! - [`inverse_american_option`]: binomial lattice in coin numeraire (`max(1 - K/S, 0)` / `max(K/S - 1, 0)`)
//! - [`inverse_barrier_option`]: exact change-of-numeraire Reiner-Rubinstein continuous barrier in coin units
//! - [`inverse_digital_option`]: coin-settled cash/coin-or-nothing digital option
//! - [`dual_currency_note_coin`]: crypto Dual-Currency Investment (DCI) structured note valuation

use crate::barrier_full::{barrier_price_with_rebate, BarrierOption as FullBarrierOption, BarrierType as FullBarrierType};
use crate::{norm_cdf, ModelError, OptionKind};

/// Coin-margined American option via CRR binomial lattice in the coin risk-neutral measure.
///
/// Payoff in base coin per unit notional:
/// - Call: `max(1 - K / S, 0)`
/// - Put: `max(K / S - 1, 0)`
///
/// Under the coin risk-neutral measure, `Y = 1 / S` is a martingale around `1 / F` when `r_coin = 0`,
/// so `S` has coin-measure drift `+sigma^2` relative to the forward `F`.
#[allow(clippy::too_many_arguments)]
pub fn inverse_american_option(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    r_coin: f64,
    sigma: f64,
    t: f64,
    steps: usize,
) -> Result<f64, ModelError> {
    if forward <= 0.0 || strike <= 0.0 || sigma < 0.0 || t < 0.0 {
        return Err(ModelError::BadInput);
    }
    let payoff_y = |y: f64| match kind {
        // Call pays max(1 - K/S, 0) = max(1 - K*Y, 0) = K * max(1/K - Y, 0) (put on Y!)
        OptionKind::Call => (1.0 - strike * y).max(0.0),
        // Put pays max(K/S - 1, 0) = max(K*Y - 1, 0) = K * max(Y - 1/K, 0) (call on Y!)
        OptionKind::Put => (strike * y - 1.0).max(0.0),
    };
    let y0 = 1.0 / forward;
    if t == 0.0 || sigma == 0.0 {
        return Ok(payoff_y(y0));
    }

    let n = steps.max(10);
    let dt = t / n as f64;
    let u = (sigma * dt.sqrt()).exp();
    let d = 1.0 / u;
    let df = (-r_coin * dt).exp();
    // Under the coin forward measure (with `E^coin[1/S_T] = 1/F`), `Y` has zero drift (`b = 0`):
    let p = ((1.0 - d) / (u - d)).clamp(0.0, 1.0);

    let mut vals: Vec<f64> = (0..=n)
        .map(|i| {
            let y_t = y0 * u.powi(i as i32) * d.powi((n - i) as i32);
            payoff_y(y_t)
        })
        .collect();

    for j in (0..n).rev() {
        for i in 0..=j {
            let cont = df * (p * vals[i + 1] + (1.0 - p) * vals[i]);
            let y_node = y0 * u.powi(i as i32) * d.powi((j - i) as i32);
            vals[i] = cont.max(payoff_y(y_node));
        }
        vals.pop();
    }
    Ok(vals[0])
}

/// Exact closed-form coin-margined continuous single-barrier option in base-coin units.
///
/// Uses the exact change-of-numeraire `Y = 1 / S`:
/// - `S` crossing upper barrier `H` <=> `Y` crossing lower barrier `1 / H` (`Up` <-> `Down`)
/// - Inverse Call `max(1 - K/S, 0) = K * max(1/K - Y, 0)` <=> `K` units of Put on `Y`
/// - Inverse Put `max(K/S - 1, 0) = K * max(Y - 1/K, 0)` <=> `K` units of Call on `Y`
#[allow(clippy::too_many_arguments)]
pub fn inverse_barrier_option(
    kind: OptionKind,
    barrier_kind: FullBarrierType,
    forward: f64,
    strike: f64,
    barrier: f64,
    rebate_coin: f64,
    r_coin: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if forward <= 0.0 || strike <= 0.0 || barrier <= 0.0 || sigma < 0.0 || t < 0.0 {
        return Err(ModelError::BadInput);
    }
    let y0 = 1.0 / forward;
    let k_y = 1.0 / strike;
    let h_y = 1.0 / barrier;
    let y_kind = match kind {
        OptionKind::Call => OptionKind::Put,
        OptionKind::Put => OptionKind::Call,
    };
    let y_bkind = match barrier_kind {
        FullBarrierType::UpOut => FullBarrierType::DownOut,
        FullBarrierType::UpIn => FullBarrierType::DownIn,
        FullBarrierType::DownOut => FullBarrierType::UpOut,
        FullBarrierType::DownIn => FullBarrierType::UpIn,
    };
    // In coin forward measure, Y has drift b = r_coin - q_y = 0 => q_y = r_coin.
    let unit_px = barrier_price_with_rebate(
        FullBarrierOption {
            kind: y_kind,
            barrier_type: y_bkind,
            spot: y0,
            strike: k_y,
            barrier: h_y,
            r: r_coin,
            q: r_coin,
            sigma,
            t,
        },
        rebate_coin / strike,
    )?;
    Ok(strike * unit_px)
}

/// Coin-settled digital option paying `1.0` base coin at expiry if `S_T > K` (Call) or `S_T < K` (Put).
///
/// Under the coin risk-neutral measure (`Y = 1 / S`, zero drift):
/// - `P^coin(S_T > K) = P^coin(Y_T < 1/K) = N(d1)` where `d1 = [ln(F/K) + 0.5*sigma^2*T] / (sigma*sqrt(T))`.
pub fn inverse_digital_option(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    r_coin: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if forward <= 0.0 || strike <= 0.0 || sigma < 0.0 || t < 0.0 {
        return Err(ModelError::BadInput);
    }
    let df = (-r_coin * t).exp();
    if t == 0.0 || sigma == 0.0 {
        return Ok(df
            * match kind {
                OptionKind::Call => if forward > strike { 1.0 } else { 0.0 },
                OptionKind::Put => if forward < strike { 1.0 } else { 0.0 },
            });
    }
    let vol_sqrt_t = sigma * t.sqrt();
    let d1 = ((forward / strike).ln() + 0.5 * vol_sqrt_t * vol_sqrt_t) / vol_sqrt_t;
    let prob = match kind {
        OptionKind::Call => norm_cdf(d1),
        OptionKind::Put => norm_cdf(-d1),
    };
    Ok(df * prob)
}

/// Crypto Dual-Currency Investment (DCI) "Sell-High" note valuation in base-coin units:
/// Investor deposits `1.0` coin, earns `coupon_apr * T`, and sells an inverse call at `strike`
/// (if `S_T > K`, redeemed in USD at `K`, i.e., `K / S_T` coins).
///
/// Fair coin PV = `exp(-r_coin * T) * (1 + coupon_apr * T) - InverseCall_coin(F, K, r_coin, sigma, T)`.
pub fn dual_currency_note_coin(
    forward: f64,
    strike: f64,
    coupon_apr: f64,
    r_coin: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    let call_coin = crate::inverse_option::inverse_option_with_rates(
        OptionKind::Call,
        forward,
        forward,
        strike,
        r_coin,
        sigma,
        t,
        1.0,
        1.0,
    )?
    .price_coin;
    let deposit_pv = (-r_coin * t).exp() * (1.0 + coupon_apr * t);
    Ok(deposit_pv - call_coin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inverse_option::inverse_option_with_rates;

    #[test]
    fn inverse_barrier_in_plus_out_equals_inverse_vanilla() {
        for kind in [OptionKind::Call, OptionKind::Put] {
            let ko = inverse_barrier_option(
                kind,
                FullBarrierType::UpOut,
                100_000.0,
                100_000.0,
                130_000.0,
                0.0,
                0.03,
                0.60,
                0.5,
            )
            .unwrap();
            let ki = inverse_barrier_option(
                kind,
                FullBarrierType::UpIn,
                100_000.0,
                100_000.0,
                130_000.0,
                0.0,
                0.03,
                0.60,
                0.5,
            )
            .unwrap();
            let van = inverse_option_with_rates(
                kind, 100_000.0, 100_000.0, 100_000.0, 0.03, 0.60, 0.5, 1.0, 1.0,
            )
            .unwrap()
            .price_coin;
            assert!((ko + ki - van).abs() < 1e-10, "ko={ko} ki={ki} van={van}");
        }
    }

    #[test]
    fn inverse_american_ge_inverse_european() {
        let am = inverse_american_option(OptionKind::Call, 100_000.0, 100_000.0, 0.05, 0.60, 1.0, 300).unwrap();
        let eu = inverse_option_with_rates(
            OptionKind::Call, 100_000.0, 100_000.0, 100_000.0, 0.05, 0.60, 1.0, 1.0, 1.0,
        )
        .unwrap()
        .price_coin;
        assert!(am >= eu - 1e-3, "am={am} eu={eu}");
    }

    #[test]
    fn inverse_digital_call_plus_put_equals_df() {
        let c = inverse_digital_option(OptionKind::Call, 100_000.0, 105_000.0, 0.04, 0.60, 1.0).unwrap();
        let p = inverse_digital_option(OptionKind::Put, 100_000.0, 105_000.0, 0.04, 0.60, 1.0).unwrap();
        assert!((c + p - (-0.04_f64).exp()).abs() < 1e-12);
    }
}
