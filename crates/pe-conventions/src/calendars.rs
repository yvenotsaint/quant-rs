//! Financial holiday calendars (MOEX, USNY, GBLO, TARGET2) and roll conventions.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;

use crate::ConventionError;

/// Canonical financial settlement and trading calendars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FinancialCalendar {
    /// Moscow Exchange (MOEX) calendar.
    Moex,
    /// US New York (USNY / SIFMA / Fedwire settlement) calendar.
    Usny,
    /// NYSE equity/options calendar (includes Good Friday, excludes Columbus/Veterans).
    Nyse,
    /// London (GBLO) bank holiday calendar.
    Gblo,
    /// Eurosystem TARGET2 settlement calendar.
    Target2,
    /// China Interbank / CFETS Beijing (CNBE) settlement calendar (for MOEX CNY/RUB).
    Cnbe,
    /// Switzerland / Zurich SIX (CHZU) settlement calendar (for CHF bonds).
    Chzu,
    /// Weekends-only calendar (Saturday/Sunday non-business).
    #[default]
    WeekendsOnly,
    /// 24/7 crypto calendar (every calendar day is a business day).
    Crypto,
}

impl FinancialCalendar {
    pub fn from_code(code: &str) -> Result<Self, ConventionError> {
        let norm: String = code
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect();
        match norm.as_str() {
            "MOEX" | "MOW" | "RUMOW" | "RUB" => Ok(Self::Moex),
            "USNY" | "USD" | "US" | "FEDWIRE" | "SIFMA" => Ok(Self::Usny),
            "NYSE" => Ok(Self::Nyse),
            "GBLO" | "LSE" | "LON" | "UK" | "GBP" => Ok(Self::Gblo),
            "TARGET2" | "TARGET" | "EUTA" | "EUR" => Ok(Self::Target2),
            "CNBE" | "CFETS" | "CN" | "CNY" | "CNH" => Ok(Self::Cnbe),
            "CHZU" | "SIX" | "CHF" | "CH" | "ZURICH" => Ok(Self::Chzu),
            "WEEKENDS" | "WEEKENDSONLY" | "NONE" | "CALENDAR" => Ok(Self::WeekendsOnly),
            "CRYPTO" | "24X7" | "247" => Ok(Self::Crypto),
            _ => Err(ConventionError::UnsupportedCalendar(code.trim().to_string())),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Moex => "MOEX",
            Self::Usny => "USNY",
            Self::Nyse => "NYSE",
            Self::Gblo => "GBLO",
            Self::Target2 => "TARGET2",
            Self::Cnbe => "CNBE",
            Self::Chzu => "CHZU",
            Self::WeekendsOnly => "WEEKENDS",
            Self::Crypto => "CRYPTO",
        }
    }
}

impl FromStr for FinancialCalendar {
    type Err = ConventionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_code(s)
    }
}

impl fmt::Display for FinancialCalendar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// ISDA business-day roll conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RollConvention {
    Unadjusted,
    Following,
    #[default]
    ModifiedFollowing,
    Preceding,
    ModifiedPreceding,
    EndOfMonth,
}

impl RollConvention {
    pub fn from_code(code: &str) -> Result<Self, ConventionError> {
        let norm: String = code
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect();
        match norm.as_str() {
            "UNADJUSTED" | "NONE" => Ok(Self::Unadjusted),
            "FOLLOWING" | "FOLLOW" => Ok(Self::Following),
            "MODIFIEDFOLLOWING" | "MODFOLLOWING" | "MF" => Ok(Self::ModifiedFollowing),
            "PRECEDING" | "PRECEDE" => Ok(Self::Preceding),
            "MODIFIEDPRECEDING" | "MODPRECEDING" | "MP" => Ok(Self::ModifiedPreceding),
            "ENDOFMOUTH" | "ENDOFM" | "EOM" | "ENDOFMONT" | "ENDOFMONTH" => Ok(Self::EndOfMonth),
            _ => Err(ConventionError::UnsupportedRoll(code.trim().to_string())),
        }
    }
}

/// Trait implemented by built-in calendars and custom holiday sets.
pub trait HolidayCalendar {
    fn is_holiday(&self, date: NaiveDate) -> bool;

    #[inline]
    fn is_weekend(&self, date: NaiveDate) -> bool {
        matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
    }

    #[inline]
    fn is_business_day(&self, date: NaiveDate) -> bool {
        !self.is_weekend(date) && !self.is_holiday(date)
    }
}

impl HolidayCalendar for FinancialCalendar {
    fn is_holiday(&self, date: NaiveDate) -> bool {
        match self {
            Self::Moex => is_moex_holiday(date),
            Self::Usny => is_usny_holiday(date),
            Self::Nyse => is_nyse_holiday(date),
            Self::Gblo => is_gblo_holiday(date),
            Self::Target2 => is_target2_holiday(date),
            Self::Cnbe => is_cnbe_holiday(date),
            Self::Chzu => is_chzu_holiday(date),
            Self::WeekendsOnly | Self::Crypto => false,
        }
    }

    #[inline]
    fn is_weekend(&self, date: NaiveDate) -> bool {
        match self {
            Self::Crypto => false,
            _ => matches!(date.weekday(), Weekday::Sat | Weekday::Sun),
        }
    }
}

/// Joint settlement calendar across multiple financial centers (e.g. MOEX + CNBE
/// for CNY/RUB TOM/SPT, MOEX + USNY for USD/RUB). A date is a holiday if ANY
/// constituent calendar marks it as a holiday or weekend.
#[derive(Debug, Clone)]
pub struct JointCalendar {
    pub calendars: Vec<FinancialCalendar>,
}

impl JointCalendar {
    pub fn new(calendars: Vec<FinancialCalendar>) -> Self {
        Self { calendars }
    }

    pub fn moex_cny() -> Self {
        Self::new(vec![FinancialCalendar::Moex, FinancialCalendar::Cnbe])
    }

    pub fn moex_usd() -> Self {
        Self::new(vec![FinancialCalendar::Moex, FinancialCalendar::Usny])
    }

    pub fn moex_eur() -> Self {
        Self::new(vec![FinancialCalendar::Moex, FinancialCalendar::Target2])
    }
}

impl HolidayCalendar for JointCalendar {
    fn is_holiday(&self, date: NaiveDate) -> bool {
        self.calendars.iter().any(|c| c.is_holiday(date))
    }

    fn is_weekend(&self, date: NaiveDate) -> bool {
        self.calendars.iter().any(|c| c.is_weekend(date))
    }
}

/// Custom calendar combining a base [`FinancialCalendar`] with ad-hoc extra holidays
/// and special working weekend days (e.g. MOEX decree-transferred Saturdays).
#[derive(Debug, Clone, Default)]
pub struct CustomCalendar {
    pub base: FinancialCalendar,
    pub extra_holidays: HashSet<NaiveDate>,
    pub extra_business_days: HashSet<NaiveDate>,
}

impl CustomCalendar {
    pub fn new(base: FinancialCalendar) -> Self {
        Self {
            base,
            extra_holidays: HashSet::new(),
            extra_business_days: HashSet::new(),
        }
    }
}

impl HolidayCalendar for CustomCalendar {
    fn is_holiday(&self, date: NaiveDate) -> bool {
        if self.extra_business_days.contains(&date) {
            return false;
        }
        self.extra_holidays.contains(&date) || self.base.is_holiday(date)
    }

    fn is_business_day(&self, date: NaiveDate) -> bool {
        if self.extra_business_days.contains(&date) {
            return true;
        }
        if self.extra_holidays.contains(&date) {
            return false;
        }
        self.base.is_business_day(date)
    }
}

/// Adjust `date` according to `roll` and `calendar`.
pub fn adjust_date<C: HolidayCalendar + ?Sized>(
    date: NaiveDate,
    roll: RollConvention,
    calendar: &C,
) -> NaiveDate {
    match roll {
        RollConvention::Unadjusted => date,
        RollConvention::Following => {
            let mut d = date;
            while !calendar.is_business_day(d) {
                d += Duration::days(1);
            }
            d
        }
        RollConvention::Preceding => {
            let mut d = date;
            while !calendar.is_business_day(d) {
                d -= Duration::days(1);
            }
            d
        }
        RollConvention::ModifiedFollowing => {
            let mut d = date;
            while !calendar.is_business_day(d) {
                d += Duration::days(1);
            }
            if d.month() != date.month() {
                d = date;
                while !calendar.is_business_day(d) {
                    d -= Duration::days(1);
                }
            }
            d
        }
        RollConvention::ModifiedPreceding => {
            let mut d = date;
            while !calendar.is_business_day(d) {
                d -= Duration::days(1);
            }
            if d.month() != date.month() {
                d = date;
                while !calendar.is_business_day(d) {
                    d += Duration::days(1);
                }
            }
            d
        }
        RollConvention::EndOfMonth => {
            let max_day = crate::day_count::days_in_month(date.year(), date.month());
            let eom = NaiveDate::from_ymd_opt(date.year(), date.month(), max_day).unwrap_or(date);
            adjust_date(eom, RollConvention::ModifiedFollowing, calendar)
        }
    }
}

/// Shift `date` by `n` business days (positive = forward, negative = backward, `0` = roll forward if non-business).
pub fn shift_business_days<C: HolidayCalendar + ?Sized>(
    date: NaiveDate,
    n: i32,
    calendar: &C,
) -> NaiveDate {
    if n == 0 {
        return adjust_date(date, RollConvention::Following, calendar);
    }
    let step = if n > 0 { 1 } else { -1 };
    let mut rem = n.abs();
    let mut d = date;
    while rem > 0 {
        d += Duration::days(step);
        if calendar.is_business_day(d) {
            rem -= 1;
        }
    }
    d
}

/// MOEX T+1 settlement date helper (`shift_business_days(trade_date, 1, &FinancialCalendar::Moex)`).
#[inline]
pub fn moex_t_plus_1_settlement(trade_date: NaiveDate) -> NaiveDate {
    shift_business_days(trade_date, 1, &FinancialCalendar::Moex)
}

/// Generic T+N settlement helper for any calendar.
#[inline]
pub fn settlement_date(trade_date: NaiveDate, t_plus: u32, calendar: FinancialCalendar) -> NaiveDate {
    shift_business_days(trade_date, t_plus as i32, &calendar)
}

// ── Holiday generators ──────────────────────────────────────────────────────

fn observe_us_weekend(date: NaiveDate) -> NaiveDate {
    match date.weekday() {
        Weekday::Sat => date - Duration::days(1),
        Weekday::Sun => date + Duration::days(1),
        _ => date,
    }
}

fn nth_weekday_of_month(year: i32, month: u32, weekday: Weekday, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    let offset = (7 + weekday.num_days_from_monday() as i32
        - first.weekday().num_days_from_monday() as i32)
        % 7;
    let day = 1 + offset as u32 + (n - 1) * 7;
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn last_weekday_of_month(year: i32, month: u32, weekday: Weekday) -> NaiveDate {
    let max_d = crate::day_count::days_in_month(year, month);
    let last = NaiveDate::from_ymd_opt(year, month, max_d).unwrap();
    let diff = (7 + last.weekday().num_days_from_monday() as i32
        - weekday.num_days_from_monday() as i32)
        % 7;
    last - Duration::days(diff as i64)
}

/// Gregorian Easter Sunday (Meeus/Jones/Butcher algorithm).
pub fn easter_sunday(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = ((h + l - 7 * m + 114) % 31) + 1;
    NaiveDate::from_ymd_opt(year, month as u32, day as u32).unwrap()
}

fn is_moex_holiday(date: NaiveDate) -> bool {
    let (m, d) = (date.month(), date.day());
    matches!(
        (m, d),
        (1, 1..=8) | (2, 23) | (3, 8) | (5, 1) | (5, 9) | (6, 12) | (11, 4)
    )
}

/// Fixed statutory China (CFETS / Beijing) public holidays.
/// Lunar holidays (Spring Festival, Qingming, Dragon Boat, Mid-Autumn) should
/// be layered via `CustomCalendar` or DB `calendar.holiday` rows.
fn is_cnbe_holiday(date: NaiveDate) -> bool {
    let (m, d) = (date.month(), date.day());
    matches!((m, d), (1, 1) | (5, 1..=3) | (10, 1..=7))
}

fn is_target2_holiday(date: NaiveDate) -> bool {
    let y = date.year();
    let (m, d) = (date.month(), date.day());
    if matches!((m, d), (1, 1) | (5, 1) | (12, 25) | (12, 26)) {
        return true;
    }
    let easter = easter_sunday(y);
    date == easter - Duration::days(2) || date == easter + Duration::days(1)
}

fn is_usny_holiday(date: NaiveDate) -> bool {
    let y = date.year();
    // Check New Year's observed on Dec 31 when Jan 1 of y+1 is Saturday.
    let ny_next = observe_us_weekend(NaiveDate::from_ymd_opt(y + 1, 1, 1).unwrap());
    if date == ny_next {
        return true;
    }
    let ny = observe_us_weekend(NaiveDate::from_ymd_opt(y, 1, 1).unwrap());
    let mlk = nth_weekday_of_month(y, 1, Weekday::Mon, 3);
    let pres = nth_weekday_of_month(y, 2, Weekday::Mon, 3);
    let memorial = last_weekday_of_month(y, 5, Weekday::Mon);
    let juneteenth = (y >= 2021).then(|| observe_us_weekend(NaiveDate::from_ymd_opt(y, 6, 19).unwrap()));
    let july4 = observe_us_weekend(NaiveDate::from_ymd_opt(y, 7, 4).unwrap());
    let labor = nth_weekday_of_month(y, 9, Weekday::Mon, 1);
    let columbus = nth_weekday_of_month(y, 10, Weekday::Mon, 2);
    let veterans = observe_us_weekend(NaiveDate::from_ymd_opt(y, 11, 11).unwrap());
    let thanksgiving = nth_weekday_of_month(y, 11, Weekday::Thu, 4);
    let christmas = observe_us_weekend(NaiveDate::from_ymd_opt(y, 12, 25).unwrap());

    date == ny
        || date == mlk
        || date == pres
        || date == memorial
        || juneteenth == Some(date)
        || date == july4
        || date == labor
        || date == columbus
        || date == veterans
        || date == thanksgiving
        || date == christmas
}

fn is_nyse_holiday(date: NaiveDate) -> bool {
    let y = date.year();
    let ny_next = observe_us_weekend(NaiveDate::from_ymd_opt(y + 1, 1, 1).unwrap());
    if date == ny_next {
        return true;
    }
    let ny = observe_us_weekend(NaiveDate::from_ymd_opt(y, 1, 1).unwrap());
    let mlk = nth_weekday_of_month(y, 1, Weekday::Mon, 3);
    let pres = nth_weekday_of_month(y, 2, Weekday::Mon, 3);
    let good_friday = easter_sunday(y) - Duration::days(2);
    let memorial = last_weekday_of_month(y, 5, Weekday::Mon);
    let juneteenth = (y >= 2021).then(|| observe_us_weekend(NaiveDate::from_ymd_opt(y, 6, 19).unwrap()));
    let july4 = observe_us_weekend(NaiveDate::from_ymd_opt(y, 7, 4).unwrap());
    let labor = nth_weekday_of_month(y, 9, Weekday::Mon, 1);
    let thanksgiving = nth_weekday_of_month(y, 11, Weekday::Thu, 4);
    let christmas = observe_us_weekend(NaiveDate::from_ymd_opt(y, 12, 25).unwrap());

    date == ny
        || date == mlk
        || date == pres
        || date == good_friday
        || date == memorial
        || juneteenth == Some(date)
        || date == july4
        || date == labor
        || date == thanksgiving
        || date == christmas
}

fn is_gblo_holiday(date: NaiveDate) -> bool {
    let y = date.year();
    let ny_raw = NaiveDate::from_ymd_opt(y, 1, 1).unwrap();
    let ny = match ny_raw.weekday() {
        Weekday::Sat => NaiveDate::from_ymd_opt(y, 1, 3).unwrap(),
        Weekday::Sun => NaiveDate::from_ymd_opt(y, 1, 2).unwrap(),
        _ => ny_raw,
    };
    let easter = easter_sunday(y);
    let good_friday = easter - Duration::days(2);
    let easter_monday = easter + Duration::days(1);
    let early_may = nth_weekday_of_month(y, 5, Weekday::Mon, 1);
    let spring = last_weekday_of_month(y, 5, Weekday::Mon);
    let summer = last_weekday_of_month(y, 8, Weekday::Mon);

    let xmas = NaiveDate::from_ymd_opt(y, 12, 25).unwrap();
    let boxing = NaiveDate::from_ymd_opt(y, 12, 26).unwrap();
    let (xmas_obs, boxing_obs) = match xmas.weekday() {
        Weekday::Sat => (
            NaiveDate::from_ymd_opt(y, 12, 27).unwrap(),
            NaiveDate::from_ymd_opt(y, 12, 28).unwrap(),
        ),
        Weekday::Sun => (
            NaiveDate::from_ymd_opt(y, 12, 27).unwrap(),
            boxing,
        ),
        Weekday::Fri => (xmas, NaiveDate::from_ymd_opt(y, 12, 28).unwrap()),
        _ => (xmas, boxing),
    };

    date == ny
        || date == good_friday
        || date == easter_monday
        || date == early_may
        || date == spring
        || date == summer
        || date == xmas_obs
        || date == boxing_obs
}

#[cfg(test)]
mod moex_fx_calendar_tests {
    use super::*;

    #[test]
    fn cnbe_and_joint_moex_cny_skip_both_national_holidays() {
        let joint = JointCalendar::moex_cny();
        // Oct 1, 2026 (Thursday) is China National Day (CNBE holiday, open in MOEX)
        let cn_national_day = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        assert!(FinancialCalendar::Cnbe.is_holiday(cn_national_day));
        assert!(!FinancialCalendar::Moex.is_holiday(cn_national_day));
        assert!(!joint.is_business_day(cn_national_day));

        // Nov 4, 2026 (Wednesday) is Russia Unity Day (MOEX holiday, open in CNBE)
        let ru_unity_day = NaiveDate::from_ymd_opt(2026, 11, 4).unwrap();
        assert!(FinancialCalendar::Moex.is_holiday(ru_unity_day));
        assert!(!FinancialCalendar::Cnbe.is_holiday(ru_unity_day));
        assert!(!joint.is_business_day(ru_unity_day));

        // Normal business day Dec 10, 2026 (Thursday) is open in both
        let open_day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        assert!(joint.is_business_day(open_day));
    }
}

fn is_chzu_holiday(date: NaiveDate) -> bool {
    let y = date.year();
    let easter = easter_sunday(y);
    let good_friday = easter - Duration::days(2);
    let easter_monday = easter + Duration::days(1);
    let ascension = easter + Duration::days(39);
    let whit_monday = easter + Duration::days(50);
    matches!(
        (date.month(), date.day()),
        (1, 1) | (1, 2) | (5, 1) | (8, 1) | (12, 25) | (12, 26)
    ) || date == good_friday
        || date == easter_monday
        || date == ascension
        || date == whit_monday
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn moex_t_plus_1_skips_new_year_and_may_holidays() {
        // 2025-12-31 is Wednesday; Jan 1..8 2026 are MOEX holidays, Jan 9 2026 is Friday.
        assert_eq!(moex_t_plus_1_settlement(d(2025, 12, 31)), d(2026, 1, 9));
        // 2026-04-30 is Thursday; May 1 is Friday holiday, Sat/Sun follow -> Monday May 4.
        assert_eq!(moex_t_plus_1_settlement(d(2026, 4, 30)), d(2026, 5, 4));
    }

    #[test]
    fn usny_holidays_and_weekend_observation() {
        // 2026-07-04 is Saturday -> observed Friday 2026-07-03.
        assert!(!FinancialCalendar::Usny.is_business_day(d(2026, 7, 3)));
        // 2026-11-26 is 4th Thursday -> Thanksgiving.
        assert!(!FinancialCalendar::Usny.is_business_day(d(2026, 11, 26)));
        // 2021-12-31 observed for Sat 2022-01-01 New Year's Day.
        assert!(!FinancialCalendar::Usny.is_business_day(d(2021, 12, 31)));
        // Columbus Day 2026-10-12 (2nd Mon Oct) closed on USNY, open on NYSE.
        assert!(!FinancialCalendar::Usny.is_business_day(d(2026, 10, 12)));
        assert!(FinancialCalendar::Nyse.is_business_day(d(2026, 10, 12)));
    }

    #[test]
    fn gblo_christmas_substitution_and_bank_holidays() {
        // 2021-12-25 was Saturday -> Mon Dec 27 and Tue Dec 28 are bank holidays.
        assert!(!FinancialCalendar::Gblo.is_business_day(d(2021, 12, 27)));
        assert!(!FinancialCalendar::Gblo.is_business_day(d(2021, 12, 28)));
        // 2022-12-25 was Sunday -> Mon Dec 26 (Boxing) and Tue Dec 27 (Xmas sub) are bank holidays.
        assert!(!FinancialCalendar::Gblo.is_business_day(d(2022, 12, 26)));
        assert!(!FinancialCalendar::Gblo.is_business_day(d(2022, 12, 27)));
        // 2026-08-31 is last Monday in August -> Summer Bank Holiday.
        assert!(!FinancialCalendar::Gblo.is_business_day(d(2026, 8, 31)));
    }

    #[test]
    fn target2_easter_and_may_day() {
        // Easter 2025: April 20 -> Good Friday Apr 18, Easter Monday Apr 21.
        assert!(!FinancialCalendar::Target2.is_business_day(d(2025, 4, 18)));
        assert!(!FinancialCalendar::Target2.is_business_day(d(2025, 4, 21)));
        assert!(!FinancialCalendar::Target2.is_business_day(d(2025, 5, 1)));
        assert!(!FinancialCalendar::Target2.is_business_day(d(2025, 12, 26)));
    }

    #[test]
    fn modified_following_snaps_back_on_month_end() {
        // 2026-05-31 is Sunday. Following crosses into June (2026-06-01 Mon),
        // so ModifiedFollowing rolls back to Friday 2026-05-29.
        let dt = d(2026, 5, 31);
        assert_eq!(
            adjust_date(dt, RollConvention::Following, &FinancialCalendar::Target2),
            d(2026, 6, 1)
        );
        assert_eq!(
            adjust_date(dt, RollConvention::ModifiedFollowing, &FinancialCalendar::Target2),
            d(2026, 5, 29)
        );
        // 2026-08-01 is Saturday; Preceding crosses into July (2026-07-31 Fri),
        // so ModifiedPreceding rolls forward to Monday 2026-08-03.
        let aug1 = d(2026, 8, 1);
        assert_eq!(
            adjust_date(aug1, RollConvention::Preceding, &FinancialCalendar::Target2),
            d(2026, 7, 31)
        );
        assert_eq!(
            adjust_date(aug1, RollConvention::ModifiedPreceding, &FinancialCalendar::Target2),
            d(2026, 8, 3)
        );
    }

    #[test]
    fn custom_calendar_overrides_weekend_trading_and_extra_holiday() {
        let mut cal = CustomCalendar::new(FinancialCalendar::Moex);
        let sat = d(2026, 5, 16);
        let mon = d(2026, 5, 18);
        assert!(!cal.is_business_day(sat));
        assert!(cal.is_business_day(mon));
        cal.extra_business_days.insert(sat);
        cal.extra_holidays.insert(mon);
        assert!(cal.is_business_day(sat));
        assert!(!cal.is_business_day(mon));
    }
}
