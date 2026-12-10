use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DslError;

/// Simulated market path: underlier → prices by day offset from pricing date.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PricePath {
    pub prices: BTreeMap<String, BTreeMap<u32, f64>>,
    #[serde(default)]
    pub initial_prices: BTreeMap<String, f64>,
    /// Credit default time (day offset) per hazard key; `f64::INFINITY` = no default.
    #[serde(default)]
    pub hazard_times: BTreeMap<String, f64>,
}

impl PricePath {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, underlier: &str, t: u32, price: f64) {
        self.prices
            .entry(underlier.to_string())
            .or_default()
            .insert(t, price);
        if t == 0 {
            self.initial_prices
                .entry(underlier.to_string())
                .or_insert(price);
        }
    }

    pub fn set_initial(&mut self, underlier: &str, s0: f64) {
        self.initial_prices.insert(underlier.to_string(), s0);
    }

    pub fn get(&self, underlier: &str, t: u32) -> Result<f64, DslError> {
        self.prices
            .get(underlier)
            .ok_or_else(|| DslError::UnknownUnderlier(underlier.to_string()))?
            .get(&t)
            .copied()
            .ok_or(DslError::MissingObservation(t))
    }

    /// Performance `S(t) / S(0)` for an asset key.
    pub fn set_hazard_time(&mut self, key: &str, tau_days: f64) {
        self.hazard_times.insert(key.to_string(), tau_days);
    }

    /// Default time in days for a hazard path key (`f64::INFINITY` if unset).
    pub fn hazard_time(&self, key: &str) -> Result<f64, DslError> {
        Ok(self
            .hazard_times
            .get(key)
            .copied()
            .unwrap_or(f64::INFINITY))
    }

    pub fn perf(&self, asset: &str, t: u32) -> Result<f64, DslError> {
        let s0 = self
            .initial_prices
            .get(asset)
            .copied()
            .or_else(|| self.prices.get(asset)?.get(&0).copied())
            .ok_or_else(|| DslError::UnknownUnderlier(asset.to_string()))?;
        if s0 <= 0.0 {
            return Err(DslError::Message(format!("non-positive S0 for {asset}")));
        }
        let st = self.get(asset, t)?;
        Ok(st / s0)
    }
}

/// Build `asset_1` … `asset_n` keys.
pub fn asset_keys(n_assets: usize) -> Vec<String> {
    (1..=n_assets).map(|i| format!("asset_{i}")).collect()
}
