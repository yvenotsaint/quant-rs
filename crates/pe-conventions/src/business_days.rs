//! Business-day utilities given an explicit holiday set (weekends + exchange holidays).
//!
//! Callers load holidays from `calendar.holiday` (or similar) and pass a `HashSet` of
//! non-business calendar dates.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use std::collections::HashSet;

#[inline]
pub fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// A **business day** is any calendar day that is neither weekend nor in `holidays`.
#[inline]
pub fn is_business_day(d: NaiveDate, holidays: &HashSet<NaiveDate>) -> bool {
    !is_weekend(d) && !holidays.contains(&d)
}

/// Move forward day-by-day until `d` is a business day.
pub fn roll_forward_to_business_day(mut d: NaiveDate, holidays: &HashSet<NaiveDate>) -> NaiveDate {
    while !is_business_day(d, holidays) {
        d += Duration::days(1);
    }
    d
}

/// `n` **business** days strictly after `start`: advance one calendar day at a time,
/// counting each business day until `n` have been seen (T+n style settlement).
///
/// With an empty holiday set, weekends still make Sat/Sun non-business.
pub fn add_business_days_after(
    start: NaiveDate,
    n: u32,
    holidays: &HashSet<NaiveDate>,
) -> NaiveDate {
    if n == 0 {
        return roll_forward_to_business_day(start, holidays);
    }
    let mut d = start;
    let mut remaining = n;
    while remaining > 0 {
        d += Duration::days(1);
        if is_business_day(d, holidays) {
            remaining = remaining.saturating_sub(1);
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_plus_one_skips_weekend() {
        let h = HashSet::new();
        // Friday 2026-05-08 + 1 business day → Monday 2026-05-11
        let fri = NaiveDate::from_ymd_opt(2026, 5, 8).unwrap();
        let mon = NaiveDate::from_ymd_opt(2026, 5, 11).unwrap();
        assert_eq!(add_business_days_after(fri, 1, &h), mon);
    }

    #[test]
    fn holiday_in_set_skipped() {
        let mon = NaiveDate::from_ymd_opt(2026, 5, 11).unwrap();
        let mut h = HashSet::new();
        h.insert(mon);
        let fri = NaiveDate::from_ymd_opt(2026, 5, 8).unwrap();
        // Fri + 1 bd skips Sat,Sun,Mon(holiday) → Tue
        let tue = NaiveDate::from_ymd_opt(2026, 5, 12).unwrap();
        assert_eq!(add_business_days_after(fri, 1, &h), tue);
    }
}
