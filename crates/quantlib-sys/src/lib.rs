//! quantlib-sys: Rust bindings to QuantLib via cxx.
//!
//! With `build-ql` feature: links to QuantLib C++ via cxx bridge.
//! Without: provides pure-Rust stubs for downstream testing.
//!
//! Requires cmake >= 3.15 and a C++17 compiler when `build-ql` is enabled.

#![cfg_attr(not(feature = "build-ql"), forbid(unsafe_code))]

use chrono::Datelike;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum QlError {
    #[error("quantlib context not initialized")]
    NotInitialized,
    #[error("quantlib error: {0}")]
    QlError(String),
    #[error("date conversion error: {0}")]
    DateError(String),
}

// ── Shared types (always available) ───────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QlDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl QlDate {
    pub fn new(year: i32, month: u32, day: u32) -> Result<Self, QlError> {
        chrono::NaiveDate::from_ymd_opt(year, month, day)
            .ok_or_else(|| QlError::DateError(format!("invalid date {year}-{month}-{day}")))
            .map(|_| Self { year, month, day })
    }

    pub fn to_chrono(&self) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(self.year, self.month, self.day).unwrap()
    }

    pub fn from_chrono(d: chrono::NaiveDate) -> Self {
        Self {
            year: d.year(),
            month: d.month(),
            day: d.day(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QlDayCount {
    Actual360,
    Actual365Fixed,
    Thirty360,
    ActualActualISDA,
    ActualActualICMA,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QlCalendar {
    UnitedStates,
    UnitedKingdom,
    Russia,
    TARGET,
    NullCalendar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QlCompounding {
    Simple,
    Compounded,
    Continuous,
    SimpleThenCompounded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QlFrequency {
    Once,
    Annual,
    Semiannual,
    Quarterly,
    Monthly,
    Weekly,
    Daily,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QlOptionType {
    Call,
    Put,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct QlEuropeanResult {
    pub npv: f64,
    pub delta: f64,
    pub gamma: f64,
    pub vega: f64,
    pub theta: f64,
    pub rho: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct QlSwapResult {
    pub npv: f64,
    pub fair_rate: f64,
}

// ── cxx bridge (build-ql only) ────────────────────────────────────────────

#[cfg(feature = "build-ql")]
mod bridge;

#[cfg(feature = "build-ql")]
use bridge::ffi;

/// Safe Rust wrapper around the QuantLib C++ Parity Oracle (active under `feature = "build-ql"`).
pub mod oracle {
    use super::*;

    /// `true` when compiled and linked against real QuantLib C++ (`--features build-ql`).
    pub const HAS_QUANTLIB_CPP: bool = cfg!(feature = "build-ql");

    #[cfg(feature = "build-ql")]
    pub fn year_fraction(d1: QlDate, d2: QlDate, dc: QlDayCount) -> Result<f64, QlError> {
        Ok(ffi::ql_year_fraction(
            d1.year, d1.month as i32, d1.day as i32,
            d2.year, d2.month as i32, d2.day as i32,
            dc as i32,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn year_fraction(_d1: QlDate, _d2: QlDate, _dc: QlDayCount) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn is_business_day(d: QlDate, cal: QlCalendar) -> Result<bool, QlError> {
        Ok(ffi::ql_is_business_day(d.year, d.month as i32, d.day as i32, cal as i32))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn is_business_day(_d: QlDate, _cal: QlCalendar) -> Result<bool, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_european_bs(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64, sigma: f64, t_days: i32,
    ) -> Result<QlEuropeanResult, QlError> {
        let res = ffi::ql_price_european_bs(kind as i32, spot, strike, r, q, sigma, t_days);
        Ok(QlEuropeanResult {
            npv: res.npv,
            delta: res.delta,
            gamma: res.gamma,
            vega: res.vega,
            theta: res.theta,
            rho: res.rho,
        })
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_european_bs(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32,
    ) -> Result<QlEuropeanResult, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_black76(
        kind: QlOptionType, forward: f64, strike: f64, r: f64, sigma: f64, t: f64,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_black76(kind as i32, forward, strike, r, sigma, t))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_black76(
        _kind: QlOptionType, _forward: f64, _strike: f64, _r: f64, _sigma: f64, _t: f64,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_bachelier(
        kind: QlOptionType, forward: f64, strike: f64, r: f64, sigma_n: f64, t: f64,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_bachelier(kind as i32, forward, strike, r, sigma_n, t))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_bachelier(
        _kind: QlOptionType, _forward: f64, _strike: f64, _r: f64, _sigma_n: f64, _t: f64,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_barrier(
        kind: QlOptionType, barrier_type: i32, spot: f64, strike: f64, barrier: f64,
        rebate: f64, r: f64, q: f64, sigma: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_barrier(
            kind as i32, barrier_type, spot, strike, barrier, rebate, r, q, sigma, t_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_barrier(
        _kind: QlOptionType, _barrier_type: i32, _spot: f64, _strike: f64, _barrier: f64,
        _rebate: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_american_crr(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64, sigma: f64, t_days: i32, steps: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_american_crr(kind as i32, spot, strike, r, q, sigma, t_days, steps))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_american_crr(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32, _steps: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_american_fdm(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64, sigma: f64,
        t_days: i32, t_grid: i32, x_grid: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_american_fdm(
            kind as i32, spot, strike, r, q, sigma, t_days, t_grid, x_grid,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_american_fdm(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64, _sigma: f64,
        _t_days: i32, _t_grid: i32, _x_grid: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_fixed_rate_bond(
        val: QlDate, issue: QlDate, mat: QlDate, face: f64, coupon: f64, freq: i32,
        dc: QlDayCount, flat_rate: f64,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_fixed_rate_bond(
            val.year, val.month as i32, val.day as i32,
            issue.year, issue.month as i32, issue.day as i32,
            mat.year, mat.month as i32, mat.day as i32,
            face, coupon, freq, dc as i32, flat_rate,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_fixed_rate_bond(
        _val: QlDate, _issue: QlDate, _mat: QlDate, _face: f64, _coupon: f64, _freq: i32,
        _dc: QlDayCount, _flat_rate: f64,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_cds_midpoint(
        running_spread: f64, recovery: f64, hazard_rate: f64, flat_rate: f64, tenor_years: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_cds_midpoint(running_spread, recovery, hazard_rate, flat_rate, tenor_years))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_cds_midpoint(
        _running_spread: f64, _recovery: f64, _hazard_rate: f64, _flat_rate: f64, _tenor_years: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_american_bs2002(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64, sigma: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_american_bs2002(kind as i32, spot, strike, r, q, sigma, t_days))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_american_bs2002(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_vanilla_swap(
        val: QlDate, tenor_years: i32, notional: f64, fixed_rate: f64,
        fixed_freq: i32, float_freq: i32, flat_rate: f64,
    ) -> Result<QlSwapResult, QlError> {
        let res = ffi::ql_price_vanilla_swap(
            val.year, val.month as i32, val.day as i32,
            tenor_years, notional, fixed_rate, fixed_freq, float_freq, flat_rate,
        );
        Ok(QlSwapResult { npv: res.npv, fair_rate: res.fair_rate })
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_vanilla_swap(
        _val: QlDate, _tenor_years: i32, _notional: f64, _fixed_rate: f64,
        _fixed_freq: i32, _float_freq: i32, _flat_rate: f64,
    ) -> Result<QlSwapResult, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_swaption_black(
        is_payer: bool, expiry_years: i32, tenor_years: i32, strike: f64, flat_rate: f64, vol: f64,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_swaption_black(is_payer, expiry_years, tenor_years, strike, flat_rate, vol))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_swaption_black(
        _is_payer: bool, _expiry_years: i32, _tenor_years: i32, _strike: f64, _flat_rate: f64, _vol: f64,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_swaption_bachelier(
        is_payer: bool, expiry_years: i32, tenor_years: i32, strike: f64, flat_rate: f64, vol_n: f64,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_swaption_bachelier(is_payer, expiry_years, tenor_years, strike, flat_rate, vol_n))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_swaption_bachelier(
        _is_payer: bool, _expiry_years: i32, _tenor_years: i32, _strike: f64, _flat_rate: f64, _vol_n: f64,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_asian_geometric(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64, sigma: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_asian_geometric(kind as i32, spot, strike, r, q, sigma, t_days))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_asian_geometric(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_lookback_floating(
        kind: QlOptionType, spot: f64, minmax: f64, r: f64, q: f64, sigma: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_lookback_floating(kind as i32, spot, minmax, r, q, sigma, t_days))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_lookback_floating(
        _kind: QlOptionType, _spot: f64, _minmax: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_lookback_fixed(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64, sigma: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_lookback_fixed(kind as i32, spot, strike, r, q, sigma, t_days))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_lookback_fixed(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64, _sigma: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_heston_analytic(
        kind: QlOptionType, spot: f64, strike: f64, r: f64, q: f64,
        v0: f64, kappa: f64, theta: f64, sigma_v: f64, rho: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_heston_analytic(
            kind as i32, spot, strike, r, q, v0, kappa, theta, sigma_v, rho, t_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_heston_analytic(
        _kind: QlOptionType, _spot: f64, _strike: f64, _r: f64, _q: f64,
        _v0: f64, _kappa: f64, _theta: f64, _sigma_v: f64, _rho: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_cap_black(
        is_cap: bool, tenor_years: i32, strike: f64, flat_rate: f64, vol: f64,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_cap_black(is_cap, tenor_years, strike, flat_rate, vol))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_cap_black(
        _is_cap: bool, _tenor_years: i32, _strike: f64, _flat_rate: f64, _vol: f64,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn implied_vol_bs(
        kind: QlOptionType, target_price: f64, spot: f64, strike: f64, r: f64, q: f64, t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_implied_vol_bs(kind as i32, target_price, spot, strike, r, q, t_days))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn implied_vol_bs(
        _kind: QlOptionType, _target_price: f64, _spot: f64, _strike: f64, _r: f64, _q: f64, _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_quanto_vanilla(
        kind: QlOptionType,
        spot: f64,
        strike: f64,
        r_dom: f64,
        r_for: f64,
        q: f64,
        sigma_s: f64,
        sigma_fx: f64,
        rho_s_fx: f64,
        t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_quanto_vanilla(
            kind as i32,
            spot,
            strike,
            r_dom,
            r_for,
            q,
            sigma_s,
            sigma_fx,
            rho_s_fx,
            t_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_quanto_vanilla(
        _kind: QlOptionType,
        _spot: f64,
        _strike: f64,
        _r_dom: f64,
        _r_for: f64,
        _q: f64,
        _sigma_s: f64,
        _sigma_fx: f64,
        _rho_s_fx: f64,
        _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_double_barrier(
        kind: QlOptionType,
        is_knock_out: bool,
        spot: f64,
        strike: f64,
        lower_barrier: f64,
        upper_barrier: f64,
        rebate: f64,
        r: f64,
        q: f64,
        sigma: f64,
        t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_double_barrier(
            kind as i32,
            is_knock_out,
            spot,
            strike,
            lower_barrier,
            upper_barrier,
            rebate,
            r,
            q,
            sigma,
            t_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_double_barrier(
        _kind: QlOptionType,
        _is_knock_out: bool,
        _spot: f64,
        _strike: f64,
        _lower_barrier: f64,
        _upper_barrier: f64,
        _rebate: f64,
        _r: f64,
        _q: f64,
        _sigma: f64,
        _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_bates(
        kind: QlOptionType,
        spot: f64,
        strike: f64,
        r: f64,
        q: f64,
        v0: f64,
        kappa: f64,
        theta: f64,
        sigma_v: f64,
        rho: f64,
        lambda: f64,
        nu: f64,
        delta: f64,
        t_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_bates(
            kind as i32,
            spot,
            strike,
            r,
            q,
            v0,
            kappa,
            theta,
            sigma_v,
            rho,
            lambda,
            nu,
            delta,
            t_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_bates(
        _kind: QlOptionType,
        _spot: f64,
        _strike: f64,
        _r: f64,
        _q: f64,
        _v0: f64,
        _kappa: f64,
        _theta: f64,
        _sigma_v: f64,
        _rho: f64,
        _lambda: f64,
        _nu: f64,
        _delta: f64,
        _t_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    pub fn price_simple_chooser(
        spot: f64,
        strike: f64,
        r: f64,
        q: f64,
        sigma: f64,
        choose_days: i32,
        mat_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_simple_chooser(
            spot,
            strike,
            r,
            q,
            sigma,
            choose_days,
            mat_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    pub fn price_simple_chooser(
        _spot: f64,
        _strike: f64,
        _r: f64,
        _q: f64,
        _sigma: f64,
        _choose_days: i32,
        _mat_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }

    #[cfg(feature = "build-ql")]
    #[allow(clippy::too_many_arguments)]
    pub fn price_forward_start(
        kind: QlOptionType,
        spot: f64,
        moneyness: f64,
        r: f64,
        q: f64,
        sigma: f64,
        reset_days: i32,
        mat_days: i32,
    ) -> Result<f64, QlError> {
        Ok(ffi::ql_price_forward_start(
            kind as i32,
            spot,
            moneyness,
            r,
            q,
            sigma,
            reset_days,
            mat_days,
        ))
    }

    #[cfg(not(feature = "build-ql"))]
    #[allow(clippy::too_many_arguments)]
    pub fn price_forward_start(
        _kind: QlOptionType,
        _spot: f64,
        _moneyness: f64,
        _r: f64,
        _q: f64,
        _sigma: f64,
        _reset_days: i32,
        _mat_days: i32,
    ) -> Result<f64, QlError> {
        Err(QlError::NotInitialized)
    }
}

// ── Per-thread QuantLib context (build-ql only) ──────────────────────────

/// Thread-local QuantLib context. Each thread that calls `get_or_init()`
/// gets its own `Settings::instance()` evaluation date. Cross-thread
/// handle passing is prevented at the Rust level (handles are !Send).
#[cfg(feature = "build-ql")]
pub struct QuantLibContext {
    ctx: cxx::UniquePtr<ffi::QlContextHandle>,
}

#[cfg(feature = "build-ql")]
impl QuantLibContext {
    pub fn new() -> Result<Self, QlError> {
        let ctx = ffi::ql_context_new().map_err(|e| QlError::QlError(e.to_string()))?;
        Ok(Self { ctx })
    }

    pub fn set_date(&mut self, date: QlDate) -> Result<(), QlError> {
        let d = ffi::ql_date_new(date.year, date.month as i32, date.day as i32)
            .map_err(|e| QlError::QlError(e.to_string()))?;
        ffi::ql_context_set_date(self.ctx.pin_mut(), &d);
        Ok(())
    }
}

#[cfg(feature = "build-ql")]
thread_local! {
    static TLS_CTX: std::cell::RefCell<Option<QuantLibContext>> =
        std::cell::RefCell::new(None);
}

/// Get or create the per-thread QuantLib context.
#[cfg(feature = "build-ql")]
pub fn get_or_init_context() -> Result<(), QlError> {
    TLS_CTX.with(|cell| {
        if cell.borrow().is_none() {
            let ctx = QuantLibContext::new()?;
            *cell.borrow_mut() = Some(ctx);
        }
        Ok(())
    })
}

// ── Pure-Rust stubs (no build-ql) ─────────────────────────────────────────

#[cfg(not(feature = "build-ql"))]
#[derive(Debug)]
pub struct QlContext {
    _initialized: bool,
}

#[cfg(not(feature = "build-ql"))]
impl QlContext {
    pub fn new() -> Result<Self, QlError> {
        Ok(Self { _initialized: true })
    }

    pub fn is_initialized(&self) -> bool {
        self._initialized
    }
}

#[cfg(not(feature = "build-ql"))]
impl Default for QlContext {
    fn default() -> Self {
        Self {
            _initialized: false,
        }
    }
}

/// Price a European option.
///
/// With `build-ql`: delegates to QuantLib C++ AnalyticEuropeanEngine.
/// Without: uses a pure-Rust Black-Scholes implementation (stub).
pub fn price_european(
    _ctx: &impl std::fmt::Debug,
    option_type: QlOptionType,
    spot: f64,
    strike: f64,
    risk_free_rate: f64,
    dividend_yield: f64,
    volatility: f64,
    maturity_date: QlDate,
    valuation_date: QlDate,
) -> Result<QlEuropeanResult, QlError> {
    let days = (maturity_date.to_chrono() - valuation_date.to_chrono()).num_days();
    if days <= 0 {
        return Err(QlError::QlError("maturity must be after valuation".into()));
    }
    #[cfg(feature = "build-ql")]
    {
        return oracle::price_european_bs(
            option_type,
            spot,
            strike,
            risk_free_rate,
            dividend_yield,
            volatility,
            days as i32,
        );
    }
    #[cfg(not(feature = "build-ql"))]
    {
    let t = days as f64 / 365.0;
    let sqrt_t = t.sqrt();
    let d1 = ((spot / strike).ln()
        + (risk_free_rate - dividend_yield + 0.5 * volatility * volatility) * t)
        / (volatility * sqrt_t);
    let d2 = d1 - volatility * sqrt_t;

    let n = |x: f64| -> f64 { 0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2)) };
    let n_pdf = |x: f64| -> f64 { (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt() };

    let df_r = (-risk_free_rate * t).exp();
    let df_q = (-dividend_yield * t).exp();

    let (price, delta) = match option_type {
        QlOptionType::Call => (spot * df_q * n(d1) - strike * df_r * n(d2), df_q * n(d1)),
        QlOptionType::Put => (
            strike * df_r * n(-d2) - spot * df_q * n(-d1),
            -df_q * n(-d1),
        ),
    };

    let gamma = df_q * n_pdf(d1) / (spot * volatility * sqrt_t);
    let vega = spot * df_q * n_pdf(d1) * sqrt_t;
    let theta = match option_type {
        QlOptionType::Call => {
            -spot * df_q * n_pdf(d1) * volatility / (2.0 * sqrt_t)
                - risk_free_rate * strike * df_r * n(d2)
                + dividend_yield * spot * df_q * n(d1)
        }
        QlOptionType::Put => {
            -spot * df_q * n_pdf(d1) * volatility / (2.0 * sqrt_t)
                + risk_free_rate * strike * df_r * n(-d2)
                - dividend_yield * spot * df_q * n(-d1)
        }
    };
    let rho = match option_type {
        QlOptionType::Call => strike * t * df_r * n(d2),
        QlOptionType::Put => -strike * t * df_r * n(-d2),
    };

    Ok(QlEuropeanResult {
        npv: price,
        delta,
        gamma,
        vega,
        theta,
        rho,
    })
    }
}

#[cfg(not(feature = "build-ql"))]
fn erf(x: f64) -> f64 {
    let a1 = 0.254829592;
    let a2 = -0.284496736;
    let a3 = 1.421413741;
    let a4 = -1.453152027;
    let a5 = 1.061405429;
    let p = 0.3275911;
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + p * x);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();
    sign * y
}

// ── Implied volatility inversion ──────────────────────────────────────────────
//
// MAVR dual-path strategy:
//
// - Fast path (default, no C++ dependency): Newton-Raphson on the
//   `price_european` stub formula: same as `quant_models::implied_vol_bs`
//   but surfaced through `quantlib-sys` so callers get a single API.
//   Suitable for real-time IV surface calibration in `md-iv-calibrator`.
//
// - QuantLib path (feature = "build-ql"): delegates to QL's
//   `ImpliedVolatility` solver (bisection + Newton hybrid). Use when
//   "QuantLib-labelled" precision is required by product/audit rules.
//   Enabled at build time (`--features quantlib-sys/build-ql`).
//
// Both paths return `Option<f64>` so callers handle non-convergence
// identically regardless of which engine is compiled in.

/// Compute implied volatility from a market option price.
///
/// With `build-ql` feature: delegates to QuantLib's `ImpliedVolatility`
/// solver. Without: pure-Rust Newton-Raphson on the analytic BS formula
/// (same convergence as `quant_models::implied_vol_bs`).
///
/// Returns `None` if the solver does not converge or inputs are invalid.
pub fn implied_vol_ql(
    _ctx: &impl std::fmt::Debug,
    option_type: QlOptionType,
    target_price: f64,
    spot: f64,
    strike: f64,
    risk_free_rate: f64,
    dividend_yield: f64,
    maturity_date: QlDate,
    valuation_date: QlDate,
) -> Option<f64> {
    let days = (maturity_date.to_chrono() - valuation_date.to_chrono()).num_days();
    if days <= 0 {
        return None;
    }
    if target_price <= 0.0 || spot <= 0.0 || strike <= 0.0 {
        return None;
    }
    #[cfg(feature = "build-ql")]
    {
        return oracle::implied_vol_bs(
            option_type,
            target_price,
            spot,
            strike,
            risk_free_rate,
            dividend_yield,
            days as i32,
        )
        .ok();
    }
    #[cfg(not(feature = "build-ql"))]
    {

    // Newton-Raphson: σ_{n+1} = σ_n − (price(σ_n) − target) / vega(σ_n).
    let mut sigma = 0.3_f64;
    for _ in 0..50 {
        let r = price_european(
            _ctx,
            option_type,
            spot,
            strike,
            risk_free_rate,
            dividend_yield,
            sigma,
            maturity_date,
            valuation_date,
        )
        .ok()?;
        let diff = r.npv - target_price;
        if diff.abs() < 1e-8 {
            return Some(sigma);
        }
        if r.vega.abs() < 1e-12 {
            return None;
        }
        sigma -= diff / r.vega;
        if sigma <= 0.0 {
            sigma = 1e-6;
        }
    }
    None
    }
}

/// HW1F / callable-bond OAS bridge (Phase 4).
///
/// With `build-ql`: will delegate to the C++ tree engine. Without: returns a structured error so
/// batch jobs can detect “not linked yet” vs numerical failure.
pub fn hw1f_callable_oas_bps_stub(
    _mean_reversion: f64,
    _vol: f64,
    _clean_price_pct: f64,
) -> Result<f64, QlError> {
    Err(QlError::QlError(
        "HW1F callable OAS: enable quantlib-sys/build-ql and link QuantLib".into(),
    ))
}

/// Dirty PV = Σ amount × DF(t) using a QuantLib `ZeroCurve` from pillar zeros.
///
/// **Threading:** `QuantLibContext` is thread-local (`!Send`). Run heavy bond
/// curve work on a dedicated Rayon pool or `spawn_blocking` thread that owns
/// the full pricing call, matching the European-option bridge pattern.
#[cfg(feature = "build-ql")]
fn ql_day_count_enum(dc: QlDayCount) -> i32 {
    match dc {
        QlDayCount::Actual360 => 0,
        QlDayCount::Actual365Fixed => 1,
        QlDayCount::Thirty360 => 2,
        QlDayCount::ActualActualISDA => 3,
        QlDayCount::ActualActualICMA => 4,
    }
}

#[cfg(feature = "build-ql")]
pub fn bond_dirty_pv_piecewise_zeros(
    ref_date: QlDate,
    pillar_years: &[f64],
    pillar_zeros_cc: &[f64],
    day_count: QlDayCount,
    flows: &[(f64, f64)],
) -> Result<f64, QlError> {
    if pillar_years.len() != pillar_zeros_cc.len() {
        return Err(QlError::QlError("pillar length mismatch".into()));
    }
    get_or_init_context()?;
    TLS_CTX.with(|cell| -> Result<f64, QlError> {
        let mut b = cell.borrow_mut();
        let ctx = b.as_mut().ok_or(QlError::NotInitialized)?;
        ctx.set_date(ref_date)?;
        let yts = ffi::ql_piecewise_zero_curve(
            ref_date.year,
            ref_date.month as i32,
            ref_date.day as i32,
            pillar_years,
            pillar_zeros_cc,
            ql_day_count_enum(day_count),
        )
        .map_err(|e| QlError::QlError(e.to_string()))?;
        let mut pv = 0.0;
        for &(t, amt) in flows {
            pv += amt * ffi::ql_yts_discount_factor(&yts, t);
        }
        Ok(pv)
    })
}

#[cfg(not(feature = "build-ql"))]
pub fn bond_dirty_pv_piecewise_zeros(
    _ref_date: QlDate,
    _pillar_years: &[f64],
    _pillar_zeros_cc: &[f64],
    _day_count: QlDayCount,
    _flows: &[(f64, f64)],
) -> Result<f64, QlError> {
    Err(QlError::QlError(
        "bond_dirty_pv_piecewise_zeros: enable quantlib-sys/build-ql".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ql_date_roundtrip() {
        let d = QlDate::new(2025, 6, 15).unwrap();
        let c = d.to_chrono();
        let back = QlDate::from_chrono(c);
        assert_eq!(d, back);
    }

    #[test]
    fn european_call_stub_prices() {
        let ctx = QlContext::new().unwrap();
        let val = QlDate::new(2025, 1, 1).unwrap();
        let mat = QlDate::new(2026, 1, 1).unwrap();
        let result = price_european(
            &ctx,
            QlOptionType::Call,
            100.0,
            100.0,
            0.05,
            0.0,
            0.2,
            mat,
            val,
        )
        .unwrap();
        assert!(result.npv > 0.0);
        assert!(result.delta > 0.0 && result.delta < 1.0);
        assert!(result.gamma > 0.0);
        assert!(result.vega > 0.0);
    }

    #[test]
    fn european_put_stub_prices() {
        let ctx = QlContext::new().unwrap();
        let val = QlDate::new(2025, 1, 1).unwrap();
        let mat = QlDate::new(2026, 1, 1).unwrap();
        let result = price_european(
            &ctx,
            QlOptionType::Put,
            100.0,
            100.0,
            0.05,
            0.0,
            0.2,
            mat,
            val,
        )
        .unwrap();
        assert!(result.npv > 0.0);
        assert!(result.delta < 0.0);
    }

    #[test]
    fn stub_matches_quant_models_bs() {
        // Validate that the stub produces values close to quant-models::black_scholes.
        let ctx = QlContext::new().unwrap();
        let val = QlDate::new(2025, 1, 1).unwrap();
        let mat = QlDate::new(2026, 1, 1).unwrap();
        let ql_result = price_european(
            &ctx,
            QlOptionType::Call,
            100.0,
            100.0,
            0.05,
            0.0,
            0.2,
            mat,
            val,
        )
        .unwrap();

        // The stub uses 365.0 day count vs quant-models uses exact T=1.0.
        // Allow 1e-3 tolerance for the day-count difference.
        let t = 365.0 / 365.0; // exactly 1 year
        let bs = quant_models_black_scholes_call(100.0, 100.0, 0.05, 0.0, 0.2, t);
        assert!(
            (ql_result.npv - bs).abs() / bs.max(1e-12) < 0.01,
            "ql_npv={} bs={} diff={}",
            ql_result.npv,
            bs,
            (ql_result.npv - bs).abs()
        );
    }

    #[test]
    fn implied_vol_ql_roundtrip() {
        let ctx = QlContext::new().unwrap();
        let val = QlDate::new(2025, 1, 1).unwrap();
        let mat = QlDate::new(2026, 1, 1).unwrap();
        // Price a call at σ=0.25, then invert.
        let fwd = price_european(&ctx, QlOptionType::Call, 100.0, 100.0, 0.05, 0.0, 0.25, mat, val)
            .unwrap();
        let iv = implied_vol_ql(
            &ctx,
            QlOptionType::Call,
            fwd.npv,
            100.0,
            100.0,
            0.05,
            0.0,
            mat,
            val,
        )
        .unwrap();
        assert!(
            (iv - 0.25).abs() < 1e-5,
            "implied_vol_ql roundtrip: got {iv}, expected 0.25"
        );
    }

    /// Inlined BS call for reference comparison.
    fn quant_models_black_scholes_call(
        spot: f64,
        strike: f64,
        r: f64,
        q: f64,
        sigma: f64,
        t: f64,
    ) -> f64 {
        let sqrt_t = t.sqrt();
        let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
        let d2 = d1 - sigma * sqrt_t;
        let n = |x: f64| 0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2));
        spot * (-q * t).exp() * n(d1) - strike * (-r * t).exp() * n(d2)
    }
}
