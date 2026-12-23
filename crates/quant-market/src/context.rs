//! Immutable, lock-free `MarketContext`, `FixingStore`, and `CorrelationMatrix`.
//!
//! Replaces QuantLib's global mutable `Settings::instance().evaluationDate` and
//! `Observer`/`Observable` graph with structurally-shared `Arc` snapshots that are
//! `Clone + Send + Sync` with zero interior mutability.

use chrono::NaiveDate;
use quant_credit::HazardCurve;
use quant_curves::Curve;
use quant_surfaces::VolSurface;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::MarketError;
use crate::keys::{
    CorrelationId, CurveId, FxPair, HazardCurveId, IndexId, InflationCurveId, SpotId, VolSurfaceId,
};

/// Immutable date-keyed historical fixing store for an index (e.g. RUONIA, SOFR, EURIBOR).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FixingStore {
    fixings: BTreeMap<NaiveDate, f64>,
}

impl FixingStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_map(fixings: BTreeMap<NaiveDate, f64>) -> Self {
        Self { fixings }
    }

    /// Return a new `FixingStore` with `(date, value)` inserted/updated.
    pub fn with_fixing(&self, date: NaiveDate, value: f64) -> Self {
        let mut next = self.fixings.clone();
        next.insert(date, value);
        Self { fixings: next }
    }

    /// Exact fixing on `date`, if present.
    pub fn fixing(&self, date: NaiveDate) -> Option<f64> {
        self.fixings.get(&date).copied()
    }

    /// Most recent fixing on or before `date`, if any.
    pub fn latest_on_or_before(&self, date: NaiveDate) -> Option<(NaiveDate, f64)> {
        self.fixings
            .range(..=date)
            .next_back()
            .map(|(&d, &v)| (d, v))
    }

    pub fn len(&self) -> usize {
        self.fixings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fixings.is_empty()
    }
}

/// Immutable symmetric correlation matrix keyed by asset names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrelationMatrix {
    pub names: Vec<String>,
    /// Row-major `n x n` correlation entries in `[-1.0, 1.0]`.
    pub values: Vec<f64>,
}

impl CorrelationMatrix {
    pub fn new(names: Vec<String>, values: Vec<f64>) -> Result<Self, MarketError> {
        let n = names.len();
        let expected = n.saturating_mul(n);
        if values.len() != expected {
            return Err(MarketError::InvalidCorrelation(format!(
                "expected {expected} entries for {n} assets, got {}",
                values.len()
            )));
        }
        for (i, row) in values.chunks(n.max(1)).enumerate() {
            for (j, &v) in row.iter().enumerate() {
                if !v.is_finite() || !(-1.0..=1.0).contains(&v) {
                    return Err(MarketError::InvalidCorrelation(format!(
                        "entry ({i},{j})={v} outside [-1, 1]"
                    )));
                }
            }
        }
        Ok(Self { names, values })
    }

    pub fn dim(&self) -> usize {
        self.names.len()
    }

    pub fn get(&self, i: usize, j: usize) -> Option<f64> {
        let n = self.names.len();
        if i < n && j < n {
            self.values.get(i.checked_mul(n)?.checked_add(j)?).copied()
        } else {
            None
        }
    }

    pub fn get_by_name(&self, a: &str, b: &str) -> Option<f64> {
        let i = self.names.iter().position(|n| n == a)?;
        let j = self.names.iter().position(|n| n == b)?;
        self.get(i, j)
    }
}

/// Immutable, structurally-shared valuation market snapshot.
///
/// Cloning or deriving a bumped `MarketContext` copies only small `BTreeMap` handles
/// and increments `Arc` reference counts for unchanged curves, surfaces, and stores.
#[derive(Clone)]
pub struct MarketContext {
    valuation_date: NaiveDate,
    curves: BTreeMap<CurveId, Arc<dyn Curve>>,
    vol_surfaces: BTreeMap<VolSurfaceId, Arc<dyn VolSurface>>,
    spots: BTreeMap<SpotId, f64>,
    fx_rates: BTreeMap<FxPair, f64>,
    hazard_curves: BTreeMap<HazardCurveId, Arc<HazardCurve>>,
    inflation_curves: BTreeMap<InflationCurveId, Arc<dyn Curve>>,
    fixings: BTreeMap<IndexId, Arc<FixingStore>>,
    correlations: BTreeMap<CorrelationId, Arc<CorrelationMatrix>>,
}

impl std::fmt::Debug for MarketContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarketContext")
            .field("valuation_date", &self.valuation_date)
            .field("curves", &self.curves.keys().collect::<Vec<_>>())
            .field(
                "vol_surfaces",
                &self.vol_surfaces.keys().collect::<Vec<_>>(),
            )
            .field("spots", &self.spots)
            .field("fx_rates", &self.fx_rates)
            .field(
                "hazard_curves",
                &self.hazard_curves.keys().collect::<Vec<_>>(),
            )
            .field(
                "inflation_curves",
                &self.inflation_curves.keys().collect::<Vec<_>>(),
            )
            .field("fixings", &self.fixings.keys().collect::<Vec<_>>())
            .field(
                "correlations",
                &self.correlations.keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl MarketContext {
    /// Create an empty `MarketContext` anchored at `valuation_date`.
    pub fn new(valuation_date: NaiveDate) -> Self {
        Self {
            valuation_date,
            curves: BTreeMap::new(),
            vol_surfaces: BTreeMap::new(),
            spots: BTreeMap::new(),
            fx_rates: BTreeMap::new(),
            hazard_curves: BTreeMap::new(),
            inflation_curves: BTreeMap::new(),
            fixings: BTreeMap::new(),
            correlations: BTreeMap::new(),
        }
    }

    pub fn valuation_date(&self) -> NaiveDate {
        self.valuation_date
    }

    // ── Immutable derivations ────────────────────────────────────────────────

    pub fn with_valuation_date(&self, valuation_date: NaiveDate) -> Self {
        let mut next = self.clone();
        next.valuation_date = valuation_date;
        next
    }

    pub fn with_curve(&self, id: impl Into<CurveId>, curve: Arc<dyn Curve>) -> Self {
        let mut next = self.clone();
        next.curves.insert(id.into(), curve);
        next
    }

    pub fn with_vol_surface(
        &self,
        id: impl Into<VolSurfaceId>,
        surface: Arc<dyn VolSurface>,
    ) -> Self {
        let mut next = self.clone();
        next.vol_surfaces.insert(id.into(), surface);
        next
    }

    pub fn with_spot(&self, id: impl Into<SpotId>, value: f64) -> Self {
        let mut next = self.clone();
        next.spots.insert(id.into(), value);
        next
    }

    pub fn with_fx(&self, pair: FxPair, rate: f64) -> Self {
        let mut next = self.clone();
        next.fx_rates.insert(pair, rate);
        next
    }

    pub fn with_hazard_curve(&self, id: impl Into<HazardCurveId>, curve: Arc<HazardCurve>) -> Self {
        let mut next = self.clone();
        next.hazard_curves.insert(id.into(), curve);
        next
    }

    pub fn with_inflation_curve(
        &self,
        id: impl Into<InflationCurveId>,
        curve: Arc<dyn Curve>,
    ) -> Self {
        let mut next = self.clone();
        next.inflation_curves.insert(id.into(), curve);
        next
    }

    pub fn with_fixing_store(&self, index: impl Into<IndexId>, store: Arc<FixingStore>) -> Self {
        let mut next = self.clone();
        next.fixings.insert(index.into(), store);
        next
    }

    pub fn with_fixing(&self, index: impl Into<IndexId>, date: NaiveDate, value: f64) -> Self {
        let key = index.into();
        let updated = match self.fixings.get(&key) {
            Some(existing) => existing.with_fixing(date, value),
            None => FixingStore::new().with_fixing(date, value),
        };
        let mut next = self.clone();
        next.fixings.insert(key, Arc::new(updated));
        next
    }

    pub fn with_correlation(
        &self,
        id: impl Into<CorrelationId>,
        matrix: Arc<CorrelationMatrix>,
    ) -> Self {
        let mut next = self.clone();
        next.correlations.insert(id.into(), matrix);
        next
    }

    // ── Read accessors ───────────────────────────────────────────────────────

    pub fn curve(&self, id: &CurveId) -> Result<&dyn Curve, MarketError> {
        self.curves
            .get(id)
            .map(|c| c.as_ref())
            .ok_or_else(|| MarketError::MissingCurve(id.0.clone()))
    }

    pub fn curve_arc(&self, id: &CurveId) -> Result<Arc<dyn Curve>, MarketError> {
        self.curves
            .get(id)
            .cloned()
            .ok_or_else(|| MarketError::MissingCurve(id.0.clone()))
    }

    pub fn curves(&self) -> &BTreeMap<CurveId, Arc<dyn Curve>> {
        &self.curves
    }

    pub fn vol_surface(&self, id: &VolSurfaceId) -> Result<&dyn VolSurface, MarketError> {
        self.vol_surfaces
            .get(id)
            .map(|v| v.as_ref())
            .ok_or_else(|| MarketError::MissingVolSurface(id.0.clone()))
    }

    pub fn vol_surface_arc(&self, id: &VolSurfaceId) -> Result<Arc<dyn VolSurface>, MarketError> {
        self.vol_surfaces
            .get(id)
            .cloned()
            .ok_or_else(|| MarketError::MissingVolSurface(id.0.clone()))
    }

    pub fn vol_surfaces(&self) -> &BTreeMap<VolSurfaceId, Arc<dyn VolSurface>> {
        &self.vol_surfaces
    }

    pub fn spot(&self, id: &SpotId) -> Result<f64, MarketError> {
        self.spots
            .get(id)
            .copied()
            .ok_or_else(|| MarketError::MissingSpot(id.0.clone()))
    }

    pub fn spots(&self) -> &BTreeMap<SpotId, f64> {
        &self.spots
    }

    pub fn fx_rate(&self, pair: &FxPair) -> Result<f64, MarketError> {
        if pair.base == pair.quote {
            return Ok(1.0);
        }
        if let Some(&rate) = self.fx_rates.get(pair) {
            return Ok(rate);
        }
        let inv = FxPair::new(pair.quote.clone(), pair.base.clone());
        if let Some(&rate) = self.fx_rates.get(&inv) {
            if rate > 0.0 {
                return Ok(1.0 / rate);
            }
        }
        Err(MarketError::MissingFxPair(pair.to_string()))
    }

    pub fn hazard_curve(&self, id: &HazardCurveId) -> Result<&HazardCurve, MarketError> {
        self.hazard_curves
            .get(id)
            .map(|h| h.as_ref())
            .ok_or_else(|| MarketError::MissingHazardCurve(id.0.clone()))
    }

    pub fn hazard_curve_arc(&self, id: &HazardCurveId) -> Result<Arc<HazardCurve>, MarketError> {
        self.hazard_curves
            .get(id)
            .cloned()
            .ok_or_else(|| MarketError::MissingHazardCurve(id.0.clone()))
    }

    pub fn inflation_curve(&self, id: &InflationCurveId) -> Result<&dyn Curve, MarketError> {
        self.inflation_curves
            .get(id)
            .map(|c| c.as_ref())
            .ok_or_else(|| MarketError::MissingInflationCurve(id.0.clone()))
    }

    pub fn fixing_store(&self, index: &IndexId) -> Result<&FixingStore, MarketError> {
        self.fixings
            .get(index)
            .map(|s| s.as_ref())
            .ok_or_else(|| MarketError::MissingFixingStore(index.0.clone()))
    }

    pub fn fixing(&self, index: &IndexId, date: NaiveDate) -> Result<f64, MarketError> {
        let store = self.fixing_store(index)?;
        store
            .fixing(date)
            .ok_or_else(|| MarketError::MissingFixing {
                index: index.0.clone(),
                date,
            })
    }

    pub fn correlation(&self, id: &CorrelationId) -> Result<&CorrelationMatrix, MarketError> {
        self.correlations
            .get(id)
            .map(|m| m.as_ref())
            .ok_or_else(|| MarketError::MissingCorrelation(id.0.clone()))
    }
}
