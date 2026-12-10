//! Bootstrapping: OIS curves and deposit+swap curves.
//!
//! Credit hazard curves and CDS bootstrapping live canonically in `quant-credit`.

use crate::{bootstrap_par_swap, CurveError, ZeroCurve};

/// Bootstrap a zero curve from OIS swap rates.
pub fn bootstrap_ois(swap_tenors: &[f64], ois_rates: &[f64]) -> Result<ZeroCurve, CurveError> {
    bootstrap_par_swap(swap_tenors, ois_rates)
}

/// Bootstrap a RUB RUONIA OIS discount curve (`rate:RUB:RUONIA_OIS`) from market
/// OIS quotes `(tenor_years, par_rate_decimal)`:
/// - Tenors `<= 1.0` year settle as single-payment OIS (`DF(t) = 1 / (1 + r * t)`).
/// - Tenors `> 1.0` year strip periodic payments at `pay_freq_per_year` (e.g. 1 = annual
///   or 4 = quarterly) using log-linear DF interpolation for intermediate dates.
pub fn bootstrap_ruonia_ois(
    quotes: &[(f64, f64)],
    pay_freq_per_year: u32,
) -> Result<ZeroCurve, CurveError> {
    if quotes.is_empty() {
        return Err(CurveError::Empty);
    }
    let mut sorted: Vec<(f64, f64)> = quotes.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut tenors: Vec<f64> = Vec::with_capacity(sorted.len());
    let mut dfs: Vec<f64> = Vec::with_capacity(sorted.len());
    let step = 1.0 / (pay_freq_per_year.max(1) as f64);

    let interp_df = |ts: &[f64], ds: &[f64], t: f64| -> f64 {
        if t <= 0.0 {
            return 1.0;
        }
        if ts.is_empty() {
            return 1.0;
        }
        if t <= ts[0] {
            let z0 = -ds[0].ln() / ts[0];
            return (-z0 * t).exp();
        }
        let last = ts.len() - 1;
        if t >= ts[last] {
            let zl = -ds[last].ln() / ts[last];
            return (-zl * t).exp();
        }
        let i = ts.partition_point(|x| *x < t);
        let (t0, t1) = (ts[i - 1], ts[i]);
        let (ln0, ln1) = (ds[i - 1].ln(), ds[i].ln());
        let w = (t - t0) / (t1 - t0);
        (ln0 + w * (ln1 - ln0)).exp()
    };

    for (t, r) in sorted {
        if t <= 0.0 || !r.is_finite() {
            return Err(CurveError::PillarMismatch(
                "RUONIA OIS tenor must be positive and rate finite".into(),
            ));
        }
        let df_t = if t <= 1.0 + 1e-9 {
            1.0 / (1.0 + r * t)
        } else {
            let mut annuity_prior = 0.0;
            let mut cur = step;
            while cur < t - 1e-9 {
                annuity_prior += step * interp_df(&tenors, &dfs, cur);
                cur += step;
            }
            let last_tau = (t - (cur - step)).max(1e-6);
            let num = 1.0 - r * annuity_prior;
            let den = 1.0 + r * last_tau;
            if num <= 0.0 || den <= 0.0 {
                return Err(CurveError::PillarMismatch(format!(
                    "non-positive discount factor at tenor {t}"
                )));
            }
            num / den
        };
        tenors.push(t);
        dfs.push(df_t);
    }

    let zeros: Vec<f64> = tenors
        .iter()
        .zip(&dfs)
        .map(|(t, df)| -df.ln() / t)
        .collect();
    ZeroCurve::new(tenors, zeros)
}

/// Bootstrap a zero curve from deposit rates (short end) and swap
/// rates (long end). Deposit rates are converted to zero rates
/// via `z = -ln(1 + r * t) / t`.
pub fn bootstrap_deposit_swap(
    deposit_tenors: &[f64],
    deposit_rates: &[f64],
    swap_tenors: &[f64],
    swap_rates: &[f64],
) -> Result<ZeroCurve, CurveError> {
    if deposit_tenors.len() != deposit_rates.len() {
        return Err(CurveError::PillarMismatch(format!(
            "{} deposit tenors vs {} deposit rates",
            deposit_tenors.len(),
            deposit_rates.len()
        )));
    }
    if swap_tenors.len() != swap_rates.len() {
        return Err(CurveError::PillarMismatch(format!(
            "{} swap tenors vs {} swap rates",
            swap_tenors.len(),
            swap_rates.len()
        )));
    }
    let mut all_tenors: Vec<f64> = Vec::new();
    let mut all_zeros: Vec<f64> = Vec::new();

    for i in 0..deposit_tenors.len() {
        let t = deposit_tenors[i];
        let r = deposit_rates[i];
        if t <= 0.0 {
            return Err(CurveError::PillarMismatch(
                "deposit tenor must be positive".into(),
            ));
        }
        let df = 1.0 / (1.0 + r * t);
        let z = -df.ln() / t;
        all_tenors.push(t);
        all_zeros.push(z);
    }

    for (i, &swap_t) in swap_tenors.iter().enumerate() {
        let par = swap_rates[i];
        let mut annuity = 0.0;
        let mut prev_t = 0.0;

        for j in 0..all_tenors.len() {
            if all_tenors[j] >= swap_t {
                break;
            }
            let tau = all_tenors[j] - prev_t;
            let df = (-all_zeros[j] * all_tenors[j]).exp();
            annuity += tau * df;
            prev_t = all_tenors[j];
        }

        let tau_i = swap_t - prev_t;
        let df_i = (1.0 - par * annuity) / (1.0 + par * tau_i);
        if df_i <= 0.0 {
            return Err(CurveError::PillarMismatch(format!(
                "bootstrap produced non-positive DF at tenor {swap_t}"
            )));
        }
        let z_i = -df_i.ln() / swap_t;
        all_tenors.push(swap_t);
        all_zeros.push(z_i);
    }

    ZeroCurve::new(all_tenors, all_zeros)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Curve;

    #[test]
    fn ois_bootstrap_replays_flat_rate() {
        let tenors = vec![1.0, 2.0, 5.0, 10.0];
        let rates = vec![0.04, 0.04, 0.04, 0.04];
        let z = bootstrap_ois(&tenors, &rates).unwrap();
        for &t in &tenors {
            let r = z.zero_rate(t);
            assert!(r > 0.035 && r < 0.045, "OIS zero {r} at {t}y out of band");
        }
    }

    #[test]
    fn deposit_swap_bootstrap_short_end_matches_deposit() {
        let dep_t = vec![0.25, 0.5];
        let dep_r = vec![0.03, 0.032];
        let swp_t = vec![1.0, 2.0, 5.0];
        let swp_r = vec![0.035, 0.037, 0.04];
        let z = bootstrap_deposit_swap(&dep_t, &dep_r, &swp_t, &swp_r).unwrap();

        for i in 0..dep_t.len() {
            let t = dep_t[i];
            let r = dep_r[i];
            let expected_df = 1.0 / (1.0 + r * t);
            let actual_df = z.discount_factor(t);
            assert!(
                (actual_df - expected_df).abs() < 1e-10,
                "deposit DF mismatch at {t}y: expected={expected_df}, actual={actual_df}"
            );
        }
    }

    #[test]
    fn deposit_swap_bootstrap_swap_par_round_trip() {
        let dep_t = vec![0.25, 0.5];
        let dep_r = vec![0.03, 0.032];
        let swp_t = vec![1.0, 2.0, 5.0];
        let swp_r = vec![0.035, 0.037, 0.04];
        let z = bootstrap_deposit_swap(&dep_t, &dep_r, &swp_t, &swp_r).unwrap();

        for (i, &t) in swp_t.iter().enumerate() {
            let par = swp_r[i];
            let mut annuity = 0.0;
            let mut prev_t = 0.0;
            for j in 0..dep_t.len() {
                if dep_t[j] >= t {
                    break;
                }
                let tau = dep_t[j] - prev_t;
                annuity += tau * z.discount_factor(dep_t[j]);
                prev_t = dep_t[j];
            }
            let mut swap_prev = prev_t;
            for j in 0..i {
                let tau = swp_t[j] - swap_prev;
                annuity += tau * z.discount_factor(swp_t[j]);
                swap_prev = swp_t[j];
            }
            let tau_i = t - swap_prev;
            annuity += tau_i * z.discount_factor(t);
            let pv = par * annuity - (1.0 - z.discount_factor(t));
            assert!(pv.abs() < 1e-8, "swap PV not zero at {t}y: pv={pv}");
        }
    }
}
