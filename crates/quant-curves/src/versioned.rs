//! Curve versioning: wraps a curve with metadata for audit and caching.

use std::fmt;
use std::sync::Arc;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

use crate::Curve;

pub struct VersionedCurve {
    pub curve_id: String,
    pub version_id: u64,
    pub as_of: NaiveDateTime,
    pub curve: Arc<dyn Curve>,
}

impl VersionedCurve {
    pub fn new(
        curve_id: String,
        version_id: u64,
        as_of: NaiveDateTime,
        curve: Arc<dyn Curve>,
    ) -> Self {
        Self {
            curve_id,
            version_id,
            as_of,
            curve,
        }
    }
}

impl fmt::Debug for VersionedCurve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VersionedCurve")
            .field("curve_id", &self.curve_id)
            .field("version_id", &self.version_id)
            .field("as_of", &self.as_of)
            .finish()
    }
}

impl Clone for VersionedCurve {
    fn clone(&self) -> Self {
        Self {
            curve_id: self.curve_id.clone(),
            version_id: self.version_id,
            as_of: self.as_of,
            curve: Arc::clone(&self.curve),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct VersionedCurveSerde {
    pub curve_id: String,
    pub version_id: u64,
    pub as_of: NaiveDateTime,
}

impl Serialize for VersionedCurve {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        VersionedCurveSerde {
            curve_id: self.curve_id.clone(),
            version_id: self.version_id,
            as_of: self.as_of,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for VersionedCurve {
    fn deserialize<D: serde::Deserializer<'de>>(_d: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom(
            "VersionedCurve cannot be deserialized without a curve registry",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FlatCurve;
    use chrono::NaiveDate;

    #[test]
    fn versioned_curve_stores_metadata() {
        let dt = NaiveDate::from_ymd_opt(2025, 1, 15)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let vc = VersionedCurve::new("USD-OIS".into(), 42, dt, Arc::new(FlatCurve::new(0.05)));
        assert_eq!(vc.curve_id, "USD-OIS");
        assert_eq!(vc.version_id, 42);
        assert_eq!(vc.as_of, dt);
    }

    #[test]
    fn versioned_curve_delegates_zero_rate() {
        let dt = NaiveDate::from_ymd_opt(2025, 1, 15)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let vc = VersionedCurve::new("test".into(), 1, dt, Arc::new(FlatCurve::new(0.03)));
        assert!((vc.curve.zero_rate(5.0) - 0.03).abs() < 1e-12);
    }

    #[test]
    fn versioned_curve_clone_shares_arc() {
        let dt = NaiveDate::from_ymd_opt(2025, 1, 15)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let vc = VersionedCurve::new("test".into(), 1, dt, Arc::new(FlatCurve::new(0.04)));
        let vc2 = vc.clone();
        assert!(Arc::ptr_eq(&vc.curve, &vc2.curve));
    }
}
