//! Garman-Kohlhagen model for European FX options.
//!
//! Equivalent to Black-Scholes with the dividend yield `q` set to the
//! foreign risk-free rate `r_for`.

use crate::{black_scholes, Greeks, ModelError, OptionKind};

/// Price + Greeks for a European FX option via Garman-Kohlhagen.
///
/// `r_dom` is the domestic (numeraire) interest rate, `r_for` is the
/// foreign interest rate. Delegates directly to `black_scholes` with
/// `q = r_for`.
pub fn garman_kohlhagen(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r_dom: f64,
    r_for: f64,
    sigma: f64,
    t: f64,
) -> Result<Greeks, ModelError> {
    black_scholes(kind, spot, strike, r_dom, r_for, sigma, t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::black_scholes;

    #[test]
    fn gk_matches_bs_when_rfor_equals_q() {
        let r_dom = 0.05;
        let r_for = 0.02;
        let gk = garman_kohlhagen(OptionKind::Call, 100.0, 100.0, r_dom, r_for, 0.2, 1.0).unwrap();
        let bs = black_scholes(OptionKind::Call, 100.0, 100.0, r_dom, r_for, 0.2, 1.0).unwrap();
        assert!((gk.price - bs.price).abs() < 1e-12);
        assert!((gk.delta - bs.delta).abs() < 1e-12);
    }

    #[test]
    fn gk_put_call_parity() {
        let s = 110.0;
        let k = 105.0;
        let r_dom = 0.03;
        let r_for = 0.01;
        let sigma = 0.15;
        let t = 0.5;
        let c = garman_kohlhagen(OptionKind::Call, s, k, r_dom, r_for, sigma, t).unwrap();
        let p = garman_kohlhagen(OptionKind::Put, s, k, r_dom, r_for, sigma, t).unwrap();
        let lhs = c.price - p.price;
        let rhs = s * (-r_for * t).exp() - k * (-r_dom * t).exp();
        assert!((lhs - rhs).abs() < 1e-8);
    }

    #[test]
    fn gk_deep_otm_call_is_near_zero() {
        let g = garman_kohlhagen(OptionKind::Call, 100.0, 200.0, 0.05, 0.02, 0.2, 0.25).unwrap();
        assert!(g.price < 1e-6);
    }
}
