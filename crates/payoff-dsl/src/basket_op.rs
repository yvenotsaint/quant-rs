use serde::{Deserialize, Serialize};

use crate::path_perf::PricePath;
use crate::DslError;

/// Basket aggregation for performance-space triggers and payoffs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BasketOp {
    WorstOf,
    BestOf,
    EqualWeightedBasketAverage,
    /// Weighted sum of asset performances; requires `custom_weights` (same length as `asset_keys`).
    Custom,
}

/// Performance `S(t)/S(0)` aggregated per basket operator.
pub fn basket_performance(
    path: &PricePath,
    op: BasketOp,
    asset_keys: &[String],
    t: u32,
    custom_weights: Option<&[f64]>,
) -> Result<f64, DslError> {
    if asset_keys.is_empty() {
        return Err(DslError::Message("empty asset basket".into()));
    }
    match op {
        BasketOp::WorstOf => {
            let mut min = f64::INFINITY;
            for key in asset_keys {
                let p = path.perf(key, t)?;
                min = min.min(p);
            }
            Ok(min)
        }
        BasketOp::BestOf => {
            let mut max = f64::NEG_INFINITY;
            for key in asset_keys {
                let p = path.perf(key, t)?;
                max = max.max(p);
            }
            Ok(max)
        }
        BasketOp::EqualWeightedBasketAverage => {
            let sum: f64 = asset_keys
                .iter()
                .map(|k| path.perf(k, t))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .sum();
            Ok(sum / asset_keys.len() as f64)
        }
        BasketOp::Custom => {
            let weights = custom_weights.ok_or_else(|| {
                DslError::Message("BasketOp::Custom requires custom_weights".into())
            })?;
            if weights.len() != asset_keys.len() {
                return Err(DslError::Message(format!(
                    "custom_weights length {} != asset count {}",
                    weights.len(),
                    asset_keys.len()
                )));
            }
            let mut weighted = 0.0;
            for (key, &w) in asset_keys.iter().zip(weights.iter()) {
                weighted += w * path.perf(key, t)?;
            }
            Ok(weighted)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_perf::asset_keys;

    #[test]
    fn custom_weighted_basket_performance() {
        let mut p = PricePath::new();
        p.insert("asset_1", 0, 100.0);
        p.insert("asset_1", 10, 120.0);
        p.insert("asset_2", 0, 100.0);
        p.insert("asset_2", 10, 80.0);
        let keys = asset_keys(2);
        let perf = basket_performance(&p, BasketOp::Custom, &keys, 10, Some(&[0.75, 0.25])).unwrap();
        assert!((perf - 1.1).abs() < 1e-9);
    }

    #[test]
    fn custom_requires_weights() {
        let mut p = PricePath::new();
        p.insert("asset_1", 0, 100.0);
        p.insert("asset_1", 10, 100.0);
        let keys = asset_keys(1);
        let err = basket_performance(&p, BasketOp::Custom, &keys, 10, None).unwrap_err();
        assert!(matches!(err, DslError::Message(_)));
    }
}
