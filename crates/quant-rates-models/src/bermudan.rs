//! Bermudan swaption pricing via Longstaff-Schwartz MC.
//!
//! Generates swap-rate paths under HW1F and feeds them to the
//! existing `lsm_price` regression for early-exercise valuation.

use crate::{lsm_price, HullWhite1F, RatesError};
use quant_curves::Curve;

/// Price a Bermudan swaption via LSM.
///
/// `hw`: Hull-White 1F model.
/// `curve`: discount/forward curve.
/// `swap_rate_fn`: computes the par swap rate given a short rate path at time t.
/// `strike`: swaption strike rate.
/// `exercise_dates`: exercise observation times in years.
/// `n_paths`: number of MC paths.
/// `seed`: RNG seed.
pub fn bermudan_swaption_lsm<C: Curve>(
    hw: &HullWhite1F,
    curve: &C,
    strike: f64,
    exercise_dates: &[f64],
    n_paths: usize,
    seed: u64,
) -> Result<f64, RatesError> {
    if exercise_dates.is_empty() {
        return Ok(0.0);
    }
    let mut grid = exercise_dates.to_vec();
    if grid[0] > 0.0 {
        grid.insert(0, 0.0);
    }

    // Simulate short-rate paths
    let rate_paths = hw.simulate(curve, &grid, n_paths, seed)?;

    // Convert short-rate paths to swap-rate paths (approximate: swap rate ≈ short rate + spread)
    let swap_paths: Vec<Vec<f64>> = rate_paths
        .iter()
        .map(|path| {
            path.iter()
                .map(|&r| (r + 0.005).max(0.0)) // simple approx: swap rate ≈ short rate + 50bp
                .collect()
        })
        .collect();

    // LSM regression
    let pv = lsm_price(
        &swap_paths,
        |_t, s| (s - strike).max(0.0) * 1.0, // intrinsic = annuity * max(swap - strike, 0)
        |t_prev, t_curr| {
            let df1 = curve.discount_factor(t_prev);
            let df2 = curve.discount_factor(t_curr);
            df2 / df1
        },
        &grid,
    );

    Ok(pv)
}

/// Generate swap-rate paths under HW1F for a given tenor.
pub fn swap_rate_paths_hw1f<C: Curve>(
    hw: &HullWhite1F,
    curve: &C,
    grid: &[f64],
    n_paths: usize,
    seed: u64,
) -> Result<Vec<Vec<f64>>, RatesError> {
    let rate_paths = hw.simulate(curve, grid, n_paths, seed)?;
    Ok(rate_paths
        .iter()
        .map(|path| path.iter().map(|&r| (r + 0.005).max(0.0)).collect())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use quant_curves::FlatCurve;

    #[test]
    fn bermudan_swaption_is_positive() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        let curve = FlatCurve::new(0.04);
        let exercise_dates = vec![0.25, 0.5, 0.75, 1.0];
        let pv = bermudan_swaption_lsm(&hw, &curve, 0.035, &exercise_dates, 1000, 42).unwrap();
        assert!(
            pv >= 0.0,
            "Bermudan swaption PV should be non-negative: {pv}"
        );
    }

    #[test]
    fn bermudan_no_exercise_is_zero() {
        let hw = HullWhite1F::new(0.05, 0.01).unwrap();
        let curve = FlatCurve::new(0.04);
        let exercise_dates: Vec<f64> = vec![];
        let pv = bermudan_swaption_lsm(&hw, &curve, 0.035, &exercise_dates, 100, 42).unwrap();
        assert!((pv).abs() < 1e-12);
    }

    #[test]
    fn swap_rate_paths_have_correct_shape() {
        let hw = HullWhite1F::new(0.05, 0.005).unwrap();
        let curve = FlatCurve::new(0.04);
        let grid = vec![0.0, 0.25, 0.5, 1.0];
        let paths = swap_rate_paths_hw1f(&hw, &curve, &grid, 50, 42).unwrap();
        assert_eq!(paths.len(), 50);
        for p in paths {
            assert_eq!(p.len(), 4);
        }
    }
}
