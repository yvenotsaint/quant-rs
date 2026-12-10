//! Cap/floor pricing via Black-76 caplet model.
//!
//! A cap is a series of caplets; each caplet pays `tau * max(F - K, 0)` at
//! the payment date. Floors use `max(K - F, 0)`. Black-76 treats the forward
//! rate as lognormal.

use crate::{norm_cdf, ModelError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CapFloorKind {
    Cap,
    Floor,
}

/// Black-76 caplet/floorlet price.
///
/// `forward_rate`: the forward rate for the caplet period.
/// `strike`: cap/floor strike rate.
/// `volatility`: Black implied vol of the forward rate.
/// `tau`: accrual fraction (e.g. 0.25 for 3M).
/// `df`: discount factor from valuation to the payment date.
/// `t_expiry`: time in years to the caplet fixing/expiry.
/// `kind`: cap or floor.
pub fn caplet_price(
    forward_rate: f64,
    strike: f64,
    volatility: f64,
    tau: f64,
    df: f64,
    t_expiry: f64,
    kind: CapFloorKind,
) -> Result<f64, ModelError> {
    if forward_rate <= 0.0 || strike <= 0.0 || tau <= 0.0 || df <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if volatility < 0.0 || t_expiry < 0.0 {
        return Err(ModelError::BadVariance);
    }
    if t_expiry == 0.0 || volatility == 0.0 {
        let intrinsic = match kind {
            CapFloorKind::Cap => (forward_rate - strike).max(0.0),
            CapFloorKind::Floor => (strike - forward_rate).max(0.0),
        };
        return Ok(df * tau * intrinsic);
    }
    let sqrt_t = t_expiry.sqrt();
    let d1 = ((forward_rate / strike).ln() + 0.5 * volatility * volatility * t_expiry)
        / (volatility * sqrt_t);
    let d2 = d1 - volatility * sqrt_t;
    let price = match kind {
        CapFloorKind::Cap => df * tau * (forward_rate * norm_cdf(d1) - strike * norm_cdf(d2)),
        CapFloorKind::Floor => df * tau * (strike * norm_cdf(-d2) - forward_rate * norm_cdf(-d1)),
    };
    Ok(price)
}

/// Sum of Black-76 caplets/floorlets.
///
/// All input slices must have the same length.
pub fn cap_floor_price(
    forward_rates: &[f64],
    strikes: &[f64],
    volatilities: &[f64],
    taus: &[f64],
    dfs: &[f64],
    t_expiries: &[f64],
    kind: CapFloorKind,
) -> Result<f64, ModelError> {
    let n = forward_rates.len();
    if n == 0
        || strikes.len() != n
        || volatilities.len() != n
        || taus.len() != n
        || dfs.len() != n
        || t_expiries.len() != n
    {
        return Err(ModelError::BadInput);
    }
    let mut total = 0.0;
    for i in 0..n {
        total += caplet_price(
            forward_rates[i],
            strikes[i],
            volatilities[i],
            taus[i],
            dfs[i],
            t_expiries[i],
            kind,
        )?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caplet_zero_vol_intrinsic() {
        let p = caplet_price(0.05, 0.04, 0.0, 0.25, 0.95, 0.5, CapFloorKind::Cap).unwrap();
        let expected = 0.95 * 0.25 * 0.01;
        assert!((p - expected).abs() < 1e-12, "p={p}");
    }

    #[test]
    fn floorlet_put_parity_with_caplet() {
        // Caplet - Floorlet = df * tau * (F - K)
        let f = 0.05;
        let k = 0.04;
        let vol = 0.2;
        let tau = 0.25;
        let df = 0.96;
        let t = 1.0;
        let cap = caplet_price(f, k, vol, tau, df, t, CapFloorKind::Cap).unwrap();
        let flr = caplet_price(f, k, vol, tau, df, t, CapFloorKind::Floor).unwrap();
        let parity = df * tau * (f - k);
        assert!(
            ((cap - flr) - parity).abs() < 1e-10,
            "cap={cap} floor={flr} parity={parity}"
        );
    }

    #[test]
    fn cap_floor_sum_matches_individual() {
        let fwds = [0.03, 0.035, 0.04];
        let strikes = [0.035, 0.035, 0.035];
        let vols = [0.2, 0.2, 0.2];
        let taus = [0.25, 0.25, 0.25];
        let dfs = [0.98, 0.96, 0.94];
        let texps = [0.25, 0.5, 0.75];
        let total = cap_floor_price(
            &fwds,
            &strikes,
            &vols,
            &taus,
            &dfs,
            &texps,
            CapFloorKind::Cap,
        )
        .unwrap();
        let mut sum = 0.0;
        for i in 0..3 {
            sum += caplet_price(
                fwds[i],
                strikes[i],
                vols[i],
                taus[i],
                dfs[i],
                texps[i],
                CapFloorKind::Cap,
            )
            .unwrap();
        }
        assert!((total - sum).abs() < 1e-12);
    }

    #[test]
    fn floor_positive_when_strike_above_forward() {
        let p = caplet_price(0.03, 0.05, 0.2, 0.25, 0.95, 1.0, CapFloorKind::Floor).unwrap();
        assert!(p > 0.0);
    }
}
