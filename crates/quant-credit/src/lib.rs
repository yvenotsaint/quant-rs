//! quant-credit: credit curves, survival probabilities, CDS + CDX
//! pricers, CDO tranche pricing. P2-QUANT-005 / 006 / 007.
//!
//! Uses the ISDA Standard Model's hazard-rate structure: a piecewise-
//! constant hazard rate `λ(t)` implies survival probability
//! `Q(t) = exp(−∫_0^t λ(u) du)`. A quoted CDS curve is bootstrapped by
//! solving `λ_i` so the par CDS at tenor `T_i` has zero upfront given
//! the already-bootstrapped pillars.
//!
//! Phase 2: CDO tranche pricing via Gaussian copula MC.

#![forbid(unsafe_code)]

pub mod base_correlation;
pub mod cdo;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CreditError {
    #[error("empty credit curve")]
    Empty,
    #[error("pillar mismatch: {0}")]
    Mismatch(String),
    #[error("bootstrap failed at tenor {0}")]
    BootstrapFailed(f64),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HazardCurve {
    pub tenors: Vec<f64>,
    pub hazards: Vec<f64>,
}

impl HazardCurve {
    pub fn new(tenors: Vec<f64>, hazards: Vec<f64>) -> Result<Self, CreditError> {
        if tenors.is_empty() {
            return Err(CreditError::Empty);
        }
        if tenors.len() != hazards.len() {
            return Err(CreditError::Mismatch(format!(
                "{} tenors vs {} hazards",
                tenors.len(),
                hazards.len()
            )));
        }
        Ok(Self { tenors, hazards })
    }

    pub fn survival(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 1.0;
        }
        let mut integral = 0.0;
        let mut prev = 0.0;
        for (i, &pillar) in self.tenors.iter().enumerate() {
            if t <= pillar {
                integral += self.hazards[i] * (t - prev);
                return (-integral).exp();
            }
            integral += self.hazards[i] * (pillar - prev);
            prev = pillar;
        }
        let Some(&last) = self.hazards.last() else {
            return 1.0;
        };
        integral += last * (t - prev);
        (-integral).exp()
    }

    pub fn default_prob(&self, t: f64) -> f64 {
        1.0 - self.survival(t)
    }
}

pub fn bootstrap_hazard_from_cds(
    quotes: &[(f64, f64)],
    discount: impl Fn(f64) -> f64,
    recovery: f64,
    premium_frequency: usize,
) -> Result<HazardCurve, CreditError> {
    if quotes.is_empty() || premium_frequency == 0 {
        return Err(CreditError::Empty);
    }
    let mut tenors: Vec<f64> = Vec::with_capacity(quotes.len());
    let mut hazards: Vec<f64> = Vec::with_capacity(quotes.len());
    let dt = 1.0 / premium_frequency as f64;

    for &(t, s) in quotes {
        let f = |lambda: f64| -> f64 {
            let mut test_tenors = tenors.clone();
            let mut test_hazards = hazards.clone();
            test_tenors.push(t);
            test_hazards.push(lambda);
            let curve = HazardCurve {
                tenors: test_tenors,
                hazards: test_hazards,
            };
            cds_par_residual(&curve, &discount, s, t, recovery, dt)
        };
        let lambda = bisect(&f, 1e-8, 5.0, 1e-10, 200)
            .or_else(|| bisect(&f, 1e-8, 50.0, 1e-10, 250))
            .ok_or(CreditError::BootstrapFailed(t))?;
        tenors.push(t);
        hazards.push(lambda);
    }
    HazardCurve::new(tenors, hazards)
}

fn bisect<F: Fn(f64) -> f64>(
    f: F,
    mut lo: f64,
    mut hi: f64,
    tol: f64,
    max_iter: usize,
) -> Option<f64> {
    let mut flo = f(lo);
    let mut fhi = f(hi);
    if flo * fhi > 0.0 {
        return None;
    }
    for _ in 0..max_iter {
        let mid = 0.5 * (lo + hi);
        let fm = f(mid);
        if fm.abs() < tol {
            return Some(mid);
        }
        if fm * flo < 0.0 {
            hi = mid;
            fhi = fm;
        } else {
            lo = mid;
            flo = fm;
        }
        let _ = fhi;
        if (hi - lo).abs() < tol {
            return Some(0.5 * (lo + hi));
        }
    }
    None
}

pub fn cds_pv(
    curve: &HazardCurve,
    discount: impl Fn(f64) -> f64,
    s: f64,
    tenor: f64,
    recovery: f64,
    premium_frequency: usize,
) -> f64 {
    if tenor <= 0.0 || premium_frequency == 0 {
        return 0.0;
    }
    let dt = 1.0 / premium_frequency as f64;
    let protection = protection_leg_pv(curve, &discount, tenor, recovery, dt);
    let premium = premium_leg_pv(curve, &discount, tenor, dt);
    protection - s * premium
}

fn protection_leg_pv<F: Fn(f64) -> f64>(
    curve: &HazardCurve,
    discount: &F,
    tenor: f64,
    recovery: f64,
    dt: f64,
) -> f64 {
    if tenor <= 0.0 || dt <= 0.0 {
        return 0.0;
    }
    let n = ((tenor / dt).ceil() as usize).max(1);
    let step = tenor / n as f64;
    let mut pv = 0.0;
    let mut t = step * 0.5;
    for _ in 0..n {
        let left = t - step * 0.5;
        let right = t + step * 0.5;
        let d_q = curve.survival(left) - curve.survival(right);
        pv += (1.0 - recovery) * (-discount(t) * t).exp() * d_q;
        t += step;
    }
    pv
}

fn premium_leg_pv<F: Fn(f64) -> f64>(
    curve: &HazardCurve,
    discount: &F,
    tenor: f64,
    dt: f64,
) -> f64 {
    if tenor <= 0.0 || dt <= 0.0 {
        return 0.0;
    }
    let n = ((tenor / dt).round() as usize).max(1);
    let step = tenor / n as f64;
    let mut pv = 0.0;
    for i in 1..=n {
        let t_prev = (i - 1) as f64 * step;
        let t = i as f64 * step;
        let t_mid = 0.5 * (t_prev + t);
        let q_prev = curve.survival(t_prev);
        let q = curve.survival(t);
        // Scheduled coupon paid if surviving at t + midpoint accrual-on-default (ISDA standard)
        pv += step * q * (-discount(t) * t).exp()
            + 0.5 * step * (q_prev - q) * (-discount(t_mid) * t_mid).exp();
    }
    pv
}

fn cds_par_residual<F: Fn(f64) -> f64>(
    curve: &HazardCurve,
    discount: &F,
    s: f64,
    tenor: f64,
    recovery: f64,
    dt: f64,
) -> f64 {
    protection_leg_pv(curve, discount, tenor, recovery, dt)
        - s * premium_leg_pv(curve, discount, tenor, dt)
}

pub fn inv_norm_cdf(p: f64) -> f64 {
    let a = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383577518672690e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    let b = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    let c = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    let d = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    let p_low = 0.02425;
    let p_high = 1.0 - p_low;
    if p < p_low {
        let q = (-2.0 * p.ln()).sqrt();
        (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    } else if p <= p_high {
        let q = p - 0.5;
        let r = q * q;
        (((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q
            / (((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5])
            / ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0)
    }
}

pub fn gaussian_copula_default_times(
    names: &[HazardCurve],
    rho: f64,
    market_factor: f64,
    idio: &[f64],
    max_t: f64,
) -> Vec<f64> {
    let rho = rho.clamp(-0.99, 0.99);
    let sqrt_r = rho.signum() * rho.abs().sqrt();
    let sqrt_1mr = (1.0 - rho.abs()).sqrt();
    let mut out = Vec::with_capacity(names.len());
    for (i, h) in names.iter().enumerate() {
        let z = sqrt_r * market_factor + sqrt_1mr * idio[i.min(idio.len() - 1)];
        let u = crate::norm_cdf(z);
        let target_survival = 1.0 - u;
        if target_survival <= h.survival(max_t) {
            out.push(f64::INFINITY);
            continue;
        }
        let mut lo = 0.0;
        let mut hi = max_t;
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            let s = h.survival(mid);
            if s > target_survival {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        out.push(0.5 * (lo + hi));
    }
    out
}

pub fn norm_cdf(x: f64) -> f64 {
    let a1 = 0.254829592;
    let a2 = -0.284496736;
    let a3 = 1.421413741;
    let a4 = -1.453152027;
    let a5 = 1.061405429;
    let p = 0.3275911;
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x_abs = x.abs() / 2f64.sqrt();
    let t = 1.0 / (1.0 + p * x_abs);
    let y = 1.0 - (((((a5 * t + a4) * t) + a3) * t + a2) * t + a1) * t * (-x_abs * x_abs).exp();
    0.5 * (1.0 + sign * y)
}

pub fn nth_to_default_mc(
    names: &[(HazardCurve, f64)],
    rho: f64,
    n_th: usize,
    maturity: f64,
    discount: impl Fn(f64) -> f64,
    recovery: f64,
    n_paths: usize,
    seed: u64,
) -> (f64, f64) {
    use rand::SeedableRng;
    use rand_distr::Distribution;
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let normal = rand_distr::Normal::new(0.0, 1.0).unwrap();
    let mut prot_sum = 0.0;
    let mut prem_sum = 0.0;
    for _ in 0..n_paths {
        let m: f64 = normal.sample(&mut rng);
        let idio: Vec<f64> = names.iter().map(|_| normal.sample(&mut rng)).collect();
        let curves: Vec<HazardCurve> = names.iter().map(|(c, _)| c.clone()).collect();
        let times = gaussian_copula_default_times(&curves, rho, m, &idio, maturity * 5.0);
        let mut indexed: Vec<(f64, usize)> = times
            .into_iter()
            .enumerate()
            .map(|(i, t)| (t, i))
            .collect();
        indexed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (tau_n, notional_n) = if n_th >= 1 && n_th <= indexed.len() {
            let (t_def, name_idx) = indexed[n_th - 1];
            (t_def, names[name_idx].1)
        } else {
            (f64::INFINITY, 0.0)
        };
        if tau_n < maturity {
            prot_sum += (1.0 - recovery) * notional_n * discount(tau_n);
        }
        // Quarterly premium schedule up to min(tau_n, maturity) with accrual-on-default
        let dt = 0.25;
        let n_steps = ((maturity / dt).ceil() as usize).max(1);
        let step = maturity / n_steps as f64;
        let mut prem_path = 0.0;
        for k in 1..=n_steps {
            let t_prev = (k - 1) as f64 * step;
            let t_curr = k as f64 * step;
            if tau_n > t_curr {
                prem_path += step * discount(t_curr);
            } else if tau_n > t_prev {
                prem_path += (tau_n - t_prev) * discount(tau_n);
                break;
            } else {
                break;
            }
        }
        prem_sum += prem_path;
    }
    (prot_sum / n_paths as f64, prem_sum / n_paths as f64)
}

pub fn cdx_pv(
    names: &[(HazardCurve, f64)],
    discount: impl Fn(f64) -> f64 + Copy,
    s: f64,
    tenor: f64,
    recovery: f64,
    premium_frequency: usize,
) -> f64 {
    let total_weight: f64 = names.iter().map(|(_, w)| *w).sum();
    if total_weight <= 0.0 {
        return 0.0;
    }
    names
        .iter()
        .map(|(c, w)| {
            *w / total_weight * cds_pv(c, discount, s, tenor, recovery, premium_frequency)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hazard_survival_is_monotone_decreasing() {
        let c = HazardCurve::new(vec![1.0, 5.0], vec![0.01, 0.02]).unwrap();
        assert!((c.survival(0.0) - 1.0).abs() < 1e-12);
        assert!(c.survival(1.0) < 1.0);
        assert!(c.survival(5.0) < c.survival(1.0));
    }

    #[test]
    fn bootstrap_replays_quoted_par_spreads() {
        let h = bootstrap_hazard_from_cds(&[(5.0, 0.01)], |_t| 0.02, 0.40, 4).unwrap();
        assert!(h.hazards[0] > 0.0 && h.hazards[0] < 0.05);
        let pv = cds_pv(&h, |_t| 0.02, 0.01, 5.0, 0.40, 4);
        assert!(pv.abs() < 5e-4, "par CDS should price near zero: {pv}");
    }

    #[test]
    fn inv_norm_cdf_matches_standard_values() {
        assert!((inv_norm_cdf(0.975) - 1.959964).abs() < 1e-3);
        assert!((inv_norm_cdf(0.5)).abs() < 1e-6);
    }

    #[test]
    fn gaussian_copula_deep_tail_defaults_early() {
        let h = HazardCurve::new(vec![5.0], vec![0.05]).unwrap();
        let names = vec![h.clone(), h.clone(), h];
        let times = gaussian_copula_default_times(&names, 0.5, -3.0, &[-3.0, -3.0, -3.0], 20.0);
        assert_eq!(times.len(), 3);
        for t in times {
            assert!(t.is_finite());
            assert!(t < 5.0, "deep-tail latent expected early default, got {t}");
        }
    }

    #[test]
    fn gaussian_copula_benign_latent_never_defaults() {
        let h = HazardCurve::new(vec![5.0], vec![0.05]).unwrap();
        let names = vec![h.clone()];
        let times = gaussian_copula_default_times(&names, 0.5, 3.0, &[3.0], 20.0);
        assert!(times[0].is_infinite());
    }

    #[test]
    fn nth_to_default_returns_finite() {
        let h = HazardCurve::new(vec![5.0], vec![0.02]).unwrap();
        let names: Vec<(HazardCurve, f64)> = (0..5).map(|_| (h.clone(), 10_000_000.0)).collect();
        let (prot, prem) = nth_to_default_mc(
            &names,
            0.3,
            1,
            5.0,
            |t| (-0.02_f64 * t).exp(),
            0.40,
            2_000,
            42,
        );
        assert!(prot.is_finite());
        assert!(prem.is_finite());
        assert!(prot > 0.0);
    }

    #[test]
    fn cdx_average_matches_single_name_when_identical() {
        let h = HazardCurve::new(vec![5.0], vec![0.02]).unwrap();
        let pv_single = cds_pv(&h, |_| 0.02, 0.012, 5.0, 0.40, 4);
        let pv_cdx = cdx_pv(
            &[(h.clone(), 1.0), (h.clone(), 1.0)],
            |_| 0.02,
            0.012,
            5.0,
            0.40,
            4,
        );
        assert!((pv_single - pv_cdx).abs() < 1e-9);
    }
}
