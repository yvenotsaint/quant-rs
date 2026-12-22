//! Swap-leg and bond payment schedule generators.
//!
//! Includes both simple fractional `(accrual_fraction, pay_time_years)` schedules
//! aligned with `pricing.v1.SwapLegPeriod` and full dated calendar-adjusted schedules.

use chrono::{Datelike, Days, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::calendars::{adjust_date, shift_business_days, HolidayCalendar, RollConvention};
use crate::day_count::{add_months, days_in_month, DayCountConvention};
use crate::ConventionError;

const DAYS_PER_WEEK: Days = Days::new(7);

/// Longest exercise schedule that is generated; later dates are dropped.
const MAX_EXERCISE_DATES: usize = 10_000;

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
///
/// # Panics
///
/// Panics if that date is past the range `NaiveDate` supports.
pub fn next_twentieth_imm(date: NaiveDate, include_today: bool) -> NaiveDate {
    checked_next_twentieth_imm(date, include_today).unwrap()
}

fn checked_next_twentieth_imm(date: NaiveDate, include_today: bool) -> Option<NaiveDate> {
    let year = date.year();
    let this_year = [3, 6, 9, 12]
        .into_iter()
        .filter_map(|month| NaiveDate::from_ymd_opt(year, month, 20))
        .find(|&candidate| candidate > date || (include_today && candidate == date));
    this_year.or_else(|| NaiveDate::from_ymd_opt(year.checked_add(1)?, 3, 20))
}

/// Error for a schedule that would run past the dates `NaiveDate` can represent.
fn out_of_range() -> ConventionError {
    ConventionError::InvalidSchedule("date out of supported range".into())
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
    let final_imm = checked_next_twentieth_imm(termination, true).ok_or_else(out_of_range)?;
    let mut dates = vec![effective];
    let mut cur = checked_next_twentieth_imm(effective, false).ok_or_else(out_of_range)?;
    while cur < final_imm {
        dates.push(cur);
        cur = checked_next_twentieth_imm(cur, false).ok_or_else(out_of_range)?;
    }
    if dates.last().is_some_and(|&last| last < final_imm) {
        dates.push(final_imm);
    }
    let periods = dates
        .iter()
        .zip(dates.iter().skip(1))
        .map(|(&start, &end)| SchedulePeriod {
            unadjusted_start: start,
            unadjusted_end: end,
            accrual_start: start,
            accrual_end: end,
            payment_date: end,
            accrual_fraction: day_count.year_fraction(start, end),
        });
    Ok(periods.collect())
}

/// `date` moved by `days` business days; a lag of 0 leaves it alone, even on a holiday.
fn apply_lag<C: HolidayCalendar + ?Sized>(date: NaiveDate, days: i32, calendar: &C) -> NaiveDate {
    if days == 0 {
        date
    } else {
        shift_business_days(date, days, calendar)
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Forward,
    Backward,
}

/// Unadjusted date one `frequency` step from `date`, keeping month ends under `EndOfMonth`.
fn step_date(
    date: NaiveDate,
    frequency: Frequency,
    roll: RollConvention,
    direction: Direction,
) -> Result<NaiveDate, ConventionError> {
    let stepped = match (frequency.months_step(), direction) {
        (Some(months), Direction::Forward) => add_months(date, months),
        (Some(months), Direction::Backward) => add_months(date, months.saturating_neg()),
        (None, Direction::Forward) => date.checked_add_days(DAYS_PER_WEEK),
        (None, Direction::Backward) => date.checked_sub_days(DAYS_PER_WEEK),
    };
    let raw = stepped.ok_or_else(out_of_range)?;
    if frequency.months_step().is_some() && roll == RollConvention::EndOfMonth && is_eom(date) {
        let month_end = days_in_month(raw.year(), raw.month());
        return Ok(raw.with_day(month_end).unwrap_or(raw));
    }
    Ok(raw)
}

/// Unadjusted period boundaries in ascending order, both ends included.
fn unadjusted_dates(
    effective: NaiveDate,
    termination: NaiveDate,
    frequency: Frequency,
    roll: RollConvention,
    stub: StubRule,
) -> Result<Vec<NaiveDate>, ConventionError> {
    if frequency == Frequency::Zero {
        return Ok(vec![effective, termination]);
    }
    let (from, to, direction) = match stub {
        StubRule::ShortInitial | StubRule::LongInitial => {
            (termination, effective, Direction::Backward)
        }
        StubRule::ShortFinal | StubRule::LongFinal => (effective, termination, Direction::Forward),
    };
    let merges_stub = matches!(stub, StubRule::LongInitial | StubRule::LongFinal);

    let mut dates = vec![from];
    let mut cur = from;
    loop {
        cur = step_date(cur, frequency, roll, direction)?;
        let overshoots = match direction {
            Direction::Forward => cur > to,
            Direction::Backward => cur < to,
        };
        if overshoots || cur == to {
            if merges_stub && overshoots && dates.len() >= 2 {
                dates.pop();
            }
            dates.push(to);
            break;
        }
        dates.push(cur);
    }
    dates.sort_unstable();
    Ok(dates)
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

    let dates = unadjusted_dates(effective, termination, frequency, roll, stub)?;
    let periods = dates
        .iter()
        .zip(dates.iter().skip(1))
        .map(|(&start, &end)| {
            let accrual_start = adjust_date(start, roll, calendar);
            let accrual_end = adjust_date(end, roll, calendar);
            SchedulePeriod {
                unadjusted_start: start,
                unadjusted_end: end,
                accrual_start,
                accrual_end,
                payment_date: apply_lag(accrual_end, payment_lag_days, calendar),
                accrual_fraction: day_count.year_fraction_with_period(
                    accrual_start,
                    accrual_end,
                    Some(start),
                    Some(end),
                    Some(frequency.periods_per_year()),
                ),
            }
        });
    Ok(periods.collect())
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
    let obs_shift = observation_shift_days.saturating_abs().saturating_neg();
    let fix_shift = fixing_lag_days.saturating_abs().saturating_neg();
    let periods = base.into_iter().map(|p| FloatingSchedulePeriod {
        unadjusted_start: p.unadjusted_start,
        unadjusted_end: p.unadjusted_end,
        accrual_start: p.accrual_start,
        accrual_end: p.accrual_end,
        payment_date: p.payment_date,
        fixing_date: apply_lag(p.accrual_start, fix_shift, calendar),
        observation_start: apply_lag(p.accrual_start, obs_shift, calendar),
        observation_end: apply_lag(p.accrual_end, obs_shift, calendar),
        accrual_fraction: p.accrual_fraction,
    });
    Ok(periods.collect())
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
    let notice_shift = notice_period_days.saturating_abs().saturating_neg();
    let to_pair = |raw: NaiveDate| -> ExerciseScheduleDate {
        let exercise_date = adjust_date(raw, roll, calendar);
        let notice_date = apply_lag(exercise_date, notice_shift, calendar);
        ExerciseScheduleDate {
            notice_date,
            exercise_date,
        }
    };

    if !explicit_dates.is_empty() {
        let mut out: Vec<ExerciseScheduleDate> =
            explicit_dates.iter().copied().map(to_pair).collect();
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
    for _ in 0..MAX_EXERCISE_DATES {
        if cur > last_exercise_date {
            break;
        }
        dates.push(to_pair(cur));
        cur = step_date(cur, frequency, roll, Direction::Forward)?;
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

    #[test]
    fn schedules_past_the_supported_date_range_return_an_error() {
        let end = NaiveDate::MAX;
        let start = end - chrono::Duration::days(15);
        let (freq, roll, dcc) = (
            Frequency::Monthly,
            RollConvention::Unadjusted,
            DayCountConvention::Act365F,
        );
        let dated = generate_dated_schedule(
            start,
            end,
            freq,
            &FinancialCalendar::Crypto,
            roll,
            dcc,
            StubRule::ShortFinal,
            0,
        );
        assert!(matches!(dated, Err(ConventionError::InvalidSchedule(_))));
        let imm = generate_imm_schedule(start, end, dcc);
        assert!(matches!(imm, Err(ConventionError::InvalidSchedule(_))));
    }
}
