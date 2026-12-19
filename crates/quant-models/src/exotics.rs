//! Closed-form exotic option and CMS convexity kernels matching QuantLib:
//! - Forward-Start / Cliquet (`forward_start_option`, Rubinstein 1991 / QuantLib `ForwardVanillaEngine`)
//! - Simple Chooser (`simple_chooser_option`, Rubinstein 1991 / QuantLib `AnalyticSimpleChooserEngine`)
//! - Spread Option (`kirk_spread_option`, Kirk 1995 approximation)
//! - CMS Convexity Adjustment (`cms_convexity_adjustment_hagan`, Hagan 2003 linear swap-rate model)

use crate::{bs_option_price, norm_cdf, ModelError, OptionKind};

/// Forward-start European option (Rubinstein 1991 / QuantLib `ForwardVanillaEngine`).
///
/// At reset time `t_reset`, the strike is set to `moneyness * S(t_reset)`.
/// Option expires at `t_maturity > t_reset`.
/// Exact closed-form under Black-Scholes:
/// `V = exp(-q * t_reset) * BS(kind, spot, moneyness * spot, r, q, sigma, t_maturity - t_reset)`.
#[allow(clippy::too_many_arguments)]
pub fn forward_start_option(
    kind: OptionKind,
    spot: f64,
    moneyness: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t_reset: f64,
    t_maturity: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || moneyness <= 0.0 || t_reset < 0.0 || t_maturity < t_reset || sigma < 0.0 {
        return Err(ModelError::BadInput);
    }
    let dt = t_maturity - t_reset;
    let bs = bs_option_price(kind, spot, moneyness * spot, r, q, sigma, dt)?;
    Ok((-q * t_reset).exp() * bs)
}

/// Simple Chooser option (Rubinstein 1991 / QuantLib `AnalyticSimpleChooserEngine`).
///
/// At choosing time `t_choose` (`0 < t_choose < t_maturity`), the holder chooses whether
/// the option becomes a European Call or Put with common strike `strike` and expiry `t_maturity`.
#[allow(clippy::too_many_arguments)]
pub fn simple_chooser_option(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t_choose: f64,
    t_maturity: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 || t_choose < 0.0 || t_maturity <= 0.0 || t_choose > t_maturity
        || sigma < 0.0
    {
        return Err(ModelError::BadInput);
    }
    if t_choose == 0.0 {
        let c = bs_option_price(OptionKind::Call, spot, strike, r, q, sigma, t_maturity)?;
        let p = bs_option_price(OptionKind::Put, spot, strike, r, q, sigma, t_maturity)?;
        return Ok(c.max(p));
    }
    if sigma == 0.0 {
        let c = bs_option_price(OptionKind::Call, spot, strike, r, q, 0.0, t_maturity)?;
        let p = bs_option_price(OptionKind::Put, spot, strike, r, q, 0.0, t_maturity)?;
        return Ok(c.max(p));
    }

    let b = r - q;
    let sqrt_tm = t_maturity.sqrt();
    let sqrt_tc = t_choose.sqrt();
    let d = ((spot / strike).ln() + (b + 0.5 * sigma * sigma) * t_maturity) / (sigma * sqrt_tm);
    let y = ((spot / strike).ln() + b * t_maturity + 0.5 * sigma * sigma * t_choose)
        / (sigma * sqrt_tc);

    let df_q = (-q * t_maturity).exp();
    let df_r = (-r * t_maturity).exp();

    let price = spot * df_q * norm_cdf(d) - strike * df_r * norm_cdf(d - sigma * sqrt_tm)
        - spot * df_q * norm_cdf(-y)
        + strike * df_r * norm_cdf(-y + sigma * sqrt_tc);
    Ok(price.max(0.0))
}

/// Kirk (1995) analytical approximation for a European spread option paying
/// `max(S1 - S2 - K, 0)` (Call) or `max(K - (S1 - S2), 0)` (Put) at time `t`.
#[allow(clippy::too_many_arguments)]
pub fn kirk_spread_option(
    kind: OptionKind,
    f1: f64,
    f2: f64,
    strike: f64,
    r: f64,
    sigma1: f64,
    sigma2: f64,
    rho: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if f1 <= 0.0 || f2 <= 0.0 || f2 + strike <= 0.0 || sigma1 < 0.0 || sigma2 < 0.0
        || t < 0.0 || !(-1.0..=1.0).contains(&rho)
    {
        return Err(ModelError::BadInput);
    }
    let df = (-r * t).exp();
    if t == 0.0 {
        return Ok(match kind {
            OptionKind::Call => (f1 - f2 - strike).max(0.0),
            OptionKind::Put => (strike - (f1 - f2)).max(0.0),
        });
    }
    let weight = f2 / (f2 + strike);
    let sigma_eff = (sigma1 * sigma1
        - 2.0 * rho * sigma1 * sigma2 * weight
        + sigma2 * sigma2 * weight * weight)
        .max(0.0)
        .sqrt();
    if sigma_eff <= 0.0 {
        return Ok(df
            * match kind {
                OptionKind::Call => (f1 - f2 - strike).max(0.0),
                OptionKind::Put => (strike - (f1 - f2)).max(0.0),
            });
    }
    let f_ratio = f1 / (f2 + strike);
    let vol_sqrt_t = sigma_eff * t.sqrt();
    let d1 = (f_ratio.ln() + 0.5 * vol_sqrt_t * vol_sqrt_t) / vol_sqrt_t;
    let d2 = d1 - vol_sqrt_t;
    let price = match kind {
        OptionKind::Call => df * (f1 * norm_cdf(d1) - (f2 + strike) * norm_cdf(d2)),
        OptionKind::Put => df * ((f2 + strike) * norm_cdf(-d2) - f1 * norm_cdf(-d1)),
    };
    Ok(price.max(0.0))
}

/// Hagan (2003) analytic convexity adjustment for a Constant Maturity Swap (CMS) rate.
///
/// Given forward swap rate `fwd_swap_rate`, lognormal swap-rate volatility `sigma`,
/// fixing time `t_fixing`, payment time `t_payment`, swap tenor `swap_tenor_years`,
/// and swap payment frequency `freq` (e.g. `2` for semiannual):
/// returns `E^{T_p}[S(T_f)] - S_0` (convexity + timing adjustment in rate space).
pub fn cms_convexity_adjustment_hagan(
    fwd_swap_rate: f64,
    sigma: f64,
    t_fixing: f64,
    t_payment: f64,
    swap_tenor_years: f64,
    freq: usize,
) -> Result<f64, ModelError> {
    if fwd_swap_rate <= 0.0 || sigma < 0.0 || t_fixing <= 0.0 || swap_tenor_years <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let m = freq.max(1) as f64;
    let n = (swap_tenor_years * m).max(1.0);
    let s = fwd_swap_rate;
    let tau = 1.0 / m;

    // Annuity derivative ratio G'(S)/G(S) for flat-yield swap annuity:
    // A(S) = (1 - (1 + S/m)^(-n)) / S
    // -A'(S)/A(S) = 1/S - n*tau / ((1 + S*tau)*((1 + S*tau)^n - 1))
    let one_plus = 1.0 + s * tau;
    let pow_n = one_plus.powf(n);
    let g_ratio = 1.0 / s - (n * tau) / (one_plus * (pow_n - 1.0));

    // Standard Hagan linear-swap-rate convexity adjustment + payment-delay timing adjustment:
    let var_s = s * s * sigma * sigma * t_fixing;
    let conv_adj = var_s * g_ratio;
    let delay = (t_payment - t_fixing).max(0.0);
    let timing_adj = -var_s * delay / (1.0 + s * delay);
    Ok(conv_adj + timing_adj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooser_exceeds_max_of_call_and_put() {
        let ch = simple_chooser_option(100.0, 100.0, 0.05, 0.02, 0.20, 0.5, 1.0).unwrap();
        let c = bs_option_price(OptionKind::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
        let p = bs_option_price(OptionKind::Put, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
        assert!(ch > c.max(p), "chooser={ch} call={c} put={p}");
    }

    #[test]
    fn kirk_spread_matches_margrabe_when_strike_zero() {
        let kirk = kirk_spread_option(OptionKind::Call, 105.0, 100.0, 0.0, 0.05, 0.25, 0.20, 0.5, 1.0).unwrap();
        let margrabe = crate::margrabe::margrabe(
            105.0 * (-0.05_f64).exp(),
            100.0 * (-0.05_f64).exp(),
            0.25,
            0.20,
            0.5,
            1.0,
        )
        .unwrap();
        assert!((kirk - margrabe).abs() < 1e-10, "kirk={kirk} margrabe={margrabe}");
    }

    #[test]
    fn cms_convexity_adjustment_positive_for_unlagged_payment() {
        let adj = cms_convexity_adjustment_hagan(0.04, 0.25, 5.0, 5.0, 10.0, 2).unwrap();
        assert!(adj > 0.0 && adj < 0.01, "cms_adj={adj}");
    }
}
