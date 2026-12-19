//! Differential evolution optimizer (DE/best/1/bin) — thin adapter delegating
//! to the canonical implementation in [`quant_calib::differential_evolution`].

pub use quant_calib::differential_evolution::{DeResult, DiffEvolConfig};

use crate::SurfaceError;

pub fn differential_evolution<F>(
    objective: F,
    bounds: &[(f64, f64)],
    config: DiffEvolConfig,
) -> Result<DeResult, SurfaceError>
where
    F: Fn(&[f64]) -> f64,
{
    quant_calib::differential_evolution::differential_evolution(objective, bounds, config)
        .map_err(|e| SurfaceError::CalibrationFailed(e.to_string()))
}
