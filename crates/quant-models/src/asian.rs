//! Asian option pricing via moment-matching approximations.
//!
//! Turnbull-Wakeman for arithmetic average, and closed-form for
//! geometric average.

use crate::{norm_cdf, ModelError};

fn tw_moments(spot: f64, r: f64, q: f64, sigma: f64, t_start: f64, t_end: f64) -> (f64, f64) {
    let tau = t_end - t_start;
    let b = r - q;
    let sigma2 = sigma * sigma;

    let m1 = if b.abs() < 1e-12 {
        spot
    } else {
        spot / (tau * b) * ((b * t_end).exp() - (b * t_start).exp())
    };

    let m2 = if tau.abs() < 1e-12 {
        spot * spot
    } else {
        let c = 2.0 * spot * spot / (tau * tau);
        let a = b + sigma2;
        let two_b_plus_s2 = 2.0 * b + sigma2;

        let term1 = if two_b_plus_s2.abs() < 1e-12 {
            tau
        } else {
            ((two_b_plus_s2 * t_end).exp() - (two_b_plus_s2 * t_start).exp()) / two_b_plus_s2
        };

        let term2 = if b.abs() < 1e-12 {
            tau * (a * t_start).exp()
        } else {
            (a * t_start).exp() * ((b * t_end).exp() - (b * t_start).exp()) / b
        };

        c / (a) * (term1 - term2)
    };

    (m1, m2)
}

/// Arithmetic-average Asian call via Turnbull-Wakeman moment matching.
///
/// `t_avg_start` is the time (in years) when averaging begins (0 for
/// a full-path average).
pub fn asian_arithmetic_call_turnbull_wakeman(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    t_avg_start: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok((spot - strike).max(0.0));
    }
    if t_avg_start >= t {
        return Ok((spot - strike).max(0.0) * (-r * t).exp());
    }

    let (m1, m2) = tw_moments(spot, r, q, sigma, t_avg_start, t);

    if m1 <= 0.0 || m2 <= 0.0 {
        return Ok((m1 - strike).max(0.0) * (-r * t).exp());
    }

    let sigma_a = ((m2 / (m1 * m1)).ln() / t).max(0.0).sqrt();
    let r_a = (m1 / spot).ln() / t + 0.5 * sigma_a * sigma_a;

    if sigma_a < 1e-12 {
        return Ok((m1 - strike).max(0.0) * (-r * t).exp());
    }

    let d1 = ((m1 / strike).ln() + (r_a + 0.5 * sigma_a * sigma_a) * t) / (sigma_a * t.sqrt());
    let d2 = d1 - sigma_a * t.sqrt();

    let df = (-r * t).exp();
    Ok(df * (m1 * norm_cdf(d1) - strike * norm_cdf(d2)))
}

/// Arithmetic-average Asian put via Turnbull-Wakeman moment matching.
pub fn asian_arithmetic_put_turnbull_wakeman(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    t_avg_start: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok((strike - spot).max(0.0));
    }
    if t_avg_start >= t {
        return Ok((strike - spot).max(0.0) * (-r * t).exp());
    }

    let (m1, m2) = tw_moments(spot, r, q, sigma, t_avg_start, t);

    if m1 <= 0.0 || m2 <= 0.0 {
        return Ok((strike - m1).max(0.0) * (-r * t).exp());
    }

    let sigma_a = ((m2 / (m1 * m1)).ln() / t).max(0.0).sqrt();
    let r_a = (m1 / spot).ln() / t + 0.5 * sigma_a * sigma_a;

    if sigma_a < 1e-12 {
        return Ok((strike - m1).max(0.0) * (-r * t).exp());
    }

    let d1 = ((m1 / strike).ln() + (r_a + 0.5 * sigma_a * sigma_a) * t) / (sigma_a * t.sqrt());
    let d2 = d1 - sigma_a * t.sqrt();

    let df = (-r * t).exp();
    Ok(df * (strike * norm_cdf(-d2) - m1 * norm_cdf(-d1)))
}

/// Geometric-average Asian call (closed-form).
pub fn asian_geometric_call(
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
        return Ok((spot * (-q * t / 2.0).exp() - strike).max(0.0) * (-r * t).exp());
    }

    let sigma_g = sigma / 3.0_f64.sqrt();
    let q_g = 0.5 * (r + q + sigma * sigma / 6.0);

    let d1 =
        ((spot / strike).ln() + (r - q_g + 0.5 * sigma_g * sigma_g) * t) / (sigma_g * t.sqrt());
    let d2 = d1 - sigma_g * t.sqrt();

    let df = (-r * t).exp();
    Ok(df * (spot * (-q_g * t).exp() * norm_cdf(d1) - strike * norm_cdf(d2)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{black_scholes, OptionKind};

    #[test]
    fn geometric_asian_call_non_negative() {
        let p = asian_geometric_call(100.0, 100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        assert!(p >= 0.0);
    }

    #[test]
    fn arithmetic_asian_call_non_negative() {
        let p = asian_arithmetic_call_turnbull_wakeman(100.0, 100.0, 0.05, 0.02, 0.2, 1.0, 0.0)
            .unwrap();
        assert!(p >= 0.0, "got {p}");
    }

    #[test]
    fn asian_geometric_le_vanilla() {
        let asian = asian_geometric_call(100.0, 100.0, 0.05, 0.0, 0.2, 1.0).unwrap();
        let vanilla = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.0, 0.2, 1.0)
            .unwrap()
            .price;
        assert!(asian <= vanilla + 1e-10);
    }

    #[test]
    fn arithmetic_asian_put_non_negative() {
        let p =
            asian_arithmetic_put_turnbull_wakeman(100.0, 100.0, 0.05, 0.02, 0.2, 1.0, 0.0).unwrap();
        assert!(p >= 0.0, "got {p}");
    }

    #[test]
    fn arithmetic_asian_call_le_geometric() {
        let arithmetic =
            asian_arithmetic_call_turnbull_wakeman(100.0, 100.0, 0.05, 0.02, 0.2, 1.0, 0.0)
                .unwrap();
        let geometric = asian_geometric_call(100.0, 100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        assert!(
            arithmetic >= geometric - 1e-6,
            "arithmetic={arithmetic} geometric={geometric}"
        );
    }
}
