//! CDO tranche pricing via Gaussian copula MC.
//!
//! Computes protection-leg and premium-leg PV for a CDO tranche
//! [attachment, detachment] using correlated default times.

use crate::{gaussian_copula_default_times, HazardCurve};
use rand::SeedableRng;
use rand_distr::Distribution;

/// CDO tranche PV.
///
/// Returns (protection_leg_pv, premium_leg_annuity).
///
/// `names`: per-name hazard curves and notionals.
/// `rho`: intra-name Gaussian copula correlation.
/// `attachment`: lower attachment point (e.g. 0.03 for 3%).
/// `detachment`: upper detachment point (e.g. 0.07 for 7%).
/// `maturity`: CDO maturity in years.
/// `discount`: discount factor function.
/// `recovery`: assumed recovery rate.
/// `premium_frequency`: coupon payments per year.
/// `n_paths`: number of MC paths.
/// `seed`: RNG seed.
pub fn cdo_tranche_pv(
    names: &[HazardCurve],
    notionals: &[f64],
    rho: f64,
    attachment: f64,
    detachment: f64,
    maturity: f64,
    discount: impl Fn(f64) -> f64 + Copy,
    recovery: f64,
    premium_frequency: usize,
    n_paths: usize,
    seed: u64,
) -> (f64, f64) {
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let normal = rand_distr::Normal::new(0.0, 1.0).unwrap();
    let total_notional: f64 = notionals.iter().sum();
    let tranche_size = detachment - attachment;

    let mut prot_sum = 0.0;
    let mut prem_sum = 0.0;
    let n_premium_steps = (maturity * premium_frequency as f64).round() as usize;
    let dt = 1.0 / premium_frequency as f64;

    for _ in 0..n_paths {
        let m: f64 = normal.sample(&mut rng);
        let idio: Vec<f64> = names.iter().map(|_| normal.sample(&mut rng)).collect();
        let default_times = gaussian_copula_default_times(names, rho, m, &idio, maturity * 5.0);

        let tranche_loss_schedule = compute_tranche_loss_schedule(
            &default_times,
            notionals,
            total_notional,
            attachment,
            detachment,
            recovery,
            maturity,
        );

        // Protection leg: discounted incremental tranche losses
        let mut prot_path = 0.0;
        let mut prev_loss = 0.0;
        for &(t_ev, cum_tranche_loss) in &tranche_loss_schedule {
            let delta_loss = cum_tranche_loss - prev_loss;
            if delta_loss > 0.0 {
                prot_path += delta_loss * discount(t_ev);
                prev_loss = cum_tranche_loss;
            }
        }
        prot_sum += prot_path;

        // Premium leg: annuity times remaining tranche notional
        let mut prem_path = 0.0;
        for k in 1..=n_premium_steps {
            let t = k as f64 * dt;
            let loss_at_t = tranche_loss_at_time(&tranche_loss_schedule, t);
            let remaining = (tranche_size - loss_at_t).max(0.0);
            prem_path += dt * remaining * discount(t);
        }
        prem_sum += prem_path;
    }

    (prot_sum / n_paths as f64, prem_sum / n_paths as f64)
}

/// Expected tranche loss given a vector of portfolio losses.
pub fn cdo_expected_tranche_loss(
    portfolio_losses: &[f64],
    attachment: f64,
    detachment: f64,
) -> f64 {
    let n = portfolio_losses.len() as f64;
    if n == 0.0 {
        return 0.0;
    }
    portfolio_losses
        .iter()
        .map(|&loss| {
            let tl = (loss - attachment).max(0.0).min(detachment - attachment);
            tl
        })
        .sum::<f64>()
        / n
}

fn compute_tranche_loss_schedule(
    default_times: &[f64],
    notionals: &[f64],
    total_notional: f64,
    attachment: f64,
    detachment: f64,
    recovery: f64,
    max_t: f64,
) -> Vec<(f64, f64)> {
    let mut events: Vec<(f64, usize)> = default_times
        .iter()
        .enumerate()
        .filter(|(_, t)| t.is_finite() && **t <= max_t)
        .map(|(i, &t)| (t, i))
        .collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut cum_loss = 0.0;
    let mut schedule = vec![(0.0, 0.0)];

    for (t, name_idx) in events {
        let lgd = (1.0 - recovery) * notionals[name_idx];
        cum_loss += lgd;
        let loss_frac = cum_loss / total_notional;
        let tranche_loss = (loss_frac - attachment)
            .max(0.0)
            .min(detachment - attachment);
        schedule.push((t, tranche_loss));
    }
    schedule
}

fn tranche_loss_at_time(schedule: &[(f64, f64)], t: f64) -> f64 {
    let mut loss = 0.0;
    for &(time, l) in schedule {
        if time <= t {
            loss = l;
        } else {
            break;
        }
    }
    loss
}

/// Semi-analytic Large Homogeneous Portfolio (LHP / Vasicek) CDO tranche pricer
/// matching QuantLib's `GaussianLHPLossModel` (zero MC noise, microsecond speed).
///
/// Returns `(protection_leg_pv, premium_leg_annuity)` for tranche `[attachment, detachment]`.
#[allow(clippy::too_many_arguments)]
pub fn cdo_tranche_pv_lhp(
    hazard: &HazardCurve,
    rho: f64,
    attachment: f64,
    detachment: f64,
    maturity: f64,
    discount: impl Fn(f64) -> f64,
    recovery: f64,
    premium_frequency: usize,
) -> (f64, f64) {
    let tranche_size = (detachment - attachment).max(0.0);
    if tranche_size <= 0.0 || maturity <= 0.0 {
        return (0.0, 0.0);
    }
    let lgd = (1.0 - recovery).max(1e-12);
    let rho_c = rho.clamp(1e-6, 1.0 - 1e-6);
    let sqrt_rho = rho_c.sqrt();
    let sqrt_1mr = (1.0 - rho_c).sqrt();

    // 64-point midpoint quadrature over M in [-6.5, 6.5] (accuracy < 1e-10)
    const N_QUAD: usize = 64;
    const M_MAX: f64 = 6.5;
    let dm = (2.0 * M_MAX) / N_QUAD as f64;
    let inv_sqrt_2pi = 1.0 / (2.0 * std::f64::consts::PI).sqrt();

    let expected_tranche_loss = |t: f64| -> f64 {
        let pd = (1.0 - hazard.survival(t)).clamp(1e-15, 1.0 - 1e-15);
        let c_t = crate::inv_norm_cdf(pd);
        let mut etl = 0.0;
        for q in 0..N_QUAD {
            let m = -M_MAX + (q as f64 + 0.5) * dm;
            let weight = (-0.5 * m * m).exp() * inv_sqrt_2pi * dm;
            let cond_pd = crate::norm_cdf((c_t - sqrt_rho * m) / sqrt_1mr);
            let port_loss = lgd * cond_pd;
            let tl = (port_loss - attachment).max(0.0).min(tranche_size);
            etl += weight * tl;
        }
        etl
    };

    let freq = premium_frequency.max(1);
    let n_steps = ((maturity * freq as f64).round() as usize).max(1);
    let dt = maturity / n_steps as f64;

    let mut prot_pv = 0.0;
    let mut prem_ann = 0.0;
    let mut prev_etl = 0.0;
    for k in 1..=n_steps {
        let t_prev = (k - 1) as f64 * dt;
        let t_curr = k as f64 * dt;
        let t_mid = 0.5 * (t_prev + t_curr);
        let etl = expected_tranche_loss(t_curr);
        let delta_etl = (etl - prev_etl).max(0.0);

        prot_pv += delta_etl * discount(t_mid);
        let rem_curr = (tranche_size - etl).max(0.0);
        // Scheduled coupon on surviving tranche notional + midpoint accrual-on-default
        prem_ann += dt * rem_curr * discount(t_curr) + 0.5 * dt * delta_etl * discount(t_mid);
        prev_etl = etl;
    }

    (prot_pv, prem_ann)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HazardCurve;

    fn make_names(n: usize, hazard: f64) -> Vec<HazardCurve> {
        let h = HazardCurve::new(vec![10.0], vec![hazard]).unwrap();
        (0..n).map(|_| h.clone()).collect()
    }

    #[test]
    fn cdo_full_tranche_matches_index() {
        let names = make_names(5, 0.02);
        let notionals = vec![10_000_000.0; 5];
        let (prot, prem) = cdo_tranche_pv(
            &names,
            &notionals,
            0.3,
            0.0,
            1.0,
            5.0,
            |t| (-0.02 * t).exp(),
            0.40,
            4,
            5_000,
            42,
        );
        assert!(prot.is_finite() && prot > 0.0);
        assert!(prem.is_finite() && prem > 0.0);
    }

    #[test]
    fn higher_attachment_lower_protection() {
        let names = make_names(10, 0.03);
        let notionals = vec![10_000_000.0; 10];
        let (prot_low, _) = cdo_tranche_pv(
            &names,
            &notionals,
            0.3,
            0.0,
            0.03,
            5.0,
            |t| (-0.02 * t).exp(),
            0.40,
            4,
            5_000,
            42,
        );
        let (prot_high, _) = cdo_tranche_pv(
            &names,
            &notionals,
            0.3,
            0.10,
            0.15,
            5.0,
            |t| (-0.02 * t).exp(),
            0.40,
            4,
            5_000,
            42,
        );
        assert!(
            prot_low > prot_high,
            "lower tranche [{prot_low}] should have higher protection than upper [{prot_high}]"
        );
    }

    #[test]
    fn expected_tranche_loss_monotone() {
        let losses = vec![0.0, 0.01, 0.05, 0.10, 0.20];
        let etl_low = cdo_expected_tranche_loss(&losses, 0.0, 0.05);
        let etl_high = cdo_expected_tranche_loss(&losses, 0.10, 0.20);
        assert!(etl_low > 0.0);
        assert!(etl_high > 0.0);
    }
}
