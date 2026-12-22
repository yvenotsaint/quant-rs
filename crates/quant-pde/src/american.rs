//! American option wrapper: CN + PSOR.

use crate::grid::{count_to_f64, interpolate_uniform, node_numbers};
use crate::psor::psor_solve;
use crate::tridiagonal::TridiagonalSystem;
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
    price_american_with_yield(
        kind, spot, strike, rate, 0.0, vol, expiry, n_price, n_time, s_max_mult,
    )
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
        return Err(PdeError::InvalidParam(
            "spot, strike, expiry must be positive".into(),
        ));
    }
    let s_max = s_max_mult * strike;
    let dx = s_max / count_to_f64(n_price);
    if dx.is_nan() || dx.abs() <= 0.0 {
        return Err(PdeError::InvalidParam(
            "s_max_mult must give a non-zero price grid".into(),
        ));
    }
    let dt = expiry / count_to_f64(n_time);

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

    let mut v: Vec<f64> = node_numbers(0.0)
        .take(n_price.saturating_add(1))
        .map(|i| payoff_fn(i * dx))
        .collect();

    let step = AmericanStep {
        rate,
        drift: rate - dividend_yield,
        sigma2: vol * vol,
        dx,
        dt,
    };
    step.solve(&mut v, n_time, bc_lower, bc_upper)?;

    let price = interpolate_uniform(&v, dx, spot);
    if price.is_nan() {
        return Err(PdeError::InvalidParam("price is NaN".into()));
    }
    Ok(price)
}

/// Constants of one Crank-Nicolson step on the American grid.
struct AmericanStep {
    rate: f64,
    drift: f64,
    sigma2: f64,
    dx: f64,
    dt: f64,
}

impl AmericanStep {
    /// Steps `v` back from expiry; on entry it holds the payoff, which is also the exercise floor.
    fn solve(
        &self,
        v: &mut Vec<f64>,
        n_time: usize,
        bc_lower: f64,
        bc_upper: f64,
    ) -> Result<(), PdeError> {
        let floor: Vec<f64> = v.windows(3).filter_map(|w| w.get(1)).copied().collect();
        for _ in 0..n_time {
            let mut system = self.system(v);
            system.apply_dirichlet(bc_lower, bc_upper);
            let TridiagonalSystem { a, b, c, rhs } = &system;
            let interior = psor_solve(a, b, c, rhs, &floor, 1.2, 1e-8, 500)?;
            v.clear();
            v.push(bc_lower);
            v.extend(interior);
            v.push(bc_upper);
        }
        Ok(())
    }

    /// The system for the interior nodes, given the values `v` of the later time level.
    fn system(&self, v: &[f64]) -> TridiagonalSystem {
        let &Self {
            rate,
            drift,
            sigma2,
            dx,
            dt,
        } = self;
        let mut system = TridiagonalSystem::with_capacity(v.len());
        for (i, window) in node_numbers(1.0).zip(v.windows(3)) {
            let &[v_below, v_here, v_above] = window else {
                continue;
            };
            let s = i * dx;
            let alpha = 0.5 * sigma2 * s * s / (dx * dx);
            let beta = 0.5 * drift * s / dx;

            let a = 0.5 * dt * (-alpha + beta);
            let b = 1.0 + dt * (alpha + 0.5 * rate);
            let c = -0.5 * dt * (alpha + beta);
            let rhs = (1.0 - dt * (alpha + 0.5 * rate)) * v_here
                + (-0.5 * dt * (-alpha + beta)) * v_below
                + (0.5 * dt * (alpha + beta)) * v_above;
            system.push((a, b, c), rhs);
        }
        system
    }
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

    #[test]
    fn bad_inputs_are_errors() {
        let price = |vol, s_max_mult| {
            price_american("put", 90.0, 100.0, 0.05, vol, 1.0, 20, 10, s_max_mult)
        };
        assert!(price(0.2, 4.0).is_ok());
        assert!(matches!(price(0.2, 0.0), Err(PdeError::InvalidParam(_))));
        assert!(matches!(
            price(0.2, f64::NAN),
            Err(PdeError::InvalidParam(_))
        ));
    }
}
