//! American option wrapper: CN + PSOR.

use crate::psor::psor_solve;
use crate::PdeError;

/// Price an American option using Crank-Nicolson + PSOR (`q = 0.0`).
#[allow(clippy::too_many_arguments)]
pub fn price_american(
    kind: &str,
    spot: f64,
    strike: f64,
    rate: f64,
    vol: f64,
    expiry: f64,
    n_price: usize,
    n_time: usize,
    s_max_mult: f64,
) -> Result<f64, PdeError> {
    price_american_with_yield(kind, spot, strike, rate, 0.0, vol, expiry, n_price, n_time, s_max_mult)
}

/// Price an American option with continuous dividend yield `q` using Crank-Nicolson + PSOR.
#[allow(clippy::too_many_arguments)]
pub fn price_american_with_yield(
    kind: &str,
    spot: f64,
    strike: f64,
    rate: f64,
    dividend_yield: f64,
    vol: f64,
    expiry: f64,
    n_price: usize,
    n_time: usize,
    s_max_mult: f64,
) -> Result<f64, PdeError> {
    if n_price < 3 || n_time == 0 {
        return Err(PdeError::TooSmall);
    }
    if !spot.is_finite() || spot <= 0.0 || !strike.is_finite() || strike <= 0.0 || expiry <= 0.0 {
        return Err(PdeError::InvalidParam("spot, strike, expiry must be positive".into()));
    }
    let s_max = s_max_mult * strike;
    let dx = s_max / n_price as f64;
    let dt = expiry / n_time as f64;
    let sigma2 = vol * vol;
    let drift = rate - dividend_yield;

    let payoff_fn = |s: f64| -> f64 {
        match kind {
            "put" => (strike - s).max(0.0),
            _ => (s - strike).max(0.0),
        }
    };

    let bc_lower = match kind {
        "put" => strike,
        _ => 0.0,
    };
    let bc_upper = match kind {
        "put" => 0.0,
        _ => s_max - strike,
    };

    let mut v = vec![0.0; n_price + 1];
    for i in 0..=n_price {
        let s = i as f64 * dx;
        v[i] = payoff_fn(s);
    }

    let payoff_interior: Vec<f64> = (1..n_price).map(|i| payoff_fn(i as f64 * dx)).collect();

    for _ in 0..n_time {
        let mut a = vec![0.0; n_price - 1];
        let mut b = vec![0.0; n_price - 1];
        let mut c = vec![0.0; n_price - 1];
        let mut rhs = vec![0.0; n_price - 1];

        for i in 1..n_price {
            let s = i as f64 * dx;
            let alpha = 0.5 * sigma2 * s * s / (dx * dx);
            let beta = 0.5 * drift * s / dx;

            let bi = 1.0 + dt * (alpha + 0.5 * rate);
            let idx = i - 1;
            a[idx] = 0.5 * dt * (-alpha + beta);
            b[idx] = bi;
            c[idx] = -0.5 * dt * (alpha + beta);
            rhs[idx] = (1.0 - dt * (alpha + 0.5 * rate)) * v[i]
                + (-0.5 * dt * (-alpha + beta)) * v[i - 1]
                + (0.5 * dt * (alpha + beta)) * v[i + 1];

            if i == 1 {
                rhs[0] -= a[0] * bc_lower;
            }
            if i == n_price - 1 {
                rhs[n_price - 2] -= c[n_price - 2] * bc_upper;
            }
        }

        let sol = psor_solve(&a, &b, &c, &rhs, &payoff_interior, 1.2, 1e-8, 500)?;
        for i in 1..n_price {
            v[i] = sol[i - 1];
        }
        v[0] = bc_lower;
        v[n_price] = bc_upper;
    }

    let idx = (spot / dx).floor() as usize;
    if idx + 1 >= v.len() {
        return Ok(*v.last().unwrap_or(&0.0));
    }
    let frac = (spot - idx as f64 * dx) / dx;
    Ok(v[idx] * (1.0 - frac) + v[idx + 1] * frac)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crank_nicolson::CnScheme;

    #[test]
    fn american_put_more_than_european() {
        let am = price_american("put", 100.0, 100.0, 0.05, 0.2, 1.0, 100, 100, 4.0).unwrap();
        // European put via CN (no early exercise)
        let mut cn = CnScheme::new(100.0, 0.05, 0.2, 1.0, 100, 100, 4.0, |s| {
            (100.0 - s).max(0.0)
        });
        cn.solve(100.0, 0.0).unwrap();
        let eu = cn.interpolate(100.0);
        assert!(am >= eu - 0.01, "American {am} < European {eu}");
    }
}
