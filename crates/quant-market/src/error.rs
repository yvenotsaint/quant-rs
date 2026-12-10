//! Error types for `quant-market`.

use chrono::NaiveDate;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum MarketError {
    #[error("missing curve: {0}")]
    MissingCurve(String),
    #[error("missing vol surface: {0}")]
    MissingVolSurface(String),
    #[error("missing spot: {0}")]
    MissingSpot(String),
    #[error("missing FX pair: {0}")]
    MissingFxPair(String),
    #[error("missing hazard curve: {0}")]
    MissingHazardCurve(String),
    #[error("missing inflation curve: {0}")]
    MissingInflationCurve(String),
    #[error("missing fixing store for index: {0}")]
    MissingFixingStore(String),
    #[error("missing fixing for index {index} on {date}")]
    MissingFixing { index: String, date: NaiveDate },
    #[error("missing correlation matrix: {0}")]
    MissingCorrelation(String),
    #[error("missing quote in market graph: {0}")]
    MissingQuote(String),
    #[error("invalid correlation matrix: {0}")]
    InvalidCorrelation(String),
    #[error("cyclic dependency detected in market graph involving: {0}")]
    CyclicDependency(String),
    #[error("market builder failed for {node}: {reason}")]
    BuildFailed { node: String, reason: String },
    #[error("invalid bump parameter: {0}")]
    InvalidBump(String),
}
