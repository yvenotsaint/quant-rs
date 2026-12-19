//! Closed-form continuous Double Barrier option pricing (Ikeda & Kunitomo 1992).
//!
//! Reference: Ikeda, M. and Kunitomo, N. (1992) "Pricing Options with Curved Boundaries",
//! Mathematical Finance 2(4), 275–298; Haug (2007) Section 4.17.2.
//!
//! Matches QuantLib's `AnalyticDoubleBarrierEngine` for flat lower/upper barriers `L < U`.

use serde::{Deserialize, Serialize};

use crate::{bs_option_price, norm_cdf, ModelError, OptionKind};

/// Double-barrier exercise / activation direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoubleBarrierKind {
    /// Knocks out if spot hits either `lower_barrier` or `upper_barrier`.
    KnockOut,
    /// Knocks in if spot hits either `lower_barrier` or `upper_barrier` (in + out = vanilla).
    KnockIn,
}

/// Continuous double-barrier option price via Ikeda-Kunitomo (1992) series expansion.
///
/// - `lower_barrier < upper_barrier` are flat continuous barriers.
/// - `rebate` is paid at expiry if knocked out (for `KnockOut`) or if never knocked in (for `KnockIn`).
/// - `n_terms` controls series summation `n in [-n_terms, n_terms]` (`n_terms = 10` gives `< 1e-12`).
#[allow(clippy::too_many_arguments)]
pub fn double_barrier_ikeda_kunitomo(
    kind: OptionKind,
    barrier_kind: DoubleBarrierKind,
    spot: f64,
    strike: f64,
    lower_barrier: f64,
    upper_barrier: f64,
    rebate: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    n_terms: i32,
) -> Result<f64, ModelError> {
    if spot <= 0.0
        || strike <= 0.0
        || lower_barrier <= 0.0
        || upper_barrier <= lower_barrier
        || sigma < 0.0
        || t < 0.0
    {
        return Err(ModelError::BadInput);
    }

    let df_r = (-r * t).exp();
    let vanilla = bs_option_price(kind, spot, strike, r, q, sigma, t)?;

    // Already breached at valuation time
    if spot <= lower_barrier || spot >= upper_barrier {
        return Ok(match barrier_kind {
            DoubleBarrierKind::KnockOut => rebate * df_r,
            DoubleBarrierKind::KnockIn => vanilla,
        });
    }

    if t == 0.0 || sigma == 0.0 {
        let ko = match kind {
            OptionKind::Call => (spot - strike).max(0.0),
            OptionKind::Put => (strike - spot).max(0.0),
        };
        return Ok(match barrier_kind {
            DoubleBarrierKind::KnockOut => ko,
            DoubleBarrierKind::KnockIn => (vanilla - ko).max(0.0) + rebate * df_r,
        });
    }

    // If strike is outside the survival corridor, knock-out payoff is identically zero:
    // - Call with K >= U can never finish ITM without breaching U
    // - Put with K <= L can never finish ITM without breaching L
    let ko_core = match kind {
        OptionKind::Call if strike >= upper_barrier => 0.0,
        OptionKind::Put if strike <= lower_barrier => 0.0,
        _ => double_ko_series(
            kind,
            spot,
            strike,
            lower_barrier,
            upper_barrier,
            r,
            q,
            sigma,
            t,
            n_terms.max(5),
        ),
    };

    let ko_price = ko_core.max(0.0);
    if rebate == 0.0 {
        return Ok(match barrier_kind {
            DoubleBarrierKind::KnockOut => ko_price,
            DoubleBarrierKind::KnockIn => (vanilla - ko_price).max(0.0),
        });
    }

    // Survival probability P(L < S_u < U for all u in [0, T]) via Kunitomo-Ikeda digital (K -> 0)
    let p_survive = double_survival_prob(spot, lower_barrier, upper_barrier, r, q, sigma, t, n_terms.max(5));
    Ok(match barrier_kind {
        DoubleBarrierKind::KnockOut => ko_price + rebate * df_r * (1.0 - p_survive),
        DoubleBarrierKind::KnockIn => (vanilla - ko_price).max(0.0) + rebate * df_r * p_survive,
    })
}

/// Ikeda-Kunitomo (1992) flat-barrier (`delta1 = delta2 = 0`) knock-out series.
#[allow(clippy::too_many_arguments)]
fn double_ko_series(
    kind: OptionKind,
    s: f64,
    k: f64,
    l: f64,
    u: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    n_terms: i32,
) -> f64 {
    let b = r - q;
    let sigma2 = sigma * sigma;
    let vol_sqrt_t = sigma * t.sqrt();
    let mu1 = 2.0 * b / sigma2 + 1.0; // = 2*(b + 0.5*sigma^2)/sigma^2
    let mu3 = mu1; // flat barriers => mu2 = 0
    let df_q = (-q * t).exp();
    let df_r = (-r * t).exp();
    let ln_u_l = (u / l).ln();

    let mut sum1 = 0.0;
    let mut sum2 = 0.0;

    match kind {
        OptionKind::Call => {
            let k_eff = k.max(l);
            for n in -n_terms..=n_terms {
                let nf = n as f64;
                let log_u_over_l_n = nf * ln_u_l;
                let d1 = ((s / k_eff).ln() + 2.0 * log_u_over_l_n + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;
                let d2 = ((s / u).ln() + 2.0 * log_u_over_l_n + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;
                let d3 = ((l * l / (s * k_eff)).ln() + 2.0 * log_u_over_l_n
                    + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;
                let d4 = ((l * l / (s * u)).ln() + 2.0 * log_u_over_l_n + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;

                let p1 = (mu1 * log_u_over_l_n).exp();
                let p2 = (mu3 * (l / s).ln() + mu1 * log_u_over_l_n).exp();
                let q1 = ((mu1 - 2.0) * log_u_over_l_n).exp();
                let q2 = ((mu3 - 2.0) * (l / s).ln() + (mu1 - 2.0) * log_u_over_l_n).exp();

                let term1 = p1 * (norm_cdf(d1) - norm_cdf(d2))
                    - p2 * (norm_cdf(d3) - norm_cdf(d4));
                let term2 = q1 * (norm_cdf(d1 - vol_sqrt_t) - norm_cdf(d2 - vol_sqrt_t))
                    - q2 * (norm_cdf(d3 - vol_sqrt_t) - norm_cdf(d4 - vol_sqrt_t));

                if term1.is_finite() {
                    sum1 += term1;
                }
                if term2.is_finite() {
                    sum2 += term2;
                }
            }
            s * df_q * sum1 - k * df_r * sum2
        }
        OptionKind::Put => {
            let k_eff = k.min(u);
            for n in -n_terms..=n_terms {
                let nf = n as f64;
                let log_u_over_l_n = nf * ln_u_l;
                let y1 = ((s / l).ln() + 2.0 * log_u_over_l_n + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;
                let y2 = ((s / k_eff).ln() + 2.0 * log_u_over_l_n + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;
                let y3 = ((l / s).ln() + 2.0 * log_u_over_l_n + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;
                let y4 = ((l * l / (s * k_eff)).ln() + 2.0 * log_u_over_l_n
                    + (b + 0.5 * sigma2) * t)
                    / vol_sqrt_t;

                let p1 = (mu1 * log_u_over_l_n).exp();
                let p2 = (mu3 * (l / s).ln() + mu1 * log_u_over_l_n).exp();
                let q1 = ((mu1 - 2.0) * log_u_over_l_n).exp();
                let q2 = ((mu3 - 2.0) * (l / s).ln() + (mu1 - 2.0) * log_u_over_l_n).exp();

                let term1 = p1 * (norm_cdf(y1) - norm_cdf(y2))
                    - p2 * (norm_cdf(y3) - norm_cdf(y4));
                let term2 = q1 * (norm_cdf(y1 - vol_sqrt_t) - norm_cdf(y2 - vol_sqrt_t))
                    - q2 * (norm_cdf(y3 - vol_sqrt_t) - norm_cdf(y4 - vol_sqrt_t));

                if term1.is_finite() {
                    sum1 += term1;
                }
                if term2.is_finite() {
                    sum2 += term2;
                }
            }
            k * df_r * sum2 - s * df_q * sum1
        }
    }
}

/// Risk-neutral probability that `S_u` stays strictly inside `(L, U)` for all `u in [0, T]`.
#[allow(clippy::too_many_arguments)]
fn double_survival_prob(
    s: f64,
    l: f64,
    u: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    n_terms: i32,
) -> f64 {
    let b = r - q;
    let sigma2 = sigma * sigma;
    let vol_sqrt_t = sigma * t.sqrt();
    let drift = (b - 0.5 * sigma2) * t;
    let lambda = 2.0 * (b - 0.5 * sigma2) / sigma2;
    let ln_u_l = (u / l).ln();

    let mut prob = 0.0;
    for n in -n_terms..=n_terms {
        let nf = n as f64;
        let shift = 2.0 * nf * ln_u_l;
        let a1 = ((s / l).ln() + shift + drift) / vol_sqrt_t;
        let a2 = ((s / u).ln() + shift + drift) / vol_sqrt_t;
        let b1 = ((l / s).ln() + shift + drift) / vol_sqrt_t;
        let b2 = ((l * l / (s * u)).ln() + shift + drift) / vol_sqrt_t;

        let w1 = (lambda * nf * ln_u_l).exp();
        let w2 = (lambda * ((l / s).ln() + nf * ln_u_l)).exp();
        let term = w1 * (norm_cdf(a1) - norm_cdf(a2)) - w2 * (norm_cdf(b1) - norm_cdf(b2));
        if term.is_finite() {
            prob += term;
        }
    }
    prob.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_barrier_in_plus_out_equals_vanilla() {
        for kind in [OptionKind::Call, OptionKind::Put] {
            let ko = double_barrier_ikeda_kunitomo(
                kind,
                DoubleBarrierKind::KnockOut,
                100.0,
                100.0,
                80.0,
                125.0,
                0.0,
                0.05,
                0.02,
                0.20,
                1.0,
                10,
            )
            .unwrap();
            let ki = double_barrier_ikeda_kunitomo(
                kind,
                DoubleBarrierKind::KnockIn,
                100.0,
                100.0,
                80.0,
                125.0,
                0.0,
                0.05,
                0.02,
                0.20,
                1.0,
                10,
            )
            .unwrap();
            let vanilla = bs_option_price(kind, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
            assert!((ko + ki - vanilla).abs() < 1e-12, "ko={ko} ki={ki} van={vanilla}");
            assert!(ko > 0.0 && ko < vanilla);
        }
    }

    #[test]
    fn wide_double_barrier_converges_to_vanilla() {
        let ko = double_barrier_ikeda_kunitomo(
            OptionKind::Call,
            DoubleBarrierKind::KnockOut,
            100.0,
            100.0,
            1.0,
            10_000.0,
            0.0,
            0.05,
            0.02,
            0.20,
            1.0,
            10,
        )
        .unwrap();
        let vanilla = bs_option_price(OptionKind::Call, 100.0, 100.0, 0.05, 0.02, 0.20, 1.0).unwrap();
        assert!((ko - vanilla).abs() < 1e-9, "ko={ko} vanilla={vanilla}");
    }
}
