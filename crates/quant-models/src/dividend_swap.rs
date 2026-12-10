//! Dividend swap pricing: PV of expected dividend strip.

/// Present value of a dividend swap (the expected dividend strip).
///
/// `dividends`: slice of `(time_years, expected_div_amount)`.
/// `discount(t)` returns the discount factor for maturity `t` (as a
/// multiplier, e.g. `(-r*t).exp()`).
pub fn dividend_swap_price(dividends: &[(f64, f64)], discount: impl Fn(f64) -> f64) -> f64 {
    dividends.iter().map(|&(t, amt)| amt * discount(t)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pv_is_sum_of_discounted_dividends() {
        let divs = vec![(0.25, 1.0), (0.5, 1.0), (0.75, 1.0), (1.0, 1.0)];
        let r = 0.05;
        let pv = dividend_swap_price(&divs, |t| (-r * t).exp());
        let expected: f64 = divs.iter().map(|&(t, _)| (-r * t).exp()).sum();
        assert!((pv - expected).abs() < 1e-12);
    }

    #[test]
    fn no_dividends_gives_zero() {
        let pv = dividend_swap_price(&[], |_t| 1.0);
        assert_eq!(pv, 0.0);
    }

    #[test]
    fn single_dividend_correct() {
        let divs = vec![(1.0, 5.0)];
        let r = 0.03;
        let pv = dividend_swap_price(&divs, |t| (-r * t).exp());
        let expected = 5.0 * (-0.03_f64).exp();
        assert!((pv - expected).abs() < 1e-12);
    }
}
