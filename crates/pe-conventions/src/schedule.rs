//! Swap-leg and bond payment schedule generators.
//!
//! Includes both simple fractional `(accrual_fraction, pay_time_years)` schedules
//! aligned with `pricing.v1.SwapLegPeriod` and full dated calendar-adjusted schedules.

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::calendars::{adjust_date, HolidayCalendar, RollConvention};
use crate::day_count::{add_months_clamped, days_in_month, DayCountConvention};
use crate::ConventionError;

/// Payment / reset frequency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Frequency {
    Annual,
    Semiannual,
    Quarterly,
    Monthly,
    Weekly,
    Zero,
}

impl Frequency {
    pub fn periods_per_year(self) -> u32 {
        match self {
            Self::Annual => 1,
            Self::Semiannual => 2,
            Self::Quarterly => 4,
            Self::Monthly => 12,
            Self::Weekly => 52,
            Self::Zero => 1,
        }
    }

    pub fn months_step(self) -> Option<i32> {
        match self {
            Self::Annual => Some(12),
            Self::Semiannual => Some(6),
            Self::Quarterly => Some(3),
            Self::Monthly => Some(1),
            Self::Weekly | Self::Zero => None,
        }
    }
}

/// Stub generation rule when `(effective, termination)` is not an exact multiple of `Frequency`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StubRule {
    /// Roll backward from termination; initial stub is short if unaligned (ISDA standard).
    #[default]
    ShortInitial,
    /// Roll backward from termination; merge short initial stub into first full period.
    LongInitial,
    /// Roll forward from effective; final stub is short if unaligned.
    ShortFinal,
    /// Roll forward from effective; merge short final stub into previous full period.
    LongFinal,
}

/// One adjusted coupon / swap accrual period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchedulePeriod {
    pub unadjusted_start: NaiveDate,
    pub unadjusted_end: NaiveDate,
    pub accrual_start: NaiveDate,
    pub accrual_end: NaiveDate,
    pub payment_date: NaiveDate,
    pub accrual_fraction: f64,
}

/// Generate a dated, business-day-adjusted accrual & payment schedule.
pub fn generate_dated_schedule<C: HolidayCalendar + ?Sized>(
    effective: NaiveDate,
    termination: NaiveDate,
    frequency: Frequency,
    calendar: &C,
    roll: RollConvention,
    day_count: DayCountConvention,
    stub: StubRule,
    payment_lag_days: i32,
) -> Result<Vec<SchedulePeriod>, ConventionError> {
    if termination <= effective {
        return Err(ConventionError::InvalidSchedule(
            "termination date must be strictly after effective date".into(),
        ));
    }

    if frequency == Frequency::Zero {
        let start = adjust_date(effective, roll, calendar);
        let end = adjust_date(termination, roll, calendar);
        let pay = if payment_lag_days == 0 {
            end
        } else {
            crate::calendars::shift_business_days(end, payment_lag_days, calendar)
        };
        let tau = day_count.year_fraction_with_period(
            start,
            end,
            Some(effective),
            Some(termination),
            Some(1),
        );
        return Ok(vec![SchedulePeriod {
            unadjusted_start: effective,
            unadjusted_end: termination,
            accrual_start: start,
            accrual_end: end,
            payment_date: pay,
            accrual_fraction: tau,
        }]);
    }

    let step = |d: NaiveDate, forward: bool| -> NaiveDate {
        let sign = if forward { 1 } else { -1 };
        match frequency.months_step() {
            Some(m) => {
                let raw = add_months_clamped(d, sign * m);
                if roll == RollConvention::EndOfMonth && is_eom(d) {
                    let max_d = days_in_month(raw.year(), raw.month());
                    NaiveDate::from_ymd_opt(raw.year(), raw.month(), max_d).unwrap_or(raw)
                } else {
                    raw
                }
            }
            None => d + Duration::days((sign * 7) as i64),
        }
    };

    let mut unadj_dates = Vec::new();
    match stub {
        StubRule::ShortInitial | StubRule::LongInitial => {
            let mut cur = termination;
            unadj_dates.push(cur);
            while cur > effective {
                let prev = step(cur, false);
                if prev <= effective {
                    if stub == StubRule::LongInitial && unadj_dates.len() >= 2 && prev < effective {
                        unadj_dates.pop();
                    }
                    unadj_dates.push(effective);
                    break;
                }
                unadj_dates.push(prev);
                cur = prev;
            }
            unadj_dates.reverse();
        }
        StubRule::ShortFinal | StubRule::LongFinal => {
            let mut cur = effective;
            unadj_dates.push(cur);
            while cur < termination {
                let next = step(cur, true);
                if next >= termination {
                    if stub == StubRule::LongFinal && unadj_dates.len() >= 2 && next > termination {
                        unadj_dates.pop();
                    }
                    unadj_dates.push(termination);
                    break;
                }
                unadj_dates.push(next);
                cur = next;
            }
        }
    }

    let freq_num = frequency.periods_per_year();
    let mut periods = Vec::with_capacity(unadj_dates.len().saturating_sub(1));
    for w in unadj_dates.windows(2) {
        let u_start = w[0];
        let u_end = w[1];
        let a_start = adjust_date(u_start, roll, calendar);
        let a_end = adjust_date(u_end, roll, calendar);
        let pay = if payment_lag_days == 0 {
            a_end
        } else {
            crate::calendars::shift_business_days(a_end, payment_lag_days, calendar)
        };
        let tau = day_count.year_fraction_with_period(
            a_start,
            a_end,
            Some(u_start),
            Some(u_end),
            Some(freq_num),
        );
        periods.push(SchedulePeriod {
            unadjusted_start: u_start,
            unadjusted_end: u_end,
            accrual_start: a_start,
            accrual_end: a_end,
            payment_date: pay,
            accrual_fraction: tau,
        });
    }
    Ok(periods)
}

#[inline]
fn is_eom(d: NaiveDate) -> bool {
    d.day() == days_in_month(d.year(), d.month())
}

/// Equal-length periods from `0..tenor_years` with `periods_per_year` payment frequency
/// (e.g. `2.0` for semi-annual). Last period may be slightly shorter when tenor is not a
/// multiple of the step.
pub fn equal_payment_schedules(tenor_years: f64, periods_per_year: f64) -> Vec<(f64, f64)> {
    let t = tenor_years.max(1e-12);
    let step = (1.0 / periods_per_year.max(1e-12)).max(1e-12);
    let mut out = Vec::new();
    let mut acc = 0.0_f64;
    while acc + step * 0.5 < t {
        let pay = (acc + step).min(t);
        let tau = pay - acc;
        if tau > 1e-15 {
            out.push((tau, pay));
        }
        acc = pay;
    }
    if out.is_empty() || (t - acc).abs() > 1e-12 {
        let tau = (t - acc).max(1e-12);
        out.push((tau, t));
    }
    out
}

/// Single-period FRA-style schedule: one accrual from `0` to `tenor_years`.
pub fn fra_schedule(tenor_years: f64) -> Vec<(f64, f64)> {
    let t = tenor_years.max(1e-12);
    vec![(t, t)]
}

/// Constant float fixings (e.g. flat index + spread) for each float period.
pub fn flat_float_fixings(n: usize, fixing: f64) -> Vec<f64> {
    vec![fixing; n]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendars::FinancialCalendar;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn semi_annual_covers_five_year() {
        let s = equal_payment_schedules(5.0, 2.0);
        assert!(!s.is_empty());
        let last = *s.last().unwrap();
        assert!((last.1 - 5.0).abs() < 1e-9);
    }

    #[test]
    fn fra_single_period() {
        let s = fra_schedule(0.25);
        assert_eq!(s.len(), 1);
        assert!((s[0].0 - 0.25).abs() < 1e-12);
    }

    #[test]
    fn dated_quarterly_swap_schedule_with_short_initial_stub() {
        let sched = generate_dated_schedule(
            d(2026, 2, 1),
            d(2027, 1, 15),
            Frequency::Quarterly,
            &FinancialCalendar::Usny,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act360,
            StubRule::ShortInitial,
            0,
        )
        .unwrap();
        // Stub [Feb 1 -> Apr 15], then [Apr 15 -> Jul 15], [Jul 15 -> Oct 15], [Oct 15 -> Jan 15]
        assert_eq!(sched.len(), 4);
        assert!(sched[0].accrual_fraction < sched[1].accrual_fraction);
        for w in sched.windows(2) {
            assert_eq!(w[0].accrual_end, w[1].accrual_start);
        }
    }

    #[test]
    fn dated_schedule_long_final_merges_short_stub() {
        let sched = generate_dated_schedule(
            d(2026, 1, 15),
            d(2026, 11, 1),
            Frequency::Quarterly,
            &FinancialCalendar::Target2,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Thirty360,
            StubRule::LongFinal,
            2,
        )
        .unwrap();
        // Forward from Jan 15 -> Apr 15 -> Jul 15 -> Oct 15 (next Jan 15 > Nov 1), merged -> [Jul 15, Nov 1]
        assert_eq!(sched.len(), 3);
        assert_eq!(sched.last().unwrap().unadjusted_end, d(2026, 11, 1));
        assert!(sched.last().unwrap().payment_date > sched.last().unwrap().accrual_end);
    }
}
