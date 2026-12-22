//! Crank-Nicolson scheme for 1D Black-Scholes PDE.

use crate::discrete_barrier::apply_barrier;
use crate::grid::{count_to_f64, interpolate_uniform, node_numbers};
use crate::tridiagonal::TridiagonalSystem;
use crate::PdeError;

/// 1D Crank-Nicolson solver on a uniform price grid.
pub struct CnScheme {
    pub v: Vec<f64>,
    pub dx: f64,
    pub dt: f64,
    pub rate: f64,
    pub dividend_yield: f64,
    pub vol: f64,
    pub n_price: usize,
    pub n_time: usize,
    pub s_max: f64,
}

impl CnScheme {
    /// Build a new CN scheme for BS PDE with zero dividend yield (`q = 0.0`).
    pub fn new(
        strike: f64,
        rate: f64,
        vol: f64,
        expiry: f64,
        n_price: usize,
        n_time: usize,
        s_max_mult: f64,
        payoff_fn: impl Fn(f64) -> f64,
    ) -> Self {
        Self::new_with_yield(
            strike, rate, 0.0, vol, expiry, n_price, n_time, s_max_mult, payoff_fn,
        )
    }

    /// Build a new CN scheme for BS PDE with continuous dividend yield `q`.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_yield(
        strike: f64,
        rate: f64,
        dividend_yield: f64,
        vol: f64,
        expiry: f64,
        n_price: usize,
        n_time: usize,
        s_max_mult: f64,
        payoff_fn: impl Fn(f64) -> f64,
    ) -> Self {
        let s_max = s_max_mult * strike;
        let dx = if n_price > 0 {
            s_max / count_to_f64(n_price)
        } else {
            0.0
        };
        let dt = if n_time > 0 {
            expiry / count_to_f64(n_time)
        } else {
            0.0
        };
        let v = node_numbers(0.0)
            .take(n_price.saturating_add(1))
            .map(|i| payoff_fn(i * dx))
            .collect();
        Self {
            v,
            dx,
            dt,
            rate,
            dividend_yield,
            vol,
            n_price,
            n_time,
            s_max,
        }
    }

    /// Step backwards one time step with configurable implicit weight `theta`
    /// (`theta = 0.5` for Crank-Nicolson, `theta = 1.0` for fully-implicit Euler).
    pub fn step_theta(
        &mut self,
        theta: f64,
        dt: f64,
        bc_lower: f64,
        bc_upper: f64,
    ) -> Result<(), PdeError> {
        let m = self.n_price;
        if m < 3 || self.dx <= 0.0 || !dt.is_finite() || dt <= 0.0 {
            return Err(PdeError::TooSmall);
        }
        let sigma2 = self.vol * self.vol;
        let dx = self.dx;
        let r = self.rate;
        let drift = r - self.dividend_yield;
        let one_minus_theta = 1.0 - theta;

        let nodes = self.v.get_mut(..=m).ok_or(PdeError::TooSmall)?;
        let mut system = TridiagonalSystem::with_capacity(m);
        for (i, window) in node_numbers(1.0).zip(nodes.windows(3)) {
            let &[v_below, v_here, v_above] = window else {
                continue;
            };
            let s = i * dx;
            let alpha = 0.5 * sigma2 * s * s / (dx * dx);
            let beta = 0.5 * drift * s / dx;

            // Spatial operator L[V]_i = (alpha - beta)*V_{i-1} - (2*alpha + r)*V_i + (alpha + beta)*V_{i+1}
            // (I - theta*dt*L) V^{n+1} = (I + (1-theta)*dt*L) V^n
            let ai = -theta * dt * (alpha - beta);
            let bi = 1.0 + theta * dt * (2.0 * alpha + r);
            let ci = -theta * dt * (alpha + beta);

            let ai_rhs = one_minus_theta * dt * (alpha - beta);
            let bi_rhs = 1.0 - one_minus_theta * dt * (2.0 * alpha + r);
            let ci_rhs = one_minus_theta * dt * (alpha + beta);

            let rhs = ai_rhs * v_below + bi_rhs * v_here + ci_rhs * v_above;
            system.push((ai, bi, ci), rhs);
        }
        system.apply_dirichlet(bc_lower, bc_upper);

        let interior = system.solve()?;
        let solution = std::iter::once(bc_lower)
            .chain(interior)
            .chain(std::iter::once(bc_upper));
        for (node, value) in nodes.iter_mut().zip(solution) {
            *node = value;
        }
        Ok(())
    }

    /// Step backwards one Crank-Nicolson (`theta = 0.5`) time step.
    pub fn step(&mut self, bc_lower: f64, bc_upper: f64) -> Result<(), PdeError> {
        self.step_theta(0.5, self.dt, bc_lower, bc_upper)
    }

    /// Step backwards one fully-implicit Euler (`theta = 1.0`) time step (used by Rannacher smoothing).
    pub fn step_implicit(&mut self, dt: f64, bc_lower: f64, bc_upper: f64) -> Result<(), PdeError> {
        self.step_theta(1.0, dt, bc_lower, bc_upper)
    }

    /// Run the full backward solve.
    pub fn solve(&mut self, bc_lower: f64, bc_upper: f64) -> Result<(), PdeError> {
        for _ in 0..self.n_time {
            self.step(bc_lower, bc_upper)?;
        }
        Ok(())
    }

    /// Run the full backward solve with discrete barrier monitoring.
    ///
    /// Steps backward from `T` to `0`, applying the barrier at each matching `observation_dates`
    /// entry. For knock-in options (`!is_knockout`), uses the exact in-out parity decomposition
    /// `KnockIn = Vanilla - KnockOut` (instead of setting breached nodes to intrinsic).
    pub fn solve_with_barrier(
        &mut self,
        bc_lower: f64,
        bc_upper: f64,
        barrier: f64,
        observation_dates: &[f64],
        is_knockout: bool,
    ) -> Result<(), PdeError> {
        if !is_knockout {
            // Exact parity: KnockIn = Vanilla - KnockOut
            let mut vanilla = Self {
                rate: self.rate,
                dividend_yield: self.dividend_yield,
                vol: self.vol,
                s_max: self.s_max,
                n_price: self.n_price,
                n_time: self.n_time,
                dx: self.dx,
                dt: self.dt,
                v: self.v.clone(),
            };
            vanilla.solve(bc_lower, bc_upper)?;
            self.solve_with_barrier(bc_lower, bc_upper, barrier, observation_dates, true)?;
            for (v_ki, v_van) in self.v.iter_mut().zip(vanilla.v.iter()) {
                *v_ki = (*v_van - *v_ki).max(0.0);
            }
            return Ok(());
        }

        let dx = self.dx;
        let grid: Vec<f64> = node_numbers(0.0)
            .take(self.n_price.saturating_add(1))
            .map(|i| i * dx)
            .collect();
        let dt = self.dt;
        let total_t = count_to_f64(self.n_time) * dt;

        for steps_taken in node_numbers(1.0).take(self.n_time) {
            self.step(bc_lower, bc_upper)?;
            // Backward time after `steps_taken` steps from T
            let t = total_t - steps_taken * dt;
            let observed = observation_dates
                .iter()
                .any(|obs_t| (t - obs_t).abs() < dt * 0.5 + 1e-12);
            if observed {
                apply_barrier(&mut self.v, &grid, barrier, true, |_| 0.0);
            }
        }
        Ok(())
    }

    /// Interpolate the solution at spot `s`.
    pub fn interpolate(&self, s: f64) -> f64 {
        interpolate_uniform(&self.v, self.dx, s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn european_call_close_to_bs() {
        let strike = 100.0;
        let rate = 0.05;
        let vol = 0.2;
        let expiry = 1.0;
        let spot = 100.0;

        let mut cn = CnScheme::new(strike, rate, vol, expiry, 200, 200, 4.0, |s| {
            (s - strike).max(0.0)
        });
        cn.solve(0.0, cn.s_max - strike).unwrap();
        let pde_price = cn.interpolate(spot);

        // BS analytic
        let d1 = ((spot / strike).ln() + (rate + 0.5 * vol * vol) * expiry) / (vol * expiry.sqrt());
        let d2 = d1 - vol * expiry.sqrt();
        let bs = spot * norm_cdf(d1) - strike * (-rate * expiry).exp() * norm_cdf(d2);

        assert!((pde_price - bs).abs() < 0.1, "PDE {pde_price} vs BS {bs}");
    }

    fn norm_cdf(x: f64) -> f64 {
        0.5 * (1.0 + erf(x / 2f64.sqrt()))
    }

    fn erf(x: f64) -> f64 {
        let a1 = 0.254829592;
        let a2 = -0.284496736;
        let a3 = 1.421413741;
        let a4 = -1.453152027;
        let a5 = 1.061405429;
        let p = 0.3275911;
        let sign = if x < 0.0 { -1.0 } else { 1.0 };
        let x = x.abs();
        let t = 1.0 / (1.0 + p * x);
        let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x * x).exp();
        sign * y
    }

    #[test]
    fn bench_pde_european_200x200() {
        let strike = 100.0;
        let rate = 0.05;
        let vol = 0.2;
        let expiry = 1.0;
        let spot = 100.0;

        let t0 = std::time::Instant::now();
        let mut cn = CnScheme::new(strike, rate, vol, expiry, 200, 200, 4.0, |s| {
            (s - strike).max(0.0)
        });
        cn.solve(0.0, cn.s_max - strike).unwrap();
        let _price = cn.interpolate(spot);
        let elapsed = t0.elapsed();

        eprintln!(
            "PDE European 200x200: {}ms (release target: <50ms)",
            elapsed.as_millis()
        );
    }

    #[test]
    fn bench_pde_barrier_200x200() {
        let strike = 100.0;
        let rate = 0.05;
        let vol = 0.2;
        let expiry = 1.0;
        let spot = 100.0;
        let barrier = 120.0;
        let obs_dates = vec![0.25, 0.5, 0.75, 1.0];

        let t0 = std::time::Instant::now();
        let mut cn = CnScheme::new(strike, rate, vol, expiry, 200, 200, 4.0, |s| {
            (s - strike).max(0.0)
        });
        cn.solve_with_barrier(0.0, cn.s_max - strike, barrier, &obs_dates, true)
            .unwrap();
        let _price = cn.interpolate(spot);
        let elapsed = t0.elapsed();

        eprintln!(
            "PDE barrier 200x200: {}ms (release target: <50ms)",
            elapsed.as_millis()
        );
    }

    #[test]
    fn bench_pde_american_200x200() {
        let strike = 100.0;
        let rate = 0.05;
        let vol = 0.2;
        let expiry = 1.0;

        let t0 = std::time::Instant::now();
        let _price =
            crate::american::price_american("put", 100.0, strike, rate, vol, expiry, 200, 200, 4.0)
                .unwrap();
        let elapsed = t0.elapsed();

        eprintln!(
            "PDE American 200x200: {}ms (release target: <50ms)",
            elapsed.as_millis()
        );
    }

    #[test]
    fn too_few_values_for_the_grid_is_an_error() {
        let mut cn = CnScheme::new(100.0, 0.05, 0.2, 1.0, 10, 10, 4.0, |s| s);
        cn.v.pop();
        assert!(matches!(cn.step(0.0, 400.0), Err(PdeError::TooSmall)));
    }

    #[test]
    fn interpolate_without_a_price_grid_returns_the_only_value() {
        let cn = CnScheme::new(100.0, 0.05, 0.2, 1.0, 0, 10, 4.0, |_| 7.0);
        assert_eq!(cn.interpolate(100.0), 7.0);
    }
}
