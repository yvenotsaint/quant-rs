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

    pub fn from_code(code: &str) -> Result<Self, ConventionError> {
        let norm: String = code
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect();
        match norm.as_str() {
            "ANNUAL" | "1Y" | "1" | "PA" | "A" => Ok(Self::Annual),
            "SEMIANNUAL" | "SEMI" | "6M" | "2" | "SA" => Ok(Self::Semiannual),
            "QUARTERLY" | "QTR" | "3M" | "4" | "Q" => Ok(Self::Quarterly),
            "MONTHLY" | "MO" | "1M" | "12" | "M" => Ok(Self::Monthly),
            "WEEKLY" | "1W" | "52" | "W" => Ok(Self::Weekly),
            "ZERO" | "ONCE" | "BULLET" | "0" => Ok(Self::Zero),
            _ => Err(ConventionError::InvalidSchedule(format!(
                "unsupported frequency: {}",
                code.trim()
            ))),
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

impl StubRule {
    pub fn from_code(code: &str) -> Result<Self, ConventionError> {
        let norm: String = code
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect();
        match norm.as_str() {
            "" | "SHORTINITIAL" | "SHORTFRONT" | "SHORTSTART" | "DEFAULT" => Ok(Self::ShortInitial),
            "LONGINITIAL" | "LONGFRONT" | "LONGSTART" => Ok(Self::LongInitial),
            "SHORTFINAL" | "SHORTBACK" | "SHORTEND" => Ok(Self::ShortFinal),
            "LONGFINAL" | "LONGBACK" | "LONGEND" => Ok(Self::LongFinal),
            _ => Err(ConventionError::InvalidSchedule(format!(
                "unsupported stub rule: {}",
                code.trim()
            ))),
        }
    }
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

/// Return the next ISDA 20th IMM date (Mar 20, Jun 20, Sep 20, Dec 20) strictly after `date`
/// (or on `date` if `include_today` is true and `date` is already a 20th IMM date).
pub fn next_twentieth_imm(date: NaiveDate, include_today: bool) -> NaiveDate {
    let imm_months = [3u32, 6, 9, 12];
    let y = date.year();
    for &m in &imm_months {
        let cand = NaiveDate::from_ymd_opt(y, m, 20).unwrap();
        if (include_today && cand >= date) || (!include_today && cand > date) {
            return cand;
        }
    }
    NaiveDate::from_ymd_opt(y + 1, 3, 20).unwrap()
}

/// Generate an ISDA `TwentiethIMM` quarterly CDS schedule from `effective` through
/// the next 20th IMM date on or after `termination` (matching QuantLib `DateGeneration::TwentiethIMM`).
pub fn generate_imm_schedule(
    effective: NaiveDate,
    termination: NaiveDate,
    day_count: DayCountConvention,
) -> Result<Vec<SchedulePeriod>, ConventionError> {
    if termination <= effective {
        return Err(ConventionError::InvalidSchedule(
            "termination must be after effective".into(),
        ));
    }
    let final_imm = next_twentieth_imm(termination, true);
    let mut dates = vec![effective];
    let mut cur = next_twentieth_imm(effective, false);
    while cur < final_imm {
        dates.push(cur);
        cur = next_twentieth_imm(cur, false);
    }
    if *dates.last().unwrap() < final_imm {
        dates.push(final_imm);
    }
    let mut periods = Vec::with_capacity(dates.len().saturating_sub(1));
    for w in dates.windows(2) {
        let s = w[0];
        let e = w[1];
        periods.push(SchedulePeriod {
            unadjusted_start: s,
            unadjusted_end: e,
            accrual_start: s,
            accrual_end: e,
            payment_date: e,
            accrual_fraction: day_count.year_fraction(s, e),
        });
    }
    Ok(periods)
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

/// One adjusted floating-leg period with fixing and observation-shift dates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FloatingSchedulePeriod {
    pub unadjusted_start: NaiveDate,
    pub unadjusted_end: NaiveDate,
    pub accrual_start: NaiveDate,
    pub accrual_end: NaiveDate,
    pub payment_date: NaiveDate,
    pub fixing_date: NaiveDate,
    pub observation_start: NaiveDate,
    pub observation_end: NaiveDate,
    pub accrual_fraction: f64,
}

/// Generate a dated, calendar-adjusted floating-leg schedule with fixing lag
/// (typically `<= 0`, e.g. `-2` business days before accrual start) and
/// observation shift (for OIS compounded/averaged methods like RUONIA/SOFR).
#[allow(clippy::too_many_arguments)]
pub fn generate_floating_schedule<C: HolidayCalendar + ?Sized>(
    effective: NaiveDate,
    termination: NaiveDate,
    frequency: Frequency,
    calendar: &C,
    roll: RollConvention,
    day_count: DayCountConvention,
    stub: StubRule,
    payment_lag_days: i32,
    fixing_lag_days: i32,
    observation_shift_days: i32,
) -> Result<Vec<FloatingSchedulePeriod>, ConventionError> {
    let base = generate_dated_schedule(
        effective,
        termination,
        frequency,
        calendar,
        roll,
        day_count,
        stub,
        payment_lag_days,
    )?;
    let obs_shift = -observation_shift_days.abs();
    let fix_shift = if fixing_lag_days > 0 {
        -fixing_lag_days
    } else {
        fixing_lag_days
    };
    let out = base
        .into_iter()
        .map(|p| {
            let fixing_date = if fix_shift == 0 {
                p.accrual_start
            } else {
                crate::calendars::shift_business_days(p.accrual_start, fix_shift, calendar)
            };
            let observation_start = if obs_shift == 0 {
                p.accrual_start
            } else {
                crate::calendars::shift_business_days(p.accrual_start, obs_shift, calendar)
            };
            let observation_end = if obs_shift == 0 {
                p.accrual_end
            } else {
                crate::calendars::shift_business_days(p.accrual_end, obs_shift, calendar)
            };
            FloatingSchedulePeriod {
                unadjusted_start: p.unadjusted_start,
                unadjusted_end: p.unadjusted_end,
                accrual_start: p.accrual_start,
                accrual_end: p.accrual_end,
                payment_date: p.payment_date,
                fixing_date,
                observation_start,
                observation_end,
                accrual_fraction: p.accrual_fraction,
            }
        })
        .collect();
    Ok(out)
}

/// One exercise / termination opportunity with its business-day-shifted notice date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExerciseScheduleDate {
    /// Notice / decision date (`shift_business_days(exercise_date, -notice_period_days, calendar)`).
    pub notice_date: NaiveDate,
    /// Effective termination / swap-entry date.
    pub exercise_date: NaiveDate,
}

/// Generate dated exercise & notice dates for a Bermudan/European/American option window.
///
/// * If `explicit_dates` is non-empty, adjusts each date on `calendar` and applies `-notice_period_days`.
/// * Otherwise generates a regular schedule from `first_exercise_date` to `last_exercise_date`
///   at `frequency` (or returns `[first_exercise_date, last_exercise_date]` endpoints if `frequency == Frequency::Zero`).
#[allow(clippy::too_many_arguments)]
pub fn generate_exercise_schedule<C: HolidayCalendar + ?Sized>(
    first_exercise_date: NaiveDate,
    last_exercise_date: NaiveDate,
    frequency: Frequency,
    calendar: &C,
    roll: RollConvention,
    notice_period_days: i32,
    explicit_dates: &[NaiveDate],
) -> Result<Vec<ExerciseScheduleDate>, ConventionError> {
    let notice_shift = -notice_period_days.abs();
    let to_pair = |raw: NaiveDate| -> ExerciseScheduleDate {
        let exercise_date = adjust_date(raw, roll, calendar);
        let notice_date = if notice_shift == 0 {
            exercise_date
        } else {
            crate::calendars::shift_business_days(exercise_date, notice_shift, calendar)
        };
        ExerciseScheduleDate {
            notice_date,
            exercise_date,
        }
    };

    if !explicit_dates.is_empty() {
        let mut out: Vec<ExerciseScheduleDate> = explicit_dates.iter().copied().map(to_pair).collect();
        out.sort_by_key(|e| e.exercise_date);
        out.dedup_by_key(|e| e.exercise_date);
        return Ok(out);
    }

    if last_exercise_date < first_exercise_date {
        return Err(ConventionError::InvalidSchedule(
            "last_exercise_date must be on or after first_exercise_date".into(),
        ));
    }

    if first_exercise_date == last_exercise_date || frequency == Frequency::Zero {
        let mut out = vec![to_pair(first_exercise_date)];
        if last_exercise_date > first_exercise_date {
            out.push(to_pair(last_exercise_date));
        }
        return Ok(out);
    }

    let mut dates = Vec::new();
    let mut cur = first_exercise_date;
    let mut guard = 0usize;
    while cur <= last_exercise_date && guard < 10_000 {
        dates.push(to_pair(cur));
        cur = match frequency.months_step() {
            Some(m) => {
                let raw = add_months_clamped(cur, m);
                if roll == RollConvention::EndOfMonth && is_eom(cur) {
                    let max_d = days_in_month(raw.year(), raw.month());
                    NaiveDate::from_ymd_opt(raw.year(), raw.month(), max_d).unwrap_or(raw)
                } else {
                    raw
                }
            }
            None => cur + Duration::days(7),
        };
        guard += 1;
    }
    dates.dedup_by_key(|e| e.exercise_date);
    Ok(dates)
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

    #[test]
    fn floating_schedule_applies_fixing_lag_and_observation_shift_on_moex() {
        let sched = generate_floating_schedule(
            d(2026, 6, 1),
            d(2027, 6, 1),
            Frequency::Quarterly,
            &FinancialCalendar::Moex,
            RollConvention::ModifiedFollowing,
            DayCountConvention::Act365F,
            StubRule::ShortInitial,
            1,
            -2,
            2,
        )
        .unwrap();
        assert_eq!(sched.len(), 4);
        for p in &sched {
            assert!(p.fixing_date < p.accrual_start);
            assert!(p.observation_start < p.accrual_start);
            assert!(p.observation_end < p.accrual_end);
            assert!(p.payment_date > p.accrual_end);
            assert!(FinancialCalendar::Moex.is_business_day(p.fixing_date));
            assert!(FinancialCalendar::Moex.is_business_day(p.payment_date));
        }
    }

    #[test]
    fn exercise_schedule_shifts_notice_dates_by_business_days() {
        let ex = generate_exercise_schedule(
            d(2026, 12, 1),
            d(2028, 6, 1),
            Frequency::Semiannual,
            &FinancialCalendar::Moex,
            RollConvention::ModifiedFollowing,
            5,
            &[],
        )
        .unwrap();
        assert_eq!(ex.len(), 4);
        for e in &ex {
            assert!(e.notice_date < e.exercise_date);
            assert!(FinancialCalendar::Moex.is_business_day(e.notice_date));
            assert!(FinancialCalendar::Moex.is_business_day(e.exercise_date));
        }
    }
}
