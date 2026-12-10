//! CashFlows, Legs, and Interest-Rate Index specifications.

use chrono::NaiveDate;
use pe_conventions::{
    generate_dated_schedule, ConventionError, DayCountConvention, FinancialCalendar, Frequency,
    RollConvention, StubRule,
};
use quant_market::{CurveId, IndexId};
use serde::{Deserialize, Serialize};

/// Specification of a floating interest-rate index (IBOR or Overnight/OIS).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSpec {
    pub id: IndexId,
    pub forward_curve_id: CurveId,
    pub day_count: DayCountConvention,
    pub calendar: FinancialCalendar,
}

/// A single contractual cashflow on a bond or swap leg.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CashFlow {
    FixedCoupon {
        accrual_start: NaiveDate,
        accrual_end: NaiveDate,
        payment_date: NaiveDate,
        notional: f64,
        rate: f64,
        accrual_fraction: f64,
    },
    FloatingCoupon {
        fixing_date: NaiveDate,
        accrual_start: NaiveDate,
        accrual_end: NaiveDate,
        payment_date: NaiveDate,
        notional: f64,
        spread: f64,
        accrual_fraction: f64,
        index: IndexSpec,
    },
    Redemption {
        payment_date: NaiveDate,
        amount: f64,
    },
}

impl CashFlow {
    pub fn payment_date(&self) -> NaiveDate {
        match *self {
            CashFlow::FixedCoupon { payment_date, .. }
            | CashFlow::FloatingCoupon { payment_date, .. }
            | CashFlow::Redemption { payment_date, .. } => payment_date,
        }
    }
}

/// Sequence of cashflows constituting a leg.
pub type Leg = Vec<CashFlow>;

/// Generate a dated fixed-rate coupon leg using `pe-conventions`.
#[allow(clippy::too_many_arguments)]
pub fn generate_fixed_leg(
    effective: NaiveDate,
    termination: NaiveDate,
    notional: f64,
    fixed_rate: f64,
    frequency: Frequency,
    calendar: FinancialCalendar,
    roll: RollConvention,
    day_count: DayCountConvention,
    stub: StubRule,
    payment_lag_days: i32,
) -> Result<Leg, ConventionError> {
    let periods = generate_dated_schedule(
        effective,
        termination,
        frequency,
        &calendar,
        roll,
        day_count,
        stub,
        payment_lag_days,
    )?;
    Ok(periods
        .into_iter()
        .map(|p| CashFlow::FixedCoupon {
            accrual_start: p.accrual_start,
            accrual_end: p.accrual_end,
            payment_date: p.payment_date,
            notional,
            rate: fixed_rate,
            accrual_fraction: p.accrual_fraction,
        })
        .collect())
}

/// Generate a dated floating-rate coupon leg using `pe-conventions`.
#[allow(clippy::too_many_arguments)]
pub fn generate_floating_leg(
    effective: NaiveDate,
    termination: NaiveDate,
    notional: f64,
    spread: f64,
    index: IndexSpec,
    frequency: Frequency,
    calendar: FinancialCalendar,
    roll: RollConvention,
    day_count: DayCountConvention,
    stub: StubRule,
    payment_lag_days: i32,
) -> Result<Leg, ConventionError> {
    let periods = generate_dated_schedule(
        effective,
        termination,
        frequency,
        &calendar,
        roll,
        day_count,
        stub,
        payment_lag_days,
    )?;
    Ok(periods
        .into_iter()
        .map(|p| CashFlow::FloatingCoupon {
            fixing_date: p.accrual_start,
            accrual_start: p.accrual_start,
            accrual_end: p.accrual_end,
            payment_date: p.payment_date,
            notional,
            spread,
            accrual_fraction: p.accrual_fraction,
            index: index.clone(),
        })
        .collect())
}
