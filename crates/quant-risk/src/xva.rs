//! Monte Carlo XVA (CVA, DVA, FCA, FBA, FVA) and Counterparty Credit Exposure
//! (`EE`, `ENE`, `EPE`, `Effective EPE`, `PFE`) engine on top of `quant-mc` + `quant-credit`.
//!
//! Reference: Gregory (2020), *The xVA Challenge* (4th ed.); Green (2015), *XVA: Credit,
//! Funding and Capital Valuation Adjustments*.

use quant_credit::HazardCurve;
use quant_curves::Curve;
use quant_mc::euler_maruyama::{gbm_paths, GbmPathParams};
use serde::{Deserialize, Serialize};

use crate::RiskError;

/// Credit Support Annex (CSA) bilateral collateralization parameters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CsaConfig {
    /// Uncollateralized threshold for positive exposure (counterparty posts above this).
    pub threshold_pos: f64,
    /// Uncollateralized threshold for negative exposure (we post above this).
    pub threshold_neg: f64,
    /// Minimum transfer amount (collateral calls smaller than `mta` are not transferred).
    pub mta: f64,
    /// Fraction of eligible excess exposure collateralized (`1.0` = full CSA).
    pub collateral_fraction: f64,
}

impl Default for CsaConfig {
    fn default() -> Self {
        Self {
            threshold_pos: 0.0,
            threshold_neg: 0.0,
            mta: 0.0,
            collateral_fraction: 1.0,
        }
    }
}

/// Configuration for bilateral CVA / DVA / FVA computation.
#[derive(Debug, Clone)]
pub struct XvaConfig {
    /// Counterparty default intensity curve (for CVA and joint survival).
    pub counterparty_hazard: HazardCurve,
    /// Counterparty recovery rate `R_cpty in [0, 1]` (LGD = `1 - R_cpty`).
    pub recovery_cpty: f64,
    /// Optional own-default hazard curve (for bilateral DVA and joint survival).
    /// If `None`, unilateral CVA is computed (`S_own(t) == 1.0`, `DVA == 0.0`).
    pub own_hazard: Option<HazardCurve>,
    /// Own recovery rate `R_own in [0, 1]`.
    pub recovery_own: f64,
    /// Unsecured funding borrowing spread over OIS (for FCA on positive uncollateralized exposure).
    pub funding_spread_borrow: f64,
    /// Unsecured funding lending spread over OIS (for FBA on negative uncollateralized exposure).
    pub funding_spread_lend: f64,
    /// Confidence level for Potential Future Exposure `PFE` (e.g. `0.975` or `0.95`).
    pub pfe_confidence: f64,
    /// Optional CSA collateral agreement applied per path before exposure aggregation.
    pub csa: Option<CsaConfig>,
}

/// Term-structure counterparty credit exposure profile across `time_grid`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExposureProfile {
    pub time_grid: Vec<f64>,
    /// Expected Positive Exposure `EE(t) = E[E^+(t)]`.
    pub ee: Vec<f64>,
    /// Expected Negative Exposure `ENE(t) = E[E^-(t)]` (reported as a non-negative magnitude).
    pub ene: Vec<f64>,
    /// Potential Future Exposure at `pfe_confidence` quantile of `E^+(t)`.
    pub pfe: Vec<f64>,
    /// Time-weighted average `EE(t)` (Expected Positive Exposure).
    pub epe: f64,
    /// Basel III Effective EPE: time-weighted average of non-decreasing running max `EffectiveEE(t)`.
    pub effective_epe: f64,
    /// Peak `PFE(t)` across all grid dates.
    pub max_pfe: f64,
}

/// Bilateral XVA valuation adjustments and underlying exposure profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XvaResult {
    /// Credit Valuation Adjustment (positive cost magnitude).
    pub cva: f64,
    /// Debit Valuation Adjustment (positive benefit magnitude).
    pub dva: f64,
    /// Funding Cost Adjustment (positive cost magnitude from financing positive exposure).
    pub fca: f64,
    /// Funding Benefit Adjustment (positive benefit magnitude from negative exposure).
    pub fba: f64,
    /// Net Funding Valuation Adjustment (`FCA - FBA`, positive = net cost).
    pub fva: f64,
    /// Net valuation adjustment to add to risk-free MtM (`-CVA + DVA - FVA`).
    pub total_xva: f64,
    pub exposure: ExposureProfile,
}

fn apply_csa_positive(v_pos: f64, csa: Option<CsaConfig>) -> f64 {
    let Some(c) = csa else {
        return v_pos;
    };
    let excess = (v_pos - c.threshold_pos.max(0.0)).max(0.0);
    let posted = if excess >= c.mta.max(0.0) {
        excess * c.collateral_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (v_pos - posted).max(0.0)
}

fn apply_csa_negative(v_neg: f64, csa: Option<CsaConfig>) -> f64 {
    let Some(c) = csa else {
        return v_neg;
    };
    let excess = (v_neg - c.threshold_neg.max(0.0)).max(0.0);
    let posted = if excess >= c.mta.max(0.0) {
        excess * c.collateral_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (v_neg - posted).max(0.0)
}

/// Compute bilateral CVA, DVA, FCA, FBA, FVA, and exposure profiles from a netting set's
/// simulated Monte Carlo MtM paths `mtm_paths[path_idx][time_idx]`.
pub fn compute_xva_from_mtm_paths<C: Curve>(
    time_grid: &[f64],
    mtm_paths: &[Vec<f64>],
    discount_curve: &C,
    cfg: &XvaConfig,
) -> Result<XvaResult, RiskError> {
    if time_grid.len() < 2 {
        return Err(RiskError::BadGrid(
            "time_grid must contain at least 2 points".into(),
        ));
    }
    if mtm_paths.is_empty() {
        return Err(RiskError::Empty);
    }
    if !(0.0..1.0).contains(&cfg.pfe_confidence) {
        return Err(RiskError::BadConfidence(cfg.pfe_confidence));
    }
    let n_times = time_grid.len();
    for path in mtm_paths {
        if path.len() != n_times {
            return Err(RiskError::BadGrid(format!(
                "path length {} != time_grid length {}",
                path.len(),
                n_times
            )));
        }
    }

    let n_paths = mtm_paths.len();
    let mut ee = vec![0.0; n_times];
    let mut ene = vec![0.0; n_times];
    let mut pfe = vec![0.0; n_times];
    let mut pos_slice = vec![0.0; n_paths];

    for t_idx in 0..n_times {
        let mut sum_pos = 0.0;
        let mut sum_neg = 0.0;
        for (p, path) in mtm_paths.iter().enumerate() {
            let v = path[t_idx];
            let ep = apply_csa_positive(v.max(0.0), cfg.csa);
            let en = apply_csa_negative((-v).max(0.0), cfg.csa);
            pos_slice[p] = ep;
            sum_pos += ep;
            sum_neg += en;
        }
        ee[t_idx] = sum_pos / n_paths as f64;
        ene[t_idx] = sum_neg / n_paths as f64;
        pos_slice.sort_by(|a, b| a.total_cmp(b));
        let q_idx = ((cfg.pfe_confidence * n_paths as f64).ceil() as usize)
            .saturating_sub(1)
            .min(n_paths - 1);
        pfe[t_idx] = pos_slice[q_idx];
    }

    // Time-weighted EPE and Basel III Effective EPE.
    let total_t = (time_grid[n_times - 1] - time_grid[0]).max(1e-12);
    let mut epe_acc = 0.0;
    let mut eff_epe_acc = 0.0;
    let mut running_max_ee = ee[0];
    let mut cva = 0.0;
    let mut dva = 0.0;
    let mut fca = 0.0;
    let mut fba = 0.0;

    let lgd_cpty = (1.0 - cfg.recovery_cpty).clamp(0.0, 1.0);
    let lgd_own = (1.0 - cfg.recovery_own).clamp(0.0, 1.0);

    for i in 1..n_times {
        let t0 = time_grid[i - 1];
        let t1 = time_grid[i];
        let dt = (t1 - t0).max(0.0);
        let t_mid = 0.5 * (t0 + t1);

        let ee_mid = 0.5 * (ee[i - 1] + ee[i]);
        let ene_mid = 0.5 * (ene[i - 1] + ene[i]);

        running_max_ee = running_max_ee.max(ee[i]);
        epe_acc += ee_mid * dt;
        eff_epe_acc += running_max_ee * dt;

        let df_mid = discount_curve.discount_factor(t_mid);

        let s_cpty_0 = cfg.counterparty_hazard.survival(t0);
        let s_cpty_1 = cfg.counterparty_hazard.survival(t1);
        let s_cpty_mid = cfg.counterparty_hazard.survival(t_mid);
        let dpd_cpty = (s_cpty_0 - s_cpty_1).max(0.0);

        let (s_own_mid, dpd_own) = if let Some(ref own_hc) = cfg.own_hazard {
            let s0 = own_hc.survival(t0);
            let s1 = own_hc.survival(t1);
            (own_hc.survival(t_mid), (s0 - s1).max(0.0))
        } else {
            (1.0, 0.0)
        };

        cva += lgd_cpty * df_mid * ee_mid * s_own_mid * dpd_cpty;
        dva += lgd_own * df_mid * ene_mid * s_cpty_mid * dpd_own;

        let s_joint = s_cpty_mid * s_own_mid;
        fca += cfg.funding_spread_borrow * dt * df_mid * ee_mid * s_joint;
        fba += cfg.funding_spread_lend * dt * df_mid * ene_mid * s_joint;
    }

    let fva = fca - fba;
    let total_xva = -cva + dva - fva;
    let max_pfe = pfe.iter().copied().fold(0.0_f64, f64::max);

    Ok(XvaResult {
        cva,
        dva,
        fca,
        fba,
        fva,
        total_xva,
        exposure: ExposureProfile {
            time_grid: time_grid.to_vec(),
            ee,
            ene,
            pfe,
            epe: epe_acc / total_t,
            effective_epe: eff_epe_acc / total_t,
            max_pfe,
        },
    })
}

/// End-to-end Monte Carlo XVA calculator for a linear forward contract (`long_sign * notional * (S_t - K * DF(t, T))`)
/// simulated with `quant-mc`'s `gbm_paths` and discounted by `discount_curve`.
#[allow(clippy::too_many_arguments)]
pub fn compute_forward_xva_mc<C: Curve>(
    is_long: bool,
    notional: f64,
    spot: f64,
    strike: f64,
    r: f64,
    sigma: f64,
    maturity: f64,
    n_steps: usize,
    n_paths: usize,
    seed: u64,
    discount_curve: &C,
    cfg: &XvaConfig,
) -> Result<XvaResult, RiskError> {
    if n_steps == 0 || maturity <= 0.0 {
        return Err(RiskError::BadGrid(
            "n_steps > 0 and maturity > 0 required".into(),
        ));
    }
    let dt = maturity / n_steps as f64;
    let time_grid: Vec<f64> = (0..=n_steps).map(|i| i as f64 * dt).collect();
    let paths = gbm_paths(
        GbmPathParams {
            s0: spot,
            drift: r,
            vol: sigma,
            steps: n_steps,
            maturity,
        },
        n_paths,
        seed,
    )
    .map_err(|e| RiskError::BadGrid(e.to_string()))?;

    let sign = if is_long { 1.0 } else { -1.0 };
    let mtm_paths: Vec<Vec<f64>> = paths
        .into_iter()
        .map(|s_path| {
            s_path
                .into_iter()
                .enumerate()
                .map(|(i, s_t)| {
                    let rem = (maturity - time_grid[i]).max(0.0);
                    let pv_fwd = s_t - strike * (-r * rem).exp();
                    sign * notional * pv_fwd
                })
                .collect()
        })
        .collect();

    compute_xva_from_mtm_paths(&time_grid, &mtm_paths, discount_curve, cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::FlatCurve;

    fn flat_hazard(lambda: f64) -> HazardCurve {
        HazardCurve::new(vec![1.0, 5.0, 10.0], vec![lambda, lambda, lambda]).unwrap()
    }

    #[test]
    fn bilateral_xva_symmetry_and_csa_collateral_reduction() {
        let disc = FlatCurve::new(0.04);
        let hc = flat_hazard(0.02);
        let cfg = XvaConfig {
            counterparty_hazard: hc.clone(),
            recovery_cpty: 0.40,
            own_hazard: Some(hc.clone()),
            recovery_own: 0.40,
            funding_spread_borrow: 0.005,
            funding_spread_lend: 0.005,
            pfe_confidence: 0.975,
            csa: None,
        };

        let long_res = compute_forward_xva_mc(
            true, 1_000.0, 100.0, 104.08, 0.04, 0.25, 2.0, 24, 4000, 42, &disc, &cfg,
        )
        .unwrap();
        let short_res = compute_forward_xva_mc(
            false, 1_000.0, 100.0, 104.08, 0.04, 0.25, 2.0, 24, 4000, 42, &disc, &cfg,
        )
        .unwrap();

        // Bilateral symmetry: CVA(long) == DVA(short) and FCA(long) == FBA(short) identically on same paths!
        assert!(long_res.cva > 0.0 && long_res.dva > 0.0);
        assert!((long_res.cva - short_res.dva).abs() < 1e-10);
        assert!((long_res.dva - short_res.cva).abs() < 1e-10);
        assert!((long_res.fca - short_res.fba).abs() < 1e-10);
        assert!((long_res.total_xva + short_res.total_xva).abs() < 1e-10);
        assert!(long_res.exposure.max_pfe > long_res.exposure.epe);
        assert!(long_res.exposure.effective_epe >= long_res.exposure.epe);

        // Adding a 90% CSA must reduce CVA and FCA by ~90%.
        let mut cfg_csa = cfg.clone();
        cfg_csa.csa = Some(CsaConfig {
            threshold_pos: 0.0,
            threshold_neg: 0.0,
            mta: 0.0,
            collateral_fraction: 0.90,
        });
        let collat_res = compute_forward_xva_mc(
            true, 1_000.0, 100.0, 104.08, 0.04, 0.25, 2.0, 24, 4000, 42, &disc, &cfg_csa,
        )
        .unwrap();
        assert!(
            (collat_res.cva / long_res.cva - 0.10).abs() < 1e-10,
            "90% CSA should leave 10% residual CVA"
        );
    }

    #[test]
    fn zero_hazard_and_zero_funding_spread_yields_zero_xva() {
        let disc = FlatCurve::new(0.03);
        let cfg = XvaConfig {
            counterparty_hazard: flat_hazard(0.0),
            recovery_cpty: 0.40,
            own_hazard: None,
            recovery_own: 0.40,
            funding_spread_borrow: 0.0,
            funding_spread_lend: 0.0,
            pfe_confidence: 0.95,
            csa: None,
        };
        let res = compute_forward_xva_mc(
            true, 100.0, 100.0, 100.0, 0.03, 0.20, 1.0, 12, 1000, 7, &disc, &cfg,
        )
        .unwrap();
        assert!(res.cva.abs() < 1e-12);
        assert!(res.dva.abs() < 1e-12);
        assert!(res.fva.abs() < 1e-12);
        assert!(res.total_xva.abs() < 1e-12);
    }
}
