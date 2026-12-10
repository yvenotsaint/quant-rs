//! Credit and structured-product contracts (`CreditDefaultSwap`, `StructuredNote`).

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_market::{CorrelationId, CurveId, HazardCurveId, SpotId, VolSurfaceId};
use serde::{Deserialize, Serialize};

use crate::traits::{Instrument, MarketDep};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtectionSide {
    Buyer,
    Seller,
}

/// Single-name Credit Default Swap contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreditDefaultSwap {
    pub side: ProtectionSide,
    pub notional: f64,
    pub running_spread: f64,
    pub recovery_rate: f64,
    pub maturity_date: NaiveDate,
    pub premium_frequency: usize,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub hazard_curve_id: HazardCurveId,
}

impl Instrument for CreditDefaultSwap {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.maturity_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::HazardCurve(self.hazard_curve_id.clone()),
        ]
    }
}

/// Declarative structured-product note backed by `payoff-dsl::Payoff` IR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructuredNote {
    pub payoff: payoff_dsl::Payoff,
    pub underlyings: Vec<SpotId>,
    pub vol_surfaces: Vec<VolSurfaceId>,
    pub discount_curve_id: CurveId,
    pub correlation_id: Option<CorrelationId>,
    /// Observation dates (ascending); the last date is maturity.
    pub observation_dates: Vec<NaiveDate>,
    pub day_count: DayCountConvention,
}

impl Instrument for StructuredNote {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.observation_dates
            .last()
            .map(|&m| valuation_date >= m)
            .unwrap_or(true)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = Vec::new();
        for s in &self.underlyings {
            deps.push(MarketDep::Spot(s.clone()));
        }
        for v in &self.vol_surfaces {
            deps.push(MarketDep::VolSurface(v.clone()));
        }
        deps.push(MarketDep::Curve(self.discount_curve_id.clone()));
        if let Some(c) = &self.correlation_id {
            deps.push(MarketDep::Correlation(c.clone()));
        }
        deps
    }
}
