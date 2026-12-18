//! Crank-Nicolson scheme for 1D Black-Scholes PDE.

use crate::{thomas_solve, PdeError};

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
        Self::new_with_yield(strike, rate, 0.0, vol, expiry, n_price, n_time, s_max_mult, payoff_fn)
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
        let dx = if n_price > 0 { s_max / n_price as f64 } else { 0.0 };
        let dt = if n_time > 0 { expiry / n_time as f64 } else { 0.0 };
        let mut v = vec![0.0; n_price + 1];
        for i in 0..=n_price {
            let s = i as f64 * dx;
            v[i] = payoff_fn(s);
        }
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

        let n_inner = m - 1;
        let mut a = vec![0.0; n_inner];
        let mut b = vec![0.0; n_inner];
        let mut c = vec![0.0; n_inner];
        let mut rhs = vec![0.0; n_inner];

        for i in 1..m {
            let s = i as f64 * dx;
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

            let idx = i - 1;
            a[idx] = ai;
            b[idx] = bi;
            c[idx] = ci;
            rhs[idx] = ai_rhs * self.v[i - 1] + bi_rhs * self.v[i] + ci_rhs * self.v[i + 1];

            if i == 1 {
                rhs[0] -= ai * bc_lower;
            }
            if i == m - 1 {
                rhs[n_inner - 1] -= ci * bc_upper;
            }
        }

        let sol = thomas_solve(&a, &b, &c, &rhs)?;
        for i in 1..m {
            self.v[i] = sol[i - 1];
        }
        self.v[0] = bc_lower;
        self.v[m] = bc_upper;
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
        let n_price = self.n_price;
        let grid: Vec<f64> = (0..=n_price).map(|i| i as f64 * dx).collect();
        let dt = self.dt;
        let total_t = self.n_time as f64 * dt;

        for step_idx in 0..self.n_time {
            self.step(bc_lower, bc_upper)?;
            // Backward time after taking step_idx + 1 steps from T
            let t = total_t - ((step_idx + 1) as f64) * dt;

            for &obs_t in observation_dates {
                if (t - obs_t).abs() < dt * 0.5 + 1e-12 {
                    crate::discrete_barrier::apply_barrier(
                        &mut self.v,
                        &grid,
                        barrier,
                        true,
                        |_| 0.0,
                    );
                    break;
                }
            }
        }
        Ok(())
    }

    /// Interpolate the solution at spot `s`.
    pub fn interpolate(&self, s: f64) -> f64 {
        let idx = (s / self.dx).floor() as usize;
        if idx + 1 >= self.v.len() {
            return *self.v.last().unwrap_or(&0.0);
        }
        let f = (s - idx as f64 * self.dx) / self.dx;
        self.v[idx] * (1.0 - f) + self.v[idx + 1] * f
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
}
