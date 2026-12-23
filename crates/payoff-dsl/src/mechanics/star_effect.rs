use crate::basket_op::{AssetBasket, BasketOp};
use crate::DslError;

/// Best-of star: any single asset at or above `star_barrier_pct` triggers par redemption.
pub(crate) fn star_triggered(
    basket: &AssetBasket<'_>,
    t: u32,
    star_barrier_pct: f64,
) -> Result<bool, DslError> {
    Ok(basket.perf(BasketOp::BestOf, t)? >= star_barrier_pct)
}
