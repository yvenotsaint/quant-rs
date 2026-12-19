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

/// Synthetic CDO tranche contract (homogeneous portfolio under Gaussian LHP copula).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyntheticCdo {
    pub side: ProtectionSide,
    pub notional: f64,
    /// Lower attachment point in `[0, 1)` (e.g. `0.03` for 3–7% mezzanine).
    pub attachment: f64,
    /// Upper detachment point in `(attachment, 1]`.
    pub detachment: f64,
    pub running_spread: f64,
    pub recovery_rate: f64,
    /// Asset correlation `rho` in `[0, 1)`.
    pub correlation: f64,
    pub maturity_date: NaiveDate,
    pub payment_frequency: usize,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub hazard_curve_id: HazardCurveId,
}

impl Instrument for SyntheticCdo {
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

/// European Credit Default Swap Option (payer = right to buy protection, receiver = right to sell).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CdsOption {
    /// `ProtectionSide::Buyer` = payer swaption (right to buy protection at `strike_spread`);
    /// `ProtectionSide::Seller` = receiver swaption (right to sell protection at `strike_spread`).
    pub side: ProtectionSide,
    pub notional: f64,
    pub strike_spread: f64,
    pub recovery_rate: f64,
    pub option_expiry: NaiveDate,
    pub cds_maturity: NaiveDate,
    pub payment_frequency: usize,
    pub day_count: DayCountConvention,
    /// If `true`, option knocks out upon default prior to `option_expiry` (no front-end protection).
    pub knock_out_on_default: bool,
    pub discount_curve_id: CurveId,
    pub hazard_curve_id: HazardCurveId,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for CdsOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.option_expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::HazardCurve(self.hazard_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ]
    }
}


/// Nth-to-Default credit basket swap (e.g. `nth = 1` for First-to-Default basket).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NthToDefaultBasket {
    pub side: ProtectionSide,
    /// Order of default (`1` = first-to-default, `2` = second-to-default, ..., `<= hazard_curve_ids.len()`).
    pub nth: usize,
    pub notional: f64,
    pub running_spread: f64,
    pub recovery_rate: f64,
    /// Single-factor Gaussian copula asset correlation `rho in [0, 1)`.
    pub correlation: f64,
    pub maturity_date: NaiveDate,
    pub payment_frequency: usize,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub hazard_curve_ids: Vec<HazardCurveId>,
}

impl Instrument for NthToDefaultBasket {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.maturity_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![MarketDep::Curve(self.discount_curve_id.clone())];
        for h in &self.hazard_curve_ids {
            deps.push(MarketDep::HazardCurve(h.clone()));
        }
        deps
    }
}
