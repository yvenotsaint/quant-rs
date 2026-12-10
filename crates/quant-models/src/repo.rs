//! Classic / reverse repo cash-leg PV.

use crate::ModelError;

/// PV of a repo cash leg from the lender's perspective.
/// Pay `-notional` at t=0, receive `notional * (1 + repo_rate * t)` at maturity.
pub fn repo_cash_leg_pv<F>(
    notional: f64,
    repo_rate: f64,
    t_years: f64,
    discount: F,
) -> Result<f64, ModelError>
where
    F: Fn(f64) -> f64,
{
    if notional <= 0.0 || t_years < 0.0 || !repo_rate.is_finite() {
        return Err(ModelError::BadInput);
    }
    let df = discount(t_years);
    Ok(-notional + notional * (1.0 + repo_rate * t_years) * df)
}

/// Collateral leg PV (haircut applied to mark).
pub fn repo_collateral_leg_pv<F>(
    collateral_mark: f64,
    haircut_pct: f64,
    t_years: f64,
    discount: F,
) -> Result<f64, ModelError>
where
    F: Fn(f64) -> f64,
{
    if collateral_mark < 0.0 || t_years < 0.0 {
        return Err(ModelError::BadInput);
    }
    let h = (haircut_pct / 100.0).clamp(0.0, 0.99);
    let adj = collateral_mark * (1.0 - h);
    Ok(adj * discount(t_years))
}

/// Net PV: cash leg minus collateral pledge (classic repo).
pub fn repo_pv<F>(
    notional: f64,
    repo_rate: f64,
    t_years: f64,
    collateral_mark: f64,
    haircut_pct: f64,
    discount: F,
) -> Result<f64, ModelError>
where
    F: Fn(f64) -> f64,
{
    let cash = repo_cash_leg_pv(notional, repo_rate, t_years, &discount)?;
    let coll = repo_collateral_leg_pv(collateral_mark, haircut_pct, t_years, discount)?;
    Ok(cash - coll)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_rate_repo_cash_leg() {
        let pv = repo_cash_leg_pv(1_000_000.0, 0.05, 0.25, |_| 1.0).unwrap();
        assert!((pv - 12_500.0).abs() < 1.0);
    }
}
