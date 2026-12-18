//! Option pricing engines wrapping `quant-models`, `quant-pde`, and `quant-mc`.

use quant_instruments::{
    AmericanOption, BarrierKind, BarrierOption, DigitalOption, EngineError, EuropeanOption,
    Instrument, PricingEngine, PricingResult,
};
use quant_market::MarketContext;
use quant_mc::{gbm_terminal_antithetic, GbmParams};
use quant_models::{
    bachelier, barrier_full, bjerksund::bjerksund_stensland_2002, black_76, black_scholes,
    norm_cdf, OptionKind,
};
use quant_pde::crank_nicolson::CnScheme;

fn extract_option_inputs(
    spot_id: &quant_market::SpotId,
    disc_id: &quant_market::CurveId,
    div_id: &Option<quant_market::CurveId>,
    vol_id: &quant_market::VolSurfaceId,
    strike: f64,
    expiry: chrono::NaiveDate,
    dc: pe_conventions::DayCountConvention,
    ctx: &MarketContext,
) -> Result<(f64, f64, f64, f64, f64), EngineError> {
    let t = dc.year_fraction(ctx.valuation_date(), expiry);
    let spot = ctx.spot(spot_id)?;
    let r = ctx.curve(disc_id)?.zero_rate(t);
    let q = match div_id {
        Some(id) => ctx.curve(id)?.zero_rate(t),
        None => 0.0,
    };
    let sigma = ctx.vol_surface(vol_id)?.implied_vol(strike, t);
    Ok((spot, r, q, sigma, t))
}

/// Analytic Black-Scholes-Merton engine (closed-form NPV + full analytic Greeks).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticBlackScholesEngine;

impl PricingEngine<EuropeanOption> for AnalyticBlackScholesEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        let g = black_scholes(opt.kind, spot, opt.strike, r, q, sigma, t)?;
        Ok(PricingResult::from_greeks(g))
    }
}

impl PricingEngine<DigitalOption> for AnalyticBlackScholesEngine {
    fn price(
        &self,
        opt: &DigitalOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        if spot <= 0.0 || opt.strike <= 0.0 || sigma < 0.0 || t < 0.0 {
            return Err(EngineError::Numerical(
                "digital option requires spot > 0, strike > 0, sigma >= 0, t >= 0".into(),
            ));
        }
        let df = (-r * t).exp();
        if t == 0.0 || sigma == 0.0 {
            let fwd = spot * ((r - q) * t).exp();
            let itm = match opt.kind {
                OptionKind::Call => fwd > opt.strike,
                OptionKind::Put => fwd < opt.strike,
            };
            return Ok(PricingResult::from_npv(if itm {
                opt.cash_payout * df
            } else {
                0.0
            }));
        }
        let sqrt_t = t.sqrt();
        let d2 = ((spot / opt.strike).ln() + (r - q - 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
        let prob = match opt.kind {
            OptionKind::Call => norm_cdf(d2),
            OptionKind::Put => norm_cdf(-d2),
        };
        let npv = opt.cash_payout * df * prob;
        Ok(PricingResult::from_npv(npv))
    }
}

impl PricingEngine<BarrierOption> for AnalyticBlackScholesEngine {
    fn price(
        &self,
        opt: &BarrierOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        if t == 0.0 {
            let knocked = match opt.barrier_kind {
                BarrierKind::DownIn | BarrierKind::DownOut => spot <= opt.barrier,
                BarrierKind::UpIn | BarrierKind::UpOut => spot >= opt.barrier,
            };
            let active = match opt.barrier_kind {
                BarrierKind::DownIn | BarrierKind::UpIn => knocked,
                BarrierKind::DownOut | BarrierKind::UpOut => !knocked,
            };
            let intrinsic = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            let npv = if active { intrinsic } else { opt.rebate };
            return Ok(PricingResult::from_npv(npv));
        }
        let btype = match opt.barrier_kind {
            BarrierKind::DownIn => barrier_full::BarrierType::DownIn,
            BarrierKind::DownOut => barrier_full::BarrierType::DownOut,
            BarrierKind::UpIn => barrier_full::BarrierType::UpIn,
            BarrierKind::UpOut => barrier_full::BarrierType::UpOut,
        };
        let mut npv = barrier_full::barrier_price(barrier_full::BarrierOption {
            kind: opt.kind,
            barrier_type: btype,
            spot,
            strike: opt.strike,
            barrier: opt.barrier,
            r,
            q,
            sigma,
            t,
        })?;
        if opt.rebate.abs() > 0.0 && sigma > 0.0 && spot > 0.0 && opt.barrier > 0.0 {
            // Reflection-principle barrier hit probability for cash rebate paid at expiry.
            let is_down = matches!(opt.barrier_kind, BarrierKind::DownIn | BarrierKind::DownOut);
            let already_hit = if is_down {
                spot <= opt.barrier
            } else {
                spot >= opt.barrier
            };
            let hit_prob = if already_hit {
                1.0
            } else {
                let eta = if is_down { 1.0 } else { -1.0 };
                let vol_sqrt_t = sigma * t.sqrt();
                let drift = r - q - 0.5 * sigma * sigma;
                let mu = drift / (sigma * sigma);
                let ln_sh = (spot / opt.barrier).ln();
                let d_minus = (ln_sh + drift * t) / vol_sqrt_t;
                let d_plus = (ln_sh - drift * t) / vol_sqrt_t;
                let power = (2.0 * mu * (opt.barrier / spot).ln()).clamp(-700.0, 700.0).exp();
                (norm_cdf(-eta * d_minus) + power * norm_cdf(-eta * d_plus)).clamp(0.0, 1.0)
            };
            let rebate_prob = match opt.barrier_kind {
                BarrierKind::DownOut | BarrierKind::UpOut => hit_prob,
                BarrierKind::DownIn | BarrierKind::UpIn => 1.0 - hit_prob,
            };
            npv += opt.rebate * (-r * t).exp() * rebate_prob;
        }
        Ok(PricingResult::from_npv(npv))
    }
}

/// Analytic Black-76 engine (interprets `spot_id` as forward price).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticBlack76Engine;

impl PricingEngine<EuropeanOption> for AnalyticBlack76Engine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let fwd = ctx.spot(&opt.spot_id)?;
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let sigma = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let g = black_76(opt.kind, fwd, opt.strike, r, sigma, t)?;
        Ok(PricingResult::from_greeks(g))
    }
}

/// Analytic Bachelier (normal) engine (interprets `spot_id` as forward price and vol as normal vol).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticBachelierEngine;

impl PricingEngine<EuropeanOption> for AnalyticBachelierEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let fwd = ctx.spot(&opt.spot_id)?;
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let sigma_n = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let g = bachelier(opt.kind, fwd, opt.strike, r, sigma_n, t)?;
        Ok(PricingResult::from_greeks(g))
    }
}

/// Closed-form Bjerksund-Stensland 2002 approximation engine for `AmericanOption`.
#[derive(Debug, Clone, Copy, Default)]
pub struct BjerksundStenslandEngine;

impl PricingEngine<AmericanOption> for BjerksundStenslandEngine {
    fn price(
        &self,
        opt: &AmericanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        let npv = bjerksund_stensland_2002(opt.kind, spot, opt.strike, r, q, sigma, t)?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// 1D Crank-Nicolson finite-difference PDE engine (with PSOR for American early exercise).
#[derive(Debug, Clone, Copy)]
pub struct Fd1dCrankNicolsonEngine {
    pub n_price: usize,
    pub n_time: usize,
    pub s_max_mult: f64,
}

impl Default for Fd1dCrankNicolsonEngine {
    fn default() -> Self {
        Self {
            n_price: 200,
            n_time: 200,
            s_max_mult: 4.0,
        }
    }
}

impl PricingEngine<EuropeanOption> for Fd1dCrankNicolsonEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        if t <= 0.0 {
            let intrinsic = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intrinsic));
        }
        let strike = opt.strike;
        let kind = opt.kind;
        let mut scheme = CnScheme::new_with_yield(
            strike,
            r,
            q,
            sigma,
            t,
            self.n_price,
            self.n_time,
            self.s_max_mult,
            move |s| match kind {
                OptionKind::Call => (s - strike).max(0.0),
                OptionKind::Put => (strike - s).max(0.0),
            },
        );
        let s_max = scheme.s_max;
        let dt = scheme.dt;
        for step_idx in 1..=self.n_time {
            let tau = step_idx as f64 * dt;
            let (bc_lo, bc_hi) = match kind {
                OptionKind::Call => (
                    0.0,
                    (s_max * (-q * tau).exp() - strike * (-r * tau).exp()).max(0.0),
                ),
                OptionKind::Put => (strike * (-r * tau).exp(), 0.0),
            };
            scheme
                .step(bc_lo, bc_hi)
                .map_err(|e| EngineError::Numerical(e.to_string()))?;
        }
        let dx = scheme.dx;
        let idx = (spot / dx).floor() as usize;
        let npv = if idx + 1 >= scheme.v.len() {
            *scheme.v.last().unwrap_or(&0.0)
        } else {
            let frac = (spot - idx as f64 * dx) / dx;
            scheme.v[idx] * (1.0 - frac) + scheme.v[idx + 1] * frac
        };
        Ok(PricingResult::from_npv(npv))
    }
}

impl PricingEngine<AmericanOption> for Fd1dCrankNicolsonEngine {
    fn price(
        &self,
        opt: &AmericanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        if t <= 0.0 {
            let intrinsic = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intrinsic));
        }
        let kind_str = match opt.kind {
            OptionKind::Call => "call",
            OptionKind::Put => "put",
        };
        let npv = quant_pde::american::price_american_with_yield(
            kind_str,
            spot,
            opt.strike,
            r,
            q,
            sigma,
            t,
            self.n_price,
            self.n_time,
            self.s_max_mult,
        )
        .map_err(|e| EngineError::Numerical(e.to_string()))?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// Monte Carlo GBM antithetic engine for `EuropeanOption`.
#[derive(Debug, Clone, Copy)]
pub struct McGbmEngine {
    pub paths: usize,
    pub seed: u64,
}

impl Default for McGbmEngine {
    fn default() -> Self {
        Self {
            paths: 100_000,
            seed: 42,
        }
    }
}

impl PricingEngine<EuropeanOption> for McGbmEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let (spot, r, q, sigma, t) = extract_option_inputs(
            &opt.spot_id,
            &opt.discount_curve_id,
            &opt.dividend_curve_id,
            &opt.vol_surface_id,
            opt.strike,
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        if t <= 0.0 {
            let intrinsic = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intrinsic)
                .with_result("std_error", 0.0)
                .with_result("paths", 0.0));
        }
        let terminal = gbm_terminal_antithetic(
            GbmParams {
                s0: spot,
                drift: r - q,
                vol: sigma,
                maturity: t,
            },
            self.paths,
            self.seed,
        )
        .map_err(|e| EngineError::Numerical(e.to_string()))?;

        let df = (-r * t).exp();
        let n = terminal.len() as f64;
        let mut sum = 0.0;
        let mut sum_sq = 0.0;
        for st in terminal {
            let pv = df
                * match opt.kind {
                    OptionKind::Call => (st - opt.strike).max(0.0),
                    OptionKind::Put => (opt.strike - st).max(0.0),
                };
            sum += pv;
            sum_sq += pv * pv;
        }
        let mean = sum / n;
        let var = ((sum_sq / n) - mean * mean).max(0.0);
        let std_err = (var / n).sqrt();
        Ok(PricingResult::from_npv(mean)
            .with_result("std_error", std_err)
            .with_result("paths", n))
    }
}
