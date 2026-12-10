//! Credit hazard-path simulation for CLN / FTD structured notes.

use rand::{Rng, RngCore};

use crate::cholesky::{apply_cholesky, cholesky_decompose};

/// Piecewise-constant hazard pillars: `(day_offset, lambda)`.
pub type HazardPillars = Vec<(u32, f64)>;

/// Simulate a single default time (years) from a piecewise-constant hazard curve.
///
/// Returns `f64::INFINITY` when no default occurs within the curve horizon.
pub fn simulate_default_time(hazard_rates: &[(u32, f64)], rng: &mut impl RngCore) -> f64 {
    if hazard_rates.is_empty() {
        return f64::INFINITY;
    }
    let u = rng.gen::<f64>().clamp(1e-15, 1.0 - 1e-15);
    let e: f64 = -u.ln();
    let mut cum_hazard = 0.0;
    let mut t_prev = 0u32;
    for &(t, lambda) in hazard_rates {
        if lambda <= 0.0 {
            t_prev = t;
            continue;
        }
        let dt = (t - t_prev) as f64 / 365.25;
        let increment = lambda * dt;
        if cum_hazard + increment >= e {
            let remaining = e - cum_hazard;
            return t_prev as f64 / 365.25 + remaining / lambda;
        }
        cum_hazard += increment;
        t_prev = t;
    }
    f64::INFINITY
}

/// Survival probability S(t) for piecewise-constant hazard (t in years).
pub fn survival_at(hazard_rates: &[(u32, f64)], t_years: f64) -> f64 {
    if t_years <= 0.0 || hazard_rates.is_empty() {
        return 1.0;
    }
    let mut integral = 0.0;
    let mut t_prev = 0.0f64;
    for &(pillar_days, lambda) in hazard_rates {
        let pillar = pillar_days as f64;
        if t_years <= pillar / 365.25 {
            integral += lambda * (t_years - t_prev / 365.25);
            return (-integral).exp();
        }
        integral += lambda * ((pillar - t_prev) / 365.25);
        t_prev = pillar;
    }
    let last_lambda = hazard_rates.last().map(|&(_, l)| l).unwrap_or(0.0);
    integral += last_lambda * (t_years - t_prev / 365.25);
    (-integral).exp()
}

/// Invert survival: find t such that S(t) = target_survival.
pub fn invert_survival(hazard_rates: &[(u32, f64)], target_survival: f64, max_years: f64) -> f64 {
    let target = target_survival.clamp(1e-12, 1.0 - 1e-12);
    if survival_at(hazard_rates, max_years) >= target {
        return f64::INFINITY;
    }
    let mut lo = 0.0;
    let mut hi = max_years;
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if survival_at(hazard_rates, mid) > target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn standard_normal_cdf(x: f64) -> f64 {
    let a1 = 0.254829592;
    let a2 = -0.284496736;
    let a3 = 1.421413741;
    let a4 = -1.453152027;
    let a5 = 1.061405429;
    let p = 0.3275911;
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x_abs = x.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + p * x_abs);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x_abs * x_abs).exp();
    0.5 * (1.0 + sign * y)
}

fn box_muller_pair(rng: &mut impl RngCore) -> (f64, f64) {
    let u1 = rng.gen::<f64>().clamp(1e-12, 1.0 - 1e-12);
    let u2 = rng.gen::<f64>();
    let r = (-2.0_f64 * u1.ln()).sqrt();
    let theta = 2.0 * std::f64::consts::PI * u2;
    (r * theta.cos(), r * theta.sin())
}

fn draw_standard_normals(n: usize, rng: &mut impl RngCore) -> Vec<f64> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let (z1, z2) = box_muller_pair(rng);
        out.push(z1);
        if out.len() < n {
            out.push(z2);
        }
    }
    out
}

/// Nearest positive-definite correction (Higham-style projection, single pass).
pub fn nearest_psd(cov: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let n = cov.len();
    let mut sym = cov.to_vec();
    for i in 0..n {
        for j in 0..i {
            let avg = 0.5 * (sym[i][j] + sym[j][i]);
            sym[i][j] = avg;
            sym[j][i] = avg;
        }
        sym[i][i] = sym[i][i].max(1e-8);
    }
    for i in 0..n {
        for j in 0..n {
            if i != j {
                sym[i][j] = sym[i][j].clamp(-0.999, 0.999);
            }
        }
        sym[i][i] = 1.0;
    }
    sym
}

fn cholesky_psd(cov: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, String> {
    match cholesky_decompose(cov) {
        Ok(l) => Ok(l),
        Err(_) => {
            let psd = nearest_psd(cov);
            cholesky_decompose(&psd)
        }
    }
}

/// Correlated default times (years) via Gaussian copula with full correlation matrix.
///
/// `hazard_curves[i]` is the piecewise-constant hazard for entity i.
/// Returns `f64::INFINITY` for entities that survive beyond `max_years`.
pub fn simulate_ftd_default_times(
    hazard_curves: &[HazardPillars],
    correlation_matrix: &[Vec<f64>],
    max_years: f64,
    rng: &mut impl RngCore,
) -> Vec<f64> {
    let n = hazard_curves.len();
    if n == 0 {
        return vec![];
    }
    if n == 1 {
        return vec![simulate_default_time(&hazard_curves[0], rng)];
    }

    let l = cholesky_psd(correlation_matrix).unwrap_or_else(|_| {
        let id: Vec<Vec<f64>> = (0..n).map(|i| {
            (0..n)
                .map(|j| if i == j { 1.0 } else { 0.0 })
                .collect()
        }).collect();
        cholesky_decompose(&id).expect("identity cholesky")
    });

    let z_indep = draw_standard_normals(n, rng);
    let z_corr = apply_cholesky(&l, &z_indep);

    z_corr
        .iter()
        .enumerate()
        .map(|(i, &z)| {
            let u = standard_normal_cdf(z);
            let target_survival = 1.0 - u;
            invert_survival(&hazard_curves[i], target_survival, max_years)
        })
        .collect()
}

/// Build flat n×n correlation matrix with off-diagonal ρ.
pub fn flat_correlation_matrix(n: usize, rho: f64) -> Vec<Vec<f64>> {
    let rho = rho.clamp(-0.99, 0.99);
    (0..n)
        .map(|i| {
            (0..n)
                .map(|j| if i == j { 1.0 } else { rho })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn flat_hazard(lambda: f64, horizon_days: u32) -> HazardPillars {
        vec![(horizon_days, lambda)]
    }

    #[test]
    fn test_cln_single_no_default() {
        let mut rng = StdRng::seed_from_u64(1);
        let curve = flat_hazard(1e-5, 3650);
        let mut no_default = 0;
        for _ in 0..1000 {
            let tau = simulate_default_time(&curve, &mut rng);
            if tau == f64::INFINITY {
                no_default += 1;
            }
        }
        assert!(no_default > 950, "low hazard should mostly survive, got {no_default}");
    }

    #[test]
    fn test_cln_single_early_default() {
        let mut rng = StdRng::seed_from_u64(2);
        let curve = flat_hazard(0.5, 3650);
        let mut early = 0;
        let mut finite = 0;
        for _ in 0..500 {
            let tau = simulate_default_time(&curve, &mut rng);
            if tau != f64::INFINITY {
                finite += 1;
                if tau < 3.0 {
                    early += 1;
                }
            }
        }
        assert!(finite > 450, "high hazard should almost always default");
        assert!(early > 300, "high hazard should default early, got {early}/{finite}");
    }

    #[test]
    fn test_ftd_two_names_first_fires() {
        let mut rng = StdRng::seed_from_u64(3);
        let curves = vec![flat_hazard(0.05, 3650), flat_hazard(0.05, 3650)];
        let corr = flat_correlation_matrix(2, 0.0);
        let mut first_wins = 0;
        for _ in 0..500 {
            let times = simulate_ftd_default_times(&curves, &corr, 10.0, &mut rng);
            assert_eq!(times.len(), 2);
            if times[0] < times[1] {
                first_wins += 1;
            }
        }
        assert!(first_wins > 150 && first_wins < 350);
    }

    #[test]
    fn test_ftd_corr_zero_independent_defaults() {
        let mut rng = StdRng::seed_from_u64(4);
        let curves = vec![flat_hazard(0.001, 3650), flat_hazard(0.001, 3650)];
        let corr = flat_correlation_matrix(2, 0.0);
        let mut both_survive = 0;
        for _ in 0..500 {
            let times = simulate_ftd_default_times(&curves, &corr, 10.0, &mut rng);
            if times[0] == f64::INFINITY && times[1] == f64::INFINITY {
                both_survive += 1;
            }
        }
        assert!(both_survive > 300);
    }

    #[test]
    fn test_ftd_corr_one_simultaneous_defaults() {
        let mut rng = StdRng::seed_from_u64(5);
        let curves = vec![flat_hazard(0.1, 3650), flat_hazard(0.1, 3650)];
        let corr_lo = flat_correlation_matrix(2, 0.0);
        let corr_hi = flat_correlation_matrix(2, 0.99);
        let mut spread_lo = 0.0;
        let mut spread_hi = 0.0;
        let mut n = 0.0;
        for _ in 0..300 {
            let times_lo = simulate_ftd_default_times(&curves, &corr_lo, 10.0, &mut rng);
            let times_hi = simulate_ftd_default_times(&curves, &corr_hi, 10.0, &mut rng);
            if times_lo[0] != f64::INFINITY
                && times_lo[1] != f64::INFINITY
                && times_hi[0] != f64::INFINITY
                && times_hi[1] != f64::INFINITY
            {
                spread_lo += (times_lo[0] - times_lo[1]).abs();
                spread_hi += (times_hi[0] - times_hi[1]).abs();
                n += 1.0;
            }
        }
        assert!(n > 50.0);
        assert!(
            spread_hi / n < spread_lo / n,
            "rho=0.99 spread {} should be less than rho=0 spread {}",
            spread_hi / n,
            spread_lo / n
        );
    }

    #[test]
    fn test_ftd_no_default_both_survive() {
        let mut rng = StdRng::seed_from_u64(6);
        let curves = vec![flat_hazard(0.0001, 3650), flat_hazard(0.0001, 3650)];
        let corr = flat_correlation_matrix(2, 0.7);
        let mut both_survive = 0;
        for _ in 0..200 {
            let times = simulate_ftd_default_times(&curves, &corr, 10.0, &mut rng);
            if times[0] == f64::INFINITY && times[1] == f64::INFINITY {
                both_survive += 1;
            }
        }
        assert!(both_survive > 150);
    }

    #[test]
    fn test_high_rho_cholesky_stable() {
        let curves = vec![flat_hazard(0.02, 3650); 3];
        let corr = flat_correlation_matrix(3, 0.99);
        let mut rng = StdRng::seed_from_u64(7);
        let times = simulate_ftd_default_times(&curves, &corr, 10.0, &mut rng);
        assert_eq!(times.len(), 3);
        assert!(times.iter().all(|t| t.is_finite() || *t == f64::INFINITY));
    }
}
