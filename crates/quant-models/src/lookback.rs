//! Goldman-Sosin-Gatto analytic lookback option pricing.
//!
//! Reference: Goldman, Sosin & Gatto (1979) "Path-dependent options:
//! buy at the low, sell at the high".

use crate::{norm_cdf, ModelError};

fn gsg_params(r: f64, q: f64, sigma: f64, t: f64) -> (f64, f64, f64) {
    let b = r - q;
    let sqrt_t = t.sqrt();
    let sigma_sqrt_t = sigma * sqrt_t;
    let a1 = (b / sigma + 0.5 * sigma) * sqrt_t;
    let a2 = a1 - sigma_sqrt_t;
    (b, a1, a2)
}

/// Lookback call with fixed strike: pays max(max(S) − K, 0).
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
        return Ok((spot * (-q * t).exp() - strike).max(0.0) * (-r * t).exp());
    }

    let (b, a1, a2) = gsg_params(r, q, sigma, t);
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    let e1 = ((spot / strike).ln() + (b + 0.5 * sigma2) * t) / (sigma * sqrt_t);
    let e2 = e1 - sigma * sqrt_t;

    if strike >= spot {
        let part1 = spot * df_q * norm_cdf(e1) - strike * df_r * norm_cdf(e2);
        let part2 = spot * df_q * sigma2 / (2.0 * b) * norm_cdf(-e1 + 2.0 * b / sigma * sqrt_t);
        Ok((part1 + part2).max(0.0))
    } else {
        Ok(spot * df_q * norm_cdf(a1) - strike * df_r * norm_cdf(a2)
            + spot * df_q * sigma2 / (2.0 * b) * norm_cdf(-a1))
    }
}

/// Lookback put with fixed strike: pays max(K − min(S), 0).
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
        return Ok((strike - spot * (-q * t).exp()).max(0.0) * (-r * t).exp());
    }

    let (b, a1, a2) = gsg_params(r, q, sigma, t);
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    let e1 = ((spot / strike).ln() + (b + 0.5 * sigma2) * t) / (sigma * sqrt_t);
    let e2 = e1 - sigma * sqrt_t;

    if strike <= spot {
        Ok(-spot * df_q * norm_cdf(-e1)
            + strike * df_r * norm_cdf(-e2)
            + spot * df_q * sigma2 / (2.0 * b) * norm_cdf(e1 - 2.0 * b / sigma * sqrt_t))
    } else {
        Ok(-spot * df_q * norm_cdf(-a1)
            + strike * df_r * norm_cdf(-a2)
            + spot * df_q * sigma2 / (2.0 * b) * norm_cdf(a1))
    }
}

/// Lookback call with floating strike: pays S_T − min(S).
///
/// Assumes the running minimum equals the current spot (fresh option).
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
        return Ok(spot * (1.0 - (-q * t).exp()) * (-r * t).exp());
    }

    let (b, a1, a2) = gsg_params(r, q, sigma, t);
    let sigma2 = sigma * sigma;
    let df_q = (-q * t).exp();
    let df_r = (-r * t).exp();

    Ok(spot * df_q * norm_cdf(a1) - spot * df_r * norm_cdf(a2)
        + spot * df_q * sigma2 / (2.0 * b) * norm_cdf(-a1))
}

/// Lookback put with floating strike: pays max(S) − S_T.
///
/// Assumes the running maximum equals the current spot (fresh option).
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
        return Ok(spot * ((q * t).exp() - 1.0) * (-r * t).exp());
    }

    let (b, a1, a2) = gsg_params(r, q, sigma, t);
    let sigma2 = sigma * sigma;
    let df_q = (-q * t).exp();
    let df_r = (-r * t).exp();

    Ok(-spot * df_q * norm_cdf(-a1)
        + spot * df_r * norm_cdf(-a2)
        + spot * df_q * sigma2 / (2.0 * b) * norm_cdf(a1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{black_scholes, OptionKind};

    #[test]
    fn floating_strike_call_non_negative() {
        let p = lookback_floating_strike_call(100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        assert!(p >= 0.0, "got {p}");
    }

    #[test]
    fn floating_strike_put_non_negative() {
        let p = lookback_floating_strike_put(100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        assert!(p >= 0.0, "got {p}");
    }

    #[test]
    fn lookback_ge_vanilla_for_atm() {
        let lookback = lookback_fixed_strike_call(100.0, 100.0, 0.05, 0.0, 0.2, 1.0).unwrap();
        let vanilla = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.0, 0.2, 1.0)
            .unwrap()
            .price;
        assert!(
            lookback >= vanilla - 1e-10,
            "lookback={lookback} vanilla={vanilla}"
        );
    }

    #[test]
    fn floating_call_ge_zero_intrinsic() {
        let p = lookback_floating_strike_call(100.0, 0.05, 0.0, 0.2, 1.0).unwrap();
        assert!(p >= 0.0, "got {p}");
    }
}
