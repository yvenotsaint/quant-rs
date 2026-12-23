use crate::basket_op::{mean, AssetBasket, BasketOp};
use crate::DslError;

/// Arithmetic mean of worst-of performance across observation dates.
pub(crate) fn avg_worst_of_performance(
    basket: &AssetBasket<'_>,
    dates: &[u32],
) -> Result<f64, DslError> {
    if dates.is_empty() {
        return Err(DslError::Message("empty avg observation dates".into()));
    }
    let perfs = dates
        .iter()
        .map(|&t| basket.perf(BasketOp::WorstOf, t))
        .collect::<Result<Vec<_>, _>>()?;
    mean(&perfs)
}
