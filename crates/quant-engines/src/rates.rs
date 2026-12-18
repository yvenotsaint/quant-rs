//! Fixed-income and interest-rate pricing engines (`DiscountingBondEngine`,
//! `DiscountingSwapEngine`, `BlackSwaptionEngine`, `BachelierSwaptionEngine`).

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_instruments::{
    CashFlow, EngineError, FixedRateBond, FloatingRateBond, IndexSpec, Instrument, Leg, OisSwap,
    PricingEngine, PricingResult, SwapSide, Swaption, VanillaSwap, ZeroCouponBond,
};
use quant_market::MarketContext;
use quant_models::{swaption_bachelier, swaption_black, SwaptionKind};

fn resolve_floating_rate(
    fixing_date: NaiveDate,
    accrual_start: NaiveDate,
    accrual_end: NaiveDate,
    index: &IndexSpec,
    ctx: &MarketContext,
) -> Result<f64, EngineError> {
    let val_date = ctx.valuation_date();
    // Past or today's fixing: honor historical FixingStore first (QuantLib "today's fixing" rule).
    if fixing_date <= val_date {
        if let Ok(store) = ctx.fixing_store(&index.id) {
            if let Some(rate) = store.fixing(fixing_date) {
                return Ok(rate);
            }
            if fixing_date < val_date {
                if let Some((_, rate)) = store.latest_on_or_before(fixing_date) {
                    return Ok(rate);
                }
            }
        }
    }
    let fwd_curve = ctx.curve(&index.forward_curve_id)?;
    Ok(fwd_curve.forward_rate_simple_date(val_date, accrual_start, accrual_end, index.day_count))
}

fn price_leg(
    leg: &Leg,
    discount_curve_id: &quant_market::CurveId,
    dc: DayCountConvention,
    ctx: &MarketContext,
) -> Result<(f64, f64), EngineError> {
    let val_date = ctx.valuation_date();
    let disc = ctx.curve(discount_curve_id)?;
    let mut npv = 0.0;
    let mut accrued = 0.0;

    for cf in leg {
        match cf {
            CashFlow::FixedCoupon {
                accrual_start,
                accrual_end,
                payment_date,
                notional,
                rate,
                accrual_fraction,
            } => {
                if *payment_date <= val_date {
                    continue;
                }
                let df = disc.discount_date(val_date, *payment_date, dc);
                npv += notional * rate * accrual_fraction * df;
                if *accrual_start < val_date && val_date < *accrual_end {
                    let freq = ((1.0 / accrual_fraction.max(1e-6)).round() as u32).max(1);
                    let frac = dc.year_fraction_with_period(
                        *accrual_start,
                        val_date,
                        Some(*accrual_start),
                        Some(*accrual_end),
                        Some(freq),
                    );
                    accrued += notional * rate * frac;
                }
            }
            CashFlow::FloatingCoupon {
                fixing_date,
                accrual_start,
                accrual_end,
                payment_date,
                notional,
                spread,
                accrual_fraction,
                index,
            } => {
                if *payment_date <= val_date {
                    continue;
                }
                let fwd = resolve_floating_rate(
                    *fixing_date,
                    *accrual_start,
                    *accrual_end,
                    index,
                    ctx,
                )?;
                let rate = fwd + spread;
                let df = disc.discount_date(val_date, *payment_date, dc);
                npv += notional * rate * accrual_fraction * df;
                if *accrual_start < val_date && val_date < *accrual_end {
                    let freq = ((1.0 / accrual_fraction.max(1e-6)).round() as u32).max(1);
                    let frac = dc.year_fraction_with_period(
                        *accrual_start,
                        val_date,
                        Some(*accrual_start),
                        Some(*accrual_end),
                        Some(freq),
                    );
                    accrued += notional * rate * frac;
                }
            }
            CashFlow::Redemption {
                payment_date,
                amount,
            } => {
                if *payment_date <= val_date {
                    continue;
                }
                let df = disc.discount_date(val_date, *payment_date, dc);
                npv += amount * df;
            }
        }
    }

    Ok((npv, accrued))
}

/// Discounting cashflow engine for `FixedRateBond`, `FloatingRateBond`, and `ZeroCouponBond`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscountingBondEngine;

impl PricingEngine<FixedRateBond> for DiscountingBondEngine {
    fn price(
        &self,
        bond: &FixedRateBond,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if bond.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (dirty, accrued) =
            price_leg(&bond.cashflows, &bond.discount_curve_id, bond.day_count, ctx)?;
        let clean = dirty - accrued;
        Ok(PricingResult::from_npv(dirty)
            .with_result("dirty_price", dirty)
            .with_result("clean_price", clean)
            .with_result("accrued_interest", accrued))
    }
}

impl PricingEngine<FloatingRateBond> for DiscountingBondEngine {
    fn price(
        &self,
        bond: &FloatingRateBond,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if bond.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (dirty, accrued) =
            price_leg(&bond.cashflows, &bond.discount_curve_id, bond.day_count, ctx)?;
        let clean = dirty - accrued;
        Ok(PricingResult::from_npv(dirty)
            .with_result("dirty_price", dirty)
            .with_result("clean_price", clean)
            .with_result("accrued_interest", accrued))
    }
}

impl PricingEngine<ZeroCouponBond> for DiscountingBondEngine {
    fn price(
        &self,
        bond: &ZeroCouponBond,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if bond.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc = ctx.curve(&bond.discount_curve_id)?;
        let df = disc.discount_date(ctx.valuation_date(), bond.maturity_date, bond.day_count);
        let npv = bond.face_value * df;
        Ok(PricingResult::from_npv(npv)
            .with_result("dirty_price", npv)
            .with_result("clean_price", npv)
            .with_result("accrued_interest", 0.0))
    }
}

/// Single- and dual-curve discounting engine for `VanillaSwap` and `OisSwap`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscountingSwapEngine;

impl PricingEngine<VanillaSwap> for DiscountingSwapEngine {
    fn price(
        &self,
        swap: &VanillaSwap,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if swap.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (fixed_npv, _) =
            price_leg(&swap.fixed_leg, &swap.discount_curve_id, swap.day_count, ctx)?;
        let (float_npv, _) =
            price_leg(&swap.float_leg, &swap.discount_curve_id, swap.day_count, ctx)?;

        // Compute fixed-leg annuity (PV01 per unit rate) to report fair par swap rate.
        let val_date = ctx.valuation_date();
        let disc = ctx.curve(&swap.discount_curve_id)?;
        let mut annuity = 0.0;
        for cf in &swap.fixed_leg {
            if let CashFlow::FixedCoupon {
                payment_date,
                notional,
                accrual_fraction,
                ..
            } = cf
            {
                if *payment_date > val_date {
                    annuity += notional
                        * accrual_fraction
                        * disc.discount_date(val_date, *payment_date, swap.day_count);
                }
            }
        }
        let fair_rate = if annuity.abs() > 1e-12 {
            float_npv / annuity
        } else {
            0.0
        };

        let npv = match swap.side {
            SwapSide::Payer => float_npv - fixed_npv,
            SwapSide::Receiver => fixed_npv - float_npv,
        };

        Ok(PricingResult::from_npv(npv)
            .with_result("fixed_leg_npv", fixed_npv)
            .with_result("float_leg_npv", float_npv)
            .with_result("annuity", annuity)
            .with_result("fair_rate", fair_rate))
    }
}

impl PricingEngine<OisSwap> for DiscountingSwapEngine {
    fn price(&self, ois: &OisSwap, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        self.price(&ois.inner, ctx)
    }
}

fn swaption_inputs(
    swaption: &Swaption,
    ctx: &MarketContext,
) -> Result<(SwaptionKind, f64, f64, f64, f64, f64), EngineError> {
    let swap_res = DiscountingSwapEngine.price(&swaption.underlying, ctx)?;
    let fwd_rate = swap_res.result("fair_rate").unwrap_or(0.0);
    let annuity = swap_res.result("annuity").unwrap_or(0.0);
    let t_exp = swaption
        .underlying
        .day_count
        .year_fraction(ctx.valuation_date(), swaption.expiry);
    let strike = swaption.underlying.fixed_rate;
    let vol = ctx
        .vol_surface(&swaption.vol_surface_id)?
        .implied_vol(strike, t_exp);
    let kind = match swaption.underlying.side {
        SwapSide::Payer => SwaptionKind::Payer,
        SwapSide::Receiver => SwaptionKind::Receiver,
    };
    Ok((kind, fwd_rate, strike, annuity, vol, t_exp))
}

/// Black-76 lognormal European swaption engine.
#[derive(Debug, Clone, Copy, Default)]
pub struct BlackSwaptionEngine;

impl PricingEngine<Swaption> for BlackSwaptionEngine {
    fn price(
        &self,
        swaption: &Swaption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if swaption.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (kind, fwd_rate, strike, annuity, vol, t_exp) = swaption_inputs(swaption, ctx)?;
        let npv = swaption_black(kind, fwd_rate, strike, annuity, vol, t_exp)?;
        Ok(PricingResult::from_npv(npv)
            .with_result("forward_swap_rate", fwd_rate)
            .with_result("annuity", annuity))
    }
}

/// Bachelier normal European swaption engine.
#[derive(Debug, Clone, Copy, Default)]
pub struct BachelierSwaptionEngine;

impl PricingEngine<Swaption> for BachelierSwaptionEngine {
    fn price(
        &self,
        swaption: &Swaption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if swaption.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (kind, fwd_rate, strike, annuity, vol, t_exp) = swaption_inputs(swaption, ctx)?;
        let npv = swaption_bachelier(kind, fwd_rate, strike, annuity, vol, t_exp)?;
        Ok(PricingResult::from_npv(npv)
            .with_result("forward_swap_rate", fwd_rate)
            .with_result("annuity", annuity))
    }
}
