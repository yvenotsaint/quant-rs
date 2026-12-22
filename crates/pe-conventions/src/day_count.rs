//! Authoritative day-count conventions and accrued-interest helpers shared
//! across `pricing-engine` and `valuation-core`.

use chrono::{Datelike, Months, NaiveDate};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::calendars::{FinancialCalendar, HolidayCalendar};
use crate::ConventionError;

/// Canonical street day-count conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DayCountConvention {
    /// Actual/360 (money-market, USD/EUR swaps float legs).
    Act360,
    /// Actual/365 Fixed (RU/MOEX bonds, UK Gilts, default internal time basis).
    #[default]
    Act365F,
    /// Actual/365.25 (leap-averaged basis used by some sovereign/corporate schedules).
    Act36525,
    /// Actual/Actual ICMA (ISMA-99, Eurozone sovereigns and fixed-coupon schedules).
    ActActIcma,
    /// Actual/Actual ISDA (splits across leap and non-leap calendar years).
    ActActIsda,
    /// 30/360 US Bond Basis (ISDA 2006 §4.16(f)).
    Thirty360,
    /// 30E/360 Eurobond Basis (ISDA 2006 §4.16(g)).
    ThirtyE360,
    /// Business/252 (Brazilian / trading-day basis against a calendar).
    Bus252,
}

impl DayCountConvention {
    /// Parse standard street labels case-insensitively (e.g. `"ACT/360"`, `"ACT/365F"`,
    /// `"ACT/ACT ICMA"`, `"30/360"`, `"30E/360"`).
    pub fn from_label(label: &str) -> Result<Self, ConventionError> {
        let norm: String = label
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect();
        match norm.as_str() {
            "ACT/360" | "ACTUAL/360" | "ACT360" | "ACTUAL360" | "A/360" => Ok(Self::Act360),
            "ACT/365F" | "ACT/365" | "ACT/365FIXED" | "ACTUAL/365" | "ACTUAL/365F"
            | "ACTUAL/365FIXED" | "ACT365F" | "ACT365" | "ACTUAL365F" | "A/365F" | "A/365" => {
                Ok(Self::Act365F)
            }
            "ACT/365.25" | "ACTUAL/365.25" | "ACT365.25" | "ACT36525" | "A/365.25" => {
                Ok(Self::Act36525)
            }
            "ACT/ACTICMA" | "ACT/ACT" | "ACTUAL/ACTUAL" | "ACTUAL/ACTUALICMA" | "ACTACTICMA"
            | "ISMA" | "ICMA" | "ACT/ACTISMA" => Ok(Self::ActActIcma),
            "ACT/ACTISDA" | "ACTUAL/ACTUALISDA" | "ACTACTISDA" | "ACTACT" => Ok(Self::ActActIsda),
            "30/360" | "30/360US" | "30/360BONDBASIS" | "30/360ISDA" | "THIRTY360" | "30360"
            | "US30/360" => Ok(Self::Thirty360),
            "30E/360" | "30E/360EUROBONDBASIS" | "EUROBONDBASIS" | "30E360" => Ok(Self::ThirtyE360),
            "BUS/252" | "BUSINESS/252" | "BUS252" => Ok(Self::Bus252),
            _ => Err(ConventionError::UnsupportedDayCount(
                label.trim().to_string(),
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Act360 => "ACT/360",
            Self::Act365F => "ACT/365F",
            Self::Act36525 => "ACT/365.25",
            Self::ActActIcma => "ACT/ACT ICMA",
            Self::ActActIsda => "ACT/ACT ISDA",
            Self::Thirty360 => "30/360",
            Self::ThirtyE360 => "30E/360",
            Self::Bus252 => "BUS/252",
        }
    }

    /// Compute the year fraction between `start` and `end`.
    /// Returns `0.0` when `end <= start`.
    pub fn year_fraction(self, start: NaiveDate, end: NaiveDate) -> f64 {
        self.year_fraction_with_calendar(start, end, FinancialCalendar::WeekendsOnly)
    }

    /// Compute the year fraction using an explicit calendar (relevant for `Bus252`).
    pub fn year_fraction_with_calendar(
        self,
        start: NaiveDate,
        end: NaiveDate,
        calendar: FinancialCalendar,
    ) -> f64 {
        if end <= start {
            return 0.0;
        }
        match self {
            Self::Act360 => days_between(start, end) / 360.0,
            Self::Act365F => days_between(start, end) / 365.0,
            Self::Act36525 => days_between(start, end) / 365.25,
            Self::ActActIsda => act_act_isda(start, end),
            Self::ActActIcma => act_act_icma_notional(start, end),
            Self::Thirty360 => thirty_360_us(start, end),
            Self::ThirtyE360 => thirty_e_360(start, end),
            Self::Bus252 => {
                let mut biz = 0_u32;
                let mut d = start;
                while d < end {
                    if calendar.is_business_day(d) {
                        biz = biz.saturating_add(1);
                    }
                    d = d.succ_opt().unwrap_or(end);
                }
                f64::from(biz) / 252.0
            }
        }
    }

    /// Compute the year fraction with optional explicit ICMA reference coupon period
    /// `[ref_start, ref_end]` and payment frequency `freq_per_year`.
    pub fn year_fraction_with_period(
        self,
        start: NaiveDate,
        end: NaiveDate,
        ref_start: Option<NaiveDate>,
        ref_end: Option<NaiveDate>,
        freq_per_year: Option<u32>,
    ) -> f64 {
        if end <= start {
            return 0.0;
        }
        if self == Self::ActActIcma {
            if let (Some(rs), Some(re)) = (ref_start, ref_end) {
                if re > rs {
                    let freq = f64::from(freq_per_year.unwrap_or(1).max(1));
                    return act_act_icma_period(start, end, rs, re, freq);
                }
            }
        }
        self.year_fraction(start, end)
    }
}

impl FromStr for DayCountConvention {
    type Err = ConventionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_label(s)
    }
}

impl fmt::Display for DayCountConvention {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[inline]
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Year fraction convenience wrapper matching street string labels.
/// Unknown labels fall back to `ACT/365F` for backwards compatibility with legacy callers.
pub fn year_fraction(start: NaiveDate, end: NaiveDate, dcc: &str) -> f64 {
    let conv = DayCountConvention::from_label(dcc).unwrap_or(DayCountConvention::Act365F);
    conv.year_fraction(start, end)
}

/// Calendar days from `start` to `end`; negative when `end` is earlier.
fn days_between(start: NaiveDate, end: NaiveDate) -> f64 {
    f64::from(end.num_days_from_ce()) - f64::from(start.num_days_from_ce())
}

/// Exact ISDA Actual/Actual year fraction across calendar-year boundaries.
pub fn act_act_isda(start: NaiveDate, end: NaiveDate) -> f64 {
    if end <= start {
        return 0.0;
    }
    let mut cur = start;
    let mut total = 0.0;
    while cur.year() < end.year() {
        // January 1 of a year no later than `end`'s always exists.
        let next_jan1 = NaiveDate::from_ymd_opt(cur.year().saturating_add(1), 1, 1).unwrap_or(end);
        let seg_end = end.min(next_jan1);
        let denom = if is_leap_year(cur.year()) {
            366.0
        } else {
            365.0
        };
        total += days_between(cur, seg_end) / denom;
        cur = seg_end;
    }
    if cur < end {
        let denom = if is_leap_year(cur.year()) {
            366.0
        } else {
            365.0
        };
        total += days_between(cur, end) / denom;
    }
    total
}

/// Exact ICMA (ISMA-99) Actual/Actual year fraction given reference coupon period `[ref_start, ref_end]`
/// and annual payment frequency `freq` (e.g. `1.0` for annual, `2.0` for semiannual).
pub fn act_act_icma_period(
    start: NaiveDate,
    end: NaiveDate,
    ref_start: NaiveDate,
    ref_end: NaiveDate,
    freq: f64,
) -> f64 {
    if end <= start || ref_end <= ref_start || freq <= 0.0 {
        return 0.0;
    }
    if start >= ref_start && end <= ref_end {
        let period_days = days_between(ref_start, ref_end);
        return days_between(start, end) / (freq * period_days);
    }

    // Split across notional periods stepping from ref_start/ref_end.
    let approx_months = (12.0 / freq).round().max(1.0) as i32;
    let mut cur = start;
    let mut total = 0.0;
    let mut p_start = ref_start;
    let mut p_end = ref_end;

    while p_end <= cur {
        p_start = p_end;
        p_end = add_months_saturating(p_start, approx_months);
    }
    while p_start > cur {
        p_end = p_start;
        p_start = add_months_saturating(p_end, approx_months.saturating_neg());
    }

    while cur < end {
        let seg_end = end.min(p_end);
        let period_days = days_between(p_start, p_end).max(1.0);
        total += days_between(cur, seg_end) / (freq * period_days);
        cur = seg_end;
        if cur < end {
            p_start = p_end;
            p_end = add_months_saturating(p_start, approx_months);
        }
    }
    total
}

/// ICMA fallback when no explicit coupon schedule boundaries are given: uses notional 1-year
/// reference periods anchored at `start`.
fn act_act_icma_notional(start: NaiveDate, end: NaiveDate) -> f64 {
    let ref_end = add_months_saturating(start, 12);
    act_act_icma_period(start, end, start, ref_end, 1.0)
}

/// 30/360 fraction from `start`'s to `end`'s month, with adjusted days `d1` and `d2`.
/// Every term is a small whole number, so the sum before the division is exact.
fn thirty_360_fraction(start: NaiveDate, d1: u32, end: NaiveDate, d2: u32) -> f64 {
    let years = f64::from(end.year()) - f64::from(start.year());
    let months = f64::from(end.month()) - f64::from(start.month());
    let days = f64::from(d2) - f64::from(d1);
    (360.0 * years + 30.0 * months + days) / 360.0
}

/// ISDA/NASD 30/360 US Bond Basis (`30/360`), including the February end-of-month rule.
pub fn thirty_360_us(start: NaiveDate, end: NaiveDate) -> f64 {
    if end <= start {
        return 0.0;
    }
    let is_last_feb =
        |d: NaiveDate| -> bool { d.month() == 2 && d.day() == days_in_month(d.year(), 2) };
    let mut d1 = start.day();
    let mut d2 = end.day();
    if is_last_feb(start) && is_last_feb(end) {
        d2 = 30;
    }
    if is_last_feb(start) || d1 == 31 {
        d1 = 30;
    }
    if d2 == 31 && d1 >= 30 {
        d2 = 30;
    }
    thirty_360_fraction(start, d1, end, d2)
}

/// Eurobond Basis `30E/360`.
pub fn thirty_e_360(start: NaiveDate, end: NaiveDate) -> f64 {
    if end <= start {
        return 0.0;
    }
    thirty_360_fraction(start, start.day().min(30), end, end.day().min(30))
}

/// Accrual fraction of a single coupon period `[last_coupon, next_coupon]` elapsed at `settlement`.
pub fn accrued_fraction(
    last_coupon: NaiveDate,
    settlement: NaiveDate,
    next_coupon: NaiveDate,
    freq_per_year: u32,
    dcc: DayCountConvention,
) -> f64 {
    if settlement <= last_coupon || next_coupon <= last_coupon {
        return 0.0;
    }
    if settlement >= next_coupon {
        return 1.0;
    }
    if dcc == DayCountConvention::ActActIcma {
        let num = days_between(last_coupon, settlement);
        let den = days_between(last_coupon, next_coupon).max(1.0);
        return num / den;
    }
    let freq = f64::from(freq_per_year.max(1));
    (dcc.year_fraction(last_coupon, settlement) * freq).min(1.0)
}

/// Accrued interest per bond given `annual_coupon_amount` (i.e. `coupon_rate * face`),
/// payment frequency `freq_per_year`, and day-count convention.
pub fn accrued_interest(
    last_coupon: NaiveDate,
    settlement: NaiveDate,
    next_coupon: NaiveDate,
    annual_coupon_amount: f64,
    freq_per_year: u32,
    dcc: DayCountConvention,
) -> f64 {
    let freq = f64::from(freq_per_year.max(1));
    let periodic_coupon = annual_coupon_amount / freq;
    periodic_coupon * accrued_fraction(last_coupon, settlement, next_coupon, freq_per_year, dcc)
}

/// Add `months` (positive or negative) to `date`, clamping day-of-month to the target month's
/// length. `None` outside the supported date range.
pub(crate) fn add_months(date: NaiveDate, months: i32) -> Option<NaiveDate> {
    let count = Months::new(months.unsigned_abs());
    if months < 0 {
        date.checked_sub_months(count)
    } else {
        date.checked_add_months(count)
    }
}

/// [`add_months`] that stops at the first or last representable date.
fn add_months_saturating(date: NaiveDate, months: i32) -> NaiveDate {
    let limit = if months < 0 {
        NaiveDate::MIN
    } else {
        NaiveDate::MAX
    };
    add_months(date, months).unwrap_or(limit)
}

pub(crate) fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 30,
    }
}

/// Act/365F year fraction when the caller already supplies elapsed time in years.
#[inline]
pub fn year_fraction_act365f(years: f64) -> f64 {
    years
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn act360_and_act365f_exact() {
        let start = d(2026, 1, 1);
        let end = d(2026, 7, 1); // 181 days
        assert!(
            (DayCountConvention::Act360.year_fraction(start, end) - 181.0 / 360.0).abs() < 1e-12
        );
        assert!(
            (DayCountConvention::Act365F.year_fraction(start, end) - 181.0 / 365.0).abs() < 1e-12
        );
        assert_eq!(DayCountConvention::Act360.year_fraction(end, start), 0.0);
    }

    #[test]
    fn act_act_isda_crosses_leap_and_non_leap() {
        let start = d(2023, 7, 1);
        let end = d(2025, 1, 1);
        // 184 days in 2023 (365) + 366 days in 2024 (366)
        let expected = 184.0 / 365.0 + 366.0 / 366.0;
        let got = DayCountConvention::ActActIsda.year_fraction(start, end);
        assert!(
            (got - expected).abs() < 1e-12,
            "got={got}, expected={expected}"
        );
    }

    #[test]
    fn act_act_icma_regular_and_notional_periods() {
        // Semiannual Bund/Eurozone coupon period [2024-01-15, 2024-07-15] = 182 days
        let ref_s = d(2024, 1, 15);
        let ref_e = d(2024, 7, 15);
        let settle = d(2024, 4, 15); // 91 days
        let yf = DayCountConvention::ActActIcma.year_fraction_with_period(
            ref_s,
            settle,
            Some(ref_s),
            Some(ref_e),
            Some(2),
        );
        // 91 / (2 * 182) = 0.25 exact
        assert!((yf - 0.25).abs() < 1e-12, "yf={yf}");

        // Full coupon period equals 0.5 exact
        let full = DayCountConvention::ActActIcma.year_fraction_with_period(
            ref_s,
            ref_e,
            Some(ref_s),
            Some(ref_e),
            Some(2),
        );
        assert!((full - 0.5).abs() < 1e-12);

        // Leap-year notional 1Y period [2024-01-01, 2025-01-01] = 1.0 exact
        let leap_yr = DayCountConvention::ActActIcma.year_fraction(d(2024, 1, 1), d(2025, 1, 1));
        assert!((leap_yr - 1.0).abs() < 1e-12);
    }

    #[test]
    fn thirty_360_us_vs_eurobond_eom() {
        // US 30/360: Jan 31 -> Mar 31: d1=31->30, d2=31->30 => 60/360 = 1/6
        let yf_us = DayCountConvention::Thirty360.year_fraction(d(2026, 1, 31), d(2026, 3, 31));
        assert!((yf_us - 60.0 / 360.0).abs() < 1e-12);

        // US 30/360: Jan 15 -> Mar 31: d1=15 (<30), so d2 stays 31 => 30*2 + 16 = 76/360
        let yf_us_2 = DayCountConvention::Thirty360.year_fraction(d(2026, 1, 15), d(2026, 3, 31));
        assert!((yf_us_2 - 76.0 / 360.0).abs() < 1e-12);

        // Eurobond 30E/360: Jan 15 -> Mar 31: d2 always clamped to 30 => 30*2 + 15 = 75/360
        let yf_eu = DayCountConvention::ThirtyE360.year_fraction(d(2026, 1, 15), d(2026, 3, 31));
        assert!((yf_eu - 75.0 / 360.0).abs() < 1e-12);
    }

    #[test]
    fn accrued_interest_matches_icma_and_act365() {
        // 6% annual coupon paid semiannually on 1000 face => annual_coupon = 60, periodic = 30.
        let last = d(2026, 1, 15);
        let next = d(2026, 7, 15); // 181 days
        let settle = d(2026, 4, 15); // 90 days
        let ai_icma = accrued_interest(last, settle, next, 60.0, 2, DayCountConvention::ActActIcma);
        assert!((ai_icma - 30.0 * 90.0 / 181.0).abs() < 1e-12);

        let ai_365 = accrued_interest(last, settle, next, 60.0, 2, DayCountConvention::Act365F);
        assert!((ai_365 - 60.0 * 90.0 / 365.0).abs() < 1e-12);
    }

    #[test]
    fn label_parsing_roundtrip() {
        for (raw, expected) in [
            ("ACT/360", DayCountConvention::Act360),
            ("actual/365f", DayCountConvention::Act365F),
            ("ACT/ACT ICMA", DayCountConvention::ActActIcma),
            ("ACT/ACT ISDA", DayCountConvention::ActActIsda),
            ("30/360", DayCountConvention::Thirty360),
            ("30E/360", DayCountConvention::ThirtyE360),
            ("BUS/252", DayCountConvention::Bus252),
        ] {
            let parsed = DayCountConvention::from_label(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(
                DayCountConvention::from_label(parsed.as_str()).unwrap(),
                expected
            );
        }
        assert!(DayCountConvention::from_label("UNKNOWN_DCC").is_err());
    }

    #[test]
    fn bus252_and_bond_cashflows_leap_year_act_act() {
        // 5 business days in a non-holiday week => 5/252
        let mon = d(2026, 5, 18);
        let next_mon = d(2026, 5, 25);
        let yf = DayCountConvention::Bus252.year_fraction_with_calendar(
            mon,
            next_mon,
            FinancialCalendar::Moex,
        );
        assert!((yf - 5.0 / 252.0).abs() < 1e-12);

        // bond_cashflows::year_fraction delegates cleanly to production day_count (leap year exact 1.0)
        let yf_bond = crate::bond_cashflows::year_fraction(d(2024, 1, 1), d(2025, 1, 1), "ACT/ACT");
        assert!((yf_bond - 1.0).abs() < 1e-12);
    }
}
