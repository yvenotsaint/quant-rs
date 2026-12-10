use crate::basket_op::{basket_performance, BasketOp};
use crate::path_perf::PricePath;
use crate::DslError;

/// Arithmetic mean of worst-of performance across observation dates.
pub fn avg_worst_of_performance(
    path: &PricePath,
    asset_keys: &[String],
    dates: &[u32],
    custom_weights: Option<&[f64]>,
) -> Result<f64, DslError> {
    if dates.is_empty() {
        return Err(DslError::Message("empty avg observation dates".into()));
    }
    let sum: f64 = dates
        .iter()
        .map(|&t| basket_performance(path, BasketOp::WorstOf, asset_keys, t, custom_weights))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    Ok(sum / dates.len() as f64)
}
