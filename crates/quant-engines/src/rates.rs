//! Fixed-income and interest-rate pricing engines (`DiscountingBondEngine`,
//! `DiscountingSwapEngine`, `BlackSwaptionEngine`, `BachelierSwaptionEngine`).

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_instruments::{
    CapFloor, CapFloorKind, CashFlow, EngineError, FixedRateBond, FloatingRateBond,
    ForwardRateAgreement, IndexSpec, Instrument, Leg, OisSwap, PricingEngine, PricingResult,
    SwapSide, Swaption, VanillaSwap, ZeroCouponBond,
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
        let swap = &ois.inner;
        let val = ctx.valuation_date();
        let disc = ctx.curve(&swap.discount_curve_id)?;

        let mut fixed_npv = 0.0;
        let mut annuity = 0.0;
        for cf in &swap.fixed_leg {
            if let CashFlow::FixedCoupon {
                payment_date,
                notional,
                rate,
                accrual_fraction,
                ..
            } = cf
            {
                if *payment_date <= val {
                    continue;
                }
                let t_pay = swap.day_count.year_fraction(val, *payment_date);
                let df = disc.discount_factor(t_pay);
                annuity += notional * accrual_fraction * df;
                fixed_npv += notional * rate * accrual_fraction * df;
            }
        }

        // OIS floating leg: compound historical daily overnight fixings up to `val`
        // and project remaining period via forward curve `(DF(t_s)/DF(t_e) - 1) / tau`.
        let mut float_npv = 0.0;
        for cf in &swap.float_leg {
            if let CashFlow::FloatingCoupon {
                accrual_start,
                accrual_end,
                payment_date,
                notional,
                spread,
                accrual_fraction,
                index,
                ..
            } = cf
            {
                if *payment_date <= val {
                    continue;
                }
                let dc = index.day_count;
                let fwd_curve = ctx.curve(&index.forward_curve_id)?;
                let mut compound_factor = 1.0_f64;

                let hist_end = (*accrual_end).min(val);
                if *accrual_start < hist_end {
                    let mut d = *accrual_start;
                    while d < hist_end {
                        let next_d = d + chrono::Duration::days(1);
                        let dt_day = dc.year_fraction(d, next_d);
                        let r_on = ctx
                            .fixing(&index.id, d)
                            .ok()
                            .or_else(|| {
                                ctx.fixing_store(&index.id)
                                    .ok()
                                    .and_then(|s| s.latest_on_or_before(d).map(|(_, v)| v))
                            })
                            .unwrap_or_else(|| {
                                fwd_curve.zero_rate(dc.year_fraction(val, next_d).max(1e-6))
                            });
                        compound_factor *= 1.0 + r_on * dt_day;
                        d = next_d;
                    }
                }
                let proj_start = (*accrual_start).max(val);
                if proj_start < *accrual_end {
                    let t_s = dc.year_fraction(val, proj_start);
                    let t_e = dc.year_fraction(val, *accrual_end);
                    let df_s = fwd_curve.discount_factor(t_s);
                    let df_e = fwd_curve.discount_factor(t_e).max(1e-30);
                    compound_factor *= df_s / df_e;
                }

                let comp_rate = if *accrual_fraction > 1e-12 {
                    (compound_factor - 1.0) / *accrual_fraction
                } else {
                    0.0
                };
                let t_pay = dc.year_fraction(val, *payment_date);
                float_npv += notional * (comp_rate + spread) * accrual_fraction * disc.discount_factor(t_pay);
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

/// Black-76 lognormal Cap/Floor pricing engine (matching QuantLib `BlackCapFloorEngine`).
#[derive(Debug, Clone, Copy, Default)]
pub struct BlackCapFloorEngine;

impl PricingEngine<CapFloor> for BlackCapFloorEngine {
    fn price(&self, cf_inst: &CapFloor, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        if cf_inst.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let val = ctx.valuation_date();
        let disc = ctx.curve(&cf_inst.discount_curve_id)?;
        let fwd_curve = ctx.curve(&cf_inst.index.forward_curve_id)?;
        let vol_surf = ctx.vol_surface(&cf_inst.vol_surface_id)?;
        let opt_kind = match cf_inst.kind {
            CapFloorKind::Cap => quant_models::OptionKind::Call,
            CapFloorKind::Floor => quant_models::OptionKind::Put,
        };

        let mut npv = 0.0;
        for cf in &cf_inst.leg {
            if let CashFlow::FloatingCoupon {
                fixing_date,
                accrual_start,
                accrual_end,
                payment_date,
                notional,
                accrual_fraction,
                ..
            } = cf
            {
                if *payment_date <= val {
                    continue;
                }
                let t_fix = cf_inst.day_count.year_fraction(val, *fixing_date);
                let t_s = cf_inst.day_count.year_fraction(val, *accrual_start);
                let t_e = cf_inst.day_count.year_fraction(val, *accrual_end);
                let t_pay = cf_inst.day_count.year_fraction(val, *payment_date);
                let df_pay = disc.discount_factor(t_pay);

                let fwd = if t_fix <= 0.0 {
                    ctx.fixing(&cf_inst.index.id, *fixing_date)
                        .ok()
                        .unwrap_or_else(|| {
                            let df_s = fwd_curve.discount_factor(t_s);
                            let df_e = fwd_curve.discount_factor(t_e).max(1e-30);
                            ((df_s / df_e) - 1.0) / (*accrual_fraction).max(1e-12)
                        })
                } else {
                    let df_s = fwd_curve.discount_factor(t_s);
                    let df_e = fwd_curve.discount_factor(t_e).max(1e-30);
                    ((df_s / df_e) - 1.0) / (*accrual_fraction).max(1e-12)
                };

                let let_val = if t_fix <= 0.0 {
                    let intr = match cf_inst.kind {
                        CapFloorKind::Cap => (fwd - cf_inst.strike).max(0.0),
                        CapFloorKind::Floor => (cf_inst.strike - fwd).max(0.0),
                    };
                    intr * df_pay
                } else {
                    let sigma = vol_surf.implied_vol(cf_inst.strike, t_fix);
                    let undiscounted =
                        quant_models::black_76(opt_kind, fwd, cf_inst.strike, 0.0, sigma, t_fix)?
                            .price;
                    undiscounted * df_pay
                };
                npv += notional * accrual_fraction * let_val;
            }
        }
        Ok(PricingResult::from_npv(npv))
    }
}

/// Bachelier (normal) Cap/Floor pricing engine (matching QuantLib `BachelierCapFloorEngine`).
#[derive(Debug, Clone, Copy, Default)]
pub struct BachelierCapFloorEngine;

impl PricingEngine<CapFloor> for BachelierCapFloorEngine {
    fn price(&self, cf_inst: &CapFloor, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        if cf_inst.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let val = ctx.valuation_date();
        let disc = ctx.curve(&cf_inst.discount_curve_id)?;
        let fwd_curve = ctx.curve(&cf_inst.index.forward_curve_id)?;
        let vol_surf = ctx.vol_surface(&cf_inst.vol_surface_id)?;
        let opt_kind = match cf_inst.kind {
            CapFloorKind::Cap => quant_models::OptionKind::Call,
            CapFloorKind::Floor => quant_models::OptionKind::Put,
        };

        let mut npv = 0.0;
        for cf in &cf_inst.leg {
            if let CashFlow::FloatingCoupon {
                fixing_date,
                accrual_start,
                accrual_end,
                payment_date,
                notional,
                accrual_fraction,
                ..
            } = cf
            {
                if *payment_date <= val {
                    continue;
                }
                let t_fix = cf_inst.day_count.year_fraction(val, *fixing_date);
                let t_s = cf_inst.day_count.year_fraction(val, *accrual_start);
                let t_e = cf_inst.day_count.year_fraction(val, *accrual_end);
                let t_pay = cf_inst.day_count.year_fraction(val, *payment_date);
                let df_pay = disc.discount_factor(t_pay);

                let df_s = fwd_curve.discount_factor(t_s);
                let df_e = fwd_curve.discount_factor(t_e).max(1e-30);
                let fwd = ((df_s / df_e) - 1.0) / (*accrual_fraction).max(1e-12);

                let let_val = if t_fix <= 0.0 {
                    let intr = match cf_inst.kind {
                        CapFloorKind::Cap => (fwd - cf_inst.strike).max(0.0),
                        CapFloorKind::Floor => (cf_inst.strike - fwd).max(0.0),
                    };
                    intr * df_pay
                } else {
                    let sigma_n = vol_surf.implied_vol(cf_inst.strike, t_fix);
                    let undiscounted =
                        quant_models::bachelier(opt_kind, fwd, cf_inst.strike, 0.0, sigma_n, t_fix)?
                            .price;
                    undiscounted * df_pay
                };
                npv += notional * accrual_fraction * let_val;
            }
        }
        Ok(PricingResult::from_npv(npv))
    }
}


/// Discounting Forward Rate Agreement (FRA) engine (standard settlement at `start_date`).
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscountingFraEngine;

impl PricingEngine<ForwardRateAgreement> for DiscountingFraEngine {
    fn price(
        &self,
        fra: &ForwardRateAgreement,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val = ctx.valuation_date();
        if fra.is_expired(val) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc = ctx.curve(&fra.discount_curve_id)?;
        let fwd_curve = ctx.curve(&fra.forward_curve_id)?;
        let t_s = fra.day_count.year_fraction(val, fra.start_date).max(0.0);
        let t_e = fra.day_count.year_fraction(val, fra.end_date);
        let tau = fra.day_count.year_fraction(fra.start_date, fra.end_date);
        if tau <= 0.0 {
            return Ok(PricingResult::from_npv(0.0));
        }
        let df_fwd_s = fwd_curve.discount_factor(t_s);
        let df_fwd_e = fwd_curve.discount_factor(t_e).max(1e-30);
        let fwd_rate = (df_fwd_s / df_fwd_e - 1.0) / tau;
        let df_disc_s = disc.discount_factor(t_s);
        let sign = if fra.is_long { 1.0 } else { -1.0 };
        let npv = sign * fra.notional * (fwd_rate - fra.strike_rate) * tau * df_disc_s
            / (1.0 + fwd_rate * tau);
        Ok(PricingResult::from_npv(npv).with_result("forward_rate", fwd_rate))
    }
}
