//! Parse curve snapshot JSON into vol models and evaluate implied vol.

use serde::Deserialize;
use serde_json::Value;

use crate::local_vol::LocalVolSurface;
use crate::strp_surface::{
    SabrSliceForStrp, ShiftedSabrSliceForStrp, SsviSurface, SviSliceForStrp, VolSurfaceForStrp,
};
use crate::{ParametricSmile, ParametricSmileParams, Sabr, Svi, VolSurface};

#[derive(Debug, Clone)]
pub enum VolModel {
    FlatVol { sigma: f64 },
    Sabr(Sabr),
    Svi(Svi),
    ParametricSmile(ParametricSmile),
}

pub fn implied_vol_from_model(model: &VolModel, forward: f64, strike: f64, tau: f64) -> f64 {
    match model {
        VolModel::FlatVol { sigma } => *sigma,
        VolModel::Sabr(s) => s.implied_vol(strike, tau),
        VolModel::Svi(s) => s.implied_vol(strike, tau),
        VolModel::ParametricSmile(p) => {
            let _ = forward;
            p.implied_vol(strike, tau)
        }
    }
}

/// JSON keys for parametric smile block (camelCase from Atlas / snake_case from curves).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
struct ParametricSmileJson {
    short: Option<f64>,
    long: Option<f64>,
    #[serde(alias = "long_vol")]
    long_vol: Option<f64>,
    skew: Option<f64>,
    curve: Option<f64>,
    speed: Option<f64>,
    eps_skew: Option<f64>,
    eps_curve: Option<f64>,
    ref_spot: Option<f64>,
    vol_floor: Option<f64>,
    vol_cap: Option<f64>,
}

fn f64_at(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

pub fn parametric_smile_from_json(params: &Value) -> Option<ParametricSmileParams> {
    let block = params
        .get("parametric_smile")
        .or_else(|| params.get("parametricSmile"))?;

    if let Ok(parsed) = serde_json::from_value::<ParametricSmileJson>(block.clone()) {
        let mut p = ParametricSmileParams::default();
        if let Some(v) = parsed.short {
            p.short = v;
        }
        if let Some(v) = parsed.long.or(parsed.long_vol) {
            p.long = v;
        }
        if let Some(v) = parsed.skew {
            p.skew = v;
        }
        if let Some(v) = parsed.curve {
            p.curve = v;
        }
        if let Some(v) = parsed.speed {
            p.speed = v;
        }
        if let Some(v) = parsed.eps_skew {
            p.eps_skew = v;
        }
        if let Some(v) = parsed.eps_curve {
            p.eps_curve = v;
        }
        if let Some(v) = parsed.ref_spot {
            p.ref_spot = v;
        }
        if let Some(v) = parsed.vol_floor {
            p.vol_floor = v;
        }
        if let Some(v) = parsed.vol_cap {
            p.vol_cap = v;
        }
        return Some(p);
    }

    let mut p = ParametricSmileParams::default();
    let mut any = false;
    for (dst, keys) in [
        (&mut p.short, &["short"][..]),
        (&mut p.long, &["long", "long_vol"][..]),
        (&mut p.skew, &["skew"][..]),
        (&mut p.curve, &["curve"][..]),
        (&mut p.speed, &["speed"][..]),
        (&mut p.eps_skew, &["eps_skew", "epsSkew"][..]),
        (&mut p.eps_curve, &["eps_curve", "epsCurve"][..]),
        (&mut p.ref_spot, &["ref_spot", "refSpot"][..]),
        (&mut p.vol_floor, &["vol_floor", "volFloor"][..]),
        (&mut p.vol_cap, &["vol_cap", "volCap"][..]),
    ] {
        for k in keys {
            if let Some(v) = f64_at(block, k) {
                *dst = v;
                any = true;
                break;
            }
        }
    }
    if any {
        Some(p)
    } else {
        None
    }
}

pub fn vol_model_from_curve_snapshot(
    model_type: &str,
    params: &Value,
    forward: f64,
    default_expiry: f64,
) -> Option<VolModel> {
    let mt = model_type.trim().to_uppercase();
    if mt == "PARAMETRIC_SMILE" || params.get("model").and_then(|v| v.as_str()) == Some("PARAMETRIC_SMILE")
    {
        let ps = parametric_smile_from_json(params)?;
        return Some(VolModel::ParametricSmile(ParametricSmile::new(ps, forward)));
    }
    if let Some(sigma) = f64_at(params, "sigma").or_else(|| f64_at(params, "vol")) {
        return Some(VolModel::FlatVol { sigma });
    }
    if mt == "FLAT_VOL" || mt == "FLAT" {
        let sigma = f64_at(params, "flat_vol").or(f64_at(params, "sigma")).unwrap_or(0.2);
        return Some(VolModel::FlatVol { sigma });
    }
    let _ = default_expiry;
    None
}

pub fn vol_surface_for_strp_from_snapshot(
    model_type: &str,
    params: &Value,
    forward: f64,
) -> VolSurfaceForStrp {
    let mt = model_type.trim().to_uppercase();

    if mt == "PARAMETRIC_SMILE"
        || params
            .get("model")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("PARAMETRIC_SMILE"))
    {
        if let Some(p) = parametric_smile_from_json(params) {
            return VolSurfaceForStrp::Parametric(p);
        }
    }

    if mt == "SSVI" {
        if let Some(ssvi) = parse_ssvi_surface(params, forward) {
            return VolSurfaceForStrp::Ssvi(ssvi);
        }
    }

    if mt == "SABR" {
        if let Some(slices) = parse_sabr_slices(params, forward) {
            if !slices.is_empty() {
                return VolSurfaceForStrp::SabrSlices(slices);
            }
        }
        if let Some(s) = parse_single_sabr(params, forward) {
            return VolSurfaceForStrp::SabrSlices(vec![s]);
        }
    }

    if mt == "SABR_SHIFTED" || mt == "SHIFTED_SABR" {
        if let Some(slices) = parse_shifted_sabr_slices(params, forward) {
            return VolSurfaceForStrp::ShiftedSabrSlices(slices);
        }
    }

    if mt == "SVI" {
        if let Some(slices) = parse_svi_slices(params, forward) {
            return VolSurfaceForStrp::SviSlices(slices);
        }
    }

    if mt == "LOCAL_VOL" || mt == "LOCAL_VOL_GRID" {
        if let Some(lv) = parse_local_vol(params, forward) {
            return VolSurfaceForStrp::LocalVol(lv);
        }
    }

    if mt == "VANNA_VOLGA" {
        let sigma = f64_at(params, "atm_vol")
            .or_else(|| f64_at(params, "sigma"))
            .or_else(|| f64_at(params, "vol"))
            .unwrap_or(0.25);
        return VolSurfaceForStrp::Flat { sigma };
    }

    let sigma = params
        .get("atm_vol")
        .or_else(|| params.get("sigma"))
        .or_else(|| params.get("vol"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.25);
    VolSurfaceForStrp::Flat { sigma }
}

fn parse_sabr_slices(params: &Value, default_forward: f64) -> Option<Vec<SabrSliceForStrp>> {
    let arr = params.get("expiry_slices")?.as_array()?;
    let slices: Vec<_> = arr
        .iter()
        .filter_map(|s| {
            Some(SabrSliceForStrp {
                expiry_years: s.get("expiry_years")?.as_f64()?,
                alpha: s.get("alpha")?.as_f64()?,
                beta: s.get("beta").and_then(|v| v.as_f64()).unwrap_or(0.5),
                rho: s.get("rho")?.as_f64()?,
                nu: s.get("nu")?.as_f64()?,
                forward: s
                    .get("forward")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(default_forward),
            })
        })
        .collect();
    if slices.is_empty() {
        None
    } else {
        Some(slices)
    }
}

fn parse_single_sabr(params: &Value, forward: f64) -> Option<SabrSliceForStrp> {
    Some(SabrSliceForStrp {
        expiry_years: params
            .get("expiry_years")
            .or_else(|| params.get("expiry"))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0),
        alpha: params.get("alpha")?.as_f64()?,
        beta: params.get("beta").and_then(|v| v.as_f64()).unwrap_or(0.5),
        rho: params.get("rho")?.as_f64()?,
        nu: params.get("nu")?.as_f64()?,
        forward,
    })
}

fn parse_shifted_sabr_slices(
    params: &Value,
    default_forward: f64,
) -> Option<Vec<ShiftedSabrSliceForStrp>> {
    let arr = params.get("expiry_slices")?.as_array()?;
    let slices: Vec<_> = arr
        .iter()
        .filter_map(|s| {
            Some(ShiftedSabrSliceForStrp {
                expiry_years: s.get("expiry_years")?.as_f64()?,
                alpha: s.get("alpha")?.as_f64()?,
                beta: s.get("beta").and_then(|v| v.as_f64()).unwrap_or(0.5),
                rho: s.get("rho")?.as_f64()?,
                nu: s.get("nu")?.as_f64()?,
                shift: s.get("shift").and_then(|v| v.as_f64()).unwrap_or(0.0),
                forward: s
                    .get("forward")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(default_forward),
            })
        })
        .collect();
    if slices.is_empty() {
        None
    } else {
        Some(slices)
    }
}

fn parse_svi_slices(params: &Value, default_forward: f64) -> Option<Vec<SviSliceForStrp>> {
    let arr = params.get("expiry_slices")?.as_array()?;
    let slices: Vec<_> = arr
        .iter()
        .filter_map(|s| {
            Some(SviSliceForStrp {
                expiry_years: s.get("expiry_years")?.as_f64()?,
                a: s.get("a")?.as_f64()?,
                b: s.get("b")?.as_f64()?,
                rho: s.get("rho")?.as_f64()?,
                m: s.get("m")?.as_f64()?,
                sigma: s.get("sigma")?.as_f64()?,
                forward: s
                    .get("forward")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(default_forward),
            })
        })
        .collect();
    if slices.is_empty() {
        None
    } else {
        Some(slices)
    }
}

fn parse_ssvi_surface(params: &Value, default_forward: f64) -> Option<SsviSurface> {
    let rho = params.get("rho")?.as_f64()?;
    let eta = params.get("eta")?.as_f64()?;
    let lambda = params.get("lambda").and_then(|v| v.as_f64()).unwrap_or(0.5);
    let forward = params
        .get("forward")
        .and_then(|v| v.as_f64())
        .unwrap_or(default_forward);

    let atm_ts: Vec<(f64, f64)> = if let Some(arr) = params
        .get("atm_term_structure")
        .and_then(|v| v.as_array())
    {
        arr.iter()
            .filter_map(|p| {
                Some((
                    p.get("expiry_years")?.as_f64()?,
                    p.get("theta")?.as_f64()?,
                ))
            })
            .collect()
    } else if let Some(arr) = params.get("expiry_slices").and_then(|v| v.as_array()) {
        arr.iter()
            .filter_map(|s| {
                let t = s.get("expiry_years")?.as_f64()?;
                let v = s.get("atm_vol")?.as_f64()?;
                Some((t, v * v * t))
            })
            .collect()
    } else {
        return None;
    };

    if atm_ts.is_empty() {
        return None;
    }
    Some(SsviSurface {
        eta,
        lambda,
        rho,
        forward,
        atm_term_structure: atm_ts,
    })
}

fn parse_local_vol(params: &Value, default_forward: f64) -> Option<LocalVolSurface> {
    let expiries: Vec<f64> = params
        .get("expiries")
        .and_then(|v| v.as_array())?
        .iter()
        .filter_map(|v| v.as_f64())
        .collect();
    let strikes: Vec<f64> = params
        .get("strikes")
        .and_then(|v| v.as_array())?
        .iter()
        .filter_map(|v| v.as_f64())
        .collect();
    let vols: Vec<Vec<f64>> = params
        .get("vols")
        .and_then(|v| v.as_array())?
        .iter()
        .filter_map(|row| {
            row.as_array()
                .map(|r| r.iter().filter_map(|v| v.as_f64()).collect())
        })
        .collect();
    let forward = params
        .get("forward")
        .and_then(|v| v.as_f64())
        .unwrap_or(default_forward);
    if expiries.is_empty() || strikes.is_empty() || vols.is_empty() {
        return None;
    }
    Some(LocalVolSurface::new(expiries, strikes, vols, forward))
}

#[cfg(test)]
mod curve_snapshot_tests {
    use super::*;
    use serde_json::json;

    /// V-10 / V-06 fixture: default SBER PARAMETRIC_SMILE params, ATM σ at T=1.
    #[test]
    fn v10_parametric_smile_curve_snapshot_atm() {
        use crate::ParametricSmileParams;

        let params = json!({
            "model": "PARAMETRIC_SMILE",
            "parametric_smile": {
                "short": 0.30,
                "long": 0.22,
                "skew": -0.05,
                "curve": 0.10,
                "speed": 2.0,
                "vol_floor": 0.005,
                "vol_cap": 5.0,
                "ref_spot": 100.0
            }
        });
        let forward = 316.35;
        let expected = ParametricSmileParams::default().atm_vol(1.0);
        let model =
            vol_model_from_curve_snapshot("PARAMETRIC_SMILE", &params, forward, 1.0).unwrap();
        let atm = implied_vol_from_model(&model, forward, forward, 1.0);
        assert!(
            (atm - expected).abs() < 1e-9,
            "ATM vol at T=1 expected {expected}, got {atm}"
        );
    }

    #[test]
    fn sabr_slices_dispatch_to_strp_surface() {
        let params = json!({
            "model": "SABR",
            "expiry_slices": [
                { "expiry_years": 0.5, "alpha": 0.21, "beta": 0.5, "rho": -0.3, "nu": 0.4, "forward": 316.35 }
            ]
        });
        let surf = vol_surface_for_strp_from_snapshot("SABR", &params, 316.35);
        assert!(matches!(surf, VolSurfaceForStrp::SabrSlices(_)));
    }
}
