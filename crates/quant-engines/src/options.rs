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
        let npv = barrier_full::barrier_price_with_rebate(
            barrier_full::BarrierOption {
                kind: opt.kind,
                barrier_type: btype,
                spot,
                strike: opt.strike,
                barrier: opt.barrier,
                r,
                q,
                sigma,
                t,
            },
            opt.rebate,
        )?;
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
        let mut res = PricingResult::from_npv(npv);
        if idx >= 1 && idx + 1 < scheme.v.len() && dx > 0.0 {
            let delta = (scheme.v[idx + 1] - scheme.v[idx - 1]) / (2.0 * dx);
            let gamma = (scheme.v[idx + 1] - 2.0 * scheme.v[idx] + scheme.v[idx - 1]) / (dx * dx);
            res.greeks = Some(quant_models::Greeks {
                price: npv,
                delta,
                gamma,
                vega: 0.0,
                theta: 0.0,
                rho: 0.0,
                epsilon_q: 0.0,
                epsilon_discrete: 0.0,
            });
        }
        Ok(res)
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

/// Semi-analytic Heston (1993) European option pricing engine using the Albrecher et al. (2007)
/// Little Heston Trap characteristic function (matching QuantLib `AnalyticHestonEngine`).
#[derive(Debug, Clone, Copy)]
pub struct AnalyticHestonEngine {
    pub v0: f64,
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
}

impl PricingEngine<EuropeanOption> for AnalyticHestonEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let spot = ctx.spot(&opt.spot_id)?;
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let npv = quant_models::heston_analytic::heston_analytic_price(
            opt.kind,
            spot,
            opt.strike,
            r,
            q,
            t,
            quant_models::heston_analytic::HestonAnalyticParams {
                v0: self.v0,
                kappa: self.kappa,
                theta: self.theta,
                sigma_v: self.sigma_v,
                rho: self.rho,
            },
        )?;
        Ok(PricingResult::from_npv(npv))
    }
}


/// Dupire Local-Volatility Monte Carlo engine for `EuropeanOption`.
///
/// Samples the full `VolSurface` in `MarketContext` across an expiry × strike grid,
/// builds a Dupire [`quant_surfaces::local_vol::LocalVolSurface`], and simulates
/// antithetic Euler-Maruyama local-vol paths discounted with the full yield curve.
#[derive(Debug, Clone, Copy)]
pub struct McLocalVolEngine {
    pub paths: usize,
    pub steps: usize,
    pub seed: u64,
}

impl Default for McLocalVolEngine {
    fn default() -> Self {
        Self {
            paths: 50_000,
            steps: 52,
            seed: 42,
        }
    }
}

impl PricingEngine<EuropeanOption> for McLocalVolEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let spot = ctx.spot(&opt.spot_id)?;
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        if t <= 0.0 {
            let intr = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intr));
        }
        let disc = ctx.curve(&opt.discount_curve_id)?;
        let df_t = disc.discount_factor(t);
        let r = disc.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let vol_surf = ctx.vol_surface(&opt.vol_surface_id)?;

        let expiries: Vec<f64> = [0.08, 0.25, 0.5, 0.75, 1.0, 1.25]
            .iter()
            .map(|&f| (f * t).max(1e-3))
            .collect();
        let strikes: Vec<f64> = [0.6, 0.75, 0.85, 0.925, 1.0, 1.075, 1.15, 1.25, 1.4]
            .iter()
            .map(|&m| spot * m)
            .collect();
        let vols: Vec<Vec<f64>> = expiries
            .iter()
            .map(|&ti| strikes.iter().map(|&ki| vol_surf.implied_vol(ki, ti)).collect())
            .collect();
        let fwd = spot * ((r - q) * t).exp();
        let lvs = quant_surfaces::local_vol::LocalVolSurface::new(expiries, strikes, vols, fwd);

        let paths = quant_mc::local_vol::local_vol_paths(
            &lvs,
            spot,
            r - q,
            self.steps.max(1),
            t,
            self.paths.max(2),
            self.seed,
        )
        .map_err(|e| EngineError::Numerical(e.to_string()))?;

        let n = paths.len() as f64;
        let mut sum = 0.0;
        let mut sum_sq = 0.0;
        for path in &paths {
            let st = *path.last().unwrap_or(&spot);
            let pv = df_t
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


/// 2D Douglas ADI Heston PDE engine for `EuropeanOption` (matching QuantLib `FdHestonVanillaEngine`).
#[derive(Debug, Clone, Copy)]
pub struct FdHestonVanillaEngine {
    pub v0: f64,
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
    pub n_s: usize,
    pub n_v: usize,
    pub n_t: usize,
}

impl PricingEngine<EuropeanOption> for FdHestonVanillaEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let spot = ctx.spot(&opt.spot_id)?;
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        if t <= 0.0 {
            let intr = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intr));
        }
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let call = quant_pde::heston_2d::heston_call_pde(
            quant_pde::heston_2d::HestonPdeParams {
                s0: spot,
                v0: self.v0,
                strike: opt.strike,
                rate: r - q,
                kappa: self.kappa,
                theta: self.theta,
                sigma_v: self.sigma_v,
                rho: self.rho,
                expiry: t,
            },
            &quant_pde::heston_2d::HestonGrid {
                n_spot: self.n_s,
                n_var: self.n_v,
                n_time: self.n_t,
                s_max_mult: 3.0,
                v_max_mult: 5.0,
            },
        )
        .map_err(|e| EngineError::Numerical(e.to_string()))?
            * (-q * t).exp();
        let npv = match opt.kind {
            OptionKind::Call => call,
            OptionKind::Put => (call - spot * (-q * t).exp() + opt.strike * (-r * t).exp()).max(0.0),
        };
        Ok(PricingResult::from_npv(npv))
    }
}

/// 1D Crank-Nicolson FDM barrier option engine (matching QuantLib `FdBlackScholesBarrierEngine`).
#[derive(Debug, Clone, Copy)]
pub struct FdBlackScholesBarrierEngine {
    pub n_price: usize,
    pub n_time: usize,
    pub s_max_mult: f64,
}

impl Default for FdBlackScholesBarrierEngine {
    fn default() -> Self {
        Self {
            n_price: 250,
            n_time: 250,
            s_max_mult: 4.0,
        }
    }
}

impl PricingEngine<BarrierOption> for FdBlackScholesBarrierEngine {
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
        let s_max = opt.strike.max(spot).max(opt.barrier) * self.s_max_mult;
        let payoff = |s: f64| match opt.kind {
            OptionKind::Call => (s - opt.strike).max(0.0),
            OptionKind::Put => (opt.strike - s).max(0.0),
        };
        let mut scheme = quant_pde::crank_nicolson::CnScheme::new_with_yield(
            opt.strike,
            r,
            q,
            sigma,
            t,
            self.n_time,
            self.n_price,
            s_max,
            payoff,
        );
        let dt = scheme.dt;
        let obs_dates: Vec<f64> = (0..self.n_time).map(|k| k as f64 * dt).collect();
        let (signed_barrier, is_knockout) = match opt.barrier_kind {
            BarrierKind::UpOut => (opt.barrier, true),
            BarrierKind::UpIn => (opt.barrier, false),
            BarrierKind::DownOut => (-opt.barrier, true),
            BarrierKind::DownIn => (-opt.barrier, false),
        };
        let (bc_lo, bc_hi) = match opt.kind {
            OptionKind::Call => (0.0, (s_max - opt.strike).max(0.0)),
            OptionKind::Put => (opt.strike, 0.0),
        };
        scheme
            .solve_with_barrier(bc_lo, bc_hi, signed_barrier, &obs_dates, is_knockout)
            .map_err(|e| EngineError::Numerical(e.to_string()))?;
        Ok(PricingResult::from_npv(scheme.interpolate(spot)))
    }
}
