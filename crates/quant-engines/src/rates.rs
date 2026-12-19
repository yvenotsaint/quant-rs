//! Fixed-income and interest-rate pricing engines (`DiscountingBondEngine`,
//! `DiscountingSwapEngine`, `BlackSwaptionEngine`, `BachelierSwaptionEngine`).

use chrono::NaiveDate;
use pe_conventions::DayCountConvention;
use quant_instruments::{
    BermudanSwaption, CallableFixedRateBond, CapFloor, CapFloorKind, CashFlow, CmsCoupon,
    ConvertibleFixedRateBond, CrossCurrencySwap, EngineError, FixedRateBond, FloatingRateBond,
    ForwardRateAgreement, IndexSpec, Instrument, Leg, OisSwap, OvernightIndexFuture, PricingEngine,
    PricingResult, SwapSide, Swaption, VanillaSwap, ZeroCouponBond, ZeroCouponInflationSwap,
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


// ── Wave 6A & 6B Rates Engines ───────────────────────────────────────────────

/// Hull-White 1F Longstaff-Schwartz Monte Carlo engine for [`BermudanSwaption`].
#[derive(Debug, Clone, Copy)]
pub struct Hw1fBermudanSwaptionEngine {
    pub mean_reversion: f64,
    pub sigma: f64,
    pub paths: usize,
    pub seed: u64,
}

impl Default for Hw1fBermudanSwaptionEngine {
    fn default() -> Self {
        Self {
            mean_reversion: 0.05,
            sigma: 0.01,
            paths: 10_000,
            seed: 42,
        }
    }
}

struct CurveRef<'a>(&'a dyn quant_curves::Curve);

impl quant_curves::Curve for CurveRef<'_> {
    fn zero_rate(&self, t: f64) -> f64 {
        self.0.zero_rate(t)
    }
    fn discount_factor(&self, t: f64) -> f64 {
        self.0.discount_factor(t)
    }
    fn forward_rate(&self, t1: f64, t2: f64) -> f64 {
        self.0.forward_rate(t1, t2)
    }
}

impl PricingEngine<BermudanSwaption> for Hw1fBermudanSwaptionEngine {
    fn price(
        &self,
        swaption: &BermudanSwaption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if swaption.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc = ctx.curve(&swaption.underlying.discount_curve_id)?;
        let hw = quant_rates_models::HullWhite1F::new(self.mean_reversion, self.sigma)
            .map_err(|e| EngineError::InvalidInput(e.to_string()))?;
        let ex_times: Vec<f64> = swaption
            .exercise_dates
            .iter()
            .map(|&d| swaption.day_count.year_fraction(val_date, d))
            .filter(|&t| t > 1e-8)
            .collect();
        if ex_times.is_empty() {
            return Ok(PricingResult::from_npv(0.0));
        }
        let unit_pv = quant_rates_models::bermudan::bermudan_swaption_lsm(
            &hw,
            &CurveRef(disc),
            swaption.underlying.fixed_rate,
            &ex_times,
            self.paths,
            self.seed,
        )
        .map_err(|e| EngineError::Numerical(e.to_string()))?;
        Ok(PricingResult::from_npv(unit_pv * swaption.underlying.notional))
    }
}

/// Hull-White 1F short-rate lattice engine for [`CallableFixedRateBond`].
///
/// Builds a recombining binomial short-rate tree calibrated to the initial discount curve
/// (`alpha_i` drift matching zero-coupon bond prices at every step) and performs backward
/// induction with issuer call caps (`min(V, call_dirty)`) and holder put floors (`max(V, put_dirty)`).
#[derive(Debug, Clone, Copy)]
pub struct TreeCallableFixedRateBondEngine {
    pub mean_reversion: f64,
    pub sigma: f64,
    pub time_steps: usize,
}

impl Default for TreeCallableFixedRateBondEngine {
    fn default() -> Self {
        Self {
            mean_reversion: 0.03,
            sigma: 0.01,
            time_steps: 100,
        }
    }
}

impl PricingEngine<CallableFixedRateBond> for TreeCallableFixedRateBondEngine {
    fn price(
        &self,
        callable: &CallableFixedRateBond,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if callable.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc = ctx.curve(&callable.bond.discount_curve_id)?;
        let dc = callable.bond.day_count;

        // Straight bond NPV via DiscountingBondEngine for embedded-option diagnostics
        let straight = DiscountingBondEngine.price(&callable.bond, ctx)?;

        // Collect future cashflows (t > 0)
        let mut cf_times = Vec::new();
        let mut cf_amounts = Vec::new();
        let mut t_max = 0.0_f64;
        for cf in &callable.bond.cashflows {
            let pay = cf.payment_date();
            if pay <= val_date {
                continue;
            }
            let t = dc.year_fraction(val_date, pay);
            let amt = match cf {
                CashFlow::FixedCoupon {
                    notional,
                    rate,
                    accrual_fraction,
                    ..
                } => notional * rate * accrual_fraction,
                CashFlow::Redemption { amount, .. } => *amount,
                CashFlow::FloatingCoupon { .. } => 0.0,
            };
            t_max = t_max.max(t);
            cf_times.push(t);
            cf_amounts.push(amt);
        }
        if t_max <= 0.0 {
            return Ok(PricingResult::from_npv(0.0));
        }

        let n = self.time_steps.max(10);
        let dt = t_max / n as f64;
        let dx = self.sigma * dt.sqrt();
        let a = self.mean_reversion.max(1e-6);

        // Step 1: Forward induction of Arrow-Debreu state prices Q[i][j] to calibrate drift alpha[i]
        // so that sum_j Q[i][j] * exp(-(alpha[i] + x_j) * dt) == P(0, (i+1)*dt).
        let mut alphas = vec![0.0_f64; n];
        let mut q_curr = vec![1.0_f64]; // step 0: single state x = 0
        for i in 0..n {
            let p_target = disc.discount_factor((i + 1) as f64 * dt).max(1e-12);
            let mut sum_weighted = 0.0;
            for (j, &q_val) in q_curr.iter().enumerate() {
                let x_j = (2.0 * j as f64 - i as f64) * dx;
                sum_weighted += q_val * (-x_j * dt).exp();
            }
            let alpha_i = (sum_weighted / p_target).ln() / dt;
            alphas[i] = alpha_i;

            // Advance Arrow-Debreu prices to step i + 1 with mean-reverting probabilities
            let mut q_next = vec![0.0_f64; i + 2];
            for (j, &q_val) in q_curr.iter().enumerate() {
                let x_j = (2.0 * j as f64 - i as f64) * dx;
                let r_ij = alpha_i + x_j;
                let df_ij = (-r_ij * dt).exp();
                let p_up = (0.5 - 0.5 * a * x_j * dt / dx).clamp(0.05, 0.95);
                q_next[j + 1] += q_val * df_ij * p_up;
                q_next[j] += q_val * df_ij * (1.0 - p_up);
            }
            q_curr = q_next;
        }

        // Map cashflows and callability onto nearest lattice step
        let mut step_cf = vec![0.0_f64; n + 1];
        for (&t, &amt) in cf_times.iter().zip(cf_amounts.iter()) {
            let idx = ((t / dt).round() as usize).min(n);
            step_cf[idx] += amt;
        }
        let mut step_call: Vec<Option<(f64, bool)>> = vec![None; n + 1];
        for entry in &callable.callability {
            if entry.date > val_date {
                let t = dc.year_fraction(val_date, entry.date);
                if t > 0.0 && t < t_max {
                    let idx = ((t / dt).round() as usize).min(n - 1).max(1);
                    step_call[idx] = Some((entry.clean_price, entry.is_call));
                }
            }
        }

        // Step 2: Backward induction
        let mut v = vec![step_cf[n]; n + 1];
        for i in (0..n).rev() {
            let mut v_prev = vec![0.0_f64; i + 1];
            let alpha_i = alphas[i];
            for j in 0..=i {
                let x_j = (2.0 * j as f64 - i as f64) * dx;
                let r_ij = alpha_i + x_j;
                let df_ij = (-r_ij * dt).exp();
                let p_up = (0.5 - 0.5 * a * x_j * dt / dx).clamp(0.05, 0.95);
                let mut cont = df_ij * (p_up * v[j + 1] + (1.0 - p_up) * v[j]);
                if let Some((strike_px, is_call)) = step_call[i] {
                    cont = if is_call {
                        cont.min(strike_px)
                    } else {
                        cont.max(strike_px)
                    };
                }
                v_prev[j] = cont + step_cf[i];
            }
            v = v_prev;
        }

        let npv = v[0];
        let accrued = straight.result("accrued_interest").unwrap_or(0.0);
        let embedded = straight.npv - npv;
        Ok(PricingResult::from_npv(npv)
            .with_result("dirty_price", npv)
            .with_result("clean_price", npv - accrued)
            .with_result("accrued_interest", accrued)
            .with_result("straight_bond_npv", straight.npv)
            .with_result("embedded_option_value", embedded))
    }
}


// ── Wave 7 Rates, Inflation, CMS & Convertible Bond Engines ──────────────────

/// Dual-curve discounting engine for [`CrossCurrencySwap`] (NPV in domestic currency).
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscountingXccySwapEngine;

impl PricingEngine<CrossCurrencySwap> for DiscountingXccySwapEngine {
    fn price(
        &self,
        swap: &CrossCurrencySwap,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if swap.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc_dom = ctx.curve(&swap.domestic_curve_id)?;
        let disc_for = ctx.curve(&swap.foreign_curve_id)?;
        let fx = ctx.spot(&swap.fx_spot_id)?;

        let pv_leg = |leg: &Leg, curve: &dyn quant_curves::Curve| -> Result<f64, EngineError> {
            let mut sum = 0.0;
            for cf in leg {
                let pay = cf.payment_date();
                if pay <= val_date {
                    continue;
                }
                let t = swap.day_count.year_fraction(val_date, pay);
                let amt = match cf {
                    CashFlow::FixedCoupon {
                        notional,
                        rate,
                        accrual_fraction,
                        ..
                    } => notional * rate * accrual_fraction,
                    CashFlow::Redemption { amount, .. } => *amount,
                    CashFlow::FloatingCoupon {
                        notional,
                        spread,
                        accrual_start,
                        accrual_end,
                        fixing_date,
                        accrual_fraction,
                        index,
                        ..
                    } => {
                        let fwd = resolve_floating_rate(
                            *fixing_date,
                            *accrual_start,
                            *accrual_end,
                            index,
                            ctx,
                        )?;
                        notional * (fwd + spread) * accrual_fraction
                    }
                };
                sum += amt * curve.discount_factor(t);
            }
            Ok(sum)
        };

        let pv_dom = pv_leg(&swap.receive_leg, disc_dom)?;
        let pv_for = pv_leg(&swap.pay_leg, disc_for)?;
        let npv = pv_dom - fx * pv_for;
        Ok(PricingResult::from_npv(npv)
            .with_result("receive_leg_dom_npv", pv_dom)
            .with_result("pay_leg_for_npv", pv_for)
            .with_result("pay_leg_dom_npv", fx * pv_for))
    }
}

/// Discounting engine for [`ZeroCouponInflationSwap`].
#[derive(Debug, Clone, Copy, Default)]
pub struct DiscountingInflationSwapEngine;

impl PricingEngine<ZeroCouponInflationSwap> for DiscountingInflationSwapEngine {
    fn price(
        &self,
        swap: &ZeroCouponInflationSwap,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if swap.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t_mat = swap.day_count.year_fraction(val_date, swap.maturity_date);
        let t_total = swap.day_count.year_fraction(swap.start_date, swap.maturity_date);
        let df = ctx.curve(&swap.discount_curve_id)?.discount_factor(t_mat);
        let pi = ctx.curve(&swap.inflation_curve_id)?.zero_rate(t_total);

        let fixed_leg = swap.notional * ((1.0 + swap.fixed_rate).powf(t_total) - 1.0) * df;
        let infl_leg = swap.notional * ((1.0 + pi).powf(t_total) - 1.0) * df;
        let npv = if swap.receive_inflation {
            infl_leg - fixed_leg
        } else {
            fixed_leg - infl_leg
        };
        Ok(PricingResult::from_npv(npv)
            .with_result("fair_inflation_rate", pi)
            .with_result("fixed_leg_npv", fixed_leg)
            .with_result("inflation_leg_npv", infl_leg))
    }
}

/// Hagan (2003) linear-swap-rate convexity-adjusted engine for [`CmsCoupon`].
#[derive(Debug, Clone, Copy, Default)]
pub struct HaganCmsEngine;

impl PricingEngine<CmsCoupon> for HaganCmsEngine {
    fn price(&self, cms: &CmsCoupon, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if cms.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t_fix = cms.day_count.year_fraction(val_date, cms.fixing_date).max(1e-6);
        let t_pay = cms.day_count.year_fraction(val_date, cms.payment_date);
        let disc = ctx.curve(&cms.discount_curve_id)?;
        let fwd_curve = ctx.curve(&cms.forward_curve_id)?;

        // Compute forward par swap rate over [t_fix, t_fix + swap_tenor_years]
        let freq = cms.swap_frequency.max(1);
        let n = (cms.swap_tenor_years * freq as f64).round().max(1.0) as usize;
        let tau = cms.swap_tenor_years / n as f64;
        let mut annuity = 0.0;
        for k in 1..=n {
            annuity += tau * fwd_curve.discount_factor(t_fix + k as f64 * tau);
        }
        let df_start = fwd_curve.discount_factor(t_fix);
        let df_end = fwd_curve.discount_factor(t_fix + cms.swap_tenor_years);
        let fwd_swap = (df_start - df_end) / annuity.max(1e-12);

        let sigma = ctx
            .vol_surface(&cms.vol_surface_id)?
            .implied_vol(fwd_swap.max(1e-6), t_fix);
        let conv_adj = quant_models::exotics::cms_convexity_adjustment_hagan(
            fwd_swap,
            sigma,
            t_fix,
            t_pay,
            cms.swap_tenor_years,
            freq,
        )?;
        let adj_rate = fwd_swap + conv_adj;
        let df_pay = disc.discount_factor(t_pay);
        let npv = cms.notional * cms.accrual_fraction * (cms.gearing * adj_rate + cms.spread) * df_pay;
        Ok(PricingResult::from_npv(npv)
            .with_result("forward_swap_rate", fwd_swap)
            .with_result("convexity_adjustment", conv_adj)
            .with_result("adjusted_cms_rate", adj_rate))
    }
}

/// Hull-White 1F convexity-adjusted engine for [`OvernightIndexFuture`] (`SOFR`/`ESTR`/`RUONIA`).
#[derive(Debug, Clone, Copy)]
pub struct ConvexityOvernightFutureEngine {
    pub mean_reversion: f64,
    pub sigma: f64,
}

impl Default for ConvexityOvernightFutureEngine {
    fn default() -> Self {
        Self {
            mean_reversion: 0.03,
            sigma: 0.01,
        }
    }
}

impl PricingEngine<OvernightIndexFuture> for ConvexityOvernightFutureEngine {
    fn price(
        &self,
        fut: &OvernightIndexFuture,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if fut.is_expired(val_date) {
            return Ok(PricingResult::from_npv(100.0));
        }
        let t1 = fut.day_count.year_fraction(val_date, fut.start_date).max(0.0);
        let t2 = fut.day_count.year_fraction(val_date, fut.end_date);
        let tau = (t2 - t1).max(1e-8);
        let curve = ctx.curve(&fut.forward_curve_id)?;
        let df1 = curve.discount_factor(t1);
        let df2 = curve.discount_factor(t2);
        let fwd_simple = (df1 / df2 - 1.0) / tau;

        // Hull-White 1F convexity adjustment (reduces to 0.5 * sigma^2 * t1 * t2 as a -> 0):
        let a = self.mean_reversion;
        let convexity = if a.abs() < 1e-6 {
            0.5 * self.sigma * self.sigma * t1 * t2
        } else {
            let b_tau = (1.0 - (-a * tau).exp()) / a;
            let b_t1 = (1.0 - (-a * t1).exp()) / a;
            let b_2t1 = (1.0 - (-2.0 * a * t1).exp()) / (2.0 * a);
            (self.sigma * self.sigma / (2.0 * a * tau))
                * (b_tau * (b_tau * b_2t1 + 2.0 * b_t1 * b_t1) * a)
                .max(0.0)
        };
        let futures_rate = fwd_simple + convexity;
        let imm_price = 100.0 * (1.0 - futures_rate);
        Ok(PricingResult::from_npv(imm_price)
            .with_result("forward_rate", fwd_simple)
            .with_result("convexity_adjustment", convexity)
            .with_result("futures_rate", futures_rate))
    }
}

/// Tsiveriotis-Fernandes (1998) equity/debt-split binomial lattice engine for [`ConvertibleFixedRateBond`].
///
/// Tracks the equity-like component `E` (discounted at risk-free `r`) separately from the
/// debt-only component `B` (discounted at risky `r + credit_spread`), applying conversion floors
/// (`conversion_ratio * S`) and optional issuer call / holder put schedules at each node.
#[derive(Debug, Clone, Copy)]
pub struct TsiveriotisFernandesEngine {
    pub steps: usize,
}

impl Default for TsiveriotisFernandesEngine {
    fn default() -> Self {
        Self { steps: 150 }
    }
}

impl PricingEngine<ConvertibleFixedRateBond> for TsiveriotisFernandesEngine {
    fn price(
        &self,
        cb: &ConvertibleFixedRateBond,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if cb.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let dc = cb.bond.day_count;
        let t_mat = dc.year_fraction(val_date, cb.bond.maturity_date);
        if t_mat <= 0.0 {
            return Ok(PricingResult::from_npv(0.0));
        }
        let spot = ctx.spot(&cb.spot_id)?;
        let r = ctx.curve(&cb.bond.discount_curve_id)?.zero_rate(t_mat);
        let q = match &cb.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t_mat),
            None => 0.0,
        };
        let sigma = ctx
            .vol_surface(&cb.vol_surface_id)?
            .implied_vol(cb.bond.face_value / cb.conversion_ratio.max(1e-8), t_mat);

        let n = self.steps.max(20);
        let dt = t_mat / n as f64;
        let u = (sigma * dt.sqrt()).exp();
        let d = 1.0 / u;
        let p = (((r - q) * dt).exp() - d) / (u - d);
        let p = p.clamp(0.0, 1.0);
        let df_rf = (-r * dt).exp();
        let df_risky = (-(r + cb.credit_spread) * dt).exp();

        // Map coupons and call/put schedule onto lattice steps
        let mut step_coupon = vec![0.0_f64; n + 1];
        for cf in &cb.bond.cashflows {
            let pay = cf.payment_date();
            if pay <= val_date {
                continue;
            }
            let t = dc.year_fraction(val_date, pay);
            if let CashFlow::FixedCoupon {
                notional,
                rate,
                accrual_fraction,
                ..
            } = cf
            {
                let idx = ((t / dt).round() as usize).min(n);
                step_coupon[idx] += notional * rate * accrual_fraction;
            }
        }
        let mut step_call: Vec<Option<(f64, bool)>> = vec![None; n + 1];
        for entry in &cb.callability {
            if entry.date > val_date {
                let t = dc.year_fraction(val_date, entry.date);
                if t > 0.0 && t < t_mat {
                    let idx = ((t / dt).round() as usize).clamp(1, n - 1);
                    step_call[idx] = Some((entry.clean_price, entry.is_call));
                }
            }
        }

        // Terminal payoff at maturity: max(face + final coupon, conversion_value)
        let mut v_tot = vec![0.0_f64; n + 1];
        let mut v_debt = vec![0.0_f64; n + 1];
        let mut v_eq = vec![0.0_f64; n + 1];
        for i in 0..=n {
            let s_t = spot * u.powi(i as i32) * d.powi((n - i) as i32);
            let conv = cb.conversion_ratio * s_t;
            let redemp = cb.bond.face_value + step_coupon[n];
            if conv >= redemp {
                v_tot[i] = conv;
                v_eq[i] = conv;
                v_debt[i] = 0.0;
            } else {
                v_tot[i] = redemp;
                v_eq[i] = 0.0;
                v_debt[i] = redemp;
            }
        }

        // Backward induction with Tsiveriotis-Fernandes split discounting
        for j in (0..n).rev() {
            let mut next_tot = vec![0.0_f64; j + 1];
            let mut next_eq = vec![0.0_f64; j + 1];
            let mut next_debt = vec![0.0_f64; j + 1];
            for i in 0..=j {
                let s_ij = spot * u.powi(i as i32) * d.powi((j - i) as i32);
                let conv = cb.conversion_ratio * s_ij;
                let e_cont = df_rf * (p * v_eq[i + 1] + (1.0 - p) * v_eq[i]);
                let b_cont = df_risky * (p * v_debt[i + 1] + (1.0 - p) * v_debt[i]) + step_coupon[j];
                let mut tot = e_cont + b_cont;
                let mut eq = e_cont;
                let mut debt = b_cont;

                if let Some((strike_px, is_call)) = step_call[j] {
                    if is_call {
                        let call_cap = strike_px.max(conv);
                        if tot > call_cap {
                            tot = call_cap;
                            if conv >= strike_px {
                                eq = conv;
                                debt = 0.0;
                            } else {
                                eq = 0.0;
                                debt = strike_px;
                            }
                        }
                    } else if tot < strike_px {
                        tot = strike_px;
                        eq = 0.0;
                        debt = strike_px;
                    }
                }

                if conv >= tot {
                    tot = conv;
                    eq = conv;
                    debt = 0.0;
                }
                next_tot[i] = tot;
                next_eq[i] = eq;
                next_debt[i] = debt;
            }
            v_tot = next_tot;
            v_eq = next_eq;
            v_debt = next_debt;
        }

        Ok(PricingResult::from_npv(v_tot[0])
            .with_result("equity_component", v_eq[0])
            .with_result("debt_component", v_debt[0])
            .with_result("conversion_value", cb.conversion_ratio * spot))
    }
}
