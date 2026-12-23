/// Result of arbitrage-free checks on an implied volatility surface.
#[derive(Debug, Clone)]
pub struct ArbCheckResult {
    pub butterfly_arb: bool,
    pub calendar_arb: bool,
    pub max_butterfly_violation: f64,
    pub max_calendar_violation: f64,
}

fn black_call_price(forward: f64, strike: f64, t: f64, sigma: f64) -> f64 {
    if t <= 0.0 || sigma <= 0.0 {
        return (forward - strike).max(0.0);
    }
    let sqrt_t = t.sqrt();
    let d1 = ((forward / strike).ln() + 0.5 * sigma * sigma * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;
    forward * norm_cdf(d1) - strike * norm_cdf(d2)
}

fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2))
}

fn erf(x: f64) -> f64 {
    let a1 = 0.254829592;
    let a2 = -0.284496736;
    let a3 = 1.421413741;
    let a4 = -1.453152027;
    let a5 = 1.061405429;
    let p = 0.3275911;
    let sign = if x >= 0.0 { 1.0 } else { -1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + p * x);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();
    sign * y
}

/// Check butterfly spread (convexity of call prices in strike) and calendar spread
/// (call prices non-decreasing in expiry) arbitrage using the median strike as forward proxy.
pub fn check_arbitrage(strikes: &[f64], vols_by_expiry: &[(f64, Vec<f64>)]) -> ArbCheckResult {
    let forward = strikes.get(strikes.len() / 2).copied().unwrap_or(100.0);
    check_arbitrage_with_forward(strikes, vols_by_expiry, forward)
}

/// Check butterfly spread and calendar spread arbitrage for an explicit `forward`.
pub fn check_arbitrage_with_forward(
    strikes: &[f64],
    vols_by_expiry: &[(f64, Vec<f64>)],
    forward: f64,
) -> ArbCheckResult {
    let butterfly = max_violation(
        vols_by_expiry
            .iter()
            .flat_map(|(expiry, vols)| butterfly_violations(strikes, *expiry, vols, forward)),
    );
    let calendar = max_violation(vols_by_expiry.iter().enumerate().flat_map(|(i, near)| {
        vols_by_expiry
            .iter()
            .skip(i)
            .skip(1)
            .flat_map(move |far| calendar_violations(strikes, near, far, forward))
    }));

    ArbCheckResult {
        butterfly_arb: butterfly.is_some(),
        calendar_arb: calendar.is_some(),
        max_butterfly_violation: butterfly.unwrap_or(0.0),
        max_calendar_violation: calendar.unwrap_or(0.0),
    }
}

/// The largest violation above the tolerance, if there is one.
fn max_violation(violations: impl Iterator<Item = f64>) -> Option<f64> {
    violations.filter(|v| *v > 1e-10).reduce(f64::max)
}

/// How far call prices fall short of convexity at each inner strike that has quotes on both sides.
fn butterfly_violations(strikes: &[f64], expiry: f64, vols: &[f64], forward: f64) -> Vec<f64> {
    let quotes: Vec<(f64, f64)> = strikes
        .iter()
        .zip(vols)
        .map(|(&k, &vol)| (k, black_call_price(forward, k, expiry, vol)))
        .collect();
    quotes
        .windows(3)
        .filter_map(|window| {
            let &[(k0, c0), (k1, c1), (k2, c2)] = window else {
                return None;
            };
            let dk0 = k1 - k0;
            let dk1 = k2 - k1;
            if dk0 <= 0.0 || dk1 <= 0.0 {
                return None;
            }
            let fwd_slope = (c2 - c1) / dk1;
            let bwd_slope = (c1 - c0) / dk0;
            Some(-(fwd_slope - bwd_slope))
        })
        .collect()
}

/// How much more a call costs at the near expiry than at the far one, at each quoted strike.
fn calendar_violations(
    strikes: &[f64],
    (t1, vols1): &(f64, Vec<f64>),
    (t2, vols2): &(f64, Vec<f64>),
    forward: f64,
) -> Vec<f64> {
    if t2 <= t1 {
        return Vec::new();
    }
    strikes
        .iter()
        .zip(vols1.iter().zip(vols2))
        .map(|(&k, (&v1, &v2))| {
            black_call_price(forward, k, *t1, v1) - black_call_price(forward, k, *t2, v2)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arbitrage_for_flat_surface() {
        let strikes: Vec<f64> = (80..=120).step_by(2).map(|k| k as f64).collect();
        let vols: Vec<f64> = strikes.iter().map(|_| 0.2).collect();
        let vols_by_expiry = vec![(0.5, vols.clone()), (1.0, vols)];
        let result = check_arbitrage(&strikes, &vols_by_expiry);
        assert!(
            !result.butterfly_arb,
            "flat surface should be butterfly-free"
        );
        assert!(!result.calendar_arb, "flat surface should be calendar-free");
    }

    #[test]
    fn detects_butterfly_violation() {
        let strikes = vec![90.0, 100.0, 110.0];
        let vols = vec![0.3, 0.4, 0.3];
        let vols_by_expiry = vec![(1.0, vols)];
        let result = check_arbitrage(&strikes, &vols_by_expiry);
        assert!(result.butterfly_arb, "should detect butterfly arbitrage");
    }

    #[test]
    fn detects_calendar_violation() {
        let strikes = vec![80.0, 90.0, 100.0, 110.0, 120.0];
        let vols_long = vec![0.15, 0.15, 0.15, 0.15, 0.15];
        let vols_short = vec![0.8, 0.8, 0.8, 0.8, 0.8];
        let vols_by_expiry = vec![(0.25, vols_short), (1.0, vols_long)];
        let result = check_arbitrage(&strikes, &vols_by_expiry);
        assert!(result.calendar_arb, "should detect calendar arbitrage");
    }

    #[test]
    fn checks_only_the_strikes_that_have_quotes() {
        let strikes = [90.0, 100.0, 110.0, 120.0, 130.0];
        let short_row = vec![(1.0, vec![0.2, 0.6, 0.2])];
        let same_quotes = check_arbitrage_with_forward(&strikes[..3], &short_row, 100.0);
        let result = check_arbitrage_with_forward(&strikes, &short_row, 100.0);
        assert!(result.butterfly_arb);
        assert_eq!(
            result.max_butterfly_violation,
            same_quotes.max_butterfly_violation
        );
    }
}
