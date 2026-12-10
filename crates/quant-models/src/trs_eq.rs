//! Equity total return swap PV (financed spot + dividend strip).

use crate::dividend_swap::dividend_swap_price;

/// TRS PV from receiver's perspective: long equity exposure financed at `financing_rate`.
pub fn trs_eq_pv(
    spot: f64,
    shares: f64,
    financing_rate: f64,
    dividends: &[(f64, f64)],
    t_years: f64,
) -> f64 {
    if shares <= 0.0 || spot <= 0.0 || t_years <= 0.0 {
        return 0.0;
    }
    let notional = shares * spot;
    let div_pv = dividend_swap_price(dividends, |t| (-financing_rate * t).exp());
    let funding_cost = notional * financing_rate * t_years;
    notional - div_pv - funding_cost
}
