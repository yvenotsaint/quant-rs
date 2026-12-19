//! Bjerksund-Stensland 2002 American option approximation.
//!
//! Reference: Bjerksund, P. and Stensland, G. (2002) "Closed Form
//! Valuation of American Options", NHH Discussion Paper.

use crate::{black_76_with_margin_style, norm_cdf, Greeks, MarginStyle, ModelError, OptionKind};

/// High-precision bivariate standard normal CDF `M(a, b; rho) = P(X <= a, Y <= b)`
/// using Genz (2004) / Drezner-Wesolowsky Gauss-Legendre quadrature (~1e-14 accuracy).
pub fn bivariate_norm_cdf(a: f64, b: f64, rho: f64) -> f64 {
    let r = rho.clamp(-1.0, 1.0);
    if r.abs() < 1e-15 {
        return norm_cdf(a) * norm_cdf(b);
    }
    if r >= 1.0 - 1e-15 {
        return norm_cdf(a.min(b));
    }
    if r <= -1.0 + 1e-15 {
        return (norm_cdf(a) + norm_cdf(b) - 1.0).max(0.0);
    }

    // Standard 10-point Gauss-Legendre on [-1, 1] (5 positive nodes + mirror)
    const GL_X: [f64; 5] = [
        0.14887433898163122,
        0.4333953941292472,
        0.6794095682990244,
        0.8650633666889845,
        0.9739065285171717,
    ];
    const GL_W: [f64; 5] = [
        0.29552422471475287,
        0.26926671930999635,
        0.21908636251598204,
        0.1494513491505806,
        0.06667134430868814,
    ];

    let h = -a;
    let k = -b;
    let hk = h * k;
    let mut bvn = 0.0;

    if r.abs() < 0.925 {
        let hs = (h * h + k * k) * 0.5;
        let asr = r.asin();
        for i in 0..5 {
            for &sign in &[-1.0_f64, 1.0_f64] {
                let sn = (asr * (sign * GL_X[i] + 1.0) * 0.5).sin();
                bvn += GL_W[i] * ((sn * hk - hs) / (1.0 - sn * sn)).exp();
            }
        }
        bvn = bvn * asr / (4.0 * std::f64::consts::PI) + norm_cdf(-h) * norm_cdf(-k);
    } else {
        let mut r_eff = r;
        let mut k_eff = k;
        let mut hk_eff = hk;
        if r_eff < 0.0 {
            k_eff = -k_eff;
            hk_eff = -hk_eff;
            r_eff = -r_eff;
        }
        let ass = (1.0 - r_eff) * (1.0 + r_eff);
        let a_s = ass.sqrt();
        let bs = (h - k_eff) * (h - k_eff);
        let c = (4.0 - hk_eff) / 8.0;
        let d = (12.0 - hk_eff) / 16.0;
        let asr = -(bs / ass + hk_eff) * 0.5;
        if asr > -100.0 {
            bvn = a_s
                * asr.exp()
                * (1.0 - c * (bs - ass) * (1.0 - d * bs / 5.0) / 3.0 + c * d * ass * ass / 5.0);
        }
        if -hk_eff < 100.0 {
            let b_s = bs.sqrt();
            bvn -= (-hk_eff * 0.5).exp()
                * (2.0 * std::f64::consts::PI).sqrt()
                * norm_cdf(-b_s / a_s)
                * b_s
                * (1.0 - c * bs * (1.0 - d * bs / 5.0) / 3.0);
        }
        let half_a = a_s * 0.5;
        for i in 0..5 {
            for &sign in &[-1.0_f64, 1.0_f64] {
                let xs = (half_a * (sign * GL_X[i] + 1.0)).powi(2);
                let rs = (1.0 - xs).sqrt();
                let asr2 = -(bs / xs + hk_eff) * 0.5;
                if asr2 > -100.0 {
                    bvn += half_a
                        * GL_W[i]
                        * asr2.exp()
                        * ((-hk_eff * (1.0 - rs) / (2.0 * (1.0 + rs))).exp() / rs
                            - (1.0 + c * xs * (1.0 + d * xs)));
                }
            }
        }
        bvn = -bvn / (2.0 * std::f64::consts::PI);
        if r > 0.0 {
            bvn += norm_cdf(-h.max(k_eff));
        } else {
            bvn = -bvn;
            if k_eff > h {
                bvn += norm_cdf(k_eff) - norm_cdf(h);
            }
        }
    }
    bvn.clamp(0.0, 1.0)
}

/// Bjerksund-Stensland 2002 approximation for the price of an American
/// equity option with continuous dividend yield.
pub fn bjerksund_stensland_2002(
    kind: OptionKind,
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
        return Ok(intrinsic(kind, spot, strike));
    }
    if sigma <= 0.0 {
        let imm = intrinsic(kind, spot, strike);
        let fwd_intr = match kind {
            OptionKind::Call => (spot * (-q * t).exp() - strike * (-r * t).exp()).max(0.0),
            OptionKind::Put => (strike * (-r * t).exp() - spot * (-q * t).exp()).max(0.0),
        };
        return Ok(imm.max(fwd_intr));
    }

    match kind {
        OptionKind::Call => bs2002_call(spot, strike, r, q, sigma, t),
        OptionKind::Put => bs2002_call(strike, spot, q, r, sigma, t),
    }
}

fn intrinsic(kind: OptionKind, spot: f64, strike: f64) -> f64 {
    match kind {
        OptionKind::Call => (spot - strike).max(0.0),
        OptionKind::Put => (strike - spot).max(0.0),
    }
}

/// Evaluates `exp(log_a) * norm_cdf(d)` without intermediate overflow (`inf * 0 = NaN`).
fn exp_times_norm_cdf(log_a: f64, d: f64) -> f64 {
    if d < -30.0 {
        let z = -d;
        let inv_z2 = 1.0 / (z * z);
        let series = 1.0
            - inv_z2 * (1.0 - inv_z2 * (3.0 - inv_z2 * (15.0 - inv_z2 * (105.0 - inv_z2 * 945.0))));
        let exponent = log_a - 0.5 * d * d;
        if exponent < -745.0 {
            return 0.0;
        }
        exponent.exp() * series / ((2.0 * std::f64::consts::PI).sqrt() * z)
    } else {
        let n = norm_cdf(d);
        if n == 0.0 || log_a > 700.0 {
            0.0
        } else {
            log_a.exp() * n
        }
    }
}

/// Scaled `phi`: evaluates `scale * i_scale^(-gamma_scale) * phi(S, T, gamma, H, I)` safely in log space.
#[allow(clippy::too_many_arguments)]
fn phi_scaled(
    s: f64,
    t_: f64,
    gamma: f64,
    h: f64,
    i_: f64,
    r_: f64,
    b: f64,
    sigma_: f64,
    scale: f64,
    i_scale: f64,
    gamma_scale: f64,
) -> f64 {
    let sigma2 = sigma_ * sigma_;
    let vol_sqrt_t = sigma_ * t_.sqrt();
    let lambda_val = (-r_ + b * gamma + 0.5 * gamma * (gamma - 1.0) * sigma2) * t_;
    let d1 = -((s / h).ln() + (b + (gamma - 0.5) * sigma2) * t_) / vol_sqrt_t;
    let kappa = 2.0 * b / sigma2 + (2.0 * gamma - 1.0);
    let ln_i_over_s = (i_ / s).ln();
    let d2 = d1 - 2.0 * ln_i_over_s / vol_sqrt_t;

    let log_base = lambda_val + gamma * s.ln() - gamma_scale * i_scale.ln();
    let term1 = exp_times_norm_cdf(log_base, d1);
    let term2 = exp_times_norm_cdf(log_base + kappa * ln_i_over_s, d2);
    scale * (term1 - term2)
}

#[allow(clippy::too_many_arguments)]
fn phi(s: f64, t_: f64, gamma: f64, h: f64, i_: f64, r_: f64, b: f64, sigma_: f64) -> f64 {
    phi_scaled(s, t_, gamma, h, i_, r_, b, sigma_, 1.0, 1.0, 0.0)
}

/// Bjerksund-Stensland (2002) `psi(S, T, gamma, H, I2, I1, t1)` with safe log-space scaling:
/// evaluates `scale * i_scale^(-gamma_scale) * psi(...)`.
#[allow(clippy::too_many_arguments)]
fn psi_scaled(
    s: f64,
    t2: f64,
    gamma: f64,
    h: f64,
    i2: f64,
    i1: f64,
    t1: f64,
    r_: f64,
    b: f64,
    sigma_: f64,
    scale: f64,
    i_scale: f64,
    gamma_scale: f64,
) -> f64 {
    let sigma2 = sigma_ * sigma_;
    let sqrt_t1 = t1.sqrt();
    let sqrt_t2 = t2.sqrt();
    let vol_t1 = sigma_ * sqrt_t1;
    let vol_t2 = sigma_ * sqrt_t2;
    let drift = b + (gamma - 0.5) * sigma2;
    let kappa = 2.0 * b / sigma2 + (2.0 * gamma - 1.0);
    let lambda_val = (-r_ + b * gamma + 0.5 * gamma * (gamma - 1.0) * sigma2) * t2;
    let rho = (t1 / t2).sqrt();

    let e1 = ((s / i1).ln() + drift * t1) / vol_t1;
    let e2 = ((i2 * i2 / (s * i1)).ln() + drift * t1) / vol_t1;
    let e3 = ((s / i1).ln() - drift * t1) / vol_t1;
    let e4 = ((i2 * i2 / (s * i1)).ln() - drift * t1) / vol_t1;

    let f1 = ((s / h).ln() + drift * t2) / vol_t2;
    let f2 = ((i2 * i2 / (s * h)).ln() + drift * t2) / vol_t2;
    let f3 = ((i1 * i1 / (s * h)).ln() + drift * t2) / vol_t2;
    let f4 = ((s * i1 * i1 / (h * i2 * i2)).ln() + drift * t2) / vol_t2;

    let log_base = lambda_val + gamma * s.ln() - gamma_scale * i_scale.ln();
    let ln_i2_s = (i2 / s).ln();
    let ln_i1_s = (i1 / s).ln();
    let ln_i1_i2 = (i1 / i2).ln();

    let eval_term = |log_coeff: f64, x: f64, y: f64, corr: f64| -> f64 {
        let m = bivariate_norm_cdf(x, y, corr);
        if m == 0.0 || log_coeff > 700.0 {
            0.0
        } else {
            log_coeff.exp() * m
        }
    };

    let t_1 = eval_term(log_base, -e1, -f1, rho);
    let t_2 = eval_term(log_base + kappa * ln_i2_s, -e2, -f2, rho);
    let t_3 = eval_term(log_base + kappa * ln_i1_s, -e3, -f3, -rho);
    let t_4 = eval_term(log_base + kappa * ln_i1_i2, -e4, -f4, -rho);

    scale * (t_1 - t_2 - t_3 + t_4)
}

#[allow(clippy::too_many_arguments)]
fn psi(
    s: f64,
    t2: f64,
    gamma: f64,
    h: f64,
    i2: f64,
    i1: f64,
    t1: f64,
    r_: f64,
    b: f64,
    sigma_: f64,
) -> f64 {
    psi_scaled(s, t2, gamma, h, i2, i1, t1, r_, b, sigma_, 1.0, 1.0, 0.0)
}

fn bs2002_call(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    // Merton (1973): no early exercise optimal for American call when b >= r (q <= 0).
    if q <= 0.0 {
        return european_call(spot, strike, r, q, sigma, t);
    }

    let b = r - q;
    let sigma2 = sigma * sigma;
    let beta = (0.5 - b / sigma2) + ((b / sigma2 - 0.5).powi(2) + 2.0 * r / sigma2).sqrt();
    let b_inf = beta / (beta - 1.0) * strike;
    let b_0 = strike.max(r / q * strike);

    let t1 = 0.5 * (5.0_f64.sqrt() - 1.0) * t;
    // Floor h(T) numerators at sigma*sqrt(dt) for extreme negative-carry / high-beta regimes
    // (e.g., high-rate, low-vol RUB American puts where b*T + 2*sigma*sqrt(T) <= 0).
    let h_arg1 = (b * (t - t1) + 2.0 * sigma * (t - t1).sqrt()).max(sigma * (t - t1).sqrt());
    let h_arg2 = (b * t + 2.0 * sigma * t.sqrt()).max(sigma * t.sqrt()).max(h_arg1);
    let ht2 = -h_arg2 * (strike * strike / ((b_inf - b_0) * b_0));
    let ht1 = -h_arg1 * (strike * strike / ((b_inf - b_0) * b_0));

    let x2 = b_0 + (b_inf - b_0) * (1.0 - ht2.exp());
    let x1 = b_0 + (b_inf - b_0) * (1.0 - ht1.exp());

    if spot >= x2 {
        return Ok(spot - strike);
    }

    let european = european_call(spot, strike, r, q, sigma, t)?;

    // Log-safe evaluation of alpha2 * S^beta = (x2 - K) * (S / x2)^beta
    let term_a2_s = (x2 - strike) * (beta * (spot / x2).ln()).exp();
    let term_a2_phi = phi_scaled(spot, t1, beta, x2, x2, r, b, sigma, x2 - strike, x2, beta);

    let term_a1_phi = phi_scaled(spot, t1, beta, x1, x2, r, b, sigma, x1 - strike, x1, beta);
    let term_a1_psi = psi_scaled(
        spot,
        t,
        beta,
        x1,
        x2,
        x1,
        t1,
        r,
        b,
        sigma,
        x1 - strike,
        x1,
        beta,
    );

    let price = term_a2_s - term_a2_phi
        + phi(spot, t1, 1.0, x2, x2, r, b, sigma)
        - phi(spot, t1, 1.0, x1, x2, r, b, sigma)
        - strike * phi(spot, t1, 0.0, x2, x2, r, b, sigma)
        + strike * phi(spot, t1, 0.0, x1, x2, r, b, sigma)
        + term_a1_phi
        - term_a1_psi
        + psi(spot, t, 1.0, x1, x2, x1, t1, r, b, sigma)
        - psi(spot, t, 1.0, strike, x2, x1, t1, r, b, sigma)
        - strike * psi(spot, t, 0.0, x1, x2, x1, t1, r, b, sigma)
        + strike * psi(spot, t, 0.0, strike, x2, x1, t1, r, b, sigma);

    Ok(price.max(european).max(spot - strike))
}

/// Price + finite-difference Greeks for an American option (equity / FX / premium futures)
/// using overflow-safe Bjerksund-Stensland 2002.
pub fn american_option_greeks(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<Greeks, ModelError> {
    let price = bjerksund_stensland_2002(kind, spot, strike, r, q, sigma, t)?;
    if t <= 0.0 || sigma <= 0.0 {
        let delta = match kind {
            OptionKind::Call => {
                if spot > strike {
                    1.0
                } else if spot < strike {
                    0.0
                } else {
                    0.5
                }
            }
            OptionKind::Put => {
                if spot < strike {
                    -1.0
                } else if spot > strike {
                    0.0
                } else {
                    -0.5
                }
            }
        };
        return Ok(Greeks {
            price,
            delta,
            ..Greeks::default()
        });
    }

    let h_s = (spot * 1e-4).max(1e-6);
    let p_up = bjerksund_stensland_2002(kind, spot + h_s, strike, r, q, sigma, t)?;
    let p_dn = bjerksund_stensland_2002(kind, (spot - h_s).max(1e-8), strike, r, q, sigma, t)?;
    let delta = (p_up - p_dn) / (2.0 * h_s);
    let gamma = ((p_up - 2.0 * price + p_dn) / (h_s * h_s)).max(0.0);

    let h_v = 1e-4;
    let v_up = bjerksund_stensland_2002(kind, spot, strike, r, q, sigma + h_v, t)?;
    let v_dn = bjerksund_stensland_2002(kind, spot, strike, r, q, (sigma - h_v).max(1e-6), t)?;
    let vega = (v_up - v_dn) / (sigma + h_v - (sigma - h_v).max(1e-6));

    let h_t = (1.0 / 3650.0_f64).min(t * 0.25);
    let p_shorter = bjerksund_stensland_2002(kind, spot, strike, r, q, sigma, (t - h_t).max(0.0))?;
    let theta = (p_shorter - price) / h_t;

    let h_r = 1e-4;
    let r_up = bjerksund_stensland_2002(kind, spot, strike, r + h_r, q, sigma, t)?;
    let r_dn = bjerksund_stensland_2002(kind, spot, strike, r - h_r, q, sigma, t)?;
    let rho = (r_up - r_dn) / (2.0 * h_r);

    let h_bp = 1e-4;
    let q_up = bjerksund_stensland_2002(kind, spot, strike, r, q + h_bp, sigma, t)?;
    let q_dn = bjerksund_stensland_2002(kind, spot, strike, r, q - h_bp, sigma, t)?;
    let epsilon_q = (q_up - q_dn) / 2.0;

    Ok(Greeks {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho,
        epsilon_q,
        epsilon_discrete: 0.0,
    })
}

/// Price + Greeks for an American option on a futures contract with explicit `MarginStyle`.
///
/// - `MarginStyle::Margined`: Undiscounted Black-76 (`df = 1.0`, `rho = 0.0`, Lieu 1990).
/// - `MarginStyle::Premium`: Cost of carry `b = 0` (`q = r`) via `american_option_greeks`.
pub fn american_futures_option(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    r: f64,
    sigma: f64,
    t: f64,
    margin_style: MarginStyle,
) -> Result<Greeks, ModelError> {
    match margin_style {
        MarginStyle::Margined => {
            black_76_with_margin_style(kind, forward, strike, r, sigma, t, MarginStyle::Margined)
        }
        MarginStyle::Premium => {
            let mut g = american_option_greeks(kind, forward, strike, r, r, sigma, t)?;
            if t > 0.0 && sigma > 0.0 {
                let h_r = 1e-4;
                let r_up =
                    bjerksund_stensland_2002(kind, forward, strike, r + h_r, r + h_r, sigma, t)?;
                let r_dn =
                    bjerksund_stensland_2002(kind, forward, strike, r - h_r, r - h_r, sigma, t)?;
                g.rho = (r_up - r_dn) / (2.0 * h_r);
                g.epsilon_q = 0.0;
            }
            Ok(g)
        }
    }
}

fn european_call(
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    let sqrt_t = t.sqrt();
    let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    Ok(spot * df_q * norm_cdf(d1) - strike * df_r * norm_cdf(d2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bivariate_normal_identities() {
        // Independent (rho = 0)
        let m0 = bivariate_norm_cdf(0.5, -0.3, 0.0);
        assert!((m0 - norm_cdf(0.5) * norm_cdf(-0.3)).abs() < 1e-12);
        // Comonotonic (rho = 1)
        let m1 = bivariate_norm_cdf(0.5, -0.3, 1.0);
        assert!((m1 - norm_cdf(-0.3)).abs() < 1e-12);
        // Symmetric origin M(0, 0; rho) = 1/4 + asin(rho) / (2*pi)
        for &rho in &[-0.95_f64, -0.5, 0.5, 0.95] {
            let expected = 0.25 + rho.asin() / (2.0 * std::f64::consts::PI);
            let actual = bivariate_norm_cdf(0.0, 0.0, rho);
            assert!(
                (actual - expected).abs() < 1e-10,
                "rho={rho}: actual={actual} expected={expected}"
            );
        }
    }

    #[test]
    fn american_call_ge_european_call() {
        let american =
            bjerksund_stensland_2002(OptionKind::Call, 100.0, 100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        let european = european_call(100.0, 100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        assert!(american >= european - 1e-10);
    }

    #[test]
    fn american_put_standard_regime_succeeds_and_beats_european() {
        // Previously failed with NumericallyUnstable { beta: 2.85 }!
        let american =
            bjerksund_stensland_2002(OptionKind::Put, 100.0, 100.0, 0.05, 0.02, 0.2, 1.0).unwrap();
        let euro_put = {
            let d1 = (0.05 - 0.02 + 0.02) / 0.2;
            let d2 = d1 - 0.2;
            100.0 * (-0.05_f64).exp() * norm_cdf(-d2) - 100.0 * (-0.02_f64).exp() * norm_cdf(-d1)
        };
        assert!(
            american > euro_put + 0.2,
            "american={american}, euro_put={euro_put}"
        );
        // True American put (2000-step CRR / QuantLib) is ~6.630
        assert!((american - 6.630).abs() < 0.01, "american={american}");
    }

    #[test]
    fn no_dividend_call_collapses_to_european() {
        let american =
            bjerksund_stensland_2002(OptionKind::Call, 200.0, 100.0, 0.05, 0.0, 0.2, 1.0).unwrap();
        let european = european_call(200.0, 100.0, 0.05, 0.0, 0.2, 1.0).unwrap();
        assert!((american - european).abs() < 1e-9);
    }

    #[test]
    fn t_zero_returns_intrinsic() {
        let c =
            bjerksund_stensland_2002(OptionKind::Call, 110.0, 100.0, 0.05, 0.02, 0.2, 0.0).unwrap();
        assert!((c - 10.0).abs() < 1e-10);
        let p =
            bjerksund_stensland_2002(OptionKind::Put, 90.0, 100.0, 0.05, 0.02, 0.2, 0.0).unwrap();
        assert!((p - 10.0).abs() < 1e-10);
    }
}
