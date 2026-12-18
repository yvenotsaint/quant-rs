//! STRP vol surface wrapper: dispatches all supported calibration models.

use serde::{Deserialize, Serialize};

use crate::sabr_shifted::ShiftedSabr;
use crate::{
    local_vol::LocalVolSurface, ParametricSmile, ParametricSmileParams, Sabr, Svi, VolSurface,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum VolSurfaceForStrp {
    Flat { sigma: f64 },
    Parametric(ParametricSmileParams),
    SabrSlices(Vec<SabrSliceForStrp>),
    ShiftedSabrSlices(Vec<ShiftedSabrSliceForStrp>),
    SviSlices(Vec<SviSliceForStrp>),
    Ssvi(SsviSurface),
    LocalVol(LocalVolSurface),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SabrSliceForStrp {
    pub expiry_years: f64,
    pub alpha: f64,
    pub beta: f64,
    pub rho: f64,
    pub nu: f64,
    pub forward: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShiftedSabrSliceForStrp {
    pub expiry_years: f64,
    pub alpha: f64,
    pub beta: f64,
    pub rho: f64,
    pub nu: f64,
    pub shift: f64,
    pub forward: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SviSliceForStrp {
    pub expiry_years: f64,
    pub a: f64,
    pub b: f64,
    pub rho: f64,
    pub m: f64,
    pub sigma: f64,
    pub forward: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SsviSurface {
    pub eta: f64,
    pub lambda: f64,
    pub rho: f64,
    pub forward: f64,
    pub atm_term_structure: Vec<(f64, f64)>,
}

impl VolSurfaceForStrp {
    pub fn flat(sigma: f64) -> Self {
        Self::Flat { sigma }
    }

    /// ATM vol at expiry t (years). Used for GBM initialisation.
    pub fn atm_vol_at(&self, t: f64) -> f64 {
        let t = t.max(1e-4);
        match self {
            Self::Flat { sigma } => *sigma,
            Self::Parametric(p) => p.atm_vol(t),
            Self::SabrSlices(slices) => {
                let (lo_idx, hi_idx) = slice_bounds(slices, t, |s| s.expiry_years);
                let s_lo = &slices[lo_idx];
                let s_hi = &slices[hi_idx];
                let atm_lo = sabr_at_slice(s_lo).lognormal_vol(s_lo.forward);
                let atm_hi = sabr_at_slice(s_hi).lognormal_vol(s_hi.forward);
                variance_interp(
                    atm_lo,
                    s_lo.expiry_years,
                    atm_hi,
                    s_hi.expiry_years,
                    t,
                )
            }
            Self::ShiftedSabrSlices(slices) => {
                let (lo_idx, hi_idx) = slice_bounds(slices, t, |s| s.expiry_years);
                let s_lo = &slices[lo_idx];
                let s_hi = &slices[hi_idx];
                let atm_lo = shifted_sabr_at_slice(s_lo).lognormal_vol(s_lo.forward);
                let atm_hi = shifted_sabr_at_slice(s_hi).lognormal_vol(s_hi.forward);
                variance_interp(
                    atm_lo,
                    s_lo.expiry_years,
                    atm_hi,
                    s_hi.expiry_years,
                    t,
                )
            }
            Self::SviSlices(slices) => {
                let (lo_idx, hi_idx) = slice_bounds(slices, t, |s| s.expiry_years);
                let s_lo = &slices[lo_idx];
                let s_hi = &slices[hi_idx];
                let atm_lo = svi_at_slice(s_lo).implied_vol(s_lo.forward, s_lo.expiry_years);
                let atm_hi = svi_at_slice(s_hi).implied_vol(s_hi.forward, s_hi.expiry_years);
                variance_interp(
                    atm_lo,
                    s_lo.expiry_years,
                    atm_hi,
                    s_hi.expiry_years,
                    t,
                )
            }
            Self::Ssvi(surf) => {
                let theta_t = interp_linear(&surf.atm_term_structure, t);
                (theta_t / t).max(1e-6).sqrt()
            }
            Self::LocalVol(lv) => lv.implied_vol_from_grid(lv.forward, t),
        }
    }

    /// Vol at moneyness K/F (e.g. 0.90 for a 90% barrier).
    pub fn vol_at_moneyness(&self, moneyness: f64, t: f64, forward: f64) -> f64 {
        let t = t.max(1e-4);
        let strike = forward * moneyness.max(1e-12);
        match self {
            Self::Flat { sigma } => *sigma,
            Self::Parametric(p) => {
                let smile = ParametricSmile::new(p.clone(), forward);
                smile.implied_vol(strike, t)
            }
            Self::SabrSlices(slices) => {
                let (lo_idx, hi_idx) = slice_bounds(slices, t, |s| s.expiry_years);
                let s_lo = &slices[lo_idx];
                let s_hi = &slices[hi_idx];
                let v_lo = {
                    let mut s = sabr_at_slice(s_lo);
                    s.forward = forward;
                    s.lognormal_vol(strike)
                };
                let v_hi = {
                    let mut s = sabr_at_slice(s_hi);
                    s.forward = forward;
                    s.lognormal_vol(strike)
                };
                variance_interp(v_lo, s_lo.expiry_years, v_hi, s_hi.expiry_years, t)
            }
            Self::ShiftedSabrSlices(slices) => {
                let (lo_idx, hi_idx) = slice_bounds(slices, t, |s| s.expiry_years);
                let s_lo = &slices[lo_idx];
                let s_hi = &slices[hi_idx];
                let v_lo = {
                    let mut s = shifted_sabr_at_slice(s_lo);
                    s.forward = forward;
                    s.lognormal_vol(strike)
                };
                let v_hi = {
                    let mut s = shifted_sabr_at_slice(s_hi);
                    s.forward = forward;
                    s.lognormal_vol(strike)
                };
                variance_interp(v_lo, s_lo.expiry_years, v_hi, s_hi.expiry_years, t)
            }
            Self::SviSlices(slices) => {
                let (lo_idx, hi_idx) = slice_bounds(slices, t, |s| s.expiry_years);
                let s_lo = &slices[lo_idx];
                let s_hi = &slices[hi_idx];
                let v_lo = {
                    let mut s = svi_at_slice(s_lo);
                    s.forward = forward;
                    s.implied_vol(strike, s_lo.expiry_years)
                };
                let v_hi = {
                    let mut s = svi_at_slice(s_hi);
                    s.forward = forward;
                    s.implied_vol(strike, s_hi.expiry_years)
                };
                variance_interp(v_lo, s_lo.expiry_years, v_hi, s_hi.expiry_years, t)
            }
            Self::Ssvi(surf) => {
                let theta_t = interp_linear(&surf.atm_term_structure, t);
                let phi = surf.eta * theta_t.powf(-surf.lambda);
                let k = moneyness.ln();
                let rho = surf.rho.clamp(-0.9999, 0.9999);
                let pk = phi * k;
                let discriminant = (pk + rho).powi(2) + (1.0 - rho * rho);
                let w = theta_t / 2.0 * (1.0 + rho * pk + discriminant.sqrt());
                (w.max(0.0) / t).sqrt()
            }
            Self::LocalVol(lv) => lv.implied_vol_from_grid(strike, t),
        }
    }
}

fn sabr_at_slice(s: &SabrSliceForStrp) -> Sabr {
    Sabr {
        alpha: s.alpha,
        beta: s.beta,
        rho: s.rho,
        nu: s.nu,
        forward: s.forward,
        expiry: s.expiry_years,
    }
}

fn shifted_sabr_at_slice(s: &ShiftedSabrSliceForStrp) -> ShiftedSabr {
    ShiftedSabr {
        alpha: s.alpha,
        beta: s.beta,
        rho: s.rho,
        nu: s.nu,
        shift: s.shift,
        forward: s.forward,
        expiry: s.expiry_years,
    }
}

fn svi_at_slice(s: &SviSliceForStrp) -> Svi {
    Svi {
        a: s.a,
        b: s.b,
        rho: s.rho,
        m: s.m,
        sigma: s.sigma,
        forward: s.forward,
        expiry: s.expiry_years,
    }
}

fn slice_bounds<T, F: Fn(&T) -> f64>(slices: &[T], t: f64, expiry: F) -> (usize, usize) {
    if slices.is_empty() {
        return (0, 0);
    }
    if slices.len() == 1 {
        return (0, 0);
    }
    let i = slices.partition_point(|s| expiry(s) < t).min(slices.len() - 1);
    let lo = if i == 0 { 0 } else { i - 1 };
    (lo, i.min(slices.len() - 1))
}

fn variance_interp(v_lo: f64, t_lo: f64, v_hi: f64, t_hi: f64, t: f64) -> f64 {
    if (t_hi - t_lo).abs() < 1e-10 {
        return v_lo;
    }
    let var_lo = v_lo * v_lo * t_lo;
    let var_hi = v_hi * v_hi * t_hi;
    let var_t = var_lo + (var_hi - var_lo) * (t - t_lo) / (t_hi - t_lo);
    (var_t / t).max(1e-8).sqrt()
}

fn interp_linear(points: &[(f64, f64)], t: f64) -> f64 {
    if points.is_empty() {
        return 0.0;
    }
    if t <= points[0].0 {
        return points[0].1;
    }
    if let Some(&(last_t, last_v)) = points.last() {
        if t >= last_t {
            return last_v;
        }
    }
    let i = points.partition_point(|(x, _)| *x < t) - 1;
    let (t0, v0) = points[i];
    let (t1, v1) = points[i + 1];
    v0 + (v1 - v0) * (t - t0) / (t1 - t0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sabr_slices() -> Vec<SabrSliceForStrp> {
        vec![
            SabrSliceForStrp {
                expiry_years: 0.5,
                alpha: 0.21,
                beta: 0.5,
                rho: -0.3,
                nu: 0.4,
                forward: 316.35,
            },
            SabrSliceForStrp {
                expiry_years: 1.0,
                alpha: 0.19,
                beta: 0.5,
                rho: -0.3,
                nu: 0.4,
                forward: 316.35,
            },
        ]
    }

    #[test]
    fn flat_surface_constant() {
        let s = VolSurfaceForStrp::flat(0.25);
        assert!((s.atm_vol_at(1.0) - 0.25).abs() < 1e-12);
        assert!((s.vol_at_moneyness(0.9, 1.0, 100.0) - 0.25).abs() < 1e-12);
    }

    #[test]
    fn sabr_barrier_vol_exceeds_atm_with_negative_skew() {
        let s = VolSurfaceForStrp::SabrSlices(sample_sabr_slices());
        let fwd = 316.35;
        let atm = s.atm_vol_at(1.0);
        let barrier = s.vol_at_moneyness(0.9, 1.0, fwd);
        assert!(
            barrier > atm,
            "90% moneyness vol {barrier} should exceed ATM {atm} with negative rho"
        );
    }

    #[test]
    fn sabr_variance_interp_between_slices() {
        let s = VolSurfaceForStrp::SabrSlices(sample_sabr_slices());
        let v_mid = s.atm_vol_at(0.75);
        assert!(v_mid.is_finite() && v_mid > 0.0);
    }
}
