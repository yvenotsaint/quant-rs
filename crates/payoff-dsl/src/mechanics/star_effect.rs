use crate::basket_op::{basket_performance, BasketOp};
use crate::path_perf::PricePath;
use crate::DslError;

/// Best-of star: any single asset at or above `star_barrier_pct` triggers par redemption.
pub fn star_triggered(
    path: &PricePath,
    asset_keys: &[String],
    t: u32,
    star_barrier_pct: f64,
    custom_weights: Option<&[f64]>,
) -> Result<bool, DslError> {
    let best = basket_performance(path, BasketOp::BestOf, asset_keys, t, custom_weights)?;
    Ok(best >= star_barrier_pct)
}
