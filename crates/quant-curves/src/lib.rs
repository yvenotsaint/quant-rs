//! quant-curves: interest-rate / discount curves.
//!
//! A `Curve` is an abstract zero/discount-factor source. Two concrete
//! implementations are shipped: a flat rate curve and a piecewise-linear
//! zero curve interpolated from tenor pillars.

#![forbid(unsafe_code)]
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

pub mod bootstrap;
pub mod conventions;
pub mod cubic_curve;
pub mod monotone_convex;
pub mod multi_curve;
pub mod nelson_siegel;
pub mod piecewise;
pub use piecewise::{PiecewiseYieldCurve, RateHelper};
pub mod strp_curve;
pub mod versioned;

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_math::{linear_interp, MathError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CurveError {
    #[error("curve has no pillars")]
    Empty,
    #[error("pillar mismatch: {0}")]
    PillarMismatch(String),
    #[error("cannot build curve from snapshot: unrecognized model_type {model_type:?} and no usable tenor/rate (or NSS beta) parameters")]
    UnresolvedSnapshot { model_type: String },
}

pub trait Curve: Send + Sync {
    /// Continuously compounded zero rate at time `t` (years).
    fn zero_rate(&self, t: f64) -> f64;
    /// Discount factor at time `t`.
    fn discount_factor(&self, t: f64) -> f64 {
        (-self.zero_rate(t) * t).exp()
    }
    /// Forward rate between `t1` and `t2` (continuous compounding).
    fn forward_rate(&self, t1: f64, t2: f64) -> f64 {
        if t2 <= t1 {
            return self.zero_rate(t1);
        }
        let df1 = self.discount_factor(t1);
        let df2 = self.discount_factor(t2);
        -(df2 / df1).ln() / (t2 - t1)
    }
    /// Discount factor for a calendar `date` relative to `reference_date` under `dc`.
    fn discount_date(&self, reference_date: NaiveDate, date: NaiveDate, dc: DayCountConvention) -> f64 {
        if date <= reference_date {
            return 1.0;
        }
        let t = dc.year_fraction(reference_date, date);
        self.discount_factor(t)
    }
    /// Continuously-compounded zero rate for a calendar `date` relative to `reference_date`.
    fn zero_rate_date(&self, reference_date: NaiveDate, date: NaiveDate, dc: DayCountConvention) -> f64 {
        let t = dc.year_fraction(reference_date, date);
        self.zero_rate(t)
    }
    /// Simply-compounded forward rate between calendar dates `start` and `end` under `dc`.
    fn forward_rate_simple_date(
        &self,
        reference_date: NaiveDate,
        start: NaiveDate,
        end: NaiveDate,
        dc: DayCountConvention,
    ) -> f64 {
        let tau = dc.year_fraction(start, end);
        if tau <= 1e-12 {
            return self.zero_rate_date(reference_date, start, dc);
        }
        let df1 = self.discount_date(reference_date, start, dc);
        let df2 = self.discount_date(reference_date, end, dc);
        ((df1 / df2) - 1.0) / tau
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FlatCurve {
    pub rate: f64,
}

impl FlatCurve {
    pub fn new(rate: f64) -> Self {
        Self { rate }
    }
}

impl Curve for FlatCurve {
    fn zero_rate(&self, _t: f64) -> f64 {
        self.rate
    }
}

/// Linear between pillars and flat outside them; a single pillar applies at every tenor.
pub(crate) fn interpolate_pillars(
    tenors: &[f64],
    values: &[f64],
    t: f64,
) -> Result<f64, MathError> {
    match (tenors, values) {
        ([_], [_]) if t.is_nan() => Ok(f64::NAN),
        ([_], [value]) => Ok(*value),
        _ => linear_interp(tenors, values, t),
    }
}

/// Piecewise-linear zero curve. Pillars are (tenor-years, zero-rate) pairs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZeroCurve {
    pub tenors: Vec<f64>,
    pub rates: Vec<f64>,
}

impl ZeroCurve {
    pub fn new(tenors: Vec<f64>, rates: Vec<f64>) -> Result<Self, CurveError> {
        if tenors.is_empty() {
            return Err(CurveError::Empty);
        }
        if tenors.len() != rates.len() {
            return Err(CurveError::PillarMismatch(format!(
                "{} tenors vs {} rates",
                tenors.len(),
                rates.len()
            )));
        }
        Ok(Self { tenors, rates })
    }
}

impl Curve for ZeroCurve {
    fn zero_rate(&self, t: f64) -> f64 {
        interpolate_pillars(&self.tenors, &self.rates, t).unwrap_or(0.0)
    }
}

/// Cross-currency basis curve (P2-QUANT-001). The *basis spread* is the
/// premium a foreign-currency borrower pays over the implied FX-forward
/// funding rate for a given tenor. Stored as (tenor, basis-bp) pillars
/// and composed with a base domestic discount curve to produce the
/// foreign-currency "collateralized" discount curve used for XCCY IRS
/// valuation.
///
/// Covered-interest parity gives us `r_foreign_implied = r_domestic −
/// fx_points / S / T`. The basis spread captures the residual funding
/// premium that CIP ignores.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XccyBasisCurve {
    pub tenors: Vec<f64>,
    /// Basis spread in basis points (1 bp = 1e-4).
    pub basis_bp: Vec<f64>,
}

impl XccyBasisCurve {
    pub fn new(tenors: Vec<f64>, basis_bp: Vec<f64>) -> Result<Self, CurveError> {
        if tenors.is_empty() {
            return Err(CurveError::Empty);
        }
        if tenors.len() != basis_bp.len() {
            return Err(CurveError::PillarMismatch(format!(
                "{} tenors vs {} basis_bp",
                tenors.len(),
                basis_bp.len()
            )));
        }
        Ok(Self { tenors, basis_bp })
    }

    /// Basis spread at `t` years, in decimal (1e-4 per bp).
    pub fn basis(&self, t: f64) -> f64 {
        interpolate_pillars(&self.tenors, &self.basis_bp, t).unwrap_or(0.0) * 1e-4
    }
}

/// Composed cross-currency discount curve: base (domestic-collateral)
/// zero + basis spread. Used to PV XCCY IRS legs on the non-collateral
/// currency side.
#[derive(Debug, Clone)]
pub struct XccyDiscountCurve<B: Curve + 'static> {
    pub base: B,
    pub basis: XccyBasisCurve,
}

impl<B: Curve + 'static> XccyDiscountCurve<B> {
    pub fn new(base: B, basis: XccyBasisCurve) -> Self {
        Self { base, basis }
    }
}

impl<B: Curve + 'static> Curve for XccyDiscountCurve<B> {
    fn zero_rate(&self, t: f64) -> f64 {
        self.base.zero_rate(t) + self.basis.basis(t)
    }
}

/// Bootstrap a zero curve from par-swap quotes under continuous
/// compounding. `swap_tenors` is in years (ascending), `par_rates` is
/// the at-the-money par rate for each tenor. Iterative: solves each
/// pillar so that the swap prices at par given all prior pillars.
///
/// This is the minimal bootstrap that P2-QUANT-001 needs to stand up
/// XCCY curves from tenor basis swaps. Real vendor bootstraps add
/// turn-handling + holiday-adjusted accrual fractions; those live in
/// curve-builder.
pub fn bootstrap_par_swap(swap_tenors: &[f64], par_rates: &[f64]) -> Result<ZeroCurve, CurveError> {
    if swap_tenors.len() != par_rates.len() {
        return Err(CurveError::PillarMismatch(format!(
            "{} tenors vs {} rates",
            swap_tenors.len(),
            par_rates.len()
        )));
    }
    if swap_tenors.is_empty() {
        return Err(CurveError::Empty);
    }
    let mut zeros: Vec<f64> = Vec::with_capacity(swap_tenors.len());
    let mut tenors: Vec<f64> = Vec::with_capacity(swap_tenors.len());
    for (&t, &par) in swap_tenors.iter().zip(par_rates) {
        let zero = par_swap_zero(t, par, tenors.iter().copied().zip(zeros.iter().copied()))?;
        zeros.push(zero);
        tenors.push(t);
    }
    ZeroCurve::new(tenors, zeros)
}

/// Zero rate at `t` that prices the `par` swap at par, given the `(tenor, zero)` pillars before it.
fn par_swap_zero(
    t: f64,
    par: f64,
    prior: impl Iterator<Item = (f64, f64)>,
) -> Result<f64, CurveError> {
    let mut annuity = 0.0;
    let mut prev_t = 0.0;
    for (tenor, zero) in prior {
        let tau = tenor - prev_t;
        annuity += tau * (-zero * tenor).exp();
        prev_t = tenor;
    }
    // Par-swap identity: par * (annuity + tau_i * DF_i) = 1 - DF_i
    //                  ⇒ DF_i = (1 - par·annuity) / (1 + par·tau_i)
    let tau_i = t - prev_t;
    let df_i = (1.0 - par * annuity) / (1.0 + par * tau_i);
    if df_i <= 0.0 {
        return Err(CurveError::PillarMismatch(format!(
            "bootstrap produced non-positive DF at tenor {t}"
        )));
    }
    Ok(-df_i.ln() / t)
}

pub use strp_curve::{rate_curve_from_snapshot, RateCurveForStrp};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_curve_discount() {
        let c = FlatCurve::new(0.05);
        let df = c.discount_factor(1.0);
        assert!((df - (-0.05_f64).exp()).abs() < 1e-12);
    }

    #[test]
    fn zero_curve_interpolates() {
        let z = ZeroCurve::new(vec![0.5, 1.0, 2.0], vec![0.02, 0.025, 0.03]).unwrap();
        let r = z.zero_rate(0.75);
        assert!((r - 0.0225).abs() < 1e-12);
    }

    #[test]
    fn xccy_basis_curve_zeros_when_no_quotes() {
        let b = XccyBasisCurve::new(vec![1.0, 5.0], vec![0.0, 0.0]).unwrap();
        let base = FlatCurve::new(0.03);
        let xccy = XccyDiscountCurve::new(base, b);
        assert!((xccy.zero_rate(2.0) - 0.03).abs() < 1e-12);
    }

    #[test]
    fn xccy_basis_adds_spread_to_base() {
        // 50 bp basis at 5y on top of 3% base → 3.5% composed.
        let b = XccyBasisCurve::new(vec![5.0, 10.0], vec![50.0, 50.0]).unwrap();
        let xccy = XccyDiscountCurve::new(FlatCurve::new(0.03), b);
        assert!((xccy.zero_rate(7.5) - 0.035).abs() < 1e-12);
    }

    #[test]
    fn bootstrap_replays_par_rates() {
        // Flat 4% par swaps across 1/2/5/10 year.
        let tenors = vec![1.0, 2.0, 5.0, 10.0];
        let par = vec![0.04, 0.04, 0.04, 0.04];
        let z = bootstrap_par_swap(&tenors, &par).unwrap();
        // The 10y zero should be close to 4% flat (exact numeric value
        // depends on the compounding convention, but monotone).
        for &t in &tenors {
            let r = z.zero_rate(t);
            assert!(
                r > 0.035 && r < 0.045,
                "bootstrap zero {r} at {t}y out of band"
            );
        }
    }
}
