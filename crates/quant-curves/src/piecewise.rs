//! Generic multi-instrument `PiecewiseYieldCurve` bootstrapper driven by composable [`RateHelper`]s.
//!
//! Analogous to QuantLib's `PiecewiseYieldCurve<Discount, LogLinear>` with Deposit, OIS,
//! and Par Swap helpers. Uses log-linear discount-factor interpolation so forward rates
//! are piecewise-constant and every calibration helper reprices to `< 1e-10` NPV.

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_math::{bisect, brent};
use serde::{Deserialize, Serialize};

use crate::{Curve, CurveError};

/// Calibration instrument helper for [`PiecewiseYieldCurve::bootstrap`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RateHelper {
    /// Money-market deposit with simple interest: `DF(T) = 1 / (1 + r * T)`.
    Deposit { tenor_years: f64, rate: f64 },
    /// Overnight-indexed swap (single-payment for `<= 1Y`, periodic for `> 1Y`).
    Ois {
        tenor_years: f64,
        par_rate: f64,
        pay_freq: u32,
    },
    /// Vanilla par fixed-vs-floating swap with fixed leg paying `fixed_freq` times/year.
    Swap {
        tenor_years: f64,
        par_rate: f64,
        fixed_freq: u32,
    },
    /// Forward Rate Agreement `[start_years, end_years]` with simple forward rate `rate`.
    Fra {
        start_years: f64,
        end_years: f64,
        rate: f64,
    },
    /// IMM Interest-Rate Future `[start_years, end_years]` quoted as `price` (e.g. 95.25 = 4.75%)
    /// with optional convexity adjustment `convexity_adj` subtracted from implied rate.
    Futures {
        start_years: f64,
        end_years: f64,
        price: f64,
        convexity_adj: f64,
    },
    /// Fixed-rate bullet bond (face = 100.0) quoted at `clean_price` (par = 100.0).
    FixedRateBond {
        tenor_years: f64,
        coupon_rate: f64,
        freq: u32,
        clean_price: f64,
    },
}

impl RateHelper {
    pub fn maturity(&self) -> f64 {
        match *self {
            RateHelper::Deposit { tenor_years, .. }
            | RateHelper::Ois { tenor_years, .. }
            | RateHelper::Swap { tenor_years, .. }
            | RateHelper::FixedRateBond { tenor_years, .. } => tenor_years,
            RateHelper::Fra { end_years, .. } | RateHelper::Futures { end_years, .. } => end_years,
        }
    }

    /// Single-curve repricing residual (NPV for unit notional; zero at exact calibration).
    pub fn residual(&self, curve: &dyn Curve) -> f64 {
        self.residual_dual_curve(curve, curve)
    }

    /// Dual-curve repricing residual using `proj_curve` for forward projection and
    /// `disc_curve` for cashflow discounting (QuantLib exogenous-discount multi-curve bootstrap).
    pub fn residual_dual_curve(&self, proj_curve: &dyn Curve, disc_curve: &dyn Curve) -> f64 {
        match *self {
            RateHelper::Deposit { tenor_years, rate } => {
                let df = proj_curve.discount_factor(tenor_years);
                df * (1.0 + rate * tenor_years) - 1.0
            }
            RateHelper::Fra {
                start_years,
                end_years,
                rate,
            } => forward_residual(proj_curve, start_years, end_years, rate),
            RateHelper::Futures {
                start_years,
                end_years,
                price,
                convexity_adj,
            } => {
                let fwd_rate = (100.0 - price) / 100.0 - convexity_adj;
                forward_residual(proj_curve, start_years, end_years, fwd_rate)
            }
            RateHelper::Ois {
                tenor_years,
                par_rate,
                pay_freq,
            } => {
                if tenor_years <= 1.0 + 1e-9 {
                    let df = proj_curve.discount_factor(tenor_years);
                    df * (1.0 + par_rate * tenor_years) - 1.0
                } else {
                    par_swap_residual_dual(proj_curve, disc_curve, tenor_years, par_rate, pay_freq)
                }
            }
            RateHelper::Swap {
                tenor_years,
                par_rate,
                fixed_freq,
            } => par_swap_residual_dual(proj_curve, disc_curve, tenor_years, par_rate, fixed_freq),
            RateHelper::FixedRateBond {
                tenor_years,
                coupon_rate,
                freq,
                clean_price,
            } => bond_residual(disc_curve, tenor_years, coupon_rate, freq, clean_price),
        }
    }
}

/// Payment times of a schedule with `freq` periods a year, the last one falling on `tenor_years`.
fn payment_times(tenor_years: f64, freq: u32) -> impl Iterator<Item = f64> {
    let dt = 1.0 / f64::from(freq.max(1));
    let n = (tenor_years / dt).round().max(1.0);
    std::iter::successors(Some(1.0_f64), |i| Some(i + 1.0))
        .take_while(move |&i| i <= n)
        .map(move |i| if i < n { i * dt } else { tenor_years })
}

fn forward_residual(proj_curve: &dyn Curve, start_years: f64, end_years: f64, rate: f64) -> f64 {
    let tau = (end_years - start_years).max(1e-12);
    let df_s = proj_curve.discount_factor(start_years);
    let df_e = proj_curve.discount_factor(end_years);
    df_e * (1.0 + rate * tau) - df_s
}

fn bond_residual(
    disc_curve: &dyn Curve,
    tenor_years: f64,
    coupon_rate: f64,
    freq: u32,
    clean_price: f64,
) -> f64 {
    let mut pv = 0.0;
    let mut prev = 0.0;
    for t in payment_times(tenor_years, freq) {
        let tau = t - prev;
        pv += 100.0 * coupon_rate * tau * disc_curve.discount_factor(t);
        prev = t;
    }
    pv += 100.0 * disc_curve.discount_factor(tenor_years);
    (pv - clean_price) / 100.0
}

fn par_swap_residual_dual(
    proj_curve: &dyn Curve,
    disc_curve: &dyn Curve,
    tenor_years: f64,
    par_rate: f64,
    freq: u32,
) -> f64 {
    let mut fixed_pv = 0.0;
    let mut float_pv = 0.0;
    let mut prev = 0.0;
    for t in payment_times(tenor_years, freq) {
        let tau = t - prev;
        let df_disc = disc_curve.discount_factor(t);
        fixed_pv += par_rate * tau * df_disc;
        let p_prev = proj_curve.discount_factor(prev);
        let p_curr = proj_curve.discount_factor(t).max(1e-30);
        let fwd_rate = (p_prev / p_curr - 1.0) / tau.max(1e-12);
        float_pv += fwd_rate * tau * df_disc;
        prev = t;
    }
    fixed_pv - float_pv
}

/// Discount factor at `t`, log-linear between pillars and flat in the zero rate outside them.
///
/// NaN if `t` is NaN, or if the pillars are unsorted or lack a discount factor.
pub(crate) fn log_linear_df(tenors: &[f64], dfs: &[f64], t: f64) -> f64 {
    if t <= 0.0 || tenors.is_empty() {
        return 1.0;
    }
    pillar_df(tenors, dfs, t).unwrap_or(f64::NAN)
}

fn pillar_df(tenors: &[f64], dfs: &[f64], t: f64) -> Option<f64> {
    let first = *tenors.first()?;
    if t <= first {
        return Some(flat_zero_df(first, *dfs.first()?, t));
    }
    let last = tenors.len().checked_sub(1)?;
    let last_tenor = *tenors.get(last)?;
    if t >= last_tenor {
        return Some(flat_zero_df(last_tenor, *dfs.get(last)?, t));
    }
    let above = tenors.partition_point(|&x| x < t);
    let below = above.checked_sub(1)?;
    let (t0, t1) = (*tenors.get(below)?, *tenors.get(above)?);
    let (ln0, ln1) = (dfs.get(below)?.ln(), dfs.get(above)?.ln());
    let w = (t - t0) / (t1 - t0);
    Some((ln0 + w * (ln1 - ln0)).exp())
}

/// Discount factor at `t` under the constant zero rate implied by `df` at `tenor`.
fn flat_zero_df(tenor: f64, df: f64, t: f64) -> f64 {
    let zero = -df.ln() / tenor;
    (-zero * t).exp()
}

/// Date-aware piecewise log-linear discount-factor yield curve.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PiecewiseYieldCurve {
    pub reference_date: NaiveDate,
    pub day_count: DayCountConvention,
    pub tenors: Vec<f64>,
    pub discount_factors: Vec<f64>,
}

impl PiecewiseYieldCurve {
    /// Construct from pre-computed `(tenor, discount_factor)` pillars.
    pub fn from_pillars(
        reference_date: NaiveDate,
        day_count: DayCountConvention,
        tenors: Vec<f64>,
        discount_factors: Vec<f64>,
    ) -> Result<Self, CurveError> {
        if tenors.is_empty() {
            return Err(CurveError::Empty);
        }
        if tenors.len() != discount_factors.len() {
            return Err(CurveError::PillarMismatch(format!(
                "{} tenors vs {} discount factors",
                tenors.len(),
                discount_factors.len()
            )));
        }
        let mut prev_t = 0.0;
        for (&t, &df) in tenors.iter().zip(discount_factors.iter()) {
            if !t.is_finite() || t <= prev_t {
                return Err(CurveError::PillarMismatch(format!(
                    "tenors must be strictly ascending and positive (got {t} after {prev_t})"
                )));
            }
            if !df.is_finite() || df <= 0.0 {
                return Err(CurveError::PillarMismatch(format!(
                    "discount factor at {t}y must be positive and finite (got {df})"
                )));
            }
            prev_t = t;
        }
        Ok(Self {
            reference_date,
            day_count,
            tenors,
            discount_factors,
        })
    }

    /// Bootstrap a single-curve [`PiecewiseYieldCurve`] from an unsorted slice of [`RateHelper`]s.
    pub fn bootstrap(
        reference_date: NaiveDate,
        day_count: DayCountConvention,
        helpers: &[RateHelper],
    ) -> Result<Self, CurveError> {
        Self::bootstrap_internal(reference_date, day_count, helpers, None)
    }

    /// Bootstrap a projection [`PiecewiseYieldCurve`] using an exogenous `discount_curve`
    /// (QuantLib dual-curve OIS-discounted IBOR bootstrapping).
    pub fn bootstrap_with_discount(
        reference_date: NaiveDate,
        day_count: DayCountConvention,
        helpers: &[RateHelper],
        discount_curve: &dyn Curve,
    ) -> Result<Self, CurveError> {
        Self::bootstrap_internal(reference_date, day_count, helpers, Some(discount_curve))
    }

    fn bootstrap_internal(
        reference_date: NaiveDate,
        day_count: DayCountConvention,
        helpers: &[RateHelper],
        exogenous_disc: Option<&dyn Curve>,
    ) -> Result<Self, CurveError> {
        if helpers.is_empty() {
            return Err(CurveError::Empty);
        }
        let mut sorted: Vec<RateHelper> = helpers.to_vec();
        sorted.sort_by(|a, b| a.maturity().total_cmp(&b.maturity()));

        let mut tenors: Vec<f64> = Vec::with_capacity(sorted.len());
        let mut dfs: Vec<f64> = Vec::with_capacity(sorted.len());

        for helper in sorted {
            let t = helper.maturity();
            if !t.is_finite() || t <= 0.0 {
                return Err(CurveError::PillarMismatch(format!(
                    "non-positive helper maturity {t}"
                )));
            }
            if let Some(&prev_t) = tenors.last() {
                if (t - prev_t).abs() < 1e-12 {
                    return Err(CurveError::PillarMismatch(format!(
                        "duplicate helper maturity {t}y"
                    )));
                }
            }
            let f = |df_t: f64| -> f64 {
                let mut ts = tenors.clone();
                let mut ds = dfs.clone();
                ts.push(t);
                ds.push(df_t);
                let trial = PiecewiseYieldCurve {
                    reference_date,
                    day_count,
                    tenors: ts,
                    discount_factors: ds,
                };
                match exogenous_disc {
                    Some(disc) => helper.residual_dual_curve(&trial, disc),
                    None => helper.residual(&trial),
                }
            };

            let df_t = brent(&f, 1e-6, 2.0, 1e-13, 100)
                .or_else(|_| bisect(&f, 1e-12, 10.0, 1e-13, 250))
                .map_err(|e| {
                    CurveError::PillarMismatch(format!(
                        "bootstrap failed at maturity {t}y: {e}"
                    ))
                })?;
            tenors.push(t);
            dfs.push(df_t);
        }

        Self::from_pillars(reference_date, day_count, tenors, dfs)
    }
}

impl Curve for PiecewiseYieldCurve {
    fn discount_factor(&self, t: f64) -> f64 {
        log_linear_df(&self.tenors, &self.discount_factors, t)
    }

    fn zero_rate(&self, t: f64) -> f64 {
        if t <= 1e-12 {
            return match (self.tenors.first(), self.discount_factors.first()) {
                (None, _) => 0.0,
                (Some(tenor), Some(df)) => -df.ln() / tenor,
                (Some(_), None) => f64::NAN,
            };
        }
        -self.discount_factor(t).ln() / t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_discount_factor_or_nan_time_gives_nan() {
        let curve = PiecewiseYieldCurve {
            reference_date: NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
            day_count: DayCountConvention::Act365F,
            tenors: vec![1.0, 2.0],
            discount_factors: vec![0.95],
        };
        assert_eq!(curve.discount_factor(1.0), 0.95_f64.ln().exp());
        assert!(curve.discount_factor(1.5).is_nan());
        assert!(curve.discount_factor(3.0).is_nan());
        assert!(curve.discount_factor(f64::NAN).is_nan());
    }

    #[test]
    fn piecewise_bootstrap_reprices_deposits_and_swaps_to_1e_10() {
        let ref_date = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let helpers = vec![
            RateHelper::Deposit {
                tenor_years: 0.25,
                rate: 0.042,
            },
            RateHelper::Deposit {
                tenor_years: 0.5,
                rate: 0.044,
            },
            RateHelper::Ois {
                tenor_years: 1.0,
                par_rate: 0.045,
                pay_freq: 1,
            },
            RateHelper::Swap {
                tenor_years: 2.0,
                par_rate: 0.047,
                fixed_freq: 2,
            },
            RateHelper::Swap {
                tenor_years: 5.0,
                par_rate: 0.050,
                fixed_freq: 2,
            },
            RateHelper::Swap {
                tenor_years: 10.0,
                par_rate: 0.052,
                fixed_freq: 2,
            },
        ];

        let curve = PiecewiseYieldCurve::bootstrap(
            ref_date,
            DayCountConvention::Act365F,
            &helpers,
        )
        .unwrap();

        for h in &helpers {
            let res = h.residual(&curve);
            assert!(
                res.abs() < 1e-10,
                "helper {:?} residual {} exceeds 1e-10",
                h,
                res
            );
        }
    }
}
