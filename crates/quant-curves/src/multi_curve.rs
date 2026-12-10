//! Multi-curve framework: separate curves for discounting, projection,
//! and other asset classes.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::Curve;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CurveFamily {
    Ois,
    TenorProjection,
    Dividend,
    Repo,
    Funding,
    Inflation,
    Credit,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CurveId {
    pub family: CurveFamily,
    pub currency: String,
    pub tenor: Option<String>,
}

impl CurveId {
    pub fn ois(currency: &str) -> Self {
        Self {
            family: CurveFamily::Ois,
            currency: currency.to_string(),
            tenor: None,
        }
    }

    pub fn projection(currency: &str, tenor: &str) -> Self {
        Self {
            family: CurveFamily::TenorProjection,
            currency: currency.to_string(),
            tenor: Some(tenor.to_string()),
        }
    }

    pub fn dividend(currency: &str) -> Self {
        Self {
            family: CurveFamily::Dividend,
            currency: currency.to_string(),
            tenor: None,
        }
    }

    pub fn repo(currency: &str) -> Self {
        Self {
            family: CurveFamily::Repo,
            currency: currency.to_string(),
            tenor: None,
        }
    }

    pub fn funding(currency: &str) -> Self {
        Self {
            family: CurveFamily::Funding,
            currency: currency.to_string(),
            tenor: None,
        }
    }

    pub fn inflation(currency: &str) -> Self {
        Self {
            family: CurveFamily::Inflation,
            currency: currency.to_string(),
            tenor: None,
        }
    }

    pub fn credit(currency: &str) -> Self {
        Self {
            family: CurveFamily::Credit,
            currency: currency.to_string(),
            tenor: None,
        }
    }
}

pub struct MultiCurve {
    curves: HashMap<CurveId, Arc<dyn Curve>>,
}

impl MultiCurve {
    pub fn new() -> Self {
        Self {
            curves: HashMap::new(),
        }
    }

    pub fn add_curve(&mut self, id: CurveId, curve: Arc<dyn Curve>) {
        self.curves.insert(id, curve);
    }

    pub fn discount_curve(&self, currency: &str) -> Option<&Arc<dyn Curve>> {
        self.curves.get(&CurveId::ois(currency))
    }

    pub fn projection_curve(&self, currency: &str, tenor: &str) -> Option<&Arc<dyn Curve>> {
        self.curves.get(&CurveId::projection(currency, tenor))
    }

    pub fn get(&self, id: &CurveId) -> Option<&Arc<dyn Curve>> {
        self.curves.get(id)
    }

    pub fn len(&self) -> usize {
        self.curves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.curves.is_empty()
    }
}

impl Default for MultiCurve {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FlatCurve;

    #[test]
    fn add_and_retrieve_ois_curve() {
        let mut mc = MultiCurve::new();
        mc.add_curve(CurveId::ois("USD"), Arc::new(FlatCurve::new(0.05)));
        let c = mc.discount_curve("USD").unwrap();
        assert!((c.zero_rate(1.0) - 0.05).abs() < 1e-12);
    }

    #[test]
    fn add_and_retrieve_projection_curve() {
        let mut mc = MultiCurve::new();
        mc.add_curve(
            CurveId::projection("EUR", "6M"),
            Arc::new(FlatCurve::new(0.03)),
        );
        let c = mc.projection_curve("EUR", "6M").unwrap();
        assert!((c.zero_rate(1.0) - 0.03).abs() < 1e-12);
    }

    #[test]
    fn missing_curve_returns_none() {
        let mc = MultiCurve::new();
        assert!(mc.discount_curve("JPY").is_none());
        assert!(mc.projection_curve("USD", "3M").is_none());
    }

    #[test]
    fn len_tracks_additions() {
        let mut mc = MultiCurve::new();
        assert!(mc.is_empty());
        mc.add_curve(CurveId::ois("USD"), Arc::new(FlatCurve::new(0.05)));
        mc.add_curve(
            CurveId::projection("USD", "3M"),
            Arc::new(FlatCurve::new(0.04)),
        );
        assert_eq!(mc.len(), 2);
    }
}
