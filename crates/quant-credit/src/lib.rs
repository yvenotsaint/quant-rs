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
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Not locked yet: too_many_arguments, which needs new public signatures.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

pub mod base_correlation;
pub mod cdo;
mod steps;

use crate::steps::{count_to_f64, step_numbers};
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

    /// Probability of surviving to `t`. NaN if a pillar needed for it has no hazard rate.
    pub fn survival(&self, t: f64) -> f64 {
        self.try_survival(t).unwrap_or(f64::NAN)
    }

    /// Like [`Self::survival`], but `None` if a pillar needed for it has no hazard rate.
    pub(crate) fn try_survival(&self, t: f64) -> Option<f64> {
        if t <= 0.0 {
            return Some(1.0);
        }
        let mut integral = 0.0;
        let mut prev = 0.0;
        for (i, &pillar) in self.tenors.iter().enumerate() {
            let hazard = self.hazards.get(i)?;
            if t <= pillar {
                integral += hazard * (t - prev);
                return Some((-integral).exp());
            }
            integral += hazard * (pillar - prev);
            prev = pillar;
        }
        let Some(&last) = self.hazards.last() else {
            return Some(1.0);
        };
        integral += last * (t - prev);
        Some((-integral).exp())
    }

    pub fn default_prob(&self, t: f64) -> f64 {
        1.0 - self.survival(t)
    }
}

/// Hazard curve that reprices the quoted CDS spreads `(tenor, spread)`.
///
/// `discount` gives the continuously compounded zero rate for a time, not a discount factor.
///
/// # Errors
/// `BootstrapFailed` with the tenor for which no hazard rate fits, for example because its
/// spread or a zero rate up to it is NaN.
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
    let dt = 1.0 / count_to_f64(premium_frequency);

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
        let lambda = bisect(f, 1e-8, 5.0, 1e-10, 200)
            .or_else(|| bisect(f, 1e-8, 50.0, 1e-10, 250))
            .ok_or(CreditError::BootstrapFailed(t))?;
        tenors.push(t);
        hazards.push(lambda);
    }
    HazardCurve::new(tenors, hazards)
}

/// Root of `f` between `lo` and `hi`. `None` without a sign change, or if `f` gives NaN.
fn bisect<F: Fn(f64) -> f64>(
    f: F,
    mut lo: f64,
    mut hi: f64,
    tol: f64,
    max_iter: usize,
) -> Option<f64> {
    let mut flo = f(lo);
    let fhi = f(hi);
    if flo.is_nan() || fhi.is_nan() || flo * fhi > 0.0 {
        return None;
    }
    for _ in 0..max_iter {
        let mid = 0.5 * (lo + hi);
        let fm = f(mid);
        if fm.is_nan() {
            return None;
        }
        if fm.abs() < tol {
            return Some(mid);
        }
        if fm * flo < 0.0 {
            hi = mid;
        } else {
            lo = mid;
            flo = fm;
        }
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
    let dt = 1.0 / count_to_f64(premium_frequency);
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
    let n = (tenor / dt).ceil().max(1.0);
    let step = tenor / n;
    let mut pv = 0.0;
    let mut t = step * 0.5;
    for _ in step_numbers(n) {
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
    let n = (tenor / dt).round().max(1.0);
    let step = tenor / n;
    let mut pv = 0.0;
    for i in step_numbers(n) {
        let t_prev = (i - 1.0) * step;
        let t = i * step;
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

/// Default time of each name: infinite if it survives past `max_t`.
///
/// A name without its own entry in `idio` uses the last one. The time is NaN if `idio` is
/// empty or the curve lacks a hazard rate.
pub fn gaussian_copula_default_times(
    names: &[HazardCurve],
    rho: f64,
    market_factor: f64,
    idio: &[f64],
    max_t: f64,
) -> Vec<f64> {
    default_times(names, rho, market_factor, idio, max_t)
        .map(|time| time.unwrap_or(f64::NAN))
        .collect()
}

/// The times of [`gaussian_copula_default_times`], with `None` for missing input.
pub(crate) fn default_times<'a>(
    names: &'a [HazardCurve],
    rho: f64,
    market_factor: f64,
    idio: &'a [f64],
    max_t: f64,
) -> impl Iterator<Item = Option<f64>> + 'a {
    let rho = rho.clamp(-0.99, 0.99);
    let sqrt_r = rho.signum() * rho.abs().sqrt();
    let sqrt_1mr = (1.0 - rho.abs()).sqrt();
    names.iter().enumerate().map(move |(i, curve)| {
        let name_factor = idio.get(i).or(idio.last())?;
        let z = sqrt_r * market_factor + sqrt_1mr * name_factor;
        default_time(curve, 1.0 - norm_cdf(z), max_t)
    })
}

/// When the survival probability falls to `target_survival`: infinite if after `max_t`, and
/// `None` if the curve lacks a hazard rate.
fn default_time(curve: &HazardCurve, target_survival: f64, max_t: f64) -> Option<f64> {
    if target_survival <= curve.try_survival(max_t)? {
        return Some(f64::INFINITY);
    }
    let mut lo = 0.0;
    let mut hi = max_t;
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if curve.try_survival(mid)? > target_survival {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(0.5 * (lo + hi))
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

/// Returns (protection leg PV, premium leg annuity) for the `n_th` default.
///
/// Both are NaN if a curve lacks a hazard rate.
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
    let normal = rand_distr::StandardNormal;
    let curves: Vec<HazardCurve> = names.iter().map(|(c, _)| c.clone()).collect();
    let mut prot_sum = 0.0;
    let mut prem_sum = 0.0;
    for _ in 0..n_paths {
        let m: f64 = normal.sample(&mut rng);
        let idio: Vec<f64> = names.iter().map(|_| normal.sample(&mut rng)).collect();
        let times = default_times(&curves, rho, m, &idio, maturity * 5.0);
        let defaults: Option<Vec<(f64, f64)>> = times
            .zip(names)
            .map(|(time, &(_, notional))| Some((time?, notional)))
            .collect();
        let Some(mut defaults) = defaults else {
            return (f64::NAN, f64::NAN);
        };
        defaults.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (tau_n, notional_n) = n_th
            .checked_sub(1)
            .and_then(|i| defaults.get(i).copied())
            .unwrap_or((f64::INFINITY, 0.0));
        if tau_n < maturity {
            prot_sum += (1.0 - recovery) * notional_n * discount(tau_n);
        }
        // Quarterly premium schedule up to min(tau_n, maturity) with accrual-on-default
        let dt = 0.25;
        let n_steps = (maturity / dt).ceil().max(1.0);
        let step = maturity / n_steps;
        let mut prem_path = 0.0;
        for k in step_numbers(n_steps) {
            let t_prev = (k - 1.0) * step;
            let t_curr = k * step;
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
    let paths = count_to_f64(n_paths);
    (prot_sum / paths, prem_sum / paths)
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
    fn bootstrap_rejects_nan() {
        let failed_tenor =
            |quotes: &[(f64, f64)], rate: fn(f64) -> f64| match bootstrap_hazard_from_cds(
                quotes, rate, 0.40, 4,
            ) {
                Err(CreditError::BootstrapFailed(tenor)) => tenor,
                other => panic!("expected a failed bootstrap, got {other:?}"),
            };
        let nan_after_three_years = |t: f64| if t > 3.0 { f64::NAN } else { 0.02 };
        let quotes = [(1.0, 0.01), (5.0, 0.01)];
        assert_eq!(failed_tenor(&quotes, nan_after_three_years), 5.0);
        assert_eq!(failed_tenor(&quotes, |_| f64::NAN), 1.0);
        assert_eq!(failed_tenor(&[(1.0, 0.01), (5.0, f64::NAN)], |_| 0.02), 5.0);
        assert!(failed_tenor(&[(f64::NAN, 0.01)], |_| 0.02).is_nan());
        assert!(bootstrap_hazard_from_cds(&quotes, |_| 0.02, f64::NAN, 4).is_err());
    }

    #[test]
    fn bisect_rejects_nan_inside_the_bracket() {
        let f = |x: f64| {
            if x < 0.3 {
                -1.0
            } else if x < 0.9 {
                f64::NAN
            } else {
                1.0
            }
        };
        assert_eq!(bisect(f, 0.0, 1.0, 1e-10, 200), None);
    }

    #[test]
    fn missing_hazard_is_nan() {
        let curve = HazardCurve {
            tenors: vec![1.0, 2.0],
            hazards: vec![0.01],
        };
        assert!(curve.survival(0.5) < 1.0);
        assert!(curve.survival(1.5).is_nan());
        assert!(curve.survival(3.0).is_nan());
        let empty = HazardCurve {
            tenors: vec![1.0],
            hazards: vec![],
        };
        assert!(empty.survival(3.0).is_nan());
    }

    /// The missing rate must not turn into an ordinary-looking price.
    #[test]
    fn prices_from_a_missing_hazard_are_nan() {
        let curve = HazardCurve {
            tenors: vec![1.0, 2.0],
            hazards: vec![0.01],
        };
        let discount = |t: f64| (-0.02 * t).exp();
        let is_nan = |(prot, prem): (f64, f64)| prot.is_nan() && prem.is_nan();
        let names = [curve.clone()];
        let tranche = cdo::cdo_tranche_pv(
            &names,
            &[1.0],
            0.3,
            0.0,
            1.0,
            5.0,
            discount,
            0.4,
            4,
            100,
            42,
        );
        let lhp = cdo::cdo_tranche_pv_lhp(&curve, 0.3, 0.0, 0.1, 5.0, discount, 0.4, 4);
        let nth = nth_to_default_mc(&[(curve.clone(), 1.0)], 0.3, 1, 5.0, discount, 0.4, 100, 42);
        assert!(is_nan(tranche) && is_nan(lhp) && is_nan(nth));
        assert!(cds_pv(&curve, |_| 0.02, 0.01, 5.0, 0.4, 4).is_nan());
        assert!(gaussian_copula_default_times(&names, 0.5, 0.0, &[0.0], 20.0)[0].is_nan());
    }

    #[test]
    fn default_times_without_factors_are_nan() {
        let h = HazardCurve::new(vec![5.0], vec![0.05]).unwrap();
        let times = gaussian_copula_default_times(&[h], 0.5, 0.0, &[], 20.0);
        assert_eq!(times.len(), 1);
        assert!(times[0].is_nan());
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
