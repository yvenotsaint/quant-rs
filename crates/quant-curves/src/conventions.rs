//! Currency-specific swap conventions for curve bootstrap.
//!
//! Each currency defines its OIS index, fixed-leg day count, float-leg
//! day count, payment frequency, and fixing calendar. These conventions
//! are used by the curve-builder to bootstrap curves from market quotes
//! with correct accrual fractions and holiday adjustments.

use serde::{Deserialize, Serialize};

/// Day count convention for a swap leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DayCount {
    Act360,
    Act365f,
    Thirty360,
    ActActIsda,
}

/// Payment frequency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Frequency {
    Annual,
    SemiAnnual,
    Quarterly,
    Monthly,
}

impl Frequency {
    pub fn payments_per_year(self) -> usize {
        match self {
            Frequency::Annual => 1,
            Frequency::SemiAnnual => 2,
            Frequency::Quarterly => 4,
            Frequency::Monthly => 12,
        }
    }
}

/// Calendar identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Calendar {
    Nyfed,
    Ecb,
    Saron,
    Tona,
    Target,
    London,
    Tokyo,
}

/// Swap conventions for a specific currency and index.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwapConventions {
    pub currency: String,
    pub ois_index: String,
    pub fixed_day_count: DayCount,
    pub float_day_count: DayCount,
    pub fixed_frequency: Frequency,
    pub float_frequency: Frequency,
    pub settlement_days: u32,
    pub calendar: Calendar,
    /// Tenor pillars available in the market (in years).
    pub standard_tenors: Vec<f64>,
}

/// USD SOFR OIS conventions.
pub fn usd_sois() -> SwapConventions {
    SwapConventions {
        currency: "USD".into(),
        ois_index: "SOFR".into(),
        fixed_day_count: DayCount::Act360,
        float_day_count: DayCount::Act360,
        fixed_frequency: Frequency::Annual,
        float_frequency: Frequency::Annual,
        settlement_days: 2,
        calendar: Calendar::Nyfed,
        standard_tenors: vec![
            0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 12.0, 15.0, 20.0, 30.0,
        ],
    }
}

/// EUR EURIBOR 3M projection curve conventions.
pub fn eur_euribor_3m() -> SwapConventions {
    SwapConventions {
        currency: "EUR".into(),
        ois_index: "EURIBOR3M".into(),
        fixed_day_count: DayCount::Thirty360,
        float_day_count: DayCount::Act360,
        fixed_frequency: Frequency::Annual,
        float_frequency: Frequency::Quarterly,
        settlement_days: 2,
        calendar: Calendar::Target,
        standard_tenors: vec![
            0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 15.0, 20.0, 30.0,
        ],
    }
}

/// EUR EURIBOR 6M projection curve conventions.
pub fn eur_euribor_6m() -> SwapConventions {
    SwapConventions {
        currency: "EUR".into(),
        ois_index: "EURIBOR6M".into(),
        fixed_day_count: DayCount::Thirty360,
        float_day_count: DayCount::Act360,
        fixed_frequency: Frequency::Annual,
        float_frequency: Frequency::SemiAnnual,
        settlement_days: 2,
        calendar: Calendar::Target,
        standard_tenors: vec![0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 15.0, 20.0, 30.0],
    }
}

/// EUR OIS (€STR) conventions.
pub fn eur_ois() -> SwapConventions {
    SwapConventions {
        currency: "EUR".into(),
        ois_index: "ESTR".into(),
        fixed_day_count: DayCount::Act360,
        float_day_count: DayCount::Act360,
        fixed_frequency: Frequency::Annual,
        float_frequency: Frequency::Annual,
        settlement_days: 2,
        calendar: Calendar::Target,
        standard_tenors: vec![
            0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 15.0, 20.0, 30.0,
        ],
    }
}

/// CHF SARON OIS conventions.
pub fn chf_sois() -> SwapConventions {
    SwapConventions {
        currency: "CHF".into(),
        ois_index: "SARON".into(),
        fixed_day_count: DayCount::Act360,
        float_day_count: DayCount::Act360,
        fixed_frequency: Frequency::Annual,
        float_frequency: Frequency::Annual,
        settlement_days: 2,
        calendar: Calendar::Saron,
        standard_tenors: vec![0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 20.0, 30.0],
    }
}

/// JPY TONA OIS conventions.
pub fn jpy_tona_ois() -> SwapConventions {
    SwapConventions {
        currency: "JPY".into(),
        ois_index: "TONA".into(),
        fixed_day_count: DayCount::Act365f,
        float_day_count: DayCount::Act365f,
        fixed_frequency: Frequency::Annual,
        float_frequency: Frequency::Annual,
        settlement_days: 2,
        calendar: Calendar::Tokyo,
        standard_tenors: vec![
            0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 15.0, 20.0, 30.0,
        ],
    }
}

/// Get swap conventions for a currency + index combination.
pub fn get_conventions(currency: &str, index: Option<&str>) -> Option<SwapConventions> {
    match currency {
        "USD" => Some(usd_sois()),
        "EUR" => match index {
            Some("3M") | Some("EURIBOR3M") => Some(eur_euribor_3m()),
            Some("6M") | Some("EURIBOR6M") => Some(eur_euribor_6m()),
            _ => Some(eur_ois()),
        },
        "CHF" => Some(chf_sois()),
        "JPY" => Some(jpy_tona_ois()),
        _ => None,
    }
}

/// Compute the exact calendar-date accrual year fraction via `pe_conventions`.
pub fn year_fraction_dates(
    dcc: DayCount,
    start: chrono::NaiveDate,
    end: chrono::NaiveDate,
) -> f64 {
    let conv = match dcc {
        DayCount::Act360 => pe_conventions::DayCountConvention::Act360,
        DayCount::Act365f => pe_conventions::DayCountConvention::Act365F,
        DayCount::Thirty360 => pe_conventions::DayCountConvention::Thirty360,
        DayCount::ActActIsda => pe_conventions::DayCountConvention::ActActIsda,
    };
    conv.year_fraction(start, end)
}

/// Compute the accrual year fraction for a day-count convention from raw day counts.
pub fn year_fraction(dcc: DayCount, start: f64, end: f64) -> f64 {
    let d = end - start;
    match dcc {
        DayCount::Act360 | DayCount::Thirty360 => d / 360.0,
        DayCount::Act365f => d / 365.0,
        DayCount::ActActIsda => d / 365.25,
    }
}

/// Compute accrual fractions for a set of payment dates given a
/// day count convention. Returns the year fraction for each period.
pub fn accrual_fractions(dcc: DayCount, payment_dates: &[f64]) -> Vec<f64> {
    if payment_dates.is_empty() {
        return vec![];
    }
    let mut fracs = Vec::with_capacity(payment_dates.len());
    let mut prev = 0.0;
    for &t in payment_dates {
        fracs.push(year_fraction(dcc, prev, t));
        prev = t;
    }
    fracs
}

/// Tenor basis spread between two projection curves (e.g., EURIBOR 3M
/// vs 6M). Returns the spread in decimal (not bp).
pub fn tenor_basis_spread(
    tenors: &[f64],
    short_rates: &[f64],
    long_rates: &[f64],
) -> Vec<(f64, f64)> {
    tenors
        .iter()
        .zip(short_rates.iter())
        .zip(long_rates.iter())
        .map(|((&t, &s), &l)| (t, l - s))
        .collect()
}

/// Bootstrap a tenor projection curve from a basis swap spread and
/// the OIS discount curve.
///
/// Given OIS zero rates and the basis spread between the projection
/// tenor and OIS, compute the projection zero rate at each pillar.
pub fn bootstrap_tenor_projection(
    ois_tenors: &[f64],
    ois_rates: &[f64],
    basis_tenors: &[f64],
    basis_spreads: &[f64],
) -> Vec<(f64, f64)> {
    use quant_math::linear_interp;
    let mut result = Vec::new();
    for (&t, &spread) in basis_tenors.iter().zip(basis_spreads.iter()) {
        let ois_rate = linear_interp(ois_tenors, ois_rates, t).unwrap_or(0.0);
        result.push((t, ois_rate + spread));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usd_sois_conventions_correct() {
        let c = usd_sois();
        assert_eq!(c.currency, "USD");
        assert_eq!(c.ois_index, "SOFR");
        assert_eq!(c.fixed_frequency.payments_per_year(), 1);
        assert_eq!(c.settlement_days, 2);
        assert!(c.standard_tenors.contains(&10.0));
    }

    #[test]
    fn eur_euribor_3m_quarterly_float() {
        let c = eur_euribor_3m();
        assert_eq!(c.float_frequency.payments_per_year(), 4);
        assert_eq!(c.float_day_count, DayCount::Act360);
    }

    #[test]
    fn eur_euribor_6m_semi_float() {
        let c = eur_euribor_6m();
        assert_eq!(c.float_frequency.payments_per_year(), 2);
    }

    #[test]
    fn jpy_tona_uses_act365f() {
        let c = jpy_tona_ois();
        assert_eq!(c.fixed_day_count, DayCount::Act365f);
        assert_eq!(c.calendar, Calendar::Tokyo);
    }

    #[test]
    fn year_fraction_act360() {
        assert!((year_fraction(DayCount::Act360, 0.0, 360.0) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn year_fraction_act365f() {
        assert!((year_fraction(DayCount::Act365f, 0.0, 365.0) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn accrual_fractions_sum_to_total() {
        let dates = vec![0.25, 0.5, 0.75, 1.0];
        let fracs = accrual_fractions(DayCount::Act360, &dates);
        let total: f64 = fracs.iter().sum();
        assert!((total - year_fraction(DayCount::Act360, 0.0, 1.0)).abs() < 1e-10);
    }

    #[test]
    fn tenor_basis_spread_positive() {
        let tenors = vec![1.0, 5.0, 10.0];
        let short = vec![0.03, 0.035, 0.04];
        let long = vec![0.032, 0.038, 0.043];
        let spreads = tenor_basis_spread(&tenors, &short, &long);
        assert_eq!(spreads.len(), 3);
        for (_, s) in &spreads {
            assert!(*s > 0.0);
        }
    }

    #[test]
    fn bootstrap_tenor_projection_adds_spread() {
        let ois_t = vec![1.0, 5.0, 10.0];
        let ois_r = vec![0.03, 0.035, 0.04];
        let basis_t = vec![1.0, 5.0, 10.0];
        let basis_s = vec![0.001, 0.002, 0.003];
        let result = bootstrap_tenor_projection(&ois_t, &ois_r, &basis_t, &basis_s);
        assert!((result[0].1 - 0.031).abs() < 1e-10);
        assert!((result[2].1 - 0.043).abs() < 1e-10);
    }

    #[test]
    fn get_conventions_unknown_returns_none() {
        assert!(get_conventions("KRW", None).is_none());
    }

    #[test]
    fn get_conventions_eur_variants() {
        assert!(get_conventions("EUR", Some("3M")).is_some());
        assert!(get_conventions("EUR", Some("6M")).is_some());
        assert!(get_conventions("EUR", None).is_some());
    }
}
