//! Goldman-Sosin-Gatto (1979) / Conze-Viswanathan (1991) analytic lookback option pricing.
//!
//! Matches QuantLib's `AnalyticContinuousFloatingLookbackEngine` and
//! `AnalyticContinuousFixedLookbackEngine`, including the smooth `r == q` (`b == 0`) limit.

use crate::{norm_cdf, ModelError};

fn norm_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt()
}

/// Lookback call with floating strike: pays `S_T - min(S)`.
/// Assumes running minimum equals current spot (`M = S`, fresh option).
pub fn lookback_floating_strike_call(
    spot: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok(0.0);
    }
    if sigma <= 0.0 {
        return Ok((spot * (-q * t).exp() - spot * (-r * t).exp()).max(0.0));
    }

    let b = r - q;
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let vol_sqrt_t = sigma * sqrt_t;
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();

    let a1 = (b + 0.5 * sigma2) * t / vol_sqrt_t;
    let a2 = a1 - vol_sqrt_t;

    let refl = if b.abs() < 1e-8 {
        // L'Hopital limit as b -> 0: S * e^{-rT} * (sigma*sqrt(T)*n(a1) - 0.5*sigma^2*T*N(-a1))
        spot * df_r * (vol_sqrt_t * norm_pdf(a1) - 0.5 * sigma2 * t * norm_cdf(-a1))
    } else {
        let a3 = a1 - 2.0 * b * sqrt_t / sigma;
        spot * (sigma2 / (2.0 * b)) * (df_r * norm_cdf(-a3) - df_q * norm_cdf(-a1))
    };

    Ok((spot * df_q * norm_cdf(a1) - spot * df_r * norm_cdf(a2) + refl).max(0.0))
}

/// Lookback put with floating strike: pays `max(S) - S_T`.
/// Assumes running maximum equals current spot (`M = S`, fresh option).
pub fn lookback_floating_strike_put(
    spot: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok(0.0);
    }
    if sigma <= 0.0 {
        return Ok((spot * (-r * t).exp() - spot * (-q * t).exp()).max(0.0));
    }

    let b = r - q;
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let vol_sqrt_t = sigma * sqrt_t;
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();

    let a1 = (b + 0.5 * sigma2) * t / vol_sqrt_t;
    let a2 = a1 - vol_sqrt_t;

    let refl = if b.abs() < 1e-8 {
        spot * df_r * (vol_sqrt_t * norm_pdf(a1) + 0.5 * sigma2 * t * norm_cdf(a1))
    } else {
        let a3 = a1 - 2.0 * b * sqrt_t / sigma;
        spot * (sigma2 / (2.0 * b)) * (df_q * norm_cdf(a1) - df_r * norm_cdf(a3))
    };

    Ok((spot * df_r * norm_cdf(-a2) - spot * df_q * norm_cdf(-a1) + refl).max(0.0))
}

/// Lookback call with fixed strike: pays `max(max(S) - K, 0)`.
/// Assumes running maximum equals current spot (`M = S`, fresh option).
pub fn lookback_fixed_strike_call(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok((spot - strike).max(0.0));
    }
    if sigma <= 0.0 {
        let fwd = spot * ((r - q) * t).exp();
        return Ok((fwd.max(spot) - strike).max(0.0) * (-r * t).exp());
    }

    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();

    if strike <= spot {
        // max(max(S) - K, 0) = (S_T - K) + (max(S) - S_T)
        let fl_put = lookback_floating_strike_put(spot, r, q, sigma, t)?;
        return Ok((spot * df_q - strike * df_r + fl_put).max(0.0));
    }

    let b = r - q;
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let vol_sqrt_t = sigma * sqrt_t;
    let d1 = ((spot / strike).ln() + (b + 0.5 * sigma2) * t) / vol_sqrt_t;
    let d2 = d1 - vol_sqrt_t;

    let refl = if b.abs() < 1e-8 {
        spot * df_r
            * (vol_sqrt_t * norm_pdf(d1) + ((spot / strike).ln() + 0.5 * sigma2 * t) * norm_cdf(d1))
    } else {
        let pow_factor = (spot / strike).powf(-2.0 * b / sigma2);
        let d3 = d1 - 2.0 * b * sqrt_t / sigma;
        spot * (sigma2 / (2.0 * b)) * (df_q * norm_cdf(d1) - df_r * pow_factor * norm_cdf(d3))
    };

    Ok((spot * df_q * norm_cdf(d1) - strike * df_r * norm_cdf(d2) + refl).max(0.0))
}

/// Lookback put with fixed strike: pays `max(K - min(S), 0)`.
/// Assumes running minimum equals current spot (`M = S`, fresh option).
pub fn lookback_fixed_strike_put(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok((strike - spot).max(0.0));
    }
    if sigma <= 0.0 {
        let fwd = spot * ((r - q) * t).exp();
        return Ok((strike - fwd.min(spot)).max(0.0) * (-r * t).exp());
    }

    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();

    if strike >= spot {
        // max(K - min(S), 0) = (K - S_T) + (S_T - min(S))
        let fl_call = lookback_floating_strike_call(spot, r, q, sigma, t)?;
        return Ok((strike * df_r - spot * df_q + fl_call).max(0.0));
    }

    let b = r - q;
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let vol_sqrt_t = sigma * sqrt_t;
    let d1 = ((spot / strike).ln() + (b + 0.5 * sigma2) * t) / vol_sqrt_t;
    let d2 = d1 - vol_sqrt_t;

    let refl = if b.abs() < 1e-8 {
        spot * df_r
            * (vol_sqrt_t * norm_pdf(d1)
                - ((spot / strike).ln() + 0.5 * sigma2 * t) * norm_cdf(-d1))
    } else {
        let pow_factor = (spot / strike).powf(-2.0 * b / sigma2);
        let d3 = d1 - 2.0 * b * sqrt_t / sigma;
        spot * (sigma2 / (2.0 * b)) * (df_r * pow_factor * norm_cdf(-d3) - df_q * norm_cdf(-d1))
    };

    Ok((strike * df_r * norm_cdf(-d2) - spot * df_q * norm_cdf(-d1) + refl).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{black_scholes, OptionKind};

    #[test]
    fn r_equals_q_limit_is_finite_and_continuous() {
        let eps = 1e-6;
        let c0 = lookback_floating_strike_call(100.0, 0.03, 0.03, 0.2, 1.0).unwrap();
        let c1 = lookback_floating_strike_call(100.0, 0.03 + eps, 0.03, 0.2, 1.0).unwrap();
        assert!(c0.is_finite() && (c0 - c1).abs() < 1e-4, "c0={c0} c1={c1}");

        let p0 = lookback_floating_strike_put(100.0, 0.03, 0.03, 0.2, 1.0).unwrap();
        let p1 = lookback_floating_strike_put(100.0, 0.03 + eps, 0.03, 0.2, 1.0).unwrap();
        assert!(p0.is_finite() && (p0 - p1).abs() < 1e-4, "p0={p0} p1={p1}");

        let fc0 = lookback_fixed_strike_call(100.0, 105.0, 0.03, 0.03, 0.2, 1.0).unwrap();
        let fc1 = lookback_fixed_strike_call(100.0, 105.0, 0.03 + eps, 0.03, 0.2, 1.0).unwrap();
        assert!(fc0.is_finite() && (fc0 - fc1).abs() < 1e-4, "fc0={fc0} fc1={fc1}");

        let fp0 = lookback_fixed_strike_put(100.0, 95.0, 0.03, 0.03, 0.2, 1.0).unwrap();
        let fp1 = lookback_fixed_strike_put(100.0, 95.0, 0.03 + eps, 0.03, 0.2, 1.0).unwrap();
        assert!(fp0.is_finite() && (fp0 - fp1).abs() < 1e-4, "fp0={fp0} fp1={fp1}");
    }

    #[test]
    fn lookback_ge_vanilla() {
        let lb = lookback_fixed_strike_call(100.0, 105.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        let van = black_scholes(OptionKind::Call, 100.0, 105.0, 0.05, 0.02, 0.2, 1.0)
            .unwrap()
            .price;
        assert!(lb >= van - 1e-10, "lb={lb} van={van}");
    }
}
