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
        valuation_date > self.expiry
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
        valuation_date > self.expiry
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
        valuation_date > self.expiry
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
        valuation_date > self.expiry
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


/// Averaging type for [`AsianOption`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsianAveragingKind {
    Geometric,
    Arithmetic,
}

/// Average-rate Asian option contract (continuous or discrete averaging).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsianOption {
    pub kind: OptionKind,
    pub averaging: AsianAveragingKind,
    pub strike: f64,
    pub expiry: NaiveDate,
    /// `None` = continuous averaging; `Some(n)` = `n` equally spaced discrete fixings.
    pub n_fixings: Option<usize>,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for AsianOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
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

/// Strike convention for [`LookbackOption`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LookbackStrikeKind {
    /// Fixed strike: call pays `max(S_max - K, 0)`, put pays `max(K - S_min, 0)`.
    Fixed,
    /// Floating strike: call pays `S_T - S_min`, put pays `S_max - S_T`.
    Floating,
}

/// Continuous lookback option contract (fixed or floating strike).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookbackOption {
    pub kind: OptionKind,
    pub strike_kind: LookbackStrikeKind,
    /// Fixed strike (ignored for `LookbackStrikeKind::Floating`).
    pub strike: f64,
    /// Observed running extremum (`S_min` for floating call / fixed put; `S_max` for floating put / fixed call).
    /// `None` defaults to current spot.
    pub observed_extremum: Option<f64>,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for LookbackOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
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

/// Variance swap contract (`notional * (realized_var - strike_var)` discounted to valuation date).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VarianceSwap {
    /// Variance notional (`N_var`).
    pub notional: f64,
    /// Contracted variance strike (`K_var = K_vol^2`).
    pub strike_variance: f64,
    pub maturity: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for VarianceSwap {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.maturity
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

/// Coin-margined, coin-settled European inverse option (e.g. OKX / Deribit / Bybit `BTC-USD`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InverseOption {
    pub kind: OptionKind,
    pub strike: f64,
    pub expiry: NaiveDate,
    pub contract_size: f64,
    pub quantity: f64,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    /// Optional expiry forward handle; if `None`, uses `spot_id`.
    pub forward_id: Option<SpotId>,
    /// Optional coin discounting curve (staking/borrow yield); if `None`, uses `r_coin = 0.0`.
    pub coin_discount_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for InverseOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ];
        if let Some(f) = &self.forward_id {
            deps.push(MarketDep::Spot(f.clone()));
        }
        if let Some(c) = &self.coin_discount_curve_id {
            deps.push(MarketDep::Curve(c.clone()));
        }
        deps
    }
}

/// Quanto European vanilla option paying in domestic currency at fixed `fx_rate` (domestic per foreign).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantoVanillaOption {
    pub kind: OptionKind,
    pub strike: f64,
    /// Fixed exchange rate (domestic per foreign) embedded in the quanto payoff.
    pub fx_rate: f64,
    /// Spot–FX correlation `rho(S, FX_dom_per_for)` in `[-1, 1]`.
    pub correlation: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub domestic_curve_id: CurveId,
    pub foreign_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
    pub fx_vol_surface_id: VolSurfaceId,
}

impl Instrument for QuantoVanillaOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::Curve(self.domestic_curve_id.clone()),
            MarketDep::Curve(self.foreign_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
            MarketDep::VolSurface(self.fx_vol_surface_id.clone()),
        ];
        if let Some(q) = &self.dividend_curve_id {
            deps.push(MarketDep::Curve(q.clone()));
        }
        deps
    }
}

/// Continuous double-barrier European option contract (`lower_barrier < upper_barrier`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DoubleBarrierOption {
    pub kind: OptionKind,
    pub barrier_kind: quant_models::double_barrier::DoubleBarrierKind,
    pub strike: f64,
    pub lower_barrier: f64,
    pub upper_barrier: f64,
    pub rebate: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for DoubleBarrierOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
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


/// Forward-start European option: strike resets to `moneyness * S(reset_date)` at `reset_date`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForwardStartOption {
    pub kind: OptionKind,
    pub moneyness: f64,
    pub reset_date: NaiveDate,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for ForwardStartOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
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

/// Simple Chooser option: at `choose_date`, holder picks Call or Put with strike `strike` and `expiry`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChooserOption {
    pub strike: f64,
    pub choose_date: NaiveDate,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for ChooserOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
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

/// Two-asset European spread option paying `max(S1 - S2 - K, 0)` (Call) or `max(K - (S1 - S2), 0)` (Put).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpreadOption {
    pub kind: OptionKind,
    pub strike: f64,
    pub correlation: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot1_id: SpotId,
    pub spot2_id: SpotId,
    pub discount_curve_id: CurveId,
    pub vol1_surface_id: VolSurfaceId,
    pub vol2_surface_id: VolSurfaceId,
}

impl Instrument for SpreadOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Spot(self.spot1_id.clone()),
            MarketDep::Spot(self.spot2_id.clone()),
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::VolSurface(self.vol1_surface_id.clone()),
            MarketDep::VolSurface(self.vol2_surface_id.clone()),
        ]
    }
}

/// American option with explicit discrete cash dividends (valued via jump-adjusted FDM).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DividendAmericanOption {
    pub kind: OptionKind,
    pub strike: f64,
    pub expiry: NaiveDate,
    pub dividends: Vec<quant_models::DiscreteDividend>,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub discount_curve_id: CurveId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for DividendAmericanOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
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

/// Coin-margined dated inverse futures contract (e.g. OKX / Deribit / Bybit `BTC-USD-261225`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InverseFuture {
    pub quantity: f64,
    pub contract_value_usd: f64,
    pub entry_price: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub usd_curve_id: CurveId,
    pub coin_curve_id: Option<CurveId>,
}

impl Instrument for InverseFuture {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::Curve(self.usd_curve_id.clone()),
        ];
        if let Some(c) = &self.coin_curve_id {
            deps.push(MarketDep::Curve(c.clone()));
        }
        deps
    }
}

/// Coin-margined inverse perpetual swap contract (e.g. OKX `BTC-USD-SWAP`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversePerpetual {
    pub quantity: f64,
    pub contract_value_usd: f64,
    pub entry_price: f64,
    pub funding_rate_per_interval: f64,
    pub hours_to_next_funding: f64,
    pub spot_id: SpotId,
}

impl Instrument for InversePerpetual {
    fn is_expired(&self, _valuation_date: NaiveDate) -> bool {
        false
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![MarketDep::Spot(self.spot_id.clone())]
    }
}

/// Coin-margined continuous single-barrier option (`InverseBarrierOption`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InverseBarrierOption {
    pub kind: OptionKind,
    pub barrier_kind: BarrierKind,
    pub strike: f64,
    pub barrier: f64,
    pub rebate_coin: f64,
    pub expiry: NaiveDate,
    pub day_count: DayCountConvention,
    pub spot_id: SpotId,
    pub forward_id: Option<SpotId>,
    pub coin_discount_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for InverseBarrierOption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date > self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = vec![
            MarketDep::Spot(self.spot_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ];
        if let Some(f) = &self.forward_id {
            deps.push(MarketDep::Spot(f.clone()));
        }
        if let Some(c) = &self.coin_discount_curve_id {
            deps.push(MarketDep::Curve(c.clone()));
        }
        deps
    }
}
