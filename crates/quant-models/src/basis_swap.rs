//! Float-float basis swap PV (spread on primary float leg).

use crate::ModelError;

fn float_leg_pv<F>(
    notional: f64,
    schedule: &[(f64, f64)],
    fixings: &[f64],
    zero_rate: F,
) -> Result<f64, ModelError>
where
    F: Fn(f64) -> f64,
{
    if schedule.len() != fixings.len() {
        return Err(ModelError::BadInput);
    }
    let mut leg = 0.0;
    for ((tau, t_pay), fix) in schedule.iter().zip(fixings.iter()) {
        let df = (-zero_rate(*t_pay) * *t_pay).exp();
        leg += notional * fix * tau * df;
    }
    Ok(leg)
}

/// Basis swap PV = PV(receive primary + spread) − PV(pay reference float).
pub fn basis_swap_pv<F>(
    notional: f64,
    primary_spread: f64,
    schedule: &[(f64, f64)],
    primary_fixings: &[f64],
    reference_fixings: &[f64],
    zero_rate: F,
) -> Result<f64, ModelError>
where
    F: Fn(f64) -> f64,
{
    let primary_adj: Vec<f64> = primary_fixings.iter().map(|f| f + primary_spread).collect();
    let recv = float_leg_pv(notional, schedule, &primary_adj, &zero_rate)?;
    let pay = float_leg_pv(notional, schedule, reference_fixings, zero_rate)?;
    Ok(recv - pay)
}
