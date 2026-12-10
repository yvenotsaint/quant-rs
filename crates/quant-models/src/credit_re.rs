//! Credit re-export from quant-credit.
//!
//! Provides convenient access to hazard curve bootstrapping and CDS
//! pricing from the quant-credit crate.

pub use quant_credit::{bootstrap_hazard_from_cds, cds_pv, HazardCurve};
