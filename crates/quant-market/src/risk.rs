//! Generic numerical Greeks (bump-and-reprice) and deterministic scenario evaluation
//! over immutable [`MarketContext`] snapshots.

use serde::{Deserialize, Serialize};

use crate::bump::{days_to_f64, BucketKernel, BumpSpec, RollMode, Shift};
use crate::context::MarketContext;
use crate::error::MarketError;
use crate::keys::{CurveId, HazardCurveId, SpotId, VolSurfaceId};

/// Configuration for bump-and-reprice numerical risk metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NumericalGreeksConfig {
    /// Relative spot bump for central Delta/Gamma (default `0.01` = 1%).
    pub spot_rel: f64,
    /// Absolute implied-vol bump for central Vega (default `0.01` = 1 vol point).
    pub vol_abs: f64,
    /// Parallel curve bump in basis points for DV01 (default `1.0` bp).
    pub rate_bp: f64,
    /// Parallel hazard bump in basis points for CS01 (default `1.0` bp).
    pub hazard_bp: f64,
    /// Calendar days for forward Theta roll (default `1` day).
    pub theta_days: i64,
    /// Curve roll mode for Theta (default `RollMode::ConstantSpotAndCurve`).
    pub theta_roll_mode: RollMode,
    /// Sorted tenor pillars (years) for Key-Rate DV01 computation.
    pub key_rate_tenors: Vec<f64>,
    /// Key-rate bucket kernel (default `BucketKernel::Triangular`).
    pub key_rate_kernel: BucketKernel,
}

impl Default for NumericalGreeksConfig {
    fn default() -> Self {
        Self {
            spot_rel: 0.01,
            vol_abs: 0.01,
            rate_bp: 1.0,
            hazard_bp: 1.0,
            theta_days: 1,
            theta_roll_mode: RollMode::ConstantSpotAndCurve,
            key_rate_tenors: Vec::new(),
            key_rate_kernel: BucketKernel::Triangular,
        }
    }
}

/// Which market handles to bump when computing numerical Greeks for a given instrument.
#[derive(Debug, Clone, Default)]
pub struct RiskTargets {
    pub spot: Option<SpotId>,
    pub vol_surface: Option<VolSurfaceId>,
    pub discount_curve: Option<CurveId>,
    pub hazard_curve: Option<HazardCurveId>,
    pub compute_theta: bool,
}

/// Output of numerical bump-and-reprice Greeks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NumericalGreeks {
    pub base_npv: f64,
    /// `dV / dS` (per 1.0 unit of spot).
    pub delta: Option<f64>,
    /// `d²V / dS²`.
    pub gamma: Option<f64>,
    /// `dV / dσ` per +1.00 (100 vol points) or scaled consistently (`(V(σ+h) - V(σ-h)) / (2h)`).
    pub vega: Option<f64>,
    /// Change in PV for a +1 bp parallel shift in the discount curve (`(V(+bp) - V(-bp)) / (2 * bp)`).
    pub dv01: Option<f64>,
    /// Localized `(tenor_years, dv01_per_bp)` key-rate sensitivities.
    pub key_rate_dv01: Vec<(f64, f64)>,
    /// Change in PV for a +1 bp parallel shift in the hazard curve.
    pub cs01: Option<f64>,
    /// Change in PV when rolling `valuation_date` forward by `theta_days`, normalized per calendar day.
    pub theta_per_day: Option<f64>,
}

/// Compute bump-and-reprice numerical Greeks for any pricer closure `pricer(&MarketContext) -> Result<f64, E>`.
pub fn compute_numerical_greeks<F, E>(
    base: &MarketContext,
    targets: &RiskTargets,
    cfg: &NumericalGreeksConfig,
    pricer: F,
) -> Result<NumericalGreeks, E>
where
    F: Fn(&MarketContext) -> Result<f64, E>,
    E: From<MarketError>,
{
    let base_npv = pricer(base)?;
    let mut out = NumericalGreeks {
        base_npv,
        ..Default::default()
    };

    if let Some(id) = &targets.spot {
        let ds = (base.spot(id)? * cfg.spot_rel).abs().max(1e-8);
        let (up, down) = price_up_and_down(base, &pricer, ds, |ds| BumpSpec::SpotBump {
            id: id.clone(),
            shift: Shift::Absolute(ds),
        })?;
        out.delta = Some((up - down) / (2.0 * ds));
        out.gamma = Some((up - 2.0 * base_npv + down) / (ds * ds));
    }

    if let Some(id) = &targets.vol_surface {
        let h = cfg.vol_abs.abs().max(1e-6);
        out.vega = Some(central_difference(base, &pricer, h, |abs_vol| {
            BumpSpec::VolParallelBump {
                id: id.clone(),
                abs_vol,
            }
        })?);
    }

    if let Some(id) = &targets.discount_curve {
        let bp = cfg.rate_bp.abs().max(1e-4);
        out.dv01 = Some(central_difference(base, &pricer, bp, |bp| {
            BumpSpec::CurveParallelBump { id: id.clone(), bp }
        })?);
        out.key_rate_dv01 = key_rate_dv01(base, &pricer, cfg, id, bp)?;
    }

    if let Some(id) = &targets.hazard_curve {
        let bp = cfg.hazard_bp.abs().max(1e-4);
        out.cs01 = Some(central_difference(base, &pricer, bp, |bp| {
            BumpSpec::HazardParallelBump { id: id.clone(), bp }
        })?);
    }

    if targets.compute_theta && cfg.theta_days != 0 {
        let rolled = base.apply_bump(&BumpSpec::TimeRoll {
            days: cfg.theta_days,
            roll_mode: cfg.theta_roll_mode,
        })?;
        let v_next = pricer(&rolled)?;
        out.theta_per_day = Some((v_next - base_npv) / days_to_f64(cfg.theta_days)?);
    }

    Ok(out)
}

/// Prices with `bump(size)` and with `bump(-size)`.
fn price_up_and_down<F, E>(
    base: &MarketContext,
    pricer: &F,
    size: f64,
    bump: impl Fn(f64) -> BumpSpec,
) -> Result<(f64, f64), E>
where
    F: Fn(&MarketContext) -> Result<f64, E>,
    E: From<MarketError>,
{
    let up = base.apply_bump(&bump(size))?;
    let down = base.apply_bump(&bump(-size))?;
    Ok((pricer(&up)?, pricer(&down)?))
}

/// Price change per unit of the bump: `(V(+size) - V(-size)) / (2 * size)`.
fn central_difference<F, E>(
    base: &MarketContext,
    pricer: &F,
    size: f64,
    bump: impl Fn(f64) -> BumpSpec,
) -> Result<f64, E>
where
    F: Fn(&MarketContext) -> Result<f64, E>,
    E: From<MarketError>,
{
    let (up, down) = price_up_and_down(base, pricer, size, bump)?;
    Ok((up - down) / (2.0 * size))
}

/// `(tenor, dv01)` for each key-rate tenor of `cfg`.
fn key_rate_dv01<F, E>(
    base: &MarketContext,
    pricer: &F,
    cfg: &NumericalGreeksConfig,
    id: &CurveId,
    size_bp: f64,
) -> Result<Vec<(f64, f64)>, E>
where
    F: Fn(&MarketContext) -> Result<f64, E>,
    E: From<MarketError>,
{
    let tenors = &cfg.key_rate_tenors;
    let previous = std::iter::once(None).chain(tenors.iter().copied().map(Some));
    let next = tenors.iter().copied().skip(1).map(Some);
    tenors
        .iter()
        .zip(previous)
        .zip(next.chain(std::iter::once(None)))
        .map(|((&tenor, prev_tenor), next_tenor)| {
            let dv01 =
                central_difference(base, pricer, size_bp, |bp| BumpSpec::CurveKeyRateBump {
                    id: id.clone(),
                    pillar_tenor: tenor,
                    prev_tenor,
                    next_tenor,
                    bp,
                    kernel: cfg.key_rate_kernel,
                })?;
            Ok((tenor, dv01))
        })
        .collect()
}

/// Evaluate a slice of scenarios sequentially in deterministic index order.
pub fn evaluate_scenarios_seq<F, T, E>(
    base: &MarketContext,
    scenarios: &[BumpSpec],
    evaluator: F,
) -> Result<Vec<T>, E>
where
    F: Fn(&MarketContext) -> Result<T, E>,
    E: From<MarketError>,
{
    let mut results = Vec::with_capacity(scenarios.len());
    for spec in scenarios {
        let bumped = base.apply_bump(spec)?;
        results.push(evaluator(&bumped)?);
    }
    Ok(results)
}

/// Evaluate a slice of scenarios in parallel via `rayon`, preserving deterministic index order.
///
/// Outputs are bit-identical to [`evaluate_scenarios_seq`] for pure/deterministic evaluators.
#[cfg(feature = "parallel")]
pub fn evaluate_scenarios_par<F, T, E>(
    base: &MarketContext,
    scenarios: &[BumpSpec],
    evaluator: F,
) -> Result<Vec<T>, E>
where
    F: Fn(&MarketContext) -> Result<T, E> + Sync,
    T: Send,
    E: From<MarketError> + Send,
{
    use rayon::prelude::*;
    scenarios
        .par_iter()
        .map(|spec| {
            let bumped = base.apply_bump(spec)?;
            evaluator(&bumped)
        })
        .collect()
}
