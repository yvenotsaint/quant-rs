//! Bond Z-spread, OAS (option-adjusted spread), and DV01.
//!
//! Z-spread is the constant parallel shift added to the zero curve so that
//! the model price matches the observed market price. OAS extends this by
//! stripping out the embedded-option component for callable/putable bonds.

use crate::{BondCashflow, ModelError};
use quant_math::newton;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BondOptionType {
    None,
    Callable,
    Putable,
}

/// Computes the Z-spread: the constant spread `z` added to the flat yield
/// curve such that `sum(cf_i * exp(-(y+z)*t_i)) = market_price`.
///
/// Uses Newton's method on the price error.
pub fn bond_zspread(
    flows: &[BondCashflow],
    market_price: f64,
    y: f64,
    guess: f64,
) -> Result<f64, ModelError> {
    if flows.is_empty() || market_price <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let f = |z: f64| -> f64 {
        let pv: f64 = flows
            .iter()
            .map(|cf| cf.amount * (-(y + z) * cf.time_years).exp())
            .sum();
        pv - market_price
    };
    let f_prime = |z: f64| -> f64 {
        flows
            .iter()
            .map(|cf| -cf.time_years * cf.amount * (-(y + z) * cf.time_years).exp())
            .sum()
    };
    newton(f, f_prime, guess, 1e-12, 100).map_err(|_| ModelError::BadInput)
}

/// OAS for callable/putable bonds.
///
/// Simplified: OAS ≈ Z-spread - option_spread. The option spread is
/// estimated analytically using a normal approximation to the embedded
/// option's value as a fraction of bond price.
pub fn bond_oas(
    flows: &[BondCashflow],
    market_price: f64,
    y: f64,
    model_vol: f64,
    option_type: BondOptionType,
    guess: f64,
) -> Result<f64, ModelError> {
    let z = bond_zspread(flows, market_price, y, guess)?;
    if option_type == BondOptionType::None {
        return Ok(z);
    }
    // Estimate the embedded option spread.
    // Duration-based approximation: option_spread ≈ vol * sqrt(T_dur) / price
    // where T_dur is the duration-weighted average time.
    let price_at_z: f64 = flows
        .iter()
        .map(|cf| cf.amount * (-(y + z) * cf.time_years).exp())
        .sum();
    if price_at_z <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let dur_weighted_t: f64 = flows
        .iter()
        .map(|cf| {
            let pv = cf.amount * (-(y + z) * cf.time_years).exp();
            cf.time_years * pv
        })
        .sum::<f64>()
        / price_at_z;
    // Analytic approximation for the option component spread.
    // For callable: option_spread ≈ vol * sqrt(dur_weighted_t)
    // For putable: option_spread ≈ -vol * sqrt(dur_weighted_t)  (holder benefits)
    let option_spread = match option_type {
        BondOptionType::Callable => model_vol * dur_weighted_t.sqrt(),
        BondOptionType::Putable => -model_vol * dur_weighted_t.sqrt(),
        BondOptionType::None => 0.0,
    };
    Ok(z - option_spread)
}

/// DV01 (dollar value of 1 basis point): the absolute price change for a
/// 1bp parallel shift in yield.
///
/// `DV01 = -(P(y+1bp) - P(y-1bp)) / 2`.
pub fn bond_dv01(flows: &[BondCashflow], y: f64) -> Result<f64, ModelError> {
    if flows.is_empty() {
        return Err(ModelError::BadInput);
    }
    let bp = 1e-4;
    let p_up = bond_price(flows, y + bp);
    let p_down = bond_price(flows, y - bp);
    Ok(-(p_up - p_down) / 2.0)
}

fn bond_price(flows: &[BondCashflow], y: f64) -> f64 {
    flows
        .iter()
        .map(|cf| cf.amount * (-y * cf.time_years).exp())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bond() -> Vec<BondCashflow> {
        vec![
            BondCashflow {
                time_years: 0.5,
                amount: 2.0,
            },
            BondCashflow {
                time_years: 1.0,
                amount: 2.0,
            },
            BondCashflow {
                time_years: 1.5,
                amount: 2.0,
            },
            BondCashflow {
                time_years: 2.0,
                amount: 102.0,
            },
        ]
    }

    #[test]
    fn zspread_round_trip() {
        let flows = sample_bond();
        let y = 0.04;
        let z_true = 0.005;
        let price: f64 = flows
            .iter()
            .map(|cf| cf.amount * (-(y + z_true) * cf.time_years).exp())
            .sum();
        let z = bond_zspread(&flows, price, y, 0.0).unwrap();
        assert!((z - z_true).abs() < 1e-10, "z={z}, expected {z_true}");
    }

    #[test]
    fn zspread_zero_for_par_bond_at_flat_yield() {
        let flows = sample_bond();
        let y = 0.04;
        let price: f64 = flows
            .iter()
            .map(|cf| cf.amount * (-y * cf.time_years).exp())
            .sum();
        let z = bond_zspread(&flows, price, y, 0.0).unwrap();
        assert!(z.abs() < 1e-10, "z={z}");
    }

    #[test]
    fn dv01_positive_for_long_bond() {
        let flows = sample_bond();
        let dv = bond_dv01(&flows, 0.04).unwrap();
        assert!(dv > 0.0, "dv01={dv}");
    }

    #[test]
    fn oas_none_equals_zspread() {
        let flows = sample_bond();
        let y = 0.04;
        let price: f64 = flows
            .iter()
            .map(|cf| cf.amount * (-(y + 0.005) * cf.time_years).exp())
            .sum();
        let z = bond_zspread(&flows, price, y, 0.0).unwrap();
        let oas = bond_oas(&flows, price, y, 0.2, BondOptionType::None, 0.0).unwrap();
        assert!((oas - z).abs() < 1e-12);
    }
}
