pub(crate) mod avg_observation;
pub(crate) mod geared_put;
pub(crate) mod memory_counter;
pub(crate) mod star_effect;

pub use memory_counter::coupon_amount;

use crate::DslError;

/// The coupon trigger of schedule row `idx`.
pub(crate) fn trigger_for_row(triggers: &[f64], idx: usize) -> Result<f64, DslError> {
    triggers.get(idx).copied().ok_or_else(|| {
        let n = memory_counter::period_number(idx);
        DslError::Message(format!("missing coupon trigger for row {n}"))
    })
}
