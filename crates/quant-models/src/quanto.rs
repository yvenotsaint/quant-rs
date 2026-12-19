//! Quanto European option valuation and Greeks (Reiner 1992 / QuantLib `QuantoEngine`).
//!
//! A quanto option pays in domestic currency at a fixed conversion rate `fx_rate`
//! (domestic per foreign): `fx_rate * max(S_T - K, 0)` (call) or `fx_rate * max(K - S_T, 0)` (put),
//! where `S` is quoted in foreign currency with foreign risk-free rate `r_for`, dividend yield `q`,
//! volatility `sigma_s`, FX volatility `sigma_fx` (domestic per foreign), and correlation `rho_s_fx`.
//!
//! Under the domestic risk-neutral measure:
//! `q_eff = r_dom - r_for + q + rho_s_fx * sigma_s * sigma_fx`
//! `V_dom = fx_rate * BS(kind, spot, strike, r_dom, q_eff, sigma_s, t)`.

use serde::{Deserialize, Serialize};

use crate::{black_scholes, bs_option_price, Greeks, ModelError, OptionKind};

/// Full domestic-currency valuation and Greeks for a quanto European option.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct QuantoGreeks {
    /// Domestic-currency option value.
    pub price: f64,
    /// `∂V_dom / ∂S` (domestic currency per 1 foreign-ccy move in spot).
    pub delta: f64,
    /// `∂²V_dom / ∂S²`.
    pub gamma: f64,
    /// `∂V_dom / ∂σ_S` (includes both vol and quanto-drift `ρ·σ_FX` channels).
    pub vega: f64,
    /// `-∂V_dom / ∂T` (annualized).
    pub theta: f64,
    /// `∂V_dom / ∂r_dom` (domestic rate sensitivity).
    pub rho_dom: f64,
    /// `∂V_dom / ∂r_for` (foreign rate sensitivity).
    pub rho_for: f64,
    /// `∂V_dom / ∂q` (dividend yield sensitivity, per +1.00).
    pub q_sens: f64,
    /// `∂V_dom / ∂σ_FX` (FX volatility sensitivity).
    pub fx_vega: f64,
    /// `∂V_dom / ∂ρ_{S,FX}` (spot-FX correlation sensitivity).
    pub corr_sens: f64,
}

impl From<QuantoGreeks> for Greeks {
    fn from(q: QuantoGreeks) -> Self {
        Greeks {
            price: q.price,
            delta: q.delta,
            gamma: q.gamma,
            vega: q.vega,
            theta: q.theta,
            rho: q.rho_dom,
            epsilon_q: q.q_sens * 1e-4,
            epsilon_discrete: 0.0,
        }
    }
}

/// Price and exact/FD Greeks for a quanto European option in domestic currency.
///
/// Matches QuantLib's `QuantoEngine<VanillaOption, AnalyticEuropeanEngine>` when `fx_rate = 1.0`.
#[allow(clippy::too_many_arguments)]
pub fn quanto_black_scholes(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r_dom: f64,
    r_for: f64,
    q: f64,
    sigma_s: f64,
    sigma_fx: f64,
    rho_s_fx: f64,
    fx_rate: f64,
    t: f64,
) -> Result<QuantoGreeks, ModelError> {
    if spot <= 0.0 || strike <= 0.0 || fx_rate <= 0.0 || !fx_rate.is_finite() {
        return Err(ModelError::BadInput);
    }
    if sigma_s < 0.0 || sigma_fx < 0.0 || t < 0.0 || !(-1.0..=1.0).contains(&rho_s_fx) {
        return Err(ModelError::BadVariance);
    }

    let q_eff = r_dom - r_for + q + rho_s_fx * sigma_s * sigma_fx;
    let bs = black_scholes(kind, spot, strike, r_dom, q_eff, sigma_s, t)?;
    let price = fx_rate * bs.price;
    let delta = fx_rate * bs.delta;
    let gamma = fx_rate * bs.gamma;
    let theta = fx_rate * bs.theta;

    if t == 0.0 || sigma_s == 0.0 {
        return Ok(QuantoGreeks {
            price,
            delta,
            gamma,
            vega: 0.0,
            theta,
            rho_dom: fx_rate * bs.rho,
            rho_for: 0.0,
            q_sens: 0.0,
            fx_vega: 0.0,
            corr_sens: 0.0,
        });
    }

    // Analytic ∂BS/∂q_eff = -T * S * exp(-q_eff * T) * N(±d1) = -T * S * bs.delta
    let dbs_dq_eff = -t * spot * bs.delta;
    let q_sens = fx_rate * dbs_dq_eff;
    // q_eff = r_dom - r_for + q + rho_s_fx * sigma_s * sigma_fx
    // ∂V/∂r_dom = fx_rate * (∂BS/∂r + ∂BS/∂q_eff)
    let rho_dom = fx_rate * (bs.rho + dbs_dq_eff);
    // ∂V/∂r_for = -fx_rate * ∂BS/∂q_eff
    let rho_for = -q_sens;
    // ∂V/∂σ_S = fx_rate * (∂BS/∂σ_S + ∂BS/∂q_eff * rho_s_fx * sigma_fx)
    let vega = fx_rate * bs.vega + q_sens * rho_s_fx * sigma_fx;
    // ∂V/∂σ_FX = fx_rate * ∂BS/∂q_eff * rho_s_fx * sigma_s
    let fx_vega = q_sens * rho_s_fx * sigma_s;
    // ∂V/∂ρ = fx_rate * ∂BS/∂q_eff * sigma_s * sigma_fx
    let corr_sens = q_sens * sigma_s * sigma_fx;

    Ok(QuantoGreeks {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho_dom,
        rho_for,
        q_sens,
        fx_vega,
        corr_sens,
    })
}

/// Price-only quanto European option helper.
#[allow(clippy::too_many_arguments)]
pub fn quanto_option_price(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r_dom: f64,
    r_for: f64,
    q: f64,
    sigma_s: f64,
    sigma_fx: f64,
    rho_s_fx: f64,
    fx_rate: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 || fx_rate <= 0.0 || !fx_rate.is_finite() {
        return Err(ModelError::BadInput);
    }
    if sigma_s < 0.0 || sigma_fx < 0.0 || t < 0.0 || !(-1.0..=1.0).contains(&rho_s_fx) {
        return Err(ModelError::BadVariance);
    }
    let q_eff = r_dom - r_for + q + rho_s_fx * sigma_s * sigma_fx;
    Ok(fx_rate * bs_option_price(kind, spot, strike, r_dom, q_eff, sigma_s, t)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quanto_reduces_to_bs_when_rates_equal_and_zero_corr() {
        let q = quanto_black_scholes(
            OptionKind::Call,
            100.0,
            100.0,
            0.05,
            0.05,
            0.02,
            0.20,
            0.10,
            0.0,
            1.0,
            1.0,
        )
        .unwrap();
        let bs = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
        assert!((q.price - bs.price).abs() < 1e-12);
        assert!((q.delta - bs.delta).abs() < 1e-12);
        assert!((q.vega - bs.vega).abs() < 1e-12);
    }

    #[test]
    fn quanto_greeks_match_central_finite_differences() {
        let (s, k, rd, rf, q, ss, sfx, rho, fx, t) =
            (105.0, 100.0, 0.05, 0.03, 0.015, 0.25, 0.12, -0.40, 1.15, 1.25);
        let g = quanto_black_scholes(OptionKind::Call, s, k, rd, rf, q, ss, sfx, rho, fx, t)
            .unwrap();
        let h = 1e-5;
        let vega_fd = (quanto_option_price(OptionKind::Call, s, k, rd, rf, q, ss + h, sfx, rho, fx, t)
            .unwrap()
            - quanto_option_price(OptionKind::Call, s, k, rd, rf, q, ss - h, sfx, rho, fx, t)
                .unwrap())
            / (2.0 * h);
        let rho_d_fd = (quanto_option_price(OptionKind::Call, s, k, rd + h, rf, q, ss, sfx, rho, fx, t)
            .unwrap()
            - quanto_option_price(OptionKind::Call, s, k, rd - h, rf, q, ss, sfx, rho, fx, t)
                .unwrap())
            / (2.0 * h);
        let rho_f_fd = (quanto_option_price(OptionKind::Call, s, k, rd, rf + h, q, ss, sfx, rho, fx, t)
            .unwrap()
            - quanto_option_price(OptionKind::Call, s, k, rd, rf - h, q, ss, sfx, rho, fx, t)
                .unwrap())
            / (2.0 * h);
        let fx_vega_fd = (quanto_option_price(OptionKind::Call, s, k, rd, rf, q, ss, sfx + h, rho, fx, t)
            .unwrap()
            - quanto_option_price(OptionKind::Call, s, k, rd, rf, q, ss, sfx - h, rho, fx, t)
                .unwrap())
            / (2.0 * h);
        let corr_fd = (quanto_option_price(OptionKind::Call, s, k, rd, rf, q, ss, sfx, rho + h, fx, t)
            .unwrap()
            - quanto_option_price(OptionKind::Call, s, k, rd, rf, q, ss, sfx, rho - h, fx, t)
                .unwrap())
            / (2.0 * h);

        assert!((g.vega - vega_fd).abs() < 1e-6, "vega={} fd={}", g.vega, vega_fd);
        assert!((g.rho_dom - rho_d_fd).abs() < 1e-6, "rho_d={} fd={}", g.rho_dom, rho_d_fd);
        assert!((g.rho_for - rho_f_fd).abs() < 1e-6, "rho_f={} fd={}", g.rho_for, rho_f_fd);
        assert!((g.fx_vega - fx_vega_fd).abs() < 1e-6, "fx_vega={} fd={}", g.fx_vega, fx_vega_fd);
        assert!((g.corr_sens - corr_fd).abs() < 1e-6, "corr={} fd={}", g.corr_sens, corr_fd);
    }
}
