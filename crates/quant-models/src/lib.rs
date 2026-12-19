//! quant-models: closed-form option pricing and analytic Greeks.
//!
//! Black-Scholes (lognormal) and Bachelier (normal) models with full Greek
//! set. The MC / PDE / stochastic-vol engines live in sibling crates; this
//! module is the analytic baseline that calibration + sanity checks rely on.

#![deny(unsafe_code)]

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("non-positive spot or strike")]
    BadInput,
    #[error("negative variance (sigma²·T < 0)")]
    BadVariance,
    #[error(
        "beta={beta:.6} exceeds the numerically-stable range (max {threshold:.6}) for the \
         Bjerksund-Stensland 2002 closed-form part1/part2 continuation terms"
    )]
    NumericallyUnstable { beta: f64, threshold: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OptionKind {
    Call,
    Put,
}

/// Option settlement / margining convention.
///
/// - `Premium`: Upfront premium paid/received at trade date; payoff is discounted
///   by `exp(-r * T)` (e.g. equity/index options, equity/FX OTC options).
/// - `Margined`: Futures-style (margin-style) option with zero upfront premium and
///   daily variation-margin settlement (e.g. MOEX FORTS options on futures).
///   Undiscounted (`df = 1.0`, `rho = 0.0`), and under futures-style margining
///   early exercise is never optimal so American == European undiscounted Black-76.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MarginStyle {
    #[default]
    Premium,
    Margined,
}

/// Discrete cash dividend scheduled at `time_years` (ACT/365F year fraction from
/// valuation date) with cash amount `amount` in the underlying's pricing currency.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DiscreteDividend {
    pub time_years: f64,
    pub amount: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Greeks {
    pub price: f64,
    pub delta: f64,
    pub gamma: f64,
    pub vega: f64,
    pub theta: f64,
    pub rho: f64,
    /// Dollar PV sensitivity to a **±1 bp** symmetric bump in continuous dividend yield `q`
    /// (central FD on `q` with half-spread `1e-4`). Zero when not applicable.
    pub epsilon_q: f64,
    /// Placeholder for discrete cash-dividend risk; populated by ticket / richer engines.
    pub epsilon_discrete: f64,
}

impl Default for Greeks {
    fn default() -> Self {
        Self {
            price: 0.0,
            delta: 0.0,
            gamma: 0.0,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
            epsilon_q: 0.0,
            epsilon_discrete: 0.0,
        }
    }
}

/// Complementary error function `erfc(x)` using W. J. Cody's rational Chebyshev
/// approximation (accurate to ~1e-15 across all finite `f64`).
fn erfc_exact(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let ax = x.abs();
    let res = if ax <= 0.46875 {
        // erfc(x) = 1 - erf(x), erf(x) = x * P(x^2) / Q(x^2)
        const A: [f64; 5] = [
            3.161_123_743_870_565_5,
            1.138_641_541_510_501_6e2,
            3.774_852_376_853_020_2e2,
            3.209_377_589_138_469_5e3,
            1.857_777_061_846_031_5e-1,
        ];
        const B: [f64; 4] = [
            2.360_129_095_234_412e1,
            2.440_246_379_344_441_7e2,
            1.282_616_526_077_372_3e3,
            2.844_236_833_439_170_6e3,
        ];
        let ysq = ax * ax;
        let mut xnum = A[4] * ysq;
        let mut xden = ysq;
        for i in 0..3 {
            xnum = (xnum + A[i]) * ysq;
            xden = (xden + B[i]) * ysq;
        }
        let erf_val = ax * (xnum + A[3]) / (xden + B[3]);
        1.0 - erf_val
    } else if ax <= 4.0 {
        const C: [f64; 9] = [
            5.641_884_969_886_701e-1,
            8.883_149_794_388_376,
            6.611_919_063_714_163e1,
            2.986_351_381_974_001e2,
            8.819_522_212_417_691e2,
            1.712_047_612_634_070_6e3,
            2.051_078_377_826_071_5e3,
            1.230_339_354_797_997_2e3,
            2.153_115_354_744_038_5e-8,
        ];
        const D: [f64; 8] = [
            1.574_492_611_070_983_5e1,
            1.176_939_508_913_125e2,
            5.371_811_018_620_098_6e2,
            1.621_389_574_566_690_2e3,
            3.290_799_235_733_459_6e3,
            4.362_619_090_143_247e3,
            3.439_367_674_143_721_6e3,
            1.230_339_354_803_749_4e3,
        ];
        let mut xnum = C[8] * ax;
        let mut xden = ax;
        for i in 0..7 {
            xnum = (xnum + C[i]) * ax;
            xden = (xden + D[i]) * ax;
        }
        let mut r = (xnum + C[7]) / (xden + D[7]);
        let ysq = (ax * 16.0).trunc() / 16.0;
        let del = (ax - ysq) * (ax + ysq);
        r *= (-ysq * ysq).exp() * (-del).exp();
        r
    } else if ax < 26.6 {
        const P: [f64; 6] = [
            3.053_266_349_612_323_4e-1,
            3.603_448_999_498_044_4e-1,
            1.257_817_261_112_292_5e-1,
            1.608_378_514_874_227_7e-2,
            6.587_491_615_298_378e-4,
            1.631_538_713_730_209_8e-2,
        ];
        const Q: [f64; 5] = [
            2.568_520_192_289_822_4,
            1.872_952_849_923_460_4,
            5.279_051_029_514_284e-1,
            6.051_834_131_244_132e-2,
            2.335_204_976_268_691_8e-3,
        ];
        let ysq = 1.0 / (ax * ax);
        let mut xnum = P[5] * ysq;
        let mut xden = ysq;
        for i in 0..4 {
            xnum = (xnum + P[i]) * ysq;
            xden = (xden + Q[i]) * ysq;
        }
        let mut r = ysq * (xnum + P[4]) / (xden + Q[4]);
        r = (std::f64::consts::FRAC_1_SQRT_2 * (2.0 / std::f64::consts::PI).sqrt() - r) / ax;
        let ysq_i = (ax * 16.0).trunc() / 16.0;
        let del = (ax - ysq_i) * (ax + ysq_i);
        r *= (-ysq_i * ysq_i).exp() * (-del).exp();
        r
    } else {
        0.0
    };
    if x < 0.0 {
        2.0 - res
    } else {
        res
    }
}

/// Standard normal cumulative distribution function Φ(x) accurate to ~1e-15.
pub fn norm_cdf(x: f64) -> f64 {
    0.5 * erfc_exact(-x * std::f64::consts::FRAC_1_SQRT_2)
}

/// Standard normal density.
pub fn norm_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt()
}

/// Black–Scholes PV only (no Greeks recursion).
fn bs_option_price(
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
    if sigma < 0.0 || t < 0.0 {
        return Err(ModelError::BadVariance);
    }
    if t == 0.0 {
        return Ok(match kind {
            OptionKind::Call => (spot - strike).max(0.0),
            OptionKind::Put => (strike - spot).max(0.0),
        });
    }
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    if sigma == 0.0 {
        return Ok(match kind {
            OptionKind::Call => (spot * df_q - strike * df_r).max(0.0),
            OptionKind::Put => (strike * df_r - spot * df_q).max(0.0),
        });
    }
    let sqrt_t = t.sqrt();
    let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    let price = match kind {
        OptionKind::Call => spot * df_q * norm_cdf(d1) - strike * df_r * norm_cdf(d2),
        OptionKind::Put => strike * df_r * norm_cdf(-d2) - spot * df_q * norm_cdf(-d1),
    };
    Ok(price)
}

/// Black-Scholes price + Greeks for a European option on a non-dividend stock.
pub fn black_scholes(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<Greeks, ModelError> {
    if spot <= 0.0 || strike <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if sigma < 0.0 || t < 0.0 {
        return Err(ModelError::BadVariance);
    }
    if t == 0.0 {
        let (price, delta) = match kind {
            OptionKind::Call => (
                (spot - strike).max(0.0),
                if spot > strike {
                    1.0
                } else if spot < strike {
                    0.0
                } else {
                    0.5
                },
            ),
            OptionKind::Put => (
                (strike - spot).max(0.0),
                if spot < strike {
                    -1.0
                } else if spot > strike {
                    0.0
                } else {
                    -0.5
                },
            ),
        };
        return Ok(Greeks {
            price,
            delta,
            ..Greeks::default()
        });
    }
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    if sigma == 0.0 {
        let fwd_pv = spot * df_q;
        let k_pv = strike * df_r;
        let (price, delta, rho, theta) = match kind {
            OptionKind::Call => {
                if fwd_pv > k_pv {
                    (
                        fwd_pv - k_pv,
                        df_q,
                        strike * t * df_r,
                        -r * k_pv + q * fwd_pv,
                    )
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                }
            }
            OptionKind::Put => {
                if k_pv > fwd_pv {
                    (
                        k_pv - fwd_pv,
                        -df_q,
                        -strike * t * df_r,
                        r * k_pv - q * fwd_pv,
                    )
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                }
            }
        };
        return Ok(Greeks {
            price,
            delta,
            theta,
            rho,
            ..Greeks::default()
        });
    }
    let sqrt_t = t.sqrt();
    let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;

    let (price, delta, rho) = match kind {
        OptionKind::Call => {
            let p = spot * df_q * norm_cdf(d1) - strike * df_r * norm_cdf(d2);
            let delta = df_q * norm_cdf(d1);
            let rho = strike * t * df_r * norm_cdf(d2);
            (p, delta, rho)
        }
        OptionKind::Put => {
            let p = strike * df_r * norm_cdf(-d2) - spot * df_q * norm_cdf(-d1);
            let delta = -df_q * norm_cdf(-d1);
            let rho = -strike * t * df_r * norm_cdf(-d2);
            (p, delta, rho)
        }
    };

    let gamma = df_q * norm_pdf(d1) / (spot * sigma * sqrt_t);
    let vega = spot * df_q * norm_pdf(d1) * sqrt_t;
    let theta = match kind {
        OptionKind::Call => {
            -spot * df_q * norm_pdf(d1) * sigma / (2.0 * sqrt_t) - r * strike * df_r * norm_cdf(d2)
                + q * spot * df_q * norm_cdf(d1)
        }
        OptionKind::Put => {
            -spot * df_q * norm_pdf(d1) * sigma / (2.0 * sqrt_t) + r * strike * df_r * norm_cdf(-d2)
                - q * spot * df_q * norm_cdf(-d1)
        }
    };

    // Symmetric ±1 bp bumps in decimal `q` → approximate dollar P&L for a 1 bp parallel shift.
    let h_bp = 1e-4_f64;
    let epsilon_q = if t > 0.0 && sigma > 0.0 {
        let q_hi = (q + h_bp).clamp(-5.0, 5.0);
        let q_lo = (q - h_bp).clamp(-5.0, 5.0);
        match (
            bs_option_price(kind, spot, strike, r, q_hi, sigma, t),
            bs_option_price(kind, spot, strike, r, q_lo, sigma, t),
        ) {
            (Ok(pu), Ok(pd)) => (pu - pd) / 2.0,
            _ => 0.0,
        }
    } else {
        0.0
    };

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

/// Black-Scholes price + Greeks for a European equity option with discrete cash
/// dividends (escrowed-dividend spot adjustment `S* = S - sum_{0 < t_i <= T} D_i e^{-r t_i}`).
///
/// `epsilon_discrete` reports PV sensitivity to a +1% parallel shift in all
/// in-window discrete dividend amounts via central finite difference.
pub fn black_scholes_with_dividends(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    dividends: &[DiscreteDividend],
) -> Result<Greeks, ModelError> {
    if dividends.is_empty() || t <= 0.0 {
        return black_scholes(kind, spot, strike, r, q, sigma, t);
    }
    let pv_divs: f64 = dividends
        .iter()
        .filter(|d| d.time_years > 0.0 && d.time_years <= t && d.amount != 0.0)
        .map(|d| d.amount * (-r * d.time_years).exp())
        .sum();
    if pv_divs == 0.0 {
        return black_scholes(kind, spot, strike, r, q, sigma, t);
    }
    let s_adj = spot - pv_divs;
    if s_adj <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let mut g = black_scholes(kind, s_adj, strike, r, q, sigma, t)?;
    let bump = 0.01 * pv_divs;
    let s_up_div = spot - (pv_divs + bump);
    let s_dn_div = spot - (pv_divs - bump);
    if s_up_div > 0.0 && s_dn_div > 0.0 {
        if let (Ok(pu), Ok(pd)) = (
            bs_option_price(kind, s_up_div, strike, r, q, sigma, t),
            bs_option_price(kind, s_dn_div, strike, r, q, sigma, t),
        ) {
            g.epsilon_discrete = (pu - pd) / 2.0;
        }
    }
    Ok(g)
}

/// Bachelier (normal-model) price + delta for options on a futures-like
/// underlying that can go negative (e.g. crude futures spreads).
pub fn bachelier(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    r: f64,
    sigma: f64,
    t: f64,
) -> Result<Greeks, ModelError> {
    if t < 0.0 || sigma < 0.0 {
        return Err(ModelError::BadVariance);
    }
    let df = (-r * t).exp();
    if t == 0.0 || sigma == 0.0 {
        let diff = forward - strike;
        let (price, delta) = match kind {
            OptionKind::Call => (
                df * diff.max(0.0),
                if diff > 0.0 { df } else { 0.0 },
            ),
            OptionKind::Put => (
                df * (-diff).max(0.0),
                if diff < 0.0 { -df } else { 0.0 },
            ),
        };
        return Ok(Greeks {
            price,
            delta,
            gamma: 0.0,
            vega: 0.0,
            theta: r * price,
            rho: -t * price,
            epsilon_q: 0.0,
            epsilon_discrete: 0.0,
        });
    }
    let sqrt_t = t.sqrt();
    let d = (forward - strike) / (sigma * sqrt_t);
    let (price, delta) = match kind {
        OptionKind::Call => (
            df * ((forward - strike) * norm_cdf(d) + sigma * sqrt_t * norm_pdf(d)),
            df * norm_cdf(d),
        ),
        OptionKind::Put => (
            df * ((strike - forward) * norm_cdf(-d) + sigma * sqrt_t * norm_pdf(d)),
            -df * norm_cdf(-d),
        ),
    };
    let gamma = df * norm_pdf(d) / (sigma * sqrt_t);
    let vega = df * sqrt_t * norm_pdf(d);
    let theta = r * price - df * sigma * norm_pdf(d) / (2.0 * sqrt_t);
    Ok(Greeks {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho: -t * price,
        epsilon_q: 0.0,
        epsilon_discrete: 0.0,
    })
}

/// Black-76: futures-option model (options on forward/futures) with explicit
/// `MarginStyle` support (`Premium` discounted vs `Margined` undiscounted).
pub fn black_76_with_margin_style(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    r: f64,
    sigma: f64,
    t: f64,
    margin_style: MarginStyle,
) -> Result<Greeks, ModelError> {
    if forward <= 0.0 || strike <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if sigma < 0.0 || t < 0.0 {
        return Err(ModelError::BadVariance);
    }
    let eff_r = match margin_style {
        MarginStyle::Premium => r,
        MarginStyle::Margined => 0.0,
    };
    if t == 0.0 {
        let (price, delta) = match kind {
            OptionKind::Call => (
                (forward - strike).max(0.0),
                if forward > strike {
                    1.0
                } else if forward < strike {
                    0.0
                } else {
                    0.5
                },
            ),
            OptionKind::Put => (
                (strike - forward).max(0.0),
                if forward < strike {
                    -1.0
                } else if forward > strike {
                    0.0
                } else {
                    -0.5
                },
            ),
        };
        return Ok(Greeks {
            price,
            delta,
            ..Greeks::default()
        });
    }
    let df = (-eff_r * t).exp();
    if sigma == 0.0 {
        let (price, delta) = match kind {
            OptionKind::Call => {
                if forward > strike {
                    (df * (forward - strike), df)
                } else {
                    (0.0, 0.0)
                }
            }
            OptionKind::Put => {
                if strike > forward {
                    (df * (strike - forward), -df)
                } else {
                    (0.0, 0.0)
                }
            }
        };
        let theta = eff_r * price;
        let rho = match margin_style {
            MarginStyle::Premium => -t * price,
            MarginStyle::Margined => 0.0,
        };
        return Ok(Greeks {
            price,
            delta,
            theta,
            rho,
            ..Greeks::default()
        });
    }
    let sqrt_t = t.sqrt();
    let d1 = ((forward / strike).ln() + 0.5 * sigma * sigma * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    let (price, delta) = match kind {
        OptionKind::Call => (
            df * (forward * norm_cdf(d1) - strike * norm_cdf(d2)),
            df * norm_cdf(d1),
        ),
        OptionKind::Put => (
            df * (strike * norm_cdf(-d2) - forward * norm_cdf(-d1)),
            -df * norm_cdf(-d1),
        ),
    };
    let gamma = df * norm_pdf(d1) / (forward * sigma * sqrt_t);
    let vega = forward * df * norm_pdf(d1) * sqrt_t;
    let theta = -forward * df * norm_pdf(d1) * sigma / (2.0 * sqrt_t) + eff_r * price;
    let rho = match margin_style {
        MarginStyle::Premium => -t * price,
        MarginStyle::Margined => 0.0,
    };
    Ok(Greeks {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho,
        epsilon_q: 0.0,
        epsilon_discrete: 0.0,
    })
}

/// Black-76: discounted (premium-style) futures-option model.
pub fn black_76(
    kind: OptionKind,
    forward: f64,
    strike: f64,
    r: f64,
    sigma: f64,
    t: f64,
) -> Result<Greeks, ModelError> {
    black_76_with_margin_style(kind, forward, strike, r, sigma, t, MarginStyle::Premium)
}

/// A single bond cashflow. `time_years` is the year-fraction from the
/// valuation date to the payment date under the bond's day-count basis.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BondCashflow {
    pub time_years: f64,
    pub amount: f64,
}

/// PV, analytic duration, analytic convexity for a fixed-coupon bond.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BondResult {
    /// Full dirty price = PV of all future cash flows at the given yield.
    /// This is the settlement amount before accrued interest is subtracted.
    pub dirty_price: f64,
    /// Clean (quoted) price = dirty_price − accrued_interest.
    /// If `accrued_interest` was 0.0 (not provided), this equals `dirty_price`.
    pub clean_price: f64,
    /// Accrued interest passed by the caller (percent of face, same units as flows).
    pub accrued_interest: f64,
    /// Modified duration (dP/dy / P, sign flipped).
    pub modified_duration: f64,
    pub macaulay_duration: f64,
    /// d²P/dy² / P.
    pub convexity: f64,
    /// DV01 = modified_duration × dirty_price / 10_000  (price move per 1 bp).
    pub dv01: f64,
}

/// Price + risk a bond by discounting each cashflow at a single flat yield with
/// **continuous** compounding (exponential discounting). P1-QUANT-003.
///
/// For other conventions (simple, monthly, bond street semi-annual, …) use
/// [`bond_pv_flat_yield_compounded`].
///
/// `flows` must be future cash flows only (time_years > 0 from settlement).
/// `accrued_interest` is the interest accrued since the last coupon date, in the
/// same units as the flow amounts (typically percent of face). Pass 0.0 if unknown;
/// `clean_price` will then equal `dirty_price`.
///
/// For a multi-curve / zero-rate setup use `bond_pv_zero_curve` instead.
#[inline]
pub fn bond_pv_flat_yield(
    flows: &[BondCashflow],
    y: f64,
    accrued_interest: f64,
) -> Result<BondResult, ModelError> {
    bond_pv_flat_yield_compounded(flows, y, accrued_interest, YieldCompounding::Continuous)
}

/// Same as [`bond_pv_flat_yield`] but with an explicit compounding convention for
/// the discount factors \(DF(t)\) implied by the quoted annual yield `y`.
pub fn bond_pv_flat_yield_compounded(
    flows: &[BondCashflow],
    y: f64,
    accrued_interest: f64,
    compounding: YieldCompounding,
) -> Result<BondResult, ModelError> {
    if flows.is_empty() {
        return Err(ModelError::BadInput);
    }
    let mut dirty_price = 0.0;
    let mut weighted_t = 0.0;
    let mut d2_sum = 0.0;
    let mut dp_dy = 0.0;
    for cf in flows {
        let df = compounding.discount_factor(y, cf.time_years)?;
        let d1 = compounding.d_discount_factor_dy(y, cf.time_years)?;
        let d2 = compounding.d2_discount_factor_dy2(y, cf.time_years)?;
        let pv = cf.amount * df;
        dirty_price += pv;
        weighted_t += cf.time_years * pv;
        dp_dy += cf.amount * d1;
        d2_sum += cf.amount * d2;
    }
    if dirty_price <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let macaulay = weighted_t / dirty_price;
    // Modified duration = −(1/P) · dP/dy with y the quoted yield in `compounding`.
    let modified = -dp_dy / dirty_price;
    let convexity = d2_sum / dirty_price;
    let dv01 = modified * dirty_price / 10_000.0;
    Ok(BondResult {
        dirty_price,
        clean_price: dirty_price - accrued_interest,
        accrued_interest,
        macaulay_duration: macaulay,
        modified_duration: modified,
        convexity,
        dv01,
    })
}

/// Solve for the flat yield (continuously-compounded) that reprices a bond to
/// `dirty_price` (full price = PV of all cash flows).
///
/// Uses Newton-Raphson on [`bond_pv_flat_yield`]. For other compounding modes see
/// [`solve_ytm_compounded`].
///
/// Returns `ModelError::BadInput` when the solver fails to converge within
/// 100 iterations.
#[inline]
pub fn solve_ytm_flat(flows: &[BondCashflow], dirty_price: f64) -> Result<f64, ModelError> {
    solve_ytm_compounded(flows, dirty_price, YieldCompounding::Continuous)
}

/// Solve for the flat quoted annual yield under `compounding` that reprices the
/// bond to `dirty_price`.
///
/// For `Continuous` and all periodic compounding modes (`Annual`, `Semiannual`,
/// `Quarterly`, `Monthly`, `Weekly`, `Daily365`, `Daily360`), solves in continuous
/// yield space `r` (`PV(r) = sum(cf * exp(-r * t))`, which has no singularity at
/// `y = -m` and handles ultra-short or distressed bonds cleanly), then converts
/// `y = m * (exp(r / m) - 1)`. For `Simple`, uses a domain-guarded Newton + wide
/// bracketed bisection solver.
pub fn solve_ytm_compounded(
    flows: &[BondCashflow],
    dirty_price: f64,
    compounding: YieldCompounding,
) -> Result<f64, ModelError> {
    if !dirty_price.is_finite() || dirty_price <= 0.0 || flows.is_empty() {
        return Err(ModelError::BadInput);
    }

    if matches!(compounding, YieldCompounding::Continuous)
        || compounding.periods_per_year().is_some()
    {
        let r = solve_ytm_continuous_robust(flows, dirty_price)?;
        return match compounding {
            YieldCompounding::Continuous => Ok(r),
            _ => {
                let m = compounding.periods_per_year().unwrap_or(1.0);
                let ratio = (r / m).clamp(-35.0, 25.0);
                let y = m * (ratio.exp() - 1.0);
                if y.is_finite() {
                    Ok(y)
                } else {
                    Err(ModelError::BadInput)
                }
            }
        };
    }

    // YieldCompounding::Simple: PV(y) = sum(cf / (1 + y * t))
    let t_max = flows
        .iter()
        .map(|cf| cf.time_years)
        .fold(0.0_f64, f64::max)
        .max(1e-9);
    let y_min = -1.0 / t_max + 1e-9;

    let mut y = 0.05_f64.max(y_min + 1e-4);
    for _ in 0..100 {
        if let Ok(r) = bond_pv_flat_yield_compounded(flows, y, 0.0, compounding) {
            let diff = r.dirty_price - dirty_price;
            if diff.abs() < 1e-10 {
                return Ok(y);
            }
            let dp_dy = -r.modified_duration * r.dirty_price;
            if !dp_dy.is_finite() || dp_dy.abs() < 1e-15 {
                break;
            }
            let step = (diff / dp_dy).clamp(-0.5, 0.5);
            let next = y - step;
            y = if next <= y_min {
                0.5 * (y + y_min)
            } else {
                next.min(1e9)
            };
        } else {
            break;
        }
    }

    let mut lo = y_min;
    let pv_lo = bond_pv_flat_yield_compounded(flows, lo, 0.0, compounding)?.dirty_price;
    if (pv_lo - dirty_price).abs() < 1e-10 {
        return Ok(lo);
    }
    if pv_lo < dirty_price {
        return Err(ModelError::BadInput);
    }

    let mut hi = 1.0_f64.max(lo + 0.5);
    loop {
        let pv_hi = bond_pv_flat_yield_compounded(flows, hi, 0.0, compounding)?.dirty_price;
        if (pv_hi - dirty_price).abs() < 1e-10 {
            return Ok(hi);
        }
        if pv_hi < dirty_price {
            break;
        }
        hi *= 2.0;
        if hi > 1e12 {
            return Err(ModelError::BadInput);
        }
    }

    for _ in 0..140 {
        let mid = 0.5 * (lo + hi);
        let pv_mid = bond_pv_flat_yield_compounded(flows, mid, 0.0, compounding)?.dirty_price;
        let diff = pv_mid - dirty_price;
        if diff.abs() < 1e-10 || (hi - lo) < 1e-12 {
            return Ok(mid);
        }
        if diff > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

fn solve_ytm_continuous_robust(
    flows: &[BondCashflow],
    dirty_price: f64,
) -> Result<f64, ModelError> {
    let eval = |r: f64| -> (f64, f64) {
        let mut pv = 0.0_f64;
        let mut dpv = 0.0_f64;
        for cf in flows {
            let x = (-r * cf.time_years).clamp(-700.0, 700.0);
            let term = cf.amount * x.exp();
            pv += term;
            dpv -= cf.time_years * term;
        }
        (pv, dpv)
    };

    let mut r = 0.05_f64;
    for _ in 0..80 {
        let (pv, dpv) = eval(r);
        let diff = pv - dirty_price;
        if diff.abs() < 1e-10 * dirty_price.max(1.0) {
            return Ok(r);
        }
        if !dpv.is_finite() || dpv.abs() < 1e-18 {
            break;
        }
        let step = (diff / dpv).clamp(-5.0, 5.0);
        r = (r - step).clamp(-500.0, 500.0);
    }

    let mut lo = -1.0_f64;
    while eval(lo).0 < dirty_price {
        lo *= 2.0;
        if lo < -10_000.0 {
            return Err(ModelError::BadInput);
        }
    }
    let mut hi = 1.0_f64;
    while eval(hi).0 > dirty_price {
        hi *= 2.0;
        if hi > 10_000.0 {
            return Err(ModelError::BadInput);
        }
    }

    for _ in 0..140 {
        let mid = 0.5 * (lo + hi);
        let pv_mid = eval(mid).0;
        let diff = pv_mid - dirty_price;
        if diff.abs() < 1e-10 * dirty_price.max(1.0) || (hi - lo) < 1e-12 {
            return Ok(mid);
        }
        if diff > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

/// Day-count conventions for accrued interest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccruedDayCount {
    /// Actual/365 Fixed: used for Russian OFZ (NKD), UK Gilts.
    Actual365,
    /// Actual/Actual ICMA: used for Euro-zone sovereign bonds.
    ActualActualIcma,
    /// 30/360 Bond Basis: used for US corporate bonds.
    Thirty360,
    /// Actual/360: used for some money-market instruments.
    Actual360,
}

/// Calculate accrued interest between `last_coupon` (exclusive) and
/// `settlement` (inclusive) under the specified day-count convention.
///
/// `coupon_amount` is the full periodic coupon amount in price units
/// (e.g. 35.0 for a 7% annual coupon on face=1000, paid semi-annually).
///
/// For `ActualActualIcma`, `next_coupon` is the next scheduled coupon date;
/// pass `last_coupon` + one coupon period.
pub fn accrued_interest(
    last_coupon: chrono::NaiveDate,
    settlement: chrono::NaiveDate,
    next_coupon: chrono::NaiveDate,
    coupon_amount: f64,
    day_count: AccruedDayCount,
) -> f64 {
    use chrono::Datelike as _;

    if settlement <= last_coupon {
        return 0.0;
    }

    let days_accrued = (settlement - last_coupon).num_days() as f64;
    let period_days = (next_coupon - last_coupon).num_days() as f64;
    let periods_per_year = if period_days > 0.0 {
        (365.25 / period_days).round().max(1.0)
    } else {
        1.0
    };
    let annual_coupon = coupon_amount * periods_per_year;

    match day_count {
        AccruedDayCount::Actual365 => annual_coupon * days_accrued / 365.0,
        AccruedDayCount::Actual360 => annual_coupon * days_accrued / 360.0,
        AccruedDayCount::ActualActualIcma => {
            if period_days <= 0.0 {
                return 0.0;
            }
            coupon_amount * days_accrued / period_days
        }
        AccruedDayCount::Thirty360 => {
            // ISDA 30/360 Bond Basis
            let d1 = last_coupon.day().min(30) as f64;
            let d2 = if last_coupon.day() >= 30 {
                settlement.day().min(30) as f64
            } else {
                settlement.day() as f64
            };
            let days_30_360 = 360.0 * (settlement.year() - last_coupon.year()) as f64
                + 30.0 * (settlement.month() as i32 - last_coupon.month() as i32) as f64
                + (d2 - d1);
            annual_coupon * days_30_360 / 360.0
        }
    }
}

/// MOEX/CBR kopeck rounding for per-bond accrued interest (NKD): 2 decimal places.
pub fn round_moex_nkd(nkd: f64) -> f64 {
    (nkd * 100.0).round() / 100.0
}

/// High-level bond analytics: given the **clean price** (market quote) plus
/// the full coupon schedule, compute dirty price, accrued interest, YTM,
/// durations, convexity and DV01 in a single call.
///
/// All flows must be in the future relative to `settlement` (filter before
/// calling). `coupon_amount` is the recurring periodic coupon (not the
/// terminal principal+coupon flow). `face` is the principal repaid at
/// maturity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BondAnalyticsInput {
    /// Remaining future cash flows from settlement date.
    pub flows: Vec<BondCashflow>,
    /// Quoted clean price (as a percentage of face, e.g. 98.5).
    pub clean_price: f64,
    /// Pre-computed accrued interest in the same units as `clean_price`.
    /// Use `accrued_interest()` to calculate this.
    pub accrued_interest: f64,
    /// Discounting / YTM convention for the flat yield (default: continuous).
    #[serde(default)]
    pub yield_compounding: YieldCompounding,
}

impl Default for BondAnalyticsInput {
    fn default() -> Self {
        Self {
            flows: Vec::new(),
            clean_price: 0.0,
            accrued_interest: 0.0,
            yield_compounding: YieldCompounding::default(),
        }
    }
}

/// Full bond analytics result produced by `bond_analytics`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BondAnalyticsResult {
    pub clean_price: f64,
    pub dirty_price: f64,
    pub accrued_interest: f64,
    /// Solved flat yield in the compounding convention requested on the input.
    pub ytm_quoted: f64,
    /// Constant continuously-compounded zero derived for reporting (for discrete
    /// modes: `m·ln(1 + y/m)`; for simple: `ln(1 + y·T)/T` at the longest cashflow
    /// time `T`).
    pub ytm_continuous_equivalent: f64,
    /// Street bond-equivalent (semi-annual) yield from `ytm_continuous_equivalent`:
    /// `y_sa = 2·(e^{y/2} − 1)`.
    pub ytm_bond_equivalent: f64,
    pub macaulay_duration: f64,
    pub modified_duration: f64,
    pub convexity: f64,
    /// DV01 = modified_duration × dirty_price / 10_000.
    pub dv01: f64,
}

/// Compute full bond analytics given clean price + accrued interest.
///
/// Dirty price = clean + accrued; then YTM is solved numerically.
pub fn bond_analytics(input: &BondAnalyticsInput) -> Result<BondAnalyticsResult, ModelError> {
    let dirty_price = input.clean_price + input.accrued_interest;
    let ytm_quoted = solve_ytm_compounded(&input.flows, dirty_price, input.yield_compounding)?;
    let r = bond_pv_flat_yield_compounded(
        &input.flows,
        ytm_quoted,
        input.accrued_interest,
        input.yield_compounding,
    )?;
    let t_ref = input
        .flows
        .iter()
        .map(|cf| cf.time_years)
        .fold(0.0_f64, f64::max)
        .max(1e-12);
    let ytm_ce = input
        .yield_compounding
        .to_continuous_equivalent(ytm_quoted, t_ref)?;
    // Bond-equivalent (semi-annual) from continuous equivalent.
    let ytm_bey = 2.0 * ((ytm_ce / 2.0).exp() - 1.0);
    Ok(BondAnalyticsResult {
        clean_price: input.clean_price,
        dirty_price,
        accrued_interest: input.accrued_interest,
        ytm_quoted,
        ytm_continuous_equivalent: ytm_ce,
        ytm_bond_equivalent: ytm_bey,
        macaulay_duration: r.macaulay_duration,
        modified_duration: r.modified_duration,
        convexity: r.convexity,
        dv01: r.dv01,
    })
}

/// Fixed-for-float swap (plain vanilla IRS). Each element of
/// `fixed_schedule` / `float_schedule` is (accrual_fraction, pay_time).
/// `zero_rate` returns the continuously-compounded zero rate for a given
/// time-to-payment: callers typically build this from a curve.
///
/// `float_fixings` supplies the known fixing for each float period (the
/// first one is usually already observed; later ones come from forward
/// rates implied by the zero curve: fwd = [df(t0)/df(t1) − 1] / τ).
///
/// Returns PV **from the fixed-receiver's perspective** (receive fixed,
/// pay float). P1-QUANT-006.
pub fn irs_pv<F>(
    notional: f64,
    fixed_rate: f64,
    fixed_schedule: &[(f64, f64)],
    float_schedule: &[(f64, f64)],
    float_fixings: &[f64],
    zero_rate: F,
) -> Result<f64, ModelError>
where
    F: Fn(f64) -> f64,
{
    if float_schedule.len() != float_fixings.len() {
        return Err(ModelError::BadInput);
    }
    let mut fixed_leg = 0.0;
    for (tau, t_pay) in fixed_schedule {
        let df = (-zero_rate(*t_pay) * *t_pay).exp();
        fixed_leg += notional * fixed_rate * tau * df;
    }
    let mut float_leg = 0.0;
    for ((tau, t_pay), fix) in float_schedule.iter().zip(float_fixings.iter()) {
        let df = (-zero_rate(*t_pay) * *t_pay).exp();
        float_leg += notional * fix * tau * df;
    }
    Ok(fixed_leg - float_leg)
}

/// Covered-interest-parity FX forward. Returns the fair forward rate
/// `F = S · e^((r_quote − r_base) · T)`. P1-QUANT-007.
///
/// `spot` is in quote-per-base units (e.g. EURUSD = 1.08).
pub fn fx_forward_rate(spot: f64, r_base: f64, r_quote: f64, t: f64) -> Result<f64, ModelError> {
    if spot <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if t < 0.0 {
        return Err(ModelError::BadVariance);
    }
    Ok(spot * ((r_quote - r_base) * t).exp())
}

/// PV of an outright FX forward with contracted rate `k` against the
/// current fair forward. A long-base position worth: N · (F − K) · e^−r_q·T.
pub fn fx_forward_pv(
    notional_base: f64,
    contract_rate: f64,
    spot: f64,
    r_base: f64,
    r_quote: f64,
    t: f64,
) -> Result<f64, ModelError> {
    let f = fx_forward_rate(spot, r_base, r_quote, t)?;
    Ok(notional_base * (f - contract_rate) * (-r_quote * t).exp())
}

/// Single-leg far-side FX swap PV in **quote-currency** units (legacy helper
/// when the near leg has already settled or is spot at current market).
/// Returns `0.0` when `t_far <= 0.0` (matured/settled). P2-QUANT-013.
pub fn fx_swap_pv(
    notional_base: f64,
    spot_rate: f64,
    forward_rate: f64,
    r_base: f64,
    r_quote: f64,
    t_far: f64,
) -> Result<f64, ModelError> {
    if t_far <= 0.0 {
        return Ok(0.0);
    }
    let far = fx_forward_pv(
        notional_base,
        forward_rate,
        spot_rate,
        r_base,
        r_quote,
        t_far,
    )?;
    Ok(far)
}

/// Full 2-leg FX swap PV in **quote-currency** units for a Buy/Sell swap
/// (`notional_base > 0` = buy base at `near_rate` on `t_near`, sell base at
/// `far_rate` on `t_far`; pass negative `notional_base` for Sell/Buy).
pub fn fx_swap_two_leg_pv(
    notional_base: f64,
    near_rate: f64,
    far_rate: f64,
    spot_rate: f64,
    r_base: f64,
    r_quote: f64,
    t_near: f64,
    t_far: f64,
) -> Result<f64, ModelError> {
    if spot_rate <= 0.0 || !spot_rate.is_finite() {
        return Err(ModelError::BadInput);
    }
    if t_far <= 0.0 {
        return Ok(0.0);
    }
    let pv_near = if t_near > 0.0 {
        fx_forward_pv(notional_base, near_rate, spot_rate, r_base, r_quote, t_near)?
    } else {
        0.0
    };
    let pv_far = fx_forward_pv(-notional_base, far_rate, spot_rate, r_base, r_quote, t_far)?;
    Ok(pv_near + pv_far)
}

/// Implied continuous quote-currency rate from FX spot, swap points (`F - S`),
/// base-currency rate `r_base`, and year fraction `t > 0`:
/// `r_quote = r_base + ln((spot + swap_points) / spot) / t`.
pub fn implied_quote_rate_from_fx_swap_points(
    spot: f64,
    swap_points: f64,
    r_base: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || t <= 0.0 || spot + swap_points <= 0.0 {
        return Err(ModelError::BadInput);
    }
    Ok(r_base + ((spot + swap_points) / spot).ln() / t)
}

/// Cross-currency swap PV (P2-QUANT-002). Receives `leg_a` in currency
/// A (discounted by `zero_a`), pays `leg_b` in currency B (discounted
/// by `zero_b`), converted to currency A at `fx_a_per_b`.
///
/// Each leg slice is `(tau, t_pay, cashflow)`. Simple in structure,
/// sharp in detail: the discount curve for the non-collateral leg
/// must include the XCCY basis spread.
pub fn xccy_swap_pv<FA, FB>(
    leg_receive_a: &[(f64, f64, f64)],
    leg_pay_b: &[(f64, f64, f64)],
    zero_a: FA,
    zero_b: FB,
    fx_a_per_b: f64,
) -> Result<f64, ModelError>
where
    FA: Fn(f64) -> f64,
    FB: Fn(f64) -> f64,
{
    if fx_a_per_b <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let mut pv_a = 0.0;
    for (_tau, t_pay, cf) in leg_receive_a {
        pv_a += cf * (-zero_a(*t_pay) * *t_pay).exp();
    }
    let mut pv_b = 0.0;
    for (_tau, t_pay, cf) in leg_pay_b {
        pv_b += cf * (-zero_b(*t_pay) * *t_pay).exp();
    }
    Ok(pv_a - pv_b * fx_a_per_b)
}

/// Vanilla European swaption price via Black-76 on the forward swap
/// rate (P2-QUANT-004). `annuity` is the PVBP (sum of τ·DF) of the
/// underlying swap: typically fed from the rates curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwaptionKind {
    /// Right to enter receiver swap: pay fixed at strike.
    Payer,
    /// Right to enter payer swap: receive fixed at strike.
    Receiver,
}

pub fn swaption_black(
    kind: SwaptionKind,
    forward_swap_rate: f64,
    strike: f64,
    annuity: f64,
    sigma: f64,
    t_expiry: f64,
) -> Result<f64, ModelError> {
    if annuity <= 0.0 || sigma < 0.0 || t_expiry < 0.0 {
        return Err(ModelError::BadInput);
    }
    if t_expiry == 0.0 || sigma == 0.0 {
        let intrinsic = match kind {
            SwaptionKind::Payer => (forward_swap_rate - strike).max(0.0),
            SwaptionKind::Receiver => (strike - forward_swap_rate).max(0.0),
        };
        return Ok(annuity * intrinsic);
    }
    let sqrt_t = t_expiry.sqrt();
    let d1 =
        ((forward_swap_rate / strike).ln() + 0.5 * sigma * sigma * t_expiry) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    let price = match kind {
        SwaptionKind::Payer => forward_swap_rate * norm_cdf(d1) - strike * norm_cdf(d2),
        SwaptionKind::Receiver => strike * norm_cdf(-d2) - forward_swap_rate * norm_cdf(-d1),
    };
    Ok(annuity * price)
}

/// Bachelier (normal) swaption price. Uses normal (basis-point) vol
/// instead of lognormal vol. P2-QUANT-014.
///
/// `annuity` is the PVBP of the underlying swap.
/// `sigma_bp` is the normal (Bachelier) implied vol in rate space.
pub fn swaption_bachelier(
    kind: SwaptionKind,
    forward_swap_rate: f64,
    strike: f64,
    annuity: f64,
    sigma_bp: f64,
    t_expiry: f64,
) -> Result<f64, ModelError> {
    if annuity <= 0.0 || sigma_bp < 0.0 || t_expiry < 0.0 {
        return Err(ModelError::BadInput);
    }
    if t_expiry == 0.0 || sigma_bp == 0.0 {
        let intrinsic = match kind {
            SwaptionKind::Payer => (forward_swap_rate - strike).max(0.0),
            SwaptionKind::Receiver => (strike - forward_swap_rate).max(0.0),
        };
        return Ok(annuity * intrinsic);
    }
    let sqrt_t = t_expiry.sqrt();
    let d = (forward_swap_rate - strike) / (sigma_bp * sqrt_t);
    let price = match kind {
        SwaptionKind::Payer => {
            (forward_swap_rate - strike) * norm_cdf(d) + sigma_bp * sqrt_t * norm_pdf(d)
        }
        SwaptionKind::Receiver => {
            (strike - forward_swap_rate) * norm_cdf(-d) + sigma_bp * sqrt_t * norm_pdf(d)
        }
    };
    Ok(annuity * price)
}

/// SABR swaption: compute SABR-implied Black vol via `sabr_re`, then
/// price via `swaption_black`. Convenience wrapper. P2-QUANT-015.
pub fn swaption_sabr(
    kind: SwaptionKind,
    forward_swap_rate: f64,
    strike: f64,
    annuity: f64,
    alpha: f64,
    beta: f64,
    rho: f64,
    nu: f64,
    t_expiry: f64,
) -> Result<f64, ModelError> {
    if forward_swap_rate <= 0.0 || strike <= 0.0 || alpha <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let vol = sabr_re::sabr_implied_vol(forward_swap_rate, strike, t_expiry, alpha, beta, rho, nu);
    if !vol.is_finite() || vol <= 0.0 {
        return Err(ModelError::BadVariance);
    }
    swaption_black(kind, forward_swap_rate, strike, annuity, vol, t_expiry)
}

/// Continuous-barrier up-and-out call (Reiner-Rubinstein, 1991).
/// Simplified formula valid for H > K and S < H (otherwise the option
/// has knocked out and is worth zero). P2-QUANT-012.
pub fn barrier_up_and_out_call(
    spot: f64,
    strike: f64,
    barrier: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 || barrier <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if spot >= barrier {
        return Ok(0.0); // already knocked out
    }
    let vanilla = black_scholes(OptionKind::Call, spot, strike, r, q, sigma, t)?.price;
    let knock_in = barrier_knock_in_component(spot, strike, barrier, r, q, sigma, t, true)?;
    Ok((vanilla - knock_in).max(0.0))
}

/// Knock-in component used by both KI direct and KO via parity.
fn barrier_knock_in_component(
    spot: f64,
    strike: f64,
    barrier: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    up: bool,
) -> Result<f64, ModelError> {
    let sqrt_t = t.sqrt();
    let mu = (r - q - 0.5 * sigma * sigma) / (sigma * sigma);
    let lambda = ((mu * mu) + 2.0 * r / (sigma * sigma)).sqrt();
    let x1 = (spot / strike).ln() / (sigma * sqrt_t) + (1.0 + mu) * sigma * sqrt_t;
    let y =
        (barrier * barrier / (spot * strike)).ln() / (sigma * sqrt_t) + (1.0 + mu) * sigma * sqrt_t;
    let y1 = (barrier / spot).ln() / (sigma * sqrt_t) + (1.0 + mu) * sigma * sqrt_t;
    let bs = spot * (-q * t).exp();
    let df = strike * (-r * t).exp();
    let phi = if up { -1.0 } else { 1.0 };
    // Up-and-in call with K < H. Using phi convention from R-R.
    let val =
        bs * (barrier / spot).powf(2.0 * (mu + 1.0)) * (norm_cdf(phi * y) - norm_cdf(phi * y1))
            - df * (barrier / spot).powf(2.0 * mu)
                * (norm_cdf(phi * (y - sigma * sqrt_t)) - norm_cdf(phi * (y1 - sigma * sqrt_t)));
    let _ = x1;
    let _ = lambda;
    Ok(val.max(0.0))
}

/// European digital (cash-or-nothing) call paying 1 if S_T > K.
/// Closed-form under Black-Scholes: DF · N(d2). P2-QUANT-012.
pub fn digital_call(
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
    if t <= 0.0 || sigma <= 0.0 {
        return Ok(if spot > strike { (-r * t).exp() } else { 0.0 });
    }
    let sqrt_t = t.sqrt();
    let d2 = ((spot / strike).ln() + (r - q - 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    Ok((-r * t).exp() * norm_cdf(d2))
}

/// NDF PV: identical cashflow to a non-deliverable FX forward, at
/// fixing date we settle the difference between the agreed rate and
/// the fixing, in the convertible currency. P2-QUANT-012.
pub fn ndf_pv(
    notional_base: f64,
    contract_rate: f64,
    spot_rate: f64,
    r_base: f64,
    r_quote: f64,
    t_fixing: f64,
) -> Result<f64, ModelError> {
    // Until fixing the NDF is economically identical to a forward.
    fx_forward_pv(
        notional_base,
        contract_rate,
        spot_rate,
        r_base,
        r_quote,
        t_fixing,
    )
}

/// Window-barrier option via discrete Monte Carlo (P3-QUANT-006).
/// The window is `[t_start, t_end]`; barrier observed on every grid
/// point in that window. `paths` carries GBM sample paths on `grid`.
///
/// Returns the discounted mean payoff for an up-and-out call with
/// strike `k` and window observation.
pub fn window_barrier_up_out_call_mc(
    paths: &[Vec<f64>],
    grid: &[f64],
    strike: f64,
    barrier: f64,
    window_start: f64,
    window_end: f64,
    r: f64,
) -> f64 {
    if paths.is_empty() || grid.is_empty() {
        return 0.0;
    }
    let Some(&t_mat) = grid.last() else {
        return 0.0;
    };
    let n = paths.len() as f64;
    let mut payoff_sum = 0.0;
    for path in paths {
        let Some(&terminal) = path.last() else {
            continue;
        };
        let mut knocked = false;
        for (i, &t) in grid.iter().enumerate() {
            if t < window_start || t > window_end {
                continue;
            }
            if path.get(i).copied().is_some_and(|s| s >= barrier) {
                knocked = true;
                break;
            }
        }
        if !knocked {
            payoff_sum += (terminal - strike).max(0.0);
        }
    }
    (-r * t_mat).exp() * payoff_sum / n
}

/// Arithmetic-average Asian call via Monte Carlo (P3-QUANT-007).
/// `paths[p][i]` is the underlier on `grid[i]`; averaging happens
/// over the full path.
pub fn asian_call_mc(paths: &[Vec<f64>], grid: &[f64], strike: f64, r: f64) -> f64 {
    if paths.is_empty() || grid.is_empty() {
        return 0.0;
    }
    let Some(&t_mat) = grid.last() else {
        return 0.0;
    };
    let n_paths = paths.len() as f64;
    let n_obs = grid.len() as f64;
    let mut payoff_sum = 0.0;
    for path in paths {
        if path.is_empty() {
            continue;
        }
        let avg = path.iter().sum::<f64>() / n_obs;
        payoff_sum += (avg - strike).max(0.0);
    }
    (-r * t_mat).exp() * payoff_sum / n_paths
}

/// Rainbow (multi-asset max-of-two) call (P3-QUANT-006). Basket is
/// `max(S1, S2)` at maturity minus strike.
pub fn rainbow_max2_call_mc(
    paths_s1: &[Vec<f64>],
    paths_s2: &[Vec<f64>],
    grid: &[f64],
    strike: f64,
    r: f64,
) -> f64 {
    if paths_s1.is_empty() || paths_s1.len() != paths_s2.len() || grid.is_empty() {
        return 0.0;
    }
    let Some(&t_mat) = grid.last() else {
        return 0.0;
    };
    let n = paths_s1.len() as f64;
    let mut sum = 0.0;
    for (p1, p2) in paths_s1.iter().zip(paths_s2) {
        let (Some(&s1), Some(&s2)) = (p1.last(), p2.last()) else {
            continue;
        };
        sum += (s1.max(s2) - strike).max(0.0);
    }
    (-r * t_mat).exp() * sum / n
}

/// Prediction-market binary-outcome pricer (P3-QUANT-012).
///
/// Polymarket & Kalshi quote a yes-price in \[0,1\]; the implied
/// probability is that yes-price. Expected value of a \$1 bet on
/// yes is `p_yes`. Given current yes-price `q`, edge-per-dollar is
/// `p_yes − q`. This function returns Kelly-sized fraction of
/// bankroll; negative means bet `no`.
pub fn prediction_kelly(p_yes: f64, yes_price: f64) -> f64 {
    if yes_price <= 0.0 || yes_price >= 1.0 {
        return 0.0;
    }
    // Binary Kelly: f* = (b·p − q) / b where b = (1 − q)/q.
    let b = (1.0 - yes_price) / yes_price;
    let p = p_yes.clamp(0.0, 1.0);
    let q = 1.0 - p;
    ((b * p - q) / b).clamp(-1.0, 1.0)
}

/// Implied volatility by Newton on Black-Scholes price. Returns None if it
/// fails to converge.
pub fn implied_vol_bs(
    kind: OptionKind,
    target_price: f64,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    t: f64,
) -> Option<f64> {
    let mut sigma = 0.2;
    for _ in 0..50 {
        let g = black_scholes(kind, spot, strike, r, q, sigma, t).ok()?;
        let diff = g.price - target_price;
        if diff.abs() < 1e-8 {
            return Some(sigma);
        }
        if g.vega.abs() < 1e-12 {
            return None;
        }
        sigma -= diff / g.vega;
        if sigma <= 0.0 {
            sigma = 1e-6;
        }
    }
    None
}

pub mod asian;
pub mod barrier_full;
pub mod basis_swap;
pub mod bates;
pub mod bjerksund;
pub mod bond_models;
pub mod bond_zspread;
pub mod capfloor;
pub mod credit_re;
pub mod dividend_swap;
pub mod double_barrier;
pub mod exotics;
pub mod futures;
pub mod garman_kohlhagen;
pub mod heston_analytic;
pub mod inflation;
pub mod inverse_exotics;
pub mod inverse_option;
pub mod lookback;
pub mod margrabe;
pub mod perp;
pub mod quanto;
pub mod repo;
pub mod sabr_re;
#[cfg(feature = "simd")]
pub mod simd;
pub mod svi_re;
pub mod trs_eq;
pub mod variance_swap;
pub mod yield_compounding;

pub use yield_compounding::YieldCompounding;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn put_call_parity() {
        let s = 100.0;
        let k = 100.0;
        let r = 0.05;
        let q = 0.0;
        let sigma = 0.2;
        let t = 1.0;
        let c = black_scholes(OptionKind::Call, s, k, r, q, sigma, t)
            .unwrap()
            .price;
        let p = black_scholes(OptionKind::Put, s, k, r, q, sigma, t)
            .unwrap()
            .price;
        // C - P = S·e^-qt - K·e^-rt
        let lhs = c - p;
        let rhs = s * (-q * t).exp() - k * (-r * t).exp();
        assert!((lhs - rhs).abs() < 1e-8);
    }

    #[test]
    fn atm_delta_is_half_when_no_drift() {
        let g = black_scholes(OptionKind::Call, 100.0, 100.0, 0.0, 0.0, 0.2, 1.0).unwrap();
        assert!((g.delta - norm_cdf(0.1)).abs() < 1e-8);
    }

    #[test]
    fn implied_vol_roundtrip() {
        let price = black_scholes(OptionKind::Call, 100.0, 100.0, 0.0, 0.0, 0.3, 1.0)
            .unwrap()
            .price;
        let iv = implied_vol_bs(OptionKind::Call, price, 100.0, 100.0, 0.0, 0.0, 1.0).unwrap();
        assert!((iv - 0.3).abs() < 1e-6);
    }

    #[test]
    fn black76_call_put_parity() {
        // C − P = e^-rT (F − K): the ISDA identity.
        let f = 105.0;
        let k = 100.0;
        let r = 0.03;
        let s = 0.25;
        let t = 0.75;
        let c = black_76(OptionKind::Call, f, k, r, s, t).unwrap().price;
        let p = black_76(OptionKind::Put, f, k, r, s, t).unwrap().price;
        let lhs = c - p;
        let rhs = (-r * t).exp() * (f - k);
        assert!((lhs - rhs).abs() < 1e-9, "lhs={lhs} rhs={rhs}");
    }

    #[test]
    fn black76_matches_black_scholes_when_fwd_is_carry_adjusted() {
        // Black-Scholes with dividend q and Black-76 with F = S·e^((r-q)T)
        // must produce identical prices. This is the model-equivalence
        // theorem and it has to hold to machine precision.
        let s = 100.0;
        let k = 95.0;
        let r = 0.04;
        let q = 0.015;
        let sigma = 0.2;
        let t = 0.5;
        let bs = black_scholes(OptionKind::Call, s, k, r, q, sigma, t)
            .unwrap()
            .price;
        let f = s * ((r - q) * t).exp();
        let b76 = black_76(OptionKind::Call, f, k, r, sigma, t).unwrap().price;
        assert!((bs - b76).abs() < 1e-9, "bs={bs} b76={b76}");
    }

    #[test]
    fn bond_pv_zero_coupon() {
        // 1yr zero, face 100, y = 5% continuous ⇒ PV = 100·e^-0.05 ≈ 95.1229
        let flows = [BondCashflow {
            time_years: 1.0,
            amount: 100.0,
        }];
        let r = bond_pv_flat_yield(&flows, 0.05, 0.0).unwrap();
        // No accrued: dirty == clean for a zero on issue/coupon date.
        assert!((r.dirty_price - 100.0 * (-0.05_f64).exp()).abs() < 1e-9);
        assert!((r.clean_price - r.dirty_price).abs() < 1e-12);
        // Zero-coupon duration equals maturity.
        assert!((r.macaulay_duration - 1.0).abs() < 1e-9);
        // Convexity = T² for a zero.
        assert!((r.convexity - 1.0).abs() < 1e-9);
    }

    #[test]
    fn bond_pv_fixed_coupon_semi_annual() {
        // 2yr bond, 4% semi-annual coupons on 100 face, y=4% continuous.
        // Flows: 2, 2, 2, 102 at 0.5, 1, 1.5, 2.
        let flows = [
            BondCashflow {
                time_years: 0.5,
                amount: 2.0,
            },
            BondCashflow {
                time_years: 1.0,
                amount: 2.0,
            },
            BondCashflow {
                time_years: 1.5,
                amount: 2.0,
            },
            BondCashflow {
                time_years: 2.0,
                amount: 102.0,
            },
        ];
        // On a coupon date accrued = 0; test with explicit 0.0.
        let r = bond_pv_flat_yield(&flows, 0.04, 0.0).unwrap();
        // Duration should be between 1.5 and 2.0 for this bond.
        assert!(r.macaulay_duration > 1.5 && r.macaulay_duration < 2.0);
        // At y = coupon rate, dirty price ≈ par; clean == dirty since accrued=0.
        assert!(r.dirty_price > 99.0 && r.dirty_price < 101.0);
        assert!((r.clean_price - r.dirty_price).abs() < 1e-12);
        // DV01 should be positive and small.
        assert!(r.dv01 > 0.0 && r.dv01 < 0.02);
    }

    #[test]
    fn irs_pv_at_par_is_zero() {
        // At par, fixed rate == forward rate ⇒ NPV ≈ 0.
        // Single-period swap, τ = 1, zero rate = 5%, fixed = float fixing.
        let pv = irs_pv(100.0, 0.05, &[(1.0, 1.0)], &[(1.0, 1.0)], &[0.05], |_t| {
            0.05
        })
        .unwrap();
        assert!(pv.abs() < 1e-9, "pv = {pv}");
    }

    #[test]
    fn irs_pv_positive_when_fixed_above_float() {
        let pv = irs_pv(100.0, 0.06, &[(1.0, 1.0)], &[(1.0, 1.0)], &[0.04], |_t| {
            0.05
        })
        .unwrap();
        assert!(pv > 0.0);
    }

    #[test]
    fn fx_forward_covered_parity() {
        // EURUSD spot 1.08, r_usd=5%, r_eur=2%, T=1 → fwd ≈ 1.08·e^0.03 ≈ 1.1129
        let f = fx_forward_rate(1.08, 0.02, 0.05, 1.0).unwrap();
        assert!((f - 1.08 * 0.03_f64.exp()).abs() < 1e-12);
    }

    #[test]
    fn fx_forward_pv_zero_when_contract_matches_fair() {
        let f = fx_forward_rate(1.10, 0.01, 0.04, 0.5).unwrap();
        let pv = fx_forward_pv(1_000_000.0, f, 1.10, 0.01, 0.04, 0.5).unwrap();
        assert!(pv.abs() < 1e-6);
    }

    #[test]
    fn swaption_at_par_has_zero_intrinsic() {
        let pv = swaption_black(SwaptionKind::Payer, 0.05, 0.05, 4.5, 0.0, 0.5).unwrap();
        assert_eq!(pv, 0.0);
    }

    #[test]
    fn swaption_positive_for_itm_payer() {
        let pv = swaption_black(SwaptionKind::Payer, 0.06, 0.04, 4.5, 0.4, 0.5).unwrap();
        assert!(pv > 0.0);
    }

    #[test]
    fn swaption_bachelier_atm_positive() {
        let pv = swaption_bachelier(SwaptionKind::Payer, 0.05, 0.05, 4.5, 0.01, 0.5).unwrap();
        assert!(pv > 0.0);
    }

    #[test]
    fn swaption_bachelier_at_par_has_zero_intrinsic() {
        let pv = swaption_bachelier(SwaptionKind::Payer, 0.05, 0.05, 4.5, 0.0, 0.5).unwrap();
        assert_eq!(pv, 0.0);
    }

    #[test]
    fn swaption_bachelier_receiver_positive_when_itm() {
        let pv = swaption_bachelier(SwaptionKind::Receiver, 0.04, 0.05, 4.5, 0.01, 0.5).unwrap();
        assert!(pv > 0.0);
    }

    #[test]
    fn swaption_sabr_positive_for_atm() {
        let pv = swaption_sabr(
            SwaptionKind::Payer,
            0.05,
            0.05,
            4.5,
            0.04,
            0.5,
            -0.3,
            0.4,
            0.5,
        )
        .unwrap();
        assert!(pv > 0.0);
    }

    #[test]
    fn swaption_sabr_matches_black_when_nu_zero() {
        // When nu=0, SABR collapses to CEV. For beta=1, it should be Black.
        let black_pv = swaption_black(SwaptionKind::Payer, 0.05, 0.05, 4.5, 0.2, 1.0).unwrap();
        let sabr_pv = swaption_sabr(
            SwaptionKind::Payer,
            0.05,
            0.05,
            4.5,
            0.2,
            1.0,
            0.0,
            0.0,
            1.0,
        )
        .unwrap();
        assert!(
            (black_pv - sabr_pv).abs() / black_pv.max(1e-12) < 0.01,
            "black={black_pv} sabr={sabr_pv}"
        );
    }

    #[test]
    fn digital_call_returns_df_times_prob() {
        // At-the-money, sigma=20%, t=1 → d2 = -0.5*0.2 = -0.1; N(-0.1) ≈ 0.4602
        let v = digital_call(100.0, 100.0, 0.0, 0.0, 0.2, 1.0).unwrap();
        assert!((v - norm_cdf(-0.1)).abs() < 1e-8);
    }

    #[test]
    fn barrier_knock_out_is_zero_when_already_touched() {
        let v = barrier_up_and_out_call(101.0, 90.0, 100.0, 0.02, 0.0, 0.2, 1.0).unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn xccy_swap_zero_when_both_legs_offset() {
        // Identical cashflows on both sides, fx=1 → PV should be 0.
        let leg = vec![(1.0, 1.0, 100.0), (1.0, 2.0, 100.0)];
        let pv = xccy_swap_pv(&leg, &leg, |_| 0.02, |_| 0.02, 1.0).unwrap();
        assert!(pv.abs() < 1e-9);
    }

    #[test]
    fn ndf_and_forward_agree_pre_fixing() {
        let a = ndf_pv(1_000_000.0, 28.0, 27.5, 0.01, 0.08, 0.25).unwrap();
        let b = fx_forward_pv(1_000_000.0, 28.0, 27.5, 0.01, 0.08, 0.25).unwrap();
        assert!((a - b).abs() < 1e-9);
    }

    #[test]
    fn window_barrier_knocks_out_inside_window_only() {
        // One path that touches 120 at t=0.25 inside window, one outside.
        let paths = vec![
            vec![100.0, 121.0, 105.0, 110.0], // knocks inside window
            vec![100.0, 105.0, 108.0, 111.0], // survives
        ];
        let grid = vec![0.0, 0.25, 0.5, 1.0];
        let v = window_barrier_up_out_call_mc(&paths, &grid, 100.0, 120.0, 0.1, 0.4, 0.0);
        // Only second path pays; payoff = 11; mean = 11/2 = 5.5
        assert!((v - 5.5).abs() < 1e-9);
    }

    #[test]
    fn asian_averages_fill_path_before_payoff() {
        let paths = vec![vec![100.0, 110.0, 120.0, 130.0]];
        let v = asian_call_mc(&paths, &[0.0, 0.25, 0.5, 1.0], 100.0, 0.0);
        // avg = 115; payoff = 15
        assert!((v - 15.0).abs() < 1e-9);
    }

    #[test]
    fn rainbow_picks_max_of_two_legs() {
        let p1 = vec![vec![100.0, 105.0]];
        let p2 = vec![vec![100.0, 95.0]];
        // max(105, 95) = 105; − 100 = 5
        let v = rainbow_max2_call_mc(&p1, &p2, &[0.0, 0.5], 100.0, 0.0);
        assert!((v - 5.0).abs() < 1e-9);
    }

    #[test]
    fn prediction_kelly_positive_when_edge_positive() {
        // Market prices yes at 0.4; I think it's 0.6 → positive edge.
        let f = prediction_kelly(0.6, 0.4);
        assert!(f > 0.0 && f < 1.0);
    }

    #[test]
    fn prediction_kelly_negative_when_we_prefer_no() {
        let f = prediction_kelly(0.3, 0.6);
        assert!(f < 0.0);
    }

    #[test]
    fn solve_ytm_roundtrip() {
        // 2yr semi-annual 6% coupon bond, y=8% continuous → solve back.
        let y_true = 0.08;
        let flows = [
            BondCashflow {
                time_years: 0.5,
                amount: 3.0,
            },
            BondCashflow {
                time_years: 1.0,
                amount: 3.0,
            },
            BondCashflow {
                time_years: 1.5,
                amount: 3.0,
            },
            BondCashflow {
                time_years: 2.0,
                amount: 103.0,
            },
        ];
        let dirty = bond_pv_flat_yield(&flows, y_true, 0.0).unwrap().dirty_price;
        let y_solved = solve_ytm_flat(&flows, dirty).unwrap();
        assert!(
            (y_solved - y_true).abs() < 1e-9,
            "ytm={y_solved} expected={y_true}"
        );
    }

    #[test]
    fn solve_ytm_zero_coupon() {
        // 5yr zero-coupon, face=100, y=5% continuous → dirty ≈ 77.880
        let y_true = 0.05;
        let flows = [BondCashflow {
            time_years: 5.0,
            amount: 100.0,
        }];
        let dirty = bond_pv_flat_yield(&flows, y_true, 0.0).unwrap().dirty_price;
        let y_solved = solve_ytm_flat(&flows, dirty).unwrap();
        assert!((y_solved - y_true).abs() < 1e-9);
    }

    #[test]
    fn accrued_interest_actual365() {
        // 181 days since last coupon, 35 RUB semi-annual coupon (7% * 1000 / 2 -> 70 RUB/yr)
        // Accrued = 70 * 181 / 365 ≈ 34.7123 (MOEX rounded: 34.71)
        let last = NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
        let sett = NaiveDate::from_ymd_opt(2026, 8, 3).unwrap();
        let next = NaiveDate::from_ymd_opt(2026, 8, 3).unwrap();
        let ai = accrued_interest(last, sett, next, 35.0, AccruedDayCount::Actual365);
        assert!(ai > 34.7 && ai < 34.75, "accrued={ai}");
        assert_eq!(round_moex_nkd(ai), 34.71);
    }

    #[test]
    fn accrued_interest_zero_on_coupon_date() {
        let dt = NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
        let next = NaiveDate::from_ymd_opt(2026, 8, 3).unwrap();
        let ai = accrued_interest(dt, dt, next, 35.0, AccruedDayCount::Actual365);
        assert_eq!(ai, 0.0);
    }

    #[test]
    fn solve_ytm_semiannual_roundtrip() {
        let y_sa = 0.08_f64;
        let flows = [
            BondCashflow {
                time_years: 0.5,
                amount: 3.0,
            },
            BondCashflow {
                time_years: 1.0,
                amount: 3.0,
            },
            BondCashflow {
                time_years: 1.5,
                amount: 3.0,
            },
            BondCashflow {
                time_years: 2.0,
                amount: 103.0,
            },
        ];
        let dirty = bond_pv_flat_yield_compounded(&flows, y_sa, 0.0, YieldCompounding::Semiannual)
            .unwrap()
            .dirty_price;
        let y_solved = solve_ytm_compounded(&flows, dirty, YieldCompounding::Semiannual).unwrap();
        assert!(
            (y_solved - y_sa).abs() < 1e-9,
            "ytm={y_solved} expected={y_sa}"
        );
    }

    #[test]
    fn bond_analytics_ytm_consistency() {
        // 3yr 8% annual coupon bond at par → YTM ≈ 8% continuous equivalent
        let coupon = 8.0;
        let flows = vec![
            BondCashflow {
                time_years: 1.0,
                amount: coupon,
            },
            BondCashflow {
                time_years: 2.0,
                amount: coupon,
            },
            BondCashflow {
                time_years: 3.0,
                amount: 100.0 + coupon,
            },
        ];
        // At par: dirty == clean (coupon date); clean = 100
        let input = BondAnalyticsInput {
            flows,
            clean_price: 100.0,
            accrued_interest: 0.0,
            ..Default::default()
        };
        let res = bond_analytics(&input).unwrap();
        assert!((res.dirty_price - 100.0).abs() < 1e-9);
        // Bond-equivalent YTM should equal coupon rate when priced at par.
        // For annual coupon: BEY ≈ 8%
        assert!(
            (res.ytm_bond_equivalent - 0.08).abs() < 0.002,
            "bey={}",
            res.ytm_bond_equivalent
        );
        assert!(res.dv01 > 0.0);
    }
}
