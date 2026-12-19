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
    let forward = if strikes.is_empty() {
        100.0
    } else {
        strikes[strikes.len() / 2]
    };
    check_arbitrage_with_forward(strikes, vols_by_expiry, forward)
}

/// Check butterfly spread and calendar spread arbitrage for an explicit `forward`.
pub fn check_arbitrage_with_forward(
    strikes: &[f64],
    vols_by_expiry: &[(f64, Vec<f64>)],
    forward: f64,
) -> ArbCheckResult {
    let mut max_butterfly = 0.0_f64;
    let mut butterfly_arb = false;
    let mut max_calendar = 0.0_f64;
    let mut calendar_arb = false;

    for &(expiry, ref vols) in vols_by_expiry {
        if strikes.len() < 3 || vols.len() < 3 {
            continue;
        }
        for i in 1..strikes.len() - 1 {
            let k0 = strikes[i - 1];
            let k1 = strikes[i];
            let k2 = strikes[i + 1];
            let c0 = black_call_price(forward, k0, expiry, vols[i - 1]);
            let c1 = black_call_price(forward, k1, expiry, vols[i]);
            let c2 = black_call_price(forward, k2, expiry, vols[i + 1]);

            let dk0 = k1 - k0;
            let dk1 = k2 - k1;
            if dk0 <= 0.0 || dk1 <= 0.0 {
                continue;
            }

            let fwd_slope = (c2 - c1) / dk1;
            let bwd_slope = (c1 - c0) / dk0;
            let convexity = fwd_slope - bwd_slope;

            if convexity < -1e-10 {
                butterfly_arb = true;
                max_butterfly = max_butterfly.max(-convexity);
            }
        }
    }

    for i in 0..vols_by_expiry.len() {
        for j in i + 1..vols_by_expiry.len() {
            let (t1, ref vols1) = vols_by_expiry[i];
            let (t2, ref vols2) = vols_by_expiry[j];
            if t2 <= t1 {
                continue;
            }
            for (si, &k) in strikes.iter().enumerate() {
                if si >= vols1.len() || si >= vols2.len() {
                    continue;
                }
                let c1 = black_call_price(forward, k, t1, vols1[si]);
                let c2 = black_call_price(forward, k, t2, vols2[si]);
                if c1 - c2 > 1e-10 {
                    calendar_arb = true;
                    max_calendar = max_calendar.max(c1 - c2);
                }
            }
        }
    }

    ArbCheckResult {
        butterfly_arb,
        calendar_arb,
        max_butterfly_violation: max_butterfly,
        max_calendar_violation: max_calendar,
    }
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
}
