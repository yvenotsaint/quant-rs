//! Fixed-income and interest-rate contracts (Bonds, Swaps, OIS, Caps/Floors, Swaptions).

use chrono::NaiveDate;
use pe_conventions::{
    ConventionError, DayCountConvention, FinancialCalendar, Frequency, RollConvention, StubRule,
};
use quant_market::{CurveId, VolSurfaceId};
use serde::{Deserialize, Serialize};

use crate::cashflows::{generate_fixed_leg, generate_floating_leg, CashFlow, IndexSpec, Leg};
use crate::traits::{Instrument, MarketDep};

/// Fixed-rate coupon bond with dated schedule and par redemption.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixedRateBond {
    pub issue_date: NaiveDate,
    pub maturity_date: NaiveDate,
    pub face_value: f64,
    pub coupon_rate: f64,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub cashflows: Leg,
}

impl FixedRateBond {
    #[allow(clippy::too_many_arguments)]
    pub fn from_schedule(
        issue_date: NaiveDate,
        maturity_date: NaiveDate,
        face_value: f64,
        coupon_rate: f64,
        frequency: Frequency,
        calendar: FinancialCalendar,
        roll: RollConvention,
        day_count: DayCountConvention,
        stub: StubRule,
        discount_curve_id: impl Into<CurveId>,
    ) -> Result<Self, ConventionError> {
        let mut cashflows = generate_fixed_leg(
            issue_date,
            maturity_date,
            face_value,
            coupon_rate,
            frequency,
            calendar,
            roll,
            day_count,
            stub,
            0,
        )?;
        let final_pay = cashflows
            .last()
            .map(|c| c.payment_date())
            .unwrap_or(maturity_date);
        cashflows.push(CashFlow::Redemption {
            payment_date: final_pay,
            amount: face_value,
        });
        Ok(Self {
            issue_date,
            maturity_date,
            face_value,
            coupon_rate,
            day_count,
            discount_curve_id: discount_curve_id.into(),
            cashflows,
        })
    }
}

impl Instrument for FixedRateBond {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.cashflows
            .iter()
            .all(|cf| cf.payment_date() <= valuation_date)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![MarketDep::Curve(self.discount_curve_id.clone())]
    }
}

/// Zero-coupon bond paying `face_value` at `maturity_date`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZeroCouponBond {
    pub maturity_date: NaiveDate,
    pub face_value: f64,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
}

impl Instrument for ZeroCouponBond {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.maturity_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![MarketDep::Curve(self.discount_curve_id.clone())]
    }
}

/// Floating-rate note (FRN) paying `index + spread` with par redemption at maturity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FloatingRateBond {
    pub issue_date: NaiveDate,
    pub maturity_date: NaiveDate,
    pub face_value: f64,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub index: IndexSpec,
    pub cashflows: Leg,
}

impl FloatingRateBond {
    #[allow(clippy::too_many_arguments)]
    pub fn from_schedule(
        issue_date: NaiveDate,
        maturity_date: NaiveDate,
        face_value: f64,
        spread: f64,
        index: IndexSpec,
        frequency: Frequency,
        calendar: FinancialCalendar,
        roll: RollConvention,
        day_count: DayCountConvention,
        stub: StubRule,
        discount_curve_id: impl Into<CurveId>,
    ) -> Result<Self, ConventionError> {
        let mut cashflows = generate_floating_leg(
            issue_date,
            maturity_date,
            face_value,
            spread,
            index.clone(),
            frequency,
            calendar,
            roll,
            day_count,
            stub,
            0,
        )?;
        let final_pay = cashflows
            .last()
            .map(|c| c.payment_date())
            .unwrap_or(maturity_date);
        cashflows.push(CashFlow::Redemption {
            payment_date: final_pay,
            amount: face_value,
        });
        Ok(Self {
            issue_date,
            maturity_date,
            face_value,
            day_count,
            discount_curve_id: discount_curve_id.into(),
            index,
            cashflows,
        })
    }
}

impl Instrument for FloatingRateBond {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.cashflows
            .iter()
            .all(|cf| cf.payment_date() <= valuation_date)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::Curve(self.index.forward_curve_id.clone()),
            MarketDep::Index(self.index.id.clone()),
        ]
    }
}

/// Payer pays fixed / receives floating; Receiver receives fixed / pays floating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwapSide {
    Payer,
    Receiver,
}

/// Vanilla fixed-vs-floating interest rate swap (single or dual-curve).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VanillaSwap {
    pub side: SwapSide,
    pub notional: f64,
    pub fixed_rate: f64,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub index: IndexSpec,
    pub fixed_leg: Leg,
    pub float_leg: Leg,
}

impl VanillaSwap {
    #[allow(clippy::too_many_arguments)]
    pub fn from_schedule(
        side: SwapSide,
        effective: NaiveDate,
        termination: NaiveDate,
        notional: f64,
        fixed_rate: f64,
        fixed_freq: Frequency,
        float_freq: Frequency,
        calendar: FinancialCalendar,
        roll: RollConvention,
        fixed_dc: DayCountConvention,
        float_dc: DayCountConvention,
        index: IndexSpec,
        discount_curve_id: impl Into<CurveId>,
    ) -> Result<Self, ConventionError> {
        let fixed_leg = generate_fixed_leg(
            effective,
            termination,
            notional,
            fixed_rate,
            fixed_freq,
            calendar,
            roll,
            fixed_dc,
            StubRule::ShortInitial,
            0,
        )?;
        let float_leg = generate_floating_leg(
            effective,
            termination,
            notional,
            0.0,
            index.clone(),
            float_freq,
            calendar,
            roll,
            float_dc,
            StubRule::ShortInitial,
            0,
        )?;
        Ok(Self {
            side,
            notional,
            fixed_rate,
            day_count: fixed_dc,
            discount_curve_id: discount_curve_id.into(),
            index,
            fixed_leg,
            float_leg,
        })
    }
}

impl Instrument for VanillaSwap {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        let fixed_done = self
            .fixed_leg
            .iter()
            .all(|cf| cf.payment_date() <= valuation_date);
        let float_done = self
            .float_leg
            .iter()
            .all(|cf| cf.payment_date() <= valuation_date);
        fixed_done && float_done
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::Curve(self.index.forward_curve_id.clone()),
            MarketDep::Index(self.index.id.clone()),
        ]
    }
}

/// Overnight-Indexed Swap (OIS) — e.g. RUONIA, SOFR, ESTR.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OisSwap {
    pub inner: VanillaSwap,
}

impl OisSwap {
    #[allow(clippy::too_many_arguments)]
    pub fn from_schedule(
        side: SwapSide,
        effective: NaiveDate,
        termination: NaiveDate,
        notional: f64,
        fixed_rate: f64,
        frequency: Frequency,
        calendar: FinancialCalendar,
        roll: RollConvention,
        day_count: DayCountConvention,
        overnight_index: IndexSpec,
        discount_curve_id: impl Into<CurveId>,
    ) -> Result<Self, ConventionError> {
        Ok(Self {
            inner: VanillaSwap::from_schedule(
                side,
                effective,
                termination,
                notional,
                fixed_rate,
                frequency,
                frequency,
                calendar,
                roll,
                day_count,
                day_count,
                overnight_index,
                discount_curve_id,
            )?,
        })
    }
}

impl Instrument for OisSwap {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.inner.is_expired(valuation_date)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        self.inner.market_dependencies()
    }
}

/// European swaption (option to enter a `VanillaSwap` at `expiry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Swaption {
    pub expiry: NaiveDate,
    pub underlying: VanillaSwap,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for Swaption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.expiry
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = self.underlying.market_dependencies();
        deps.push(MarketDep::VolSurface(self.vol_surface_id.clone()));
        deps
    }
}

/// Interest-rate cap or floor kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapFloorKind {
    Cap,
    Floor,
}

/// Interest-rate Cap or Floor (strip of caplets / floorlets over a floating schedule).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapFloor {
    pub kind: CapFloorKind,
    pub notional: f64,
    pub strike: f64,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub vol_surface_id: VolSurfaceId,
    pub index: IndexSpec,
    pub leg: Leg,
}

impl CapFloor {
    #[allow(clippy::too_many_arguments)]
    pub fn from_schedule(
        kind: CapFloorKind,
        effective: NaiveDate,
        termination: NaiveDate,
        notional: f64,
        strike: f64,
        frequency: Frequency,
        calendar: FinancialCalendar,
        roll: RollConvention,
        day_count: DayCountConvention,
        index: IndexSpec,
        discount_curve_id: impl Into<CurveId>,
        vol_surface_id: impl Into<VolSurfaceId>,
    ) -> Result<Self, ConventionError> {
        let leg = generate_floating_leg(
            effective,
            termination,
            notional,
            0.0,
            index.clone(),
            frequency,
            calendar,
            roll,
            day_count,
            StubRule::ShortInitial,
            0,
        )?;
        Ok(Self {
            kind,
            notional,
            strike,
            day_count,
            discount_curve_id: discount_curve_id.into(),
            vol_surface_id: vol_surface_id.into(),
            index,
            leg,
        })
    }
}

impl Instrument for CapFloor {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.leg.iter().all(|cf| cf.payment_date() <= valuation_date)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::Curve(self.index.forward_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ]
    }
}


/// Forward Rate Agreement (FRA) on a forward rate over `[start_date, end_date]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForwardRateAgreement {
    /// `true` = long FRA (pays fixed `strike_rate`, receives floating forward rate).
    pub is_long: bool,
    pub notional: f64,
    pub strike_rate: f64,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub forward_curve_id: CurveId,
}

impl Instrument for ForwardRateAgreement {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.end_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::Curve(self.forward_curve_id.clone()),
        ]
    }
}

/// Bermudan swaption exercisable on any date in `exercise_dates` into `underlying`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BermudanSwaption {
    pub underlying: VanillaSwap,
    /// Ascending exercise dates.
    pub exercise_dates: Vec<NaiveDate>,
    pub day_count: DayCountConvention,
}

impl Instrument for BermudanSwaption {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.exercise_dates
            .last()
            .map(|&d| valuation_date > d)
            .unwrap_or(true)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        self.underlying.market_dependencies()
    }
}

/// Single call or put date on a [`CallableFixedRateBond`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CallabilityEntry {
    pub date: NaiveDate,
    /// Clean call/put strike price (in same units as `bond.face`, e.g. `100.0`).
    pub clean_price: f64,
    /// `true` = issuer call (caps bond value); `false` = holder put (floors bond value).
    pub is_call: bool,
}

/// Fixed-rate bond with embedded issuer call and/or holder put schedule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallableFixedRateBond {
    pub bond: FixedRateBond,
    pub callability: Vec<CallabilityEntry>,
}

impl Instrument for CallableFixedRateBond {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.bond.is_expired(valuation_date)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        self.bond.market_dependencies()
    }
}


/// Cross-currency swap paying `pay_leg` in foreign currency and receiving `receive_leg` in domestic currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrossCurrencySwap {
    pub receive_leg: Leg,
    pub pay_leg: Leg,
    pub domestic_curve_id: CurveId,
    pub foreign_curve_id: CurveId,
    /// FX spot handle (`domestic per foreign`).
    pub fx_spot_id: quant_market::SpotId,
    pub day_count: DayCountConvention,
}

impl Instrument for CrossCurrencySwap {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        let r_done = self.receive_leg.iter().all(|cf| cf.payment_date() <= valuation_date);
        let p_done = self.pay_leg.iter().all(|cf| cf.payment_date() <= valuation_date);
        r_done && p_done
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.domestic_curve_id.clone()),
            MarketDep::Curve(self.foreign_curve_id.clone()),
            MarketDep::Spot(self.fx_spot_id.clone()),
        ]
    }
}

/// Zero-Coupon Inflation-Indexed Swap (ZCIIS): exchanges fixed compounded inflation `(1 + K)^T - 1`
/// for realized CPI ratio `CPI(T) / CPI(0) - 1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZeroCouponInflationSwap {
    /// `true` = receive inflation, pay fixed; `false` = pay inflation, receive fixed.
    pub receive_inflation: bool,
    pub notional: f64,
    pub fixed_rate: f64,
    pub start_date: NaiveDate,
    pub maturity_date: NaiveDate,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    /// Zero-coupon inflation breakeven curve handle (`zero_rate(t)` = annualized breakeven inflation).
    pub inflation_curve_id: CurveId,
}

impl Instrument for ZeroCouponInflationSwap {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.maturity_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::Curve(self.inflation_curve_id.clone()),
        ]
    }
}

/// Constant Maturity Swap (CMS) single coupon paying `notional * accrual * (gearing * S_cms + spread)`
/// with Hagan (2003) convexity adjustment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CmsCoupon {
    pub notional: f64,
    pub gearing: f64,
    pub spread: f64,
    pub fixing_date: NaiveDate,
    pub payment_date: NaiveDate,
    pub accrual_fraction: f64,
    pub swap_tenor_years: f64,
    pub swap_frequency: usize,
    pub day_count: DayCountConvention,
    pub discount_curve_id: CurveId,
    pub forward_curve_id: CurveId,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for CmsCoupon {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.payment_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![
            MarketDep::Curve(self.discount_curve_id.clone()),
            MarketDep::Curve(self.forward_curve_id.clone()),
            MarketDep::VolSurface(self.vol_surface_id.clone()),
        ]
    }
}

/// Overnight-indexed interest rate future (e.g. CME 3M SOFR / ICE ESTR future) with HW1F convexity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OvernightIndexFuture {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub day_count: DayCountConvention,
    pub forward_curve_id: CurveId,
}

impl Instrument for OvernightIndexFuture {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        valuation_date >= self.end_date
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        vec![MarketDep::Curve(self.forward_curve_id.clone())]
    }
}

/// Convertible fixed-rate bond (valued via Tsiveriotis-Fernandes equity/debt split lattice).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvertibleFixedRateBond {
    pub bond: FixedRateBond,
    /// Shares received per bond upon conversion (`conversion_ratio * spot`).
    pub conversion_ratio: f64,
    /// Constant credit spread over risk-free curve applied to the debt component.
    pub credit_spread: f64,
    pub callability: Vec<CallabilityEntry>,
    pub spot_id: quant_market::SpotId,
    pub dividend_curve_id: Option<CurveId>,
    pub vol_surface_id: VolSurfaceId,
}

impl Instrument for ConvertibleFixedRateBond {
    fn is_expired(&self, valuation_date: NaiveDate) -> bool {
        self.bond.is_expired(valuation_date)
    }

    fn market_dependencies(&self) -> Vec<MarketDep> {
        let mut deps = self.bond.market_dependencies();
        deps.push(MarketDep::Spot(self.spot_id.clone()));
        deps.push(MarketDep::VolSurface(self.vol_surface_id.clone()));
        if let Some(q) = &self.dividend_curve_id {
            deps.push(MarketDep::Curve(q.clone()));
        }
        deps
    }
}
