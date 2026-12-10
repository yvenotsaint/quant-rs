//! Inflation-linked bond pricing and zero-coupon inflation swap rates.

use crate::ModelError;

/// Price of an inflation-linked (linker) bond.
///
/// Each coupon and principal payment is scaled by the CPI ratio
/// (`current_cpi / base_cpi`). The notional is assumed inflation-adjusted
/// already at issuance (as for TIPS / UK linkers).
///
/// `flows`: slice of `(time_years, accrual_fraction)`, one entry per
/// coupon period; the last entry includes the principal repayment in
/// addition to the coupon accrual.
///
/// `zero_rate(t)` returns the continuously-compounded real zero rate for
/// maturity `t`.
pub fn inflation_linked_bond_price(
    notional: f64,
    coupon_rate: f64,
    cpi_ratio: f64,
    flows: &[(f64, f64)],
    zero_rate: impl Fn(f64) -> f64,
) -> Result<f64, ModelError> {
    if notional <= 0.0 || cpi_ratio <= 0.0 || flows.is_empty() {
        return Err(ModelError::BadInput);
    }
    let n = flows.len();
    let mut price = 0.0;
    for (i, &(t, tau)) in flows.iter().enumerate() {
        let df = (-zero_rate(t) * t).exp();
        let principal = if i == n - 1 { notional } else { 0.0 };
        let cf = (notional * coupon_rate * tau + principal) * cpi_ratio;
        price += cf * df;
    }
    Ok(price)
}

/// MOEX OFZ-IN inflation-linked bond pricer with 3-month CPI lag and deflation
/// floor at maturity (`max(index_ratio, 1.0)` on principal redemption).
///
/// - `lagged_cpi / base_cpi` is the published 3-month lagged indexation ratio today.
/// - `expected_inflation` is the annualized breakeven / expected CPI rate (decimal).
/// - `flows` are `(time_years, accrual_fraction)` for each remaining coupon period.
/// - `nominal_zero_rate(t)` returns the continuously-compounded nominal zero rate.
pub fn ofz_in_price(
    face: f64,
    real_coupon_rate: f64,
    base_cpi: f64,
    lagged_cpi: f64,
    expected_inflation: f64,
    flows: &[(f64, f64)],
    nominal_zero_rate: impl Fn(f64) -> f64,
) -> Result<f64, ModelError> {
    if face <= 0.0 || base_cpi <= 0.0 || lagged_cpi <= 0.0 || flows.is_empty() {
        return Err(ModelError::BadInput);
    }
    let current_ratio = lagged_cpi / base_cpi;
    let lag_years = 0.25; // 3-month Russian Rosstat CPI indexation lag
    let n = flows.len();
    let mut pv = 0.0;
    for (i, &(t, tau)) in flows.iter().enumerate() {
        let proj_years = (t - lag_years).max(0.0);
        let projected_ratio = current_ratio * (1.0 + expected_inflation).powf(proj_years);
        let cpn = face * projected_ratio * real_coupon_rate * tau;
        let principal = if i == n - 1 {
            // Deflation floor: principal redemption cannot fall below par face
            face * projected_ratio.max(1.0)
        } else {
            0.0
        };
        let df = (-nominal_zero_rate(t) * t).exp();
        pv += (cpn + principal) * df;
    }
    Ok(pv)
}

/// Fair rate for a zero-coupon inflation swap.
///
/// The swap exchanges a fixed rate (paid on the inflation leg) for the
/// realized CPI change over `t` years. At inception the fair rate is:
///
/// `rate = cpi_fwd / cpi_spot - 1`  (simple convention).
///
/// For annualized: `((cpi_fwd / cpi_spot)^(1/t) - 1)`.
pub fn zero_coupon_inflation_swap_rate(
    cpi_fwd: f64,
    cpi_spot: f64,
    t: f64,
) -> Result<f64, ModelError> {
    if cpi_fwd <= 0.0 || cpi_spot <= 0.0 || t <= 0.0 {
        return Err(ModelError::BadInput);
    }
    Ok((cpi_fwd / cpi_spot).powf(1.0 / t) - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_scales_linearly_with_cpi_ratio() {
        let flows = vec![(0.5, 0.5), (1.0, 0.5)];
        let p1 = inflation_linked_bond_price(100.0, 0.04, 1.0, &flows, |_t| 0.03).unwrap();
        let p2 = inflation_linked_bond_price(100.0, 0.04, 1.5, &flows, |_t| 0.03).unwrap();
        assert!(
            (p2 / p1 - 1.5).abs() < 1e-10,
            "p1={p1} p2={p2} ratio={}",
            p2 / p1
        );
    }

    #[test]
    fn zero_coupon_linker_equals_notional_times_cpi_ratio_discounted() {
        let flows = vec![(1.0, 0.0)];
        let cpi = 1.2;
        let r = 0.03;
        let p = inflation_linked_bond_price(1000.0, 0.0, cpi, &flows, |_t| r).unwrap();
        let expected = 1000.0 * cpi * (-r * 1.0).exp();
        assert!((p - expected).abs() < 1e-9, "p={p} expected={expected}");
    }

    #[test]
    fn zciis_rate_from_known_cpi() {
        // spot CPI = 100, expected future CPI in 5y = 115
        let rate = zero_coupon_inflation_swap_rate(115.0, 100.0, 5.0).unwrap();
        let expected = (115.0 / 100.0_f64).powf(0.2) - 1.0;
        assert!((rate - expected).abs() < 1e-12, "rate={rate}");
    }

    #[test]
    fn bad_inputs_rejected() {
        assert!(inflation_linked_bond_price(-1.0, 0.04, 1.0, &[(1.0, 1.0)], |_t| 0.03).is_err());
        assert!(zero_coupon_inflation_swap_rate(100.0, 100.0, 0.0).is_err());
    }
}
