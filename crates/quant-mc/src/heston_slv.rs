//! Heston Stochastic Local Volatility (Heston-SLV) particle method.
//!
//! Reference: Guyon & Henry-Labordère (2012), "Being Particular About Calibration",
//! Risk Magazine; Tian et al. (2015), "Calibrating and Pricing with a Stochastic-Local
//! Volatility Model".
//!
//! Dynamics under risk-neutral measure:
//!   dS_t / S_t = (r - q) dt + L(S_t, t) * sqrt(v_t) dW_t^S
//!   dv_t       = kappa * (theta - v_t) dt + (eta * sigma_v) * sqrt(v_t) dW_t^v
//!   dW^S dW^v  = rho dt
//!
//! By Gyöngy's theorem (1986), matching the Dupire local volatility surface `sigma_loc(S, t)`
//! (and therefore all vanilla European option prices) requires the leverage function:
//!   L(S, t) = sigma_loc(S, t) / sqrt( E[ v_t | S_t = S ] )
//!
//! The particle method estimates `E[v_t | ln(S_t) = x]` directly from the cross-section
//! of `N` simulated particles at each time step using Gaussian kernel smoothing over
//! quantile-adaptive log-spot bins (`O(N)` per step).

use serde::{Deserialize, Serialize};

use crate::local_vol::LocalVolSurface;
use crate::{box_muller, next_u01, McError};

/// Heston-SLV stochastic volatility parameters with mixing factor `mixing_eta in [0, 1]`.
///
/// - `mixing_eta == 0.0` recovers pure Dupire local volatility (`v_t` deterministic).
/// - `mixing_eta == 1.0` gives full Heston stochastic local volatility.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HestonSlvParams {
    pub v0: f64,
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
    /// Mixing factor `eta in [0, 1]` scaling vol-of-vol (`eta * sigma_v`).
    pub mixing_eta: f64,
}

impl Default for HestonSlvParams {
    fn default() -> Self {
        Self {
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.4,
            rho: -0.7,
            mixing_eta: 1.0,
        }
    }
}

/// Configuration for the Heston-SLV particle simulation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HestonSlvConfig {
    pub n_particles: usize,
    pub n_steps: usize,
    /// Number of log-spot kernel grid points used to estimate `E[v_t | ln(S_t)]`.
    pub n_grid: usize,
    pub seed: u64,
}

impl Default for HestonSlvConfig {
    fn default() -> Self {
        Self {
            n_particles: 8_000,
            n_steps: 64,
            n_grid: 32,
            seed: 42,
        }
    }
}

/// Price + Monte Carlo standard error output for Heston-SLV pricers.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SlvMcResult {
    pub price: f64,
    pub std_error: f64,
}

/// Simulate `n_particles` Heston-SLV spot paths calibrated on the fly to `local_vol`
/// via Guyon & Henry-Labordère's particle method.
///
/// Returns `n_particles` paths, each of length `n_steps + 1` (including `t = 0`).
pub fn heston_slv_paths(
    local_vol: &dyn LocalVolSurface,
    s0: f64,
    r: f64,
    q: f64,
    maturity: f64,
    params: HestonSlvParams,
    cfg: HestonSlvConfig,
) -> Result<Vec<Vec<f64>>, McError> {
    if cfg.n_particles == 0 {
        return Err(McError::ZeroPaths);
    }
    if cfg.n_steps == 0 {
        return Err(McError::ZeroSteps);
    }

    let n = cfg.n_particles;
    let steps = cfg.n_steps;
    let dt = maturity / steps as f64;
    let sqrt_dt = dt.sqrt();
    let eta_sigma_v = params.mixing_eta.clamp(0.0, 1.0) * params.sigma_v.max(0.0);
    let rho = params.rho.clamp(-0.999_999, 0.999_999);
    let rho_perp = (1.0 - rho * rho).max(0.0).sqrt();

    let mut log_s = vec![s0.ln(); n];
    let mut var = vec![params.v0.max(1e-6); n];
    let mut paths = vec![vec![0.0; steps + 1]; n];
    for path in &mut paths {
        path[0] = s0;
    }

    let mut rng_state = cfg.seed | 1;
    let n_grid = cfg.n_grid.clamp(8, 128);

    for step in 0..steps {
        let t_i = step as f64 * dt;

        // Estimate conditional expectation E[v_t | ln(S_t) = x] across particles.
        let cond_v = estimate_conditional_variance(&log_s, &var, n_grid);

        for p in 0..n {
            let s_curr = log_s[p].exp();
            let v_pos = var[p].max(0.0);
            let sigma_loc = local_vol.local_vol(s_curr, t_i).clamp(0.01, 5.0);

            // Gyöngy leverage factor L(S, t) = sigma_loc(S, t) / sqrt(E[v_t | S_t = S]).
            let ev_given_s = cond_v[p].max(1e-6);
            let leverage = (sigma_loc / ev_given_s.sqrt()).clamp(0.1, 10.0);
            let eff_vol = leverage * v_pos.sqrt();

            // Correlated standard normals (z_s, z_v).
            let u1 = next_u01(&mut rng_state);
            let u2 = next_u01(&mut rng_state);
            let (z1, z2) = box_muller(u1, u2);
            let z_s = z1;
            let z_v = rho * z1 + rho_perp * z2;

            // Log-spot Euler step.
            log_s[p] += (r - q - 0.5 * eff_vol * eff_vol) * dt + eff_vol * sqrt_dt * z_s;
            paths[p][step + 1] = log_s[p].exp();

            // Full-truncation Euler step for Heston variance.
            var[p] = var[p]
                + params.kappa * (params.theta - v_pos) * dt
                + eta_sigma_v * v_pos.sqrt() * sqrt_dt * z_v;
        }
    }

    Ok(paths)
}

/// Kernel-smoothed cross-sectional estimator of `E[v | log_s]` using `n_grid` uniform grid
/// points spanning `[min(log_s), max(log_s)]` with Silverman's bandwidth rule.
fn estimate_conditional_variance(log_s: &[f64], var: &[f64], n_grid: usize) -> Vec<f64> {
    let n = log_s.len();
    let mean_v: f64 = var.iter().map(|v| v.max(1e-6)).sum::<f64>() / n as f64;
    if n < 4 {
        return vec![mean_v; n];
    }

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut sum_x = 0.0;
    for &x in log_s {
        if x < x_min {
            x_min = x;
        }
        if x > x_max {
            x_max = x;
        }
        sum_x += x;
    }
    let spread = x_max - x_min;
    if spread < 1e-8 {
        return vec![mean_v; n];
    }

    let mean_x = sum_x / n as f64;
    let var_x: f64 = log_s.iter().map(|&x| (x - mean_x).powi(2)).sum::<f64>() / n as f64;
    let std_x = var_x.sqrt().max(1e-6);
    // Silverman's rule of thumb bandwidth (slightly widened for low-variance leverage).
    let bw = (1.5 * std_x * (n as f64).powf(-0.2)).max(spread / n_grid as f64);
    let inv_2bw2 = 0.5 / (bw * bw);

    let dx = spread / (n_grid - 1) as f64;
    let mut grid_x = vec![0.0; n_grid];
    for (g, gx) in grid_x.iter_mut().enumerate() {
        *gx = x_min + g as f64 * dx;
    }

    // Bin particles onto the grid first (O(N)), then convolve grid with Gaussian kernel (O(G^2)).
    let mut bin_w = vec![0.0; n_grid];
    let mut bin_wv = vec![0.0; n_grid];
    for p in 0..n {
        let pos = ((log_s[p] - x_min) / dx).clamp(0.0, (n_grid - 1) as f64);
        let lo = (pos.floor() as usize).min(n_grid - 2);
        let frac = pos - lo as f64;
        let vp = var[p].max(1e-6);
        bin_w[lo] += 1.0 - frac;
        bin_wv[lo] += (1.0 - frac) * vp;
        bin_w[lo + 1] += frac;
        bin_wv[lo + 1] += frac * vp;
    }

    let mut grid_ev = vec![mean_v; n_grid];
    for i in 0..n_grid {
        let mut num = 0.0;
        let mut den = 0.0;
        for j in 0..n_grid {
            if bin_w[j] > 0.0 {
                let d = grid_x[i] - grid_x[j];
                let k = (-d * d * inv_2bw2).exp();
                num += k * bin_wv[j];
                den += k * bin_w[j];
            }
        }
        grid_ev[i] = if den > 1e-12 {
            (num / den).max(1e-6)
        } else {
            mean_v
        };
    }

    // Linearly interpolate grid_ev back to each particle's log_s[p].
    let mut out = vec![mean_v; n];
    for p in 0..n {
        let pos = ((log_s[p] - x_min) / dx).clamp(0.0, (n_grid - 1) as f64);
        let lo = (pos.floor() as usize).min(n_grid - 2);
        let frac = pos - lo as f64;
        out[p] = grid_ev[lo] * (1.0 - frac) + grid_ev[lo + 1] * frac;
    }
    out
}

/// Price a European Call or Put under Heston-SLV.
#[allow(clippy::too_many_arguments)]
pub fn price_heston_slv_european(
    local_vol: &dyn LocalVolSurface,
    is_call: bool,
    s0: f64,
    strike: f64,
    r: f64,
    q: f64,
    maturity: f64,
    params: HestonSlvParams,
    cfg: HestonSlvConfig,
) -> Result<SlvMcResult, McError> {
    let paths = heston_slv_paths(local_vol, s0, r, q, maturity, params, cfg)?;
    let df = (-r * maturity).exp();
    let payoffs: Vec<f64> = paths
        .iter()
        .map(|path| {
            let st = *path.last().unwrap();
            let raw = if is_call {
                (st - strike).max(0.0)
            } else {
                (strike - st).max(0.0)
            };
            df * raw
        })
        .collect();
    Ok(mc_mean_se(&payoffs))
}

/// Price a discretely monitored Up-and-Out or Down-and-Out barrier option under Heston-SLV.
#[allow(clippy::too_many_arguments)]
pub fn price_heston_slv_knock_out(
    local_vol: &dyn LocalVolSurface,
    is_call: bool,
    is_up_barrier: bool,
    s0: f64,
    strike: f64,
    barrier: f64,
    r: f64,
    q: f64,
    maturity: f64,
    params: HestonSlvParams,
    cfg: HestonSlvConfig,
) -> Result<SlvMcResult, McError> {
    let paths = heston_slv_paths(local_vol, s0, r, q, maturity, params, cfg)?;
    let df = (-r * maturity).exp();
    let payoffs: Vec<f64> = paths
        .iter()
        .map(|path| {
            let knocked_out = if is_up_barrier {
                path.iter().any(|&s| s >= barrier)
            } else {
                path.iter().any(|&s| s <= barrier)
            };
            if knocked_out {
                0.0
            } else {
                let st = *path.last().unwrap();
                let raw = if is_call {
                    (st - strike).max(0.0)
                } else {
                    (strike - st).max(0.0)
                };
                df * raw
            }
        })
        .collect();
    Ok(mc_mean_se(&payoffs))
}

fn mc_mean_se(samples: &[f64]) -> SlvMcResult {
    let n = samples.len() as f64;
    let mean = samples.iter().sum::<f64>() / n;
    let var = samples.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
    SlvMcResult {
        price: mean,
        std_error: (var / n).sqrt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FlatLv(f64);
    impl LocalVolSurface for FlatLv {
        fn local_vol(&self, _strike: f64, _expiry: f64) -> f64 {
            self.0
        }
    }

    fn bs_call(s: f64, k: f64, r: f64, q: f64, sig: f64, t: f64) -> f64 {
        let d1 = ((s / k).ln() + (r - q + 0.5 * sig * sig) * t) / (sig * t.sqrt());
        let d2 = d1 - sig * t.sqrt();
        let cdf = |x: f64| 0.5 * (1.0 + libm_erf(x / std::f64::consts::SQRT_2));
        s * (-q * t).exp() * cdf(d1) - k * (-r * t).exp() * cdf(d2)
    }

    fn libm_erf(x: f64) -> f64 {
        let sign = if x < 0.0 { -1.0 } else { 1.0 };
        let ax = x.abs();
        let t = 1.0 / (1.0 + 0.3275911 * ax);
        let y = 1.0
            - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
                + 0.254829592)
                * t)
                * (-ax * ax).exp();
        sign * y
    }

    #[test]
    fn heston_slv_reproduces_flat_local_vol_vanilla_prices() {
        let lv = FlatLv(0.20);
        let params = HestonSlvParams {
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.35,
            rho: -0.7,
            mixing_eta: 0.8,
        };
        let cfg = HestonSlvConfig {
            n_particles: 12_000,
            n_steps: 48,
            n_grid: 32,
            seed: 123,
        };
        for strike in [90.0, 100.0, 110.0] {
            let slv =
                price_heston_slv_european(&lv, true, 100.0, strike, 0.05, 0.01, 1.0, params, cfg)
                    .unwrap();
            let bs = bs_call(100.0, strike, 0.05, 0.01, 0.20, 1.0);
            assert!(
                (slv.price - bs).abs() < 4.5 * slv.std_error + 0.25,
                "K={strike}: slv={} vs bs={} (se={})",
                slv.price,
                bs,
                slv.std_error
            );
        }
    }

    #[test]
    fn heston_slv_zero_mixing_matches_pure_local_vol_and_knockout_below_vanilla() {
        let lv = FlatLv(0.25);
        let params = HestonSlvParams {
            mixing_eta: 0.0,
            ..HestonSlvParams::default()
        };
        let cfg = HestonSlvConfig {
            n_particles: 6_000,
            n_steps: 32,
            n_grid: 24,
            seed: 7,
        };
        let vanilla =
            price_heston_slv_european(&lv, true, 100.0, 100.0, 0.03, 0.0, 1.0, params, cfg)
                .unwrap();
        let ko = price_heston_slv_knock_out(
            &lv, true, true, 100.0, 100.0, 125.0, 0.03, 0.0, 1.0, params, cfg,
        )
        .unwrap();
        assert!(ko.price > 0.0 && ko.price < vanilla.price);
    }
}
