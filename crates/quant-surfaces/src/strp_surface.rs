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
            Self::SabrSlices(slices) => interp_slices(
                slices,
                t,
                |s| s.expiry_years,
                |s| sabr_at_slice(s).lognormal_vol(s.forward),
            ),
            Self::ShiftedSabrSlices(slices) => interp_slices(
                slices,
                t,
                |s| s.expiry_years,
                |s| shifted_sabr_at_slice(s).lognormal_vol(s.forward),
            ),
            Self::SviSlices(slices) => interp_slices(
                slices,
                t,
                |s| s.expiry_years,
                |s| svi_at_slice(s).implied_vol(s.forward, s.expiry_years),
            ),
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
            Self::SabrSlices(slices) => interp_slices(
                slices,
                t,
                |s| s.expiry_years,
                |s| {
                    let sabr = Sabr {
                        forward,
                        ..sabr_at_slice(s)
                    };
                    sabr.lognormal_vol(strike)
                },
            ),
            Self::ShiftedSabrSlices(slices) => interp_slices(
                slices,
                t,
                |s| s.expiry_years,
                |s| {
                    let sabr = ShiftedSabr {
                        forward,
                        ..shifted_sabr_at_slice(s)
                    };
                    sabr.lognormal_vol(strike)
                },
            ),
            Self::SviSlices(slices) => interp_slices(
                slices,
                t,
                |s| s.expiry_years,
                |s| {
                    let svi = Svi {
                        forward,
                        ..svi_at_slice(s)
                    };
                    svi.implied_vol(strike, s.expiry_years)
                },
            ),
            Self::Ssvi(surf) => surf.vol_at_moneyness(moneyness, t),
            Self::LocalVol(lv) => lv.implied_vol_from_grid(strike, t),
        }
    }
}

impl SsviSurface {
    fn vol_at_moneyness(&self, moneyness: f64, t: f64) -> f64 {
        let theta_t = interp_linear(&self.atm_term_structure, t);
        let phi = self.eta * theta_t.powf(-self.lambda);
        let k = moneyness.ln();
        let rho = self.rho.clamp(-0.9999, 0.9999);
        let pk = phi * k;
        let discriminant = (pk + rho).powi(2) + (1.0 - rho * rho);
        let w = theta_t / 2.0 * (1.0 + rho * pk + discriminant.sqrt());
        (w.max(0.0) / t).sqrt()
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

/// Interpolate total variance between the slices around `t`. NaN if there are no slices.
fn interp_slices<S>(
    slices: &[S],
    t: f64,
    expiry: impl Fn(&S) -> f64,
    vol: impl Fn(&S) -> f64,
) -> f64 {
    let last = slices.len().saturating_sub(1);
    let hi = slices.partition_point(|s| expiry(s) < t).min(last);
    let (Some(s_lo), Some(s_hi)) = (slices.get(hi.saturating_sub(1)), slices.get(hi)) else {
        return f64::NAN;
    };
    variance_interp(vol(s_lo), expiry(s_lo), vol(s_hi), expiry(s_hi), t)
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

/// Zero without points, and NaN if a NaN time leaves `t` without a pair of neighbours.
fn interp_linear(points: &[(f64, f64)], t: f64) -> f64 {
    let (Some(&(first_t, first_v)), Some(&(last_t, last_v))) = (points.first(), points.last())
    else {
        return 0.0;
    };
    if t <= first_t {
        return first_v;
    }
    if t >= last_t {
        return last_v;
    }
    let hi = points.partition_point(|(x, _)| *x < t);
    let lo = hi.checked_sub(1).and_then(|lo| points.get(lo));
    let (Some(&(t0, v0)), Some(&(t1, v1))) = (lo, points.get(hi)) else {
        return f64::NAN;
    };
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

    #[test]
    fn surface_without_slices_gives_nan() {
        for surface in [
            VolSurfaceForStrp::SabrSlices(vec![]),
            VolSurfaceForStrp::ShiftedSabrSlices(vec![]),
            VolSurfaceForStrp::SviSlices(vec![]),
        ] {
            assert!(surface.atm_vol_at(1.0).is_nan());
            assert!(surface.vol_at_moneyness(0.9, 1.0, 100.0).is_nan());
        }
    }

    #[test]
    fn nan_time_in_the_atm_term_structure_gives_nan() {
        assert!(interp_linear(&[(f64::NAN, 0.04)], 1.0).is_nan());
    }
}
