//! Shared **bullet** bond coupon ladders (year-fractions from `as_of`) and year-count
//! conventions used by `pricing-service` bond_curve and `valuation-core` bond_kernel.
//!
//! Curves desk schedules (`curves.coupon_schedule.periods`) should be converted to dated
//! `(pay_date, amount)` rows by the caller, then passed to [`flows_from_dated_payments`].

use chrono::{Datelike, Duration, NaiveDate};

/// One future cashflow as used by `quant_models::bond_pv_*` (amount in **currency units**).
#[derive(Debug, Clone, PartialEq)]
pub struct BondFlow {
    pub time_years: f64,
    pub amount: f64,
}

/// Quality / lineage tags (caller may forward to `quality_flags` on API responses).
pub const Q_SCHEDULE_FROM_DB: &str = "COUPON_SCHEDULE_FROM_DB";
pub const Q_SCHEDULE_SYNTHETIC_BULLET: &str = "SCHEDULE_SYNTHETIC_BULLET";

/// Year fraction from `from` to `to` for common street day-count labels.
pub fn year_fraction(from: NaiveDate, to: NaiveDate, dcc: &str) -> f64 {
    crate::day_count::year_fraction(from, to, dcc)
}

/// Build flows from explicit payment dates (e.g. `curves.coupon_schedule` JSON), sorted by time.
pub fn flows_from_dated_payments(
    as_of: NaiveDate,
    payments: &[(NaiveDate, f64)],
    dcc: &str,
) -> (Vec<BondFlow>, Vec<&'static str>) {
    let mut tags: Vec<&'static str> = vec![];
    if payments.is_empty() {
        return (vec![], tags);
    }
    let mut out: Vec<BondFlow> = Vec::new();
    for &(d, amt) in payments {
        if amt.abs() < 1e-15 {
            continue;
        }
        if d <= as_of {
            continue;
        }
        let t = year_fraction(as_of, d, dcc);
        if t > 0.0 {
            out.push(BondFlow {
                time_years: t,
                amount: amt,
            });
        }
    }
    out.sort_by(|a, b| {
        a.time_years
            .partial_cmp(&b.time_years)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if !out.is_empty() {
        tags.push(Q_SCHEDULE_FROM_DB);
    }
    (out, tags)
}

/// Synthetic semi-regular coupon + principal ladder (matches legacy `bond_curve` / `bond_kernel` bullet heuristics).
pub fn flows_bullet_from_statics(
    as_of: NaiveDate,
    maturity: NaiveDate,
    coupon_rate: f64,
    payment_frequency_per_year: i32,
    face_value: f64,
    dcc: &str,
) -> (Vec<BondFlow>, Vec<&'static str>) {
    let tags = vec![Q_SCHEDULE_SYNTHETIC_BULLET];
    if maturity <= as_of {
        return (vec![], tags);
    }
    let freq = payment_frequency_per_year.max(1);
    let period_coupon = coupon_rate * face_value / (freq as f64);
    let months_per_period = (12 / freq).max(1);

    let mut payment = maturity;
    let mut cfs: Vec<BondFlow> = Vec::new();
    while payment > as_of {
        let t = year_fraction(as_of, payment, dcc);
        if t > 0.0 {
            cfs.push(BondFlow {
                time_years: t,
                amount: period_coupon,
            });
        }
        let y = payment.year();
        let m = payment.month() as i32 - months_per_period;
        let (new_y, new_m) = if m <= 0 { (y - 1, m + 12) } else { (y, m) };
        let max_d = crate::day_count::days_in_month(new_y, new_m as u32);
        payment = NaiveDate::from_ymd_opt(new_y, new_m as u32, payment.day().min(max_d))
            .unwrap_or(payment - Duration::days(30));
    }

    let t_mat = year_fraction(as_of, maturity, dcc);
    if t_mat > 0.0 {
        if let Some(last) = cfs.first_mut() {
            last.amount += face_value;
        } else {
            cfs.push(BondFlow {
                time_years: t_mat,
                amount: face_value,
            });
        }
    }
    cfs.sort_by(|a, b| {
        a.time_years
            .partial_cmp(&b.time_years)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    (cfs, tags)
}

/// Build generic amortizing bond cashflows by merging dated coupon payments and
/// scheduled principal amortizations (declining notional).
pub fn flows_amortizing_from_schedule(
    as_of: NaiveDate,
    coupons: &[(NaiveDate, f64)],
    amortizations: &[(NaiveDate, f64)],
    dcc: &str,
) -> Vec<BondFlow> {
    use std::collections::BTreeMap;
    let mut by_date: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for &(dt, amt) in coupons.iter().chain(amortizations.iter()) {
        if dt > as_of && amt.is_finite() && amt.abs() > 1e-15 {
            *by_date.entry(dt).or_insert(0.0) += amt;
        }
    }
    by_date
        .into_iter()
        .filter_map(|(dt, amt)| {
            let t = year_fraction(as_of, dt, dcc);
            (t > 0.0).then_some(BondFlow {
                time_years: t,
                amount: amt,
            })
        })
        .collect()
}

/// Weighted Average Life (WAL) in years for an amortizing bond schedule.
pub fn weighted_average_life(
    as_of: NaiveDate,
    amortizations: &[(NaiveDate, f64)],
    dcc: &str,
) -> Option<f64> {
    let mut num = 0.0;
    let mut den = 0.0;
    for &(dt, prin) in amortizations {
        if dt > as_of && prin > 0.0 {
            let t = year_fraction(as_of, dt, dcc);
            num += t * prin;
            den += prin;
        }
    }
    if den > 0.0 {
        Some(num / den)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bullet_matches_act365f_semi() {
        let as_of = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let mat = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let (flows, tags) = flows_bullet_from_statics(as_of, mat, 0.05, 2, 1000.0, "ACT/365F");
        assert!(tags.contains(&Q_SCHEDULE_SYNTHETIC_BULLET));
        assert!(!flows.is_empty());
        let last = flows.last().unwrap();
        assert!(last.amount >= 1000.0);
    }

    #[test]
    fn dated_payments_sorted() {
        let as_of = NaiveDate::from_ymd_opt(2025, 6, 1).unwrap();
        let p = vec![
            (NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(), 25.0),
            (NaiveDate::from_ymd_opt(2025, 12, 1).unwrap(), 25.0),
        ];
        let (flows, _) = flows_from_dated_payments(as_of, &p, "ACT/365F");
        assert_eq!(flows.len(), 2);
        assert!(flows[0].time_years < flows[1].time_years);
    }
}
