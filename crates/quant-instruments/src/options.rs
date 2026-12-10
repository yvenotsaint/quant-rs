//! Pure option contract definitions (European, American, Barrier, Digital).

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_market::{CurveId, SpotId, VolSurfaceId};
use quant_models::OptionKind;
use serde::{Deserialize, Serialize};

use crate::traits::{Instrument, MarketDep};

/// Vanilla European option contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EuropeanOption {
    pub kind: OptionKind,
    pub strike: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for EuropeanOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ];
        if let Some(q) = &self.dividend_curve_id {
            deps.push(MarketDep::Curve(q.clone()));
        }
        deps
    }
}

/// Vanilla American option contract (early exercise up to `expiry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AmericanOption {
    pub kind: OptionKind,
    pub strike: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for AmericanOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ];
        if let Some(q) = &self.dividend_curve_id {
            deps.push(MarketDep::Curve(q.clone()));
        }
        deps
    }
}

/// Barrier direction and knock-in / knock-out type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarrierKind {
    DownIn,
    DownOut,
    UpIn,
    UpOut,
}

/// Single-barrier European option contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarrierOption {
    pub kind: OptionKind,
    pub barrier_kind: BarrierKind,
    pub strike: f64,
    pub barrier: f64,
    pub rebate: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for BarrierOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ];
        if let Some(q) = &self.dividend_curve_id {
            deps.push(MarketDep::Curve(q.clone()));
        }
        deps
    }
}

/// Cash-or-nothing digital option contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DigitalOption {
    pub kind: OptionKind,
    pub strike: f64,
    pub cash_payout: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for DigitalOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ];
        if let Some(q) = &self.dividend_curve_id {
            deps.push(MarketDep::Curve(q.clone()));
        }
        deps
    }
}
