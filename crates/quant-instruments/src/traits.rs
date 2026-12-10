//! Core QuantLib-style `Instrument` and `PricingEngine` trait abstractions.
//!
//! Contracts (`Instrument`) hold only legal/economic terms and market dependency declarations;
//! valuation models and numerical methods live strictly in `PricingEngine<I>` implementations.

use chrono::NaiveDate;
use quant_market::{
    CorrelationId, CurveId, HazardCurveId, IndexId, MarketContext, MarketError, SpotId,
    VolSurfaceId,
};
use quant_models::Greeks;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Error returned by any [`PricingEngine`].
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("market error: {0}")]
    Market(#[from] MarketError),
    #[error("convention error: {0}")]
    Convention(#[from] pe_conventions::ConventionError),
    #[error("model error: {0}")]
    Model(#[from] quant_models::ModelError),
    #[error("invalid instrument or engine input: {0}")]
    InvalidInput(String),
    #[error("numerical failure: {0}")]
    Numerical(String),
}

/// Declarative market dependency required to value an [`Instrument`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MarketDep {
    Spot(SpotId),
    Curve(CurveId),
    VolSurface(VolSurfaceId),
    HazardCurve(HazardCurveId),
    Index(IndexId),
    Correlation(CorrelationId),
}

/// Standardized valuation result returned by every [`PricingEngine`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PricingResult {
    pub npv: f64,
    pub greeks: Option<Greeks>,
    /// Extensible engine-specific diagnostics (analogous to QuantLib's `additionalResults`,
    /// e.g. `clean_price`, `dirty_price`, `accrued_interest`, `fair_rate`, `fixed_leg_npv`, `std_error`).
    pub additional_results: BTreeMap<String, f64>,
}

impl PricingResult {
    pub fn from_npv(npv: f64) -> Self {
        Self {
            npv,
            greeks: None,
            additional_results: BTreeMap::new(),
        }
    }

    pub fn from_greeks(greeks: Greeks) -> Self {
        Self {
            npv: greeks.price,
            greeks: Some(greeks),
            additional_results: BTreeMap::new(),
        }
    }

    pub fn with_result(mut self, key: impl Into<String>, value: f64) -> Self {
        self.additional_results.insert(key.into(), value);
        self
    }

    pub fn result(&self, key: &str) -> Option<f64> {
        self.additional_results.get(key).copied()
    }
}

/// Pure financial contract specification (no pricing or numerical logic).
pub trait Instrument: Send + Sync {
    /// Returns `true` if all cashflows / exercise rights have expired on or before `valuation_date`.
    fn is_expired(&self, valuation_date: NaiveDate) -> bool;

    /// Declares all market handles needed to value this instrument.
    fn market_dependencies(&self) -> Vec<MarketDep>;
}

/// Model + numerical method capable of valuing an [`Instrument`] against an immutable [`MarketContext`].
pub trait PricingEngine<I: Instrument>: Send + Sync {
    fn price(&self, instrument: &I, ctx: &MarketContext) -> Result<PricingResult, EngineError>;
}
