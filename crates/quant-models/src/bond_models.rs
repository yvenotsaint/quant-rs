//! Generic convention-driven bond pricing models (Fixed, Zero, Floating-Rate,
//! Inflation-Linked, Amortizing, Callable/Puttable/Offer-Date, Perpetual, and
//! Dual-Currency / FX-Settled).
//!
//! Market-specific rules (such as RU / MOEX kopeck NKD rounding, 3-month CPI
//! lag + deflation floor, 7-day overnight lookback lag, and Russian effective
//! yield) are parameterized via [`BondMarketMode`] rather than issuer-specific
//! model names.

use crate::yield_compounding::YieldCompounding;
use crate::{BondCashflow, ModelError};

/// Market / exchange convention mode for bond pricing and settlement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BondMarketMode {
    /// Standard international / ICMA convention (no kopeck rounding, semiannual/ICMA).
    #[default]
    Standard,
    /// Russian exchange (MOEX) convention:
    /// - 2dp kopeck rounding on per-bond accrued interest (NKD)
    /// - Annual effective yield default (MOEX YTM)
    /// - 3-month CPI indexation lag + par deflation floor for inflation-linked bonds
    /// - 7-calendar-day lookback lag for overnight floating-rate notes
    RuMoex,
}

impl BondMarketMode {
    /// Parse convention mode from a static label (`"RU_MOEX"`, `"RU"`, `"MOEX"`, else `Standard`).
    pub fn from_label(label: Option<&str>) -> Self {
        match label.map(|s| s.trim().to_ascii_uppercase()).as_deref() {
            Some("RU_MOEX") | Some("RU") | Some("MOEX") => Self::RuMoex,
            _ => Self::Standard,
        }
    }

    /// Default yield compounding convention for this market mode.
    pub fn default_yield_compounding(self) -> YieldCompounding {
        match self {
            Self::RuMoex => YieldCompounding::Annual,
            Self::Standard => YieldCompounding::Semiannual,
        }
    }

    /// Round per-bond accrued interest according to market convention.
    pub fn round_accrued_interest(self, nkd: f64) -> f64 {
        match self {
            Self::RuMoex => (nkd * 100.0).round() / 100.0,
            Self::Standard => nkd,
        }
    }

    /// Default CPI indexation lag in years (3 months in RU mode, 3 months standard).
    pub fn default_cpi_lag_years(self) -> f64 {
        0.25
    }

    /// Default overnight floater lookback lag in calendar days.
    pub fn default_floater_lookback_days(self) -> i32 {
        match self {
            Self::RuMoex => 7,
            Self::Standard => 5,
        }
    }
}

// ---------------------------------------------------------------------------
// 1. Curve Z-Spread & Key-Rate Durations (KRD)
// ---------------------------------------------------------------------------

/// Solve the additive continuous **Z-spread** (in decimal, e.g. `0.015` = 150 bps)
/// over an arbitrary zero-rate curve `zero_rate(t)` such that:
/// `sum_i cf_i * exp(-(zero_rate(t_i) + z) * t_i) == target_dirty_price`.
pub fn bond_curve_zspread(
    flows: &[BondCashflow],
    target_dirty_price: f64,
    zero_rate: impl Fn(f64) -> f64,
) -> Result<f64, ModelError> {
    if flows.is_empty() || target_dirty_price <= 0.0 || !target_dirty_price.is_finite() {
        return Err(ModelError::BadInput);
    }
    let mut z = 0.0_f64;
    for _ in 0..80 {
        let mut pv = 0.0;
        let mut dpv = 0.0;
        for cf in flows {
            if cf.time_years <= 0.0 {
                continue;
            }
            let r = zero_rate(cf.time_years) + z;
            let df = (-r * cf.time_years).exp();
            pv += cf.amount * df;
            dpv -= cf.time_years * cf.amount * df;
        }
        let err = pv - target_dirty_price;
        if err.abs() < 1e-10 {
            return Ok(z);
        }
        if dpv.abs() < 1e-15 {
            break;
        }
        z -= (err / dpv).clamp(-0.5, 0.5);
        z = z.clamp(-0.95, 5.0);
    }
    Err(ModelError::BadInput)
}

/// Compute per-tenor **Key-Rate DV01** (price change for a +1 bp triangular bump
/// at each key pillar `key_tenors`, holding Z-spread fixed).
pub fn bond_curve_krd(
    flows: &[BondCashflow],
    zero_rate: impl Fn(f64) -> f64,
    z_spread: f64,
    key_tenors: &[f64],
) -> Vec<(f64, f64)> {
    if flows.is_empty() || key_tenors.is_empty() {
        return Vec::new();
    }
    let bump = 1e-4_f64; // 1 bp
    let pv_at = |k_idx: usize, sign: f64| -> f64 {
        let k_t = key_tenors[k_idx];
        let prev_t = if k_idx == 0 {
            0.0
        } else {
            key_tenors[k_idx - 1]
        };
        let next_t = if k_idx + 1 < key_tenors.len() {
            key_tenors[k_idx + 1]
        } else {
            f64::INFINITY
        };
        flows
            .iter()
            .filter(|cf| cf.time_years > 0.0)
            .map(|cf| {
                let t = cf.time_years;
                let w = if (t - k_t).abs() < 1e-12 {
                    1.0
                } else if t < k_t && k_idx == 0 {
                    1.0
                } else if t > k_t && k_idx + 1 == key_tenors.len() {
                    1.0
                } else if t > prev_t && t < k_t {
                    (t - prev_t) / (k_t - prev_t)
                } else if t > k_t && t < next_t {
                    (next_t - t) / (next_t - k_t)
                } else {
                    0.0
                };
                let r = zero_rate(t) + z_spread + sign * bump * w;
                cf.amount * (-r * t).exp()
            })
            .sum()
    };

    (0..key_tenors.len())
        .map(|i| {
            let pv_up = pv_at(i, 1.0);
            let pv_dn = pv_at(i, -1.0);
            // Positive DV01 convention: -(PV(+1bp) - PV(-1bp)) / 2
            let krd_dv01 = -(pv_up - pv_dn) / 2.0;
            (key_tenors[i], krd_dv01)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 2. Floating-Rate Note (FRN) Model (Overnight / Term Reference + Spread)
// ---------------------------------------------------------------------------

/// A single remaining coupon period of a floating-rate bond.
#[derive(Debug, Clone, Copy)]
pub struct FloaterPeriod {
    /// Period start time in years from settlement (may be < 0 for current accruing period).
    pub start_years: f64,
    /// Payment time in years from settlement (> 0).
    pub pay_years: f64,
    /// Accrual year fraction (tau).
    pub accrual_fraction: f64,
    /// Outstanding notional during this period (supports amortizing floaters).
    pub notional: f64,
    /// Principal repayment on `pay_years` (0 for non-amortizing intermediate periods).
    pub principal_repayment: f64,
    /// Known/fixed coupon rate if already fixed (decimal, e.g. 0.165 for 16.5%); `None` to project.
    pub fixed_rate_override: Option<f64>,
}

/// Parameters for a generic floating-rate bond (e.g. RUONIA/KeyRate/SOFR/EURIBOR floater).
#[derive(Debug, Clone, Copy)]
pub struct FloatingRateBondParams {
    /// Contractual quoted spread over reference index (decimal, e.g. 0.015 = 150 bps).
    pub spread: f64,
    /// Lookback lag in calendar days (e.g. 7 days for RU/MOEX overnight floaters).
    pub lookback_days: i32,
    /// Optional coupon floor (decimal).
    pub floor: Option<f64>,
    /// Optional coupon cap (decimal).
    pub cap: Option<f64>,
    /// Market convention mode.
    pub mode: BondMarketMode,
}

/// Valuation result for a floating-rate bond.
#[derive(Debug, Clone, Copy)]
pub struct FloatingRateBondResult {
    pub dirty_price: f64,
    pub dv01_discount: f64,
    pub dm01: f64,
}

/// Price a floating-rate bond given a forward projection zero curve `fwd_zero_rate(t)`,
/// discount zero curve `disc_zero_rate(t)`, and discount margin `dm` (decimal).
pub fn price_floating_rate_bond(
    periods: &[FloaterPeriod],
    params: &FloatingRateBondParams,
    fwd_zero_rate: impl Fn(f64) -> f64,
    disc_zero_rate: impl Fn(f64) -> f64,
    discount_margin: f64,
) -> Result<FloatingRateBondResult, ModelError> {
    if periods.is_empty() {
        return Err(ModelError::BadInput);
    }
    let lag_years = (params.lookback_days.max(0) as f64) / 365.0;

    let pv_with = |disc_bump: f64, dm_bump: f64| -> f64 {
        let mut pv = 0.0;
        for p in periods {
            if p.pay_years <= 0.0 {
                continue;
            }
            let rate = if let Some(fixed) = p.fixed_rate_override {
                fixed
            } else {
                let t1 = (p.start_years - lag_years).max(0.0);
                let t2 = (p.pay_years - lag_years).max(t1 + 1e-6);
                let r1 = fwd_zero_rate(t1);
                let r2 = fwd_zero_rate(t2);
                let fwd_cont = (r2 * t2 - r1 * t1) / (t2 - t1);
                // Convert continuous forward to simple period rate
                let fwd_simple =
                    ((fwd_cont * p.accrual_fraction).exp() - 1.0) / p.accrual_fraction.max(1e-6);
                let mut r = fwd_simple + params.spread;
                if let Some(fl) = params.floor {
                    r = r.max(fl);
                }
                if let Some(cp) = params.cap {
                    r = r.min(cp);
                }
                r
            };
            let cf = p.notional * rate * p.accrual_fraction + p.principal_repayment;
            let r_disc = disc_zero_rate(p.pay_years) + disc_bump + discount_margin + dm_bump;
            pv += cf * (-r_disc * p.pay_years).exp();
        }
        pv
    };

    let dirty = pv_with(0.0, 0.0);
    let bump = 1e-4;
    let dv01_discount = -(pv_with(bump, 0.0) - pv_with(-bump, 0.0)) / 2.0;
    let dm01 = -(pv_with(0.0, bump) - pv_with(0.0, -bump)) / 2.0;
    Ok(FloatingRateBondResult {
        dirty_price: dirty,
        dv01_discount,
        dm01,
    })
}

/// Solve the **Discount Margin (DM)** (decimal) for a floating-rate bond given `target_dirty_price`.
pub fn solve_discount_margin(
    periods: &[FloaterPeriod],
    params: &FloatingRateBondParams,
    fwd_zero_rate: impl Fn(f64) -> f64,
    disc_zero_rate: impl Fn(f64) -> f64,
    target_dirty_price: f64,
) -> Result<f64, ModelError> {
    if periods.is_empty() || target_dirty_price <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let mut dm = 0.0_f64;
    for _ in 0..80 {
        let res = price_floating_rate_bond(periods, params, &fwd_zero_rate, &disc_zero_rate, dm)?;
        let err = res.dirty_price - target_dirty_price;
        if err.abs() < 1e-9 {
            return Ok(dm);
        }
        let deriv = -res.dm01 * 10_000.0; // dPV / d(dm)
        if deriv.abs() < 1e-12 {
            break;
        }
        dm -= (err / deriv).clamp(-0.25, 0.25);
        dm = dm.clamp(-0.95, 5.0);
    }
    Err(ModelError::BadInput)
}

// ---------------------------------------------------------------------------
// 3. Inflation-Linked Bond Model (Generic with Market Convention Mode)
// ---------------------------------------------------------------------------

/// Parameters for an inflation-linked bond (CPI-indexed notional, e.g. TIPS / UK Linkers / RU CPI linkers).
#[derive(Debug, Clone, Copy)]
pub struct InflationLinkedBondParams {
    pub initial_face: f64,
    pub real_coupon_rate: f64,
    pub base_cpi: f64,
    pub lagged_cpi: f64,
    pub indexation_lag_years: f64,
    pub has_deflation_floor: bool,
    pub mode: BondMarketMode,
}

impl InflationLinkedBondParams {
    /// Current published CPI indexation ratio (`lagged_cpi / base_cpi`).
    pub fn current_index_ratio(&self) -> f64 {
        if self.base_cpi > 0.0 {
            self.lagged_cpi / self.base_cpi
        } else {
            1.0
        }
    }

    /// Current indexed face value (`initial_face * current_index_ratio`).
    pub fn indexed_face(&self) -> f64 {
        self.initial_face * self.current_index_ratio()
    }
}

/// Price an inflation-linked bond on a nominal zero curve given expected annualized inflation.
pub fn inflation_linked_bond_price_with_mode(
    params: &InflationLinkedBondParams,
    expected_inflation: f64,
    flows: &[(f64, f64)],
    nominal_zero_rate: impl Fn(f64) -> f64,
) -> Result<f64, ModelError> {
    if params.initial_face <= 0.0
        || params.base_cpi <= 0.0
        || params.lagged_cpi <= 0.0
        || flows.is_empty()
    {
        return Err(ModelError::BadInput);
    }
    let current_ratio = params.current_index_ratio();
    let lag = params.indexation_lag_years.max(0.0);
    let n = flows.len();
    let mut pv = 0.0;
    for (i, &(t, tau)) in flows.iter().enumerate() {
        let proj_years = (t - lag).max(0.0);
        let projected_ratio = current_ratio * (1.0 + expected_inflation).powf(proj_years);
        let cpn = params.initial_face * projected_ratio * params.real_coupon_rate * tau;
        let principal = if i == n - 1 {
            let final_ratio = if params.has_deflation_floor {
                projected_ratio.max(1.0)
            } else {
                projected_ratio
            };
            params.initial_face * final_ratio
        } else {
            0.0
        };
        let df = (-nominal_zero_rate(t) * t).exp();
        pv += (cpn + principal) * df;
    }
    Ok(pv)
}

/// Solve the **breakeven inflation rate** (annualized decimal) implied by `target_dirty_price`
/// on a nominal zero curve `nominal_zero_rate(t)`.
pub fn solve_breakeven_inflation(
    params: &InflationLinkedBondParams,
    flows: &[(f64, f64)],
    nominal_zero_rate: impl Fn(f64) -> f64,
    target_dirty_price: f64,
) -> Result<f64, ModelError> {
    if target_dirty_price <= 0.0 || flows.is_empty() {
        return Err(ModelError::BadInput);
    }
    let mut lo = -0.20_f64;
    let mut hi = 0.60_f64;
    let f_lo = inflation_linked_bond_price_with_mode(params, lo, flows, &nominal_zero_rate)?
        - target_dirty_price;
    let f_hi = inflation_linked_bond_price_with_mode(params, hi, flows, &nominal_zero_rate)?
        - target_dirty_price;
    if f_lo * f_hi > 0.0 {
        return Err(ModelError::BadInput);
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        let f_mid = inflation_linked_bond_price_with_mode(params, mid, flows, &nominal_zero_rate)?
            - target_dirty_price;
        if f_mid.abs() < 1e-8 || (hi - lo) < 1e-10 {
            return Ok(mid);
        }
        if f_lo * f_mid <= 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

/// Solve the **real yield** (continuously compounded) of an inflation-linked bond given
/// `target_dirty_price` in currency units (using current indexed cashflows).
pub fn solve_real_yield(
    params: &InflationLinkedBondParams,
    flows: &[(f64, f64)],
    target_dirty_price: f64,
) -> Result<f64, ModelError> {
    if params.initial_face <= 0.0 || target_dirty_price <= 0.0 || flows.is_empty() {
        return Err(ModelError::BadInput);
    }
    let idx_face = params.indexed_face();
    let n = flows.len();
    let real_flows: Vec<BondCashflow> = flows
        .iter()
        .enumerate()
        .map(|(i, &(t, tau))| {
            let prin = if i == n - 1 { idx_face } else { 0.0 };
            BondCashflow {
                time_years: t,
                amount: idx_face * params.real_coupon_rate * tau + prin,
            }
        })
        .collect();
    crate::solve_ytm_flat(&real_flows, target_dirty_price)
}

// ---------------------------------------------------------------------------
// 4. Callable / Puttable / Offer-Date Yield-to-Workout (YTP / YTC / YTW)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionWorkoutKind {
    Maturity,
    PutOffer,
    CallOption,
}

#[derive(Debug, Clone, Copy)]
pub struct EmbeddedOffer {
    pub time_years: f64,
    pub redemption_price: f64, // in currency units (e.g. face * price_pct / 100)
    pub kind: OptionWorkoutKind,
}

#[derive(Debug, Clone, Copy)]
pub struct WorkoutYieldResult {
    pub ytm: f64,
    pub ytw: f64,
    pub workout_kind: OptionWorkoutKind,
    pub workout_time_years: f64,
}

/// Compute YTM and Yield-to-Worst (YTW) across maturity and all future put/call offer dates.
pub fn solve_yield_to_workout(
    full_maturity_flows: &[BondCashflow],
    offers: &[EmbeddedOffer],
    target_dirty_price: f64,
    compounding: YieldCompounding,
) -> Result<WorkoutYieldResult, ModelError> {
    let ytm = crate::solve_ytm_compounded(full_maturity_flows, target_dirty_price, compounding)?;
    let mat_t = full_maturity_flows
        .iter()
        .map(|f| f.time_years)
        .fold(0.0_f64, f64::max);

    let mut best_y = ytm;
    let mut best_kind = OptionWorkoutKind::Maturity;
    let mut best_t = mat_t;

    for offer in offers {
        if offer.time_years <= 0.0 || offer.time_years >= mat_t {
            continue;
        }
        let mut trunc: Vec<BondCashflow> = full_maturity_flows
            .iter()
            .filter(|f| f.time_years <= offer.time_years + 1e-6)
            .copied()
            .collect();
        if let Some(last) = trunc.last_mut() {
            if (last.time_years - offer.time_years).abs() < 1e-4 {
                last.amount += offer.redemption_price;
            } else {
                trunc.push(BondCashflow {
                    time_years: offer.time_years,
                    amount: offer.redemption_price,
                });
            }
        } else {
            trunc.push(BondCashflow {
                time_years: offer.time_years,
                amount: offer.redemption_price,
            });
        }
        if let Ok(y_offer) = crate::solve_ytm_compounded(&trunc, target_dirty_price, compounding) {
            // For callable bonds, issuer calls when rates fall (lower yield = worst for holder);
            // for puttable bonds, holder puts when rates rise, so YTP is reported if lower/active.
            if y_offer < best_y {
                best_y = y_offer;
                best_kind = offer.kind;
                best_t = offer.time_years;
            }
        }
    }

    Ok(WorkoutYieldResult {
        ytm,
        ytw: best_y,
        workout_kind: best_kind,
        workout_time_years: best_t,
    })
}

// ---------------------------------------------------------------------------
// 5. Perpetual Bond & Dual-Currency Settlement Helpers
// ---------------------------------------------------------------------------

/// Dirty price of a perpetual fixed-coupon bond discounted at yield `y` (`annual_coupon / y`).
pub fn perpetual_bond_price(annual_coupon: f64, yield_rate: f64) -> Result<f64, ModelError> {
    if annual_coupon < 0.0 || yield_rate <= 0.0 {
        return Err(ModelError::BadInput);
    }
    Ok(annual_coupon / yield_rate)
}

/// Current / perpetual yield (`annual_coupon / clean_price_currency`).
pub fn perpetual_current_yield(
    annual_coupon: f64,
    clean_price_currency: f64,
) -> Result<f64, ModelError> {
    if annual_coupon < 0.0 || clean_price_currency <= 0.0 {
        return Err(ModelError::BadInput);
    }
    Ok(annual_coupon / clean_price_currency)
}

/// Dual-currency / FX-settled bond dirty consideration per bond in settlement currency
/// (e.g. USD/EUR/CNY face value settled in RUB at CBR official FX fixing).
pub fn dual_currency_dirty_settlement(
    clean_price_pct: f64,
    current_face_in_face_ccy: f64,
    accrued_in_face_ccy: f64,
    fx_rate_face_to_settle: f64,
    mode: BondMarketMode,
) -> Result<f64, ModelError> {
    if current_face_in_face_ccy <= 0.0 || fx_rate_face_to_settle <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let clean_face = (clean_price_pct / 100.0) * current_face_in_face_ccy;
    let dirty_settle = (clean_face + accrued_in_face_ccy) * fx_rate_face_to_settle;
    Ok(mode.round_accrued_interest(dirty_settle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_zspread_and_krd_roundtrip() {
        let flows = vec![
            BondCashflow {
                time_years: 1.0,
                amount: 100.0,
            },
            BondCashflow {
                time_years: 2.0,
                amount: 100.0,
            },
            BondCashflow {
                time_years: 3.0,
                amount: 1100.0,
            },
        ];
        let z_true = 0.015; // 150 bps
        let curve = |t: f64| 0.14 + 0.005 * t;
        let dirty: f64 = flows
            .iter()
            .map(|cf| cf.amount * (-(curve(cf.time_years) + z_true) * cf.time_years).exp())
            .sum();
        let z_solved = bond_curve_zspread(&flows, dirty, curve).unwrap();
        assert!((z_solved - z_true).abs() < 1e-7, "z_solved={z_solved}");

        let krds = bond_curve_krd(&flows, curve, z_solved, &[1.0, 2.0, 3.0]);
        assert_eq!(krds.len(), 3);
        // Sum of key-rate DV01s should approximate parallel DV01 (> 0)
        let sum_krd: f64 = krds.iter().map(|(_, d)| *d).sum();
        assert!(sum_krd > 0.1 && sum_krd < 0.5, "sum_krd={sum_krd}");
    }

    #[test]
    fn floater_discount_margin_roundtrip_ru_mode() {
        let periods = vec![
            FloaterPeriod {
                start_years: 0.0,
                pay_years: 0.25,
                accrual_fraction: 0.25,
                notional: 1000.0,
                principal_repayment: 0.0,
                fixed_rate_override: Some(0.18),
            },
            FloaterPeriod {
                start_years: 0.25,
                pay_years: 0.50,
                accrual_fraction: 0.25,
                notional: 1000.0,
                principal_repayment: 1000.0,
                fixed_rate_override: None,
            },
        ];
        let params = FloatingRateBondParams {
            spread: 0.012, // +120 bps over RUONIA
            lookback_days: BondMarketMode::RuMoex.default_floater_lookback_days(),
            floor: Some(0.0),
            cap: None,
            mode: BondMarketMode::RuMoex,
        };
        let curve = |_t: f64| 0.16;
        let dm_true = 0.008; // 80 bps
        let res = price_floating_rate_bond(&periods, &params, curve, curve, dm_true).unwrap();
        let dm_solved =
            solve_discount_margin(&periods, &params, curve, curve, res.dirty_price).unwrap();
        assert!((dm_solved - dm_true).abs() < 1e-6, "dm_solved={dm_solved}");
        assert!(res.dm01 > 0.0);
    }

    #[test]
    fn inflation_linked_ru_mode_breakeven_and_real_yield() {
        let params = InflationLinkedBondParams {
            initial_face: 1000.0,
            real_coupon_rate: 0.025,
            base_cpi: 100.0,
            lagged_cpi: 140.0,
            indexation_lag_years: BondMarketMode::RuMoex.default_cpi_lag_years(),
            has_deflation_floor: true,
            mode: BondMarketMode::RuMoex,
        };
        let flows = vec![(0.5, 0.5), (1.0, 0.5), (1.5, 0.5), (2.0, 0.5)];
        let nom_curve = |_t: f64| 0.15;
        let exp_infl = 0.075;
        let pv =
            inflation_linked_bond_price_with_mode(&params, exp_infl, &flows, nom_curve).unwrap();
        assert!(pv > 1100.0 && pv < 1600.0, "pv={pv}");

        let be = solve_breakeven_inflation(&params, &flows, nom_curve, pv).unwrap();
        assert!((be - exp_infl).abs() < 1e-5, "be={be}");

        let ry = solve_real_yield(&params, &flows, pv).unwrap();
        assert!(ry > 0.03 && ry < 0.12, "ry={ry}");
    }

    #[test]
    fn callable_yield_to_workout_picks_lower_call_yield() {
        // High-coupon bond trading at premium (1100) with call at 1000 in 1y vs 3y maturity
        let flows = vec![
            BondCashflow {
                time_years: 1.0,
                amount: 150.0,
            },
            BondCashflow {
                time_years: 2.0,
                amount: 150.0,
            },
            BondCashflow {
                time_years: 3.0,
                amount: 1150.0,
            },
        ];
        let offers = vec![EmbeddedOffer {
            time_years: 1.0,
            redemption_price: 1000.0,
            kind: OptionWorkoutKind::CallOption,
        }];
        let res =
            solve_yield_to_workout(&flows, &offers, 1100.0, YieldCompounding::Annual).unwrap();
        assert_eq!(res.workout_kind, OptionWorkoutKind::CallOption);
        assert!(res.ytw < res.ytm, "ytw={} ytm={}", res.ytw, res.ytm);
    }

    #[test]
    fn perpetual_and_dual_currency_helpers() {
        let px = perpetual_bond_price(120.0, 0.15).unwrap();
        assert!((px - 800.0).abs() < 1e-9);
        let cy = perpetual_current_yield(120.0, 800.0).unwrap();
        assert!((cy - 0.15).abs() < 1e-9);

        // USD 1000 face at 95% clean + 12.50 USD NKD, CBR USDRUB = 92.50
        let rub =
            dual_currency_dirty_settlement(95.0, 1000.0, 12.50, 92.50, BondMarketMode::RuMoex)
                .unwrap();
        assert!((rub - 89_031.25).abs() < 1e-2, "rub={rub}");
    }
}
