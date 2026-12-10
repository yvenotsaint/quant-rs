use crate::VolSurface;
use chrono::NaiveDateTime;

/// A versioned volatility surface with metadata for audit and cache invalidation.
pub struct VersionedSurface {
    pub surface_id: String,
    pub version_id: u64,
    pub as_of: NaiveDateTime,
    pub surface: Box<dyn VolSurface>,
}

impl VolSurface for VersionedSurface {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        self.surface.implied_vol(strike, expiry)
    }
}
