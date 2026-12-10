//! Forward price and term-structure GBM helpers for STRP Phoenix MC.

use chrono::{Duration, NaiveDate};
use quant_curves::RateCurveForStrp;
use quant_surfaces::VolSurfaceForStrp;
use serde::{Deserialize, Serialize};

use crate::cholesky::{apply_cholesky, cholesky_decompose};
use crate::{box_muller, next_u01, McError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscreteDividend {
    pub ex_date: NaiveDate,
    pub pay_date: NaiveDate,
    pub net_amount: f64,
    pub gross_amount: f64,
    pub withholding_rate: f64,
    pub confidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetGbmParams {
    #[serde(default)]
    pub ticker: Option<String>,
    pub spot: f64,
    pub initial_price: f64,
    pub vol_surface: VolSurfaceForStrp,
    pub discount_curve: RateCurveForStrp,
    pub repo_curve: RateCurveForStrp,
    #[serde(default)]
    pub dividends: Vec<DiscreteDividend>,
    pub pricing_date: NaiveDate,
    pub barrier_moneyness_for_vol: f64,
}

/// Dividend-adjusted forward for carry and smile moneyness.
pub fn compute_forward(
    spot: f64,
    t_years: f64,
    discount_curve: &RateCurveForStrp,
    repo_curve: &RateCurveForStrp,
    dividends: &[DiscreteDividend],
    pricing_date: NaiveDate,
) -> f64 {
    let t_date = pricing_date + Duration::days((t_years * 365.25) as i64);
    let pv_divs: f64 = dividends
        .iter()
        .filter(|d| d.ex_date <= t_date && d.ex_date >= pricing_date)
        .filter(|d| {
            matches!(
                d.confidence.as_str(),
                "CONFIRMED" | "ESTIMATED" | "PROJECTED" | "PAID"
            )
        })
        .map(|d| {
            let t_ex = (d.ex_date - pricing_date).num_days() as f64 / 365.25;
            d.net_amount * discount_curve.discount_factor(t_ex)
        })
        .sum();

    let net_spot = (spot - pv_divs).max(0.0);
    let r = discount_curve.zero_rate(t_years);
    let b = repo_curve.zero_rate(t_years);
    net_spot * ((r - b) * t_years).exp()
}

pub fn gbm_drift_at(
    t: f64,
    discount_curve: &RateCurveForStrp,
    repo_curve: &RateCurveForStrp,
) -> f64 {
    discount_curve.zero_rate(t) - repo_curve.zero_rate(t)
}

/// Correlated GBM paths stepped on observation dates with term-structure vol/rates.
pub fn correlated_gbm_paths_obs(
    assets: &[AssetGbmParams],
    corr: &[Vec<f64>],
    observation_times: &[f64],
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<Vec<f64>>>, McError> {
    if n_paths == 0 {
        return Err(McError::ZeroPaths);
    }
    if observation_times.is_empty() {
        return Err(McError::ZeroSteps);
    }
    let n_assets = assets.len();
    if n_assets == 0 {
        return Err(McError::ZeroPaths);
    }

    let l = cholesky_decompose(corr).map_err(|_| McError::ZeroSteps)?;
    let steps = observation_times.len();
    let mut rng_state = seed | 1;

    let mut all_paths: Vec<Vec<Vec<f64>>> = Vec::with_capacity(n_paths);
    for _ in 0..n_paths {
        let mut asset_paths: Vec<Vec<f64>> = assets
            .iter()
            .map(|a| vec![a.spot; steps + 1])
            .collect();

        let mut t_prev = 0.0f64;
        for (step, &t) in observation_times.iter().enumerate() {
            let dt = t - t_prev;
            if dt <= 0.0 {
                t_prev = t;
                continue;
            }
            let t_mid = 0.5 * (t_prev + t);
            let sqrt_dt = dt.sqrt();

            let vols: Vec<f64> = assets
                .iter()
                .map(|a| {
                    let fwd_t = compute_forward(
                        a.spot,
                        t_mid,
                        &a.discount_curve,
                        &a.repo_curve,
                        &a.dividends,
                        a.pricing_date,
                    );
                    let barrier_strike = a.initial_price * a.barrier_moneyness_for_vol;
                    let moneyness = if fwd_t > 0.0 {
                        barrier_strike / fwd_t
                    } else {
                        a.barrier_moneyness_for_vol
                    };
                    a.vol_surface
                        .vol_at_moneyness(moneyness, t_mid, fwd_t.max(1e-12))
                })
                .collect();
            let drifts: Vec<f64> = assets
                .iter()
                .map(|a| gbm_drift_at(t_mid, &a.discount_curve, &a.repo_curve))
                .collect();

            let mut z_indep = Vec::with_capacity(n_assets);
            for _ in 0..n_assets {
                let u1 = next_u01(&mut rng_state);
                let u2 = next_u01(&mut rng_state);
                let (z, _) = box_muller(u1, u2);
                z_indep.push(z);
            }
            let z_corr = apply_cholesky(&l, &z_indep);

            for (i, asset) in assets.iter().enumerate() {
                let prev = asset_paths[i][step];
                let drift = (drifts[i] - 0.5 * vols[i] * vols[i]) * dt;
                let diff = vols[i] * sqrt_dt * z_corr[i];
                let mut next = prev * (drift + diff).exp();

                let t_prev_date =
                    asset.pricing_date + Duration::days((t_prev * 365.25) as i64);
                let t_date = asset.pricing_date + Duration::days((t * 365.25) as i64);
                let div_sum: f64 = asset
                    .dividends
                    .iter()
                    .filter(|d| d.ex_date > t_prev_date && d.ex_date <= t_date)
                    .map(|d| d.net_amount)
                    .sum();
                next = (next - div_sum).max(0.0);
                asset_paths[i][step + 1] = next;
            }
            t_prev = t;
        }
        all_paths.push(asset_paths);
    }
    Ok(all_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::RateCurveForStrp;
use quant_surfaces::VolSurfaceForStrp;

    #[test]
    fn forward_reduces_with_dividend_pv() {
        let disc = RateCurveForStrp::flat(0.05);
        let repo = RateCurveForStrp::flat(0.01);
        let pricing_date = NaiveDate::from_ymd_opt(2025, 6, 16).unwrap();
        let divs = vec![DiscreteDividend {
            ex_date: NaiveDate::from_ymd_opt(2025, 9, 15).unwrap(),
            pay_date: NaiveDate::from_ymd_opt(2025, 9, 19).unwrap(),
            net_amount: 30.0,
            gross_amount: 34.0,
            withholding_rate: 0.15,
            confidence: "CONFIRMED".into(),
        }];
        let f_no_div = compute_forward(300.0, 1.0, &disc, &repo, &[], pricing_date);
        let f_div = compute_forward(300.0, 1.0, &disc, &repo, &divs, pricing_date);
        assert!(f_div < f_no_div);
    }

    #[test]
    fn repo_spread_reduces_forward_vs_r_only() {
        let disc = RateCurveForStrp::flat(0.05);
        let no_repo = RateCurveForStrp::flat(0.0);
        let with_repo = RateCurveForStrp::flat(0.02);
        let pricing_date = NaiveDate::from_ymd_opt(2025, 6, 16).unwrap();
        let f_no_repo = compute_forward(100.0, 1.0, &disc, &no_repo, &[], pricing_date);
        let f_with_repo = compute_forward(100.0, 1.0, &disc, &with_repo, &[], pricing_date);
        assert!(
            f_with_repo < f_no_repo,
            "repo borrow should reduce forward: {f_with_repo} vs {f_no_repo}"
        );
        let drift_no_repo = gbm_drift_at(0.5, &disc, &no_repo);
        let drift_repo = gbm_drift_at(0.5, &disc, &with_repo);
        assert!(drift_repo < drift_no_repo);
    }

    #[test]
    fn obs_paths_have_correct_shape() {
        let pricing_date = NaiveDate::from_ymd_opt(2025, 6, 16).unwrap();
        let asset = AssetGbmParams {
            ticker: Some("SBER".into()),
            spot: 316.0,
            initial_price: 310.0,
            vol_surface: VolSurfaceForStrp::flat(0.25),
            discount_curve: RateCurveForStrp::flat(0.15),
            repo_curve: RateCurveForStrp::flat(0.005),
            dividends: vec![],
            pricing_date,
            barrier_moneyness_for_vol: 0.9,
        };
        let obs = vec![0.25, 0.5, 1.0];
        let paths =
            correlated_gbm_paths_obs(&[asset], &[vec![1.0]], &obs, 100, 42).unwrap();
        assert_eq!(paths.len(), 100);
        assert_eq!(paths[0][0].len(), 4);
    }
}
