//! Option pricing engines wrapping `quant-models`, `quant-pde`, and `quant-mc`.

use quant_instruments::{
    AmericanOption, AsianAveragingKind, AsianOption, BarrierKind, BarrierOption, ChooserOption,
    DigitalOption, DividendAmericanOption, DoubleBarrierOption, EngineError, EuropeanOption,
    ForwardStartOption, Instrument, InverseBarrierOption, InverseFuture, InverseOption,
    InversePerpetual, LookbackOption, LookbackStrikeKind, PricingEngine, PricingResult,
    QuantoVanillaOption, SpreadOption, VarianceSwap,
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
        check_barrier_terms(opt, spot)?;
        let breached = is_beyond_barrier(opt, spot);
        if breached && is_knockout(opt) {
            // Knocked out now, so the rebate is due now.
            return Ok(PricingResult::from_npv(opt.rebate));
        }
        let inputs = (spot, r, q, sigma, t);
        let mut npv = self.solve_on_grid(opt, inputs, breached)?;
        if opt.rebate > 0.0 && !breached {
            npv += self.solve_rebate_on_grid(opt, inputs)?;
        }
        Ok(PricingResult::from_npv(npv))
    }
}

fn check_barrier_terms(opt: &BarrierOption, spot: f64) -> Result<(), EngineError> {
    let levels_ok = [spot, opt.strike, opt.barrier]
        .iter()
        .all(|level| level.is_finite() && *level > 0.0);
    if levels_ok && opt.rebate.is_finite() && opt.rebate >= 0.0 {
        return Ok(());
    }
    Err(EngineError::Numerical(
        "barrier option requires spot > 0, strike > 0, barrier > 0, rebate >= 0".into(),
    ))
}

/// Whether `s` is at or beyond the barrier.
fn is_beyond_barrier(opt: &BarrierOption, s: f64) -> bool {
    match opt.barrier_kind {
        BarrierKind::UpIn | BarrierKind::UpOut => s >= opt.barrier,
        BarrierKind::DownIn | BarrierKind::DownOut => s <= opt.barrier,
    }
}

/// The barrier as the scheme reads it: a negative level is a lower barrier.
fn signed_barrier(opt: &BarrierOption) -> f64 {
    match opt.barrier_kind {
        BarrierKind::UpIn | BarrierKind::UpOut => opt.barrier,
        BarrierKind::DownIn | BarrierKind::DownOut => -opt.barrier,
    }
}

fn is_knockout(opt: &BarrierOption) -> bool {
    matches!(opt.barrier_kind, BarrierKind::UpOut | BarrierKind::DownOut)
}

impl FdBlackScholesBarrierEngine {
    /// Upper grid limit as a multiple of the strike, which is how the scheme takes it.
    fn s_max_in_strikes(&self, opt: &BarrierOption, spot: f64) -> f64 {
        opt.strike.max(spot).max(opt.barrier) * self.s_max_mult / opt.strike
    }

    /// Finite-difference price for `(spot, r, q, sigma, t)`.
    ///
    /// `breached` means the spot is already at or beyond the barrier of a knock-in, which is then
    /// the vanilla option.
    fn solve_on_grid(
        &self,
        opt: &BarrierOption,
        (spot, r, q, sigma, t): (f64, f64, f64, f64, f64),
        breached: bool,
    ) -> Result<f64, EngineError> {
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
            self.n_price,
            self.n_time,
            self.s_max_in_strikes(opt, spot),
            payoff,
        );
        let s_max = scheme.s_max;
        let dt = scheme.dt;
        let obs_dates: Vec<f64> = (0..self.n_time).map(|k| k as f64 * dt).collect();
        let (bc_lo, bc_hi) = match opt.kind {
            OptionKind::Call => (0.0, (s_max - opt.strike).max(0.0)),
            OptionKind::Put => (opt.strike, 0.0),
        };
        let solved = if breached {
            scheme.solve(bc_lo, bc_hi)
        } else {
            scheme.solve_with_barrier(bc_lo, bc_hi, signed_barrier(opt), &obs_dates, is_knockout(opt))
        };
        solved.map_err(|e| EngineError::Numerical(e.to_string()))?;
        Ok(scheme.interpolate(spot))
    }

    /// Value of the rebate alone, with the barrier not yet touched.
    ///
    /// A knock-out pays it when the barrier is hit, so its value is the rebate at and beyond the
    /// barrier. A knock-in pays it at expiry if the barrier was never hit, so its value there is
    /// zero.
    fn solve_rebate_on_grid(
        &self,
        opt: &BarrierOption,
        (spot, r, q, sigma, t): (f64, f64, f64, f64, f64),
    ) -> Result<f64, EngineError> {
        let (beyond, at_expiry) = if is_knockout(opt) {
            (opt.rebate, 0.0)
        } else {
            (0.0, opt.rebate)
        };
        let mut scheme = CnScheme::new_with_yield(
            opt.strike,
            r,
            q,
            sigma,
            t,
            self.n_price,
            self.n_time,
            self.s_max_in_strikes(opt, spot),
            |s| if is_beyond_barrier(opt, s) { beyond } else { at_expiry },
        );
        let (dx, dt) = (scheme.dx, scheme.dt);
        let count_from = |first: f64| std::iter::successors(Some(first), |i| Some(i + 1.0));
        for steps_taken in count_from(1.0).take(self.n_time) {
            // Far from the barrier only the payment at expiry is left.
            let far = at_expiry * (-r * steps_taken * dt).exp();
            let (bc_lo, bc_hi) = match opt.barrier_kind {
                BarrierKind::UpIn | BarrierKind::UpOut => (far, beyond),
                BarrierKind::DownIn | BarrierKind::DownOut => (beyond, far),
            };
            scheme
                .step(bc_lo, bc_hi)
                .map_err(|e| EngineError::Numerical(e.to_string()))?;
            for (value, i) in scheme.v.iter_mut().zip(count_from(0.0)) {
                if is_beyond_barrier(opt, i * dx) {
                    *value = beyond;
                }
            }
        }
        Ok(scheme.interpolate(spot))
    }
}


// ── Wave 6A & 6B Option Engines ──────────────────────────────────────────────

/// Closed-form Asian option engine (Kemna-Vorst for geometric, Turnbull-Wakeman for arithmetic).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticAsianEngine;

impl PricingEngine<AsianOption> for AnalyticAsianEngine {
    fn price(&self, opt: &AsianOption, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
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
        let npv = match (opt.averaging, opt.kind) {
            (AsianAveragingKind::Geometric, OptionKind::Call) => {
                quant_models::asian::asian_geometric_call(spot, opt.strike, r, q, sigma, t)?
            }
            (AsianAveragingKind::Geometric, OptionKind::Put) => {
                quant_models::asian::asian_geometric_put(spot, opt.strike, r, q, sigma, t)?
            }
            (AsianAveragingKind::Arithmetic, OptionKind::Call) => {
                quant_models::asian::asian_arithmetic_call_turnbull_wakeman(
                    spot, opt.strike, r, q, sigma, t, 0.0,
                )?
            }
            (AsianAveragingKind::Arithmetic, OptionKind::Put) => {
                quant_models::asian::asian_arithmetic_put_turnbull_wakeman(
                    spot, opt.strike, r, q, sigma, t, 0.0,
                )?
            }
        };
        Ok(PricingResult::from_npv(npv))
    }
}

/// Closed-form continuous Lookback option engine (Conze-Viswanathan / Goldman-Sosin-Gatto).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticLookbackEngine;

impl PricingEngine<LookbackOption> for AnalyticLookbackEngine {
    fn price(
        &self,
        opt: &LookbackOption,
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
            opt.strike.max(1e-8),
            opt.expiry,
            opt.day_count,
            ctx,
        )?;
        let npv = match (opt.strike_kind, opt.kind) {
            (LookbackStrikeKind::Floating, OptionKind::Call) => {
                quant_models::lookback::lookback_floating_strike_call(spot, r, q, sigma, t)?
            }
            (LookbackStrikeKind::Floating, OptionKind::Put) => {
                quant_models::lookback::lookback_floating_strike_put(spot, r, q, sigma, t)?
            }
            (LookbackStrikeKind::Fixed, OptionKind::Call) => {
                quant_models::lookback::lookback_fixed_strike_call(
                    spot, opt.strike, r, q, sigma, t,
                )?
            }
            (LookbackStrikeKind::Fixed, OptionKind::Put) => {
                quant_models::lookback::lookback_fixed_strike_put(
                    spot, opt.strike, r, q, sigma, t,
                )?
            }
        };
        Ok(PricingResult::from_npv(npv))
    }
}

/// Static Carr-Madan OTM option-strip replication engine for [`VarianceSwap`].
#[derive(Debug, Clone, Copy)]
pub struct AnalyticVarianceSwapEngine {
    /// Number of strikes in the OTM replicating strip (default: 81).
    pub n_strikes: usize,
    /// Minimum strike as a multiple of forward (default: `0.25`).
    pub min_strike_mult: f64,
    /// Maximum strike as a multiple of forward (default: `2.5`).
    pub max_strike_mult: f64,
}

impl Default for AnalyticVarianceSwapEngine {
    fn default() -> Self {
        Self {
            n_strikes: 81,
            min_strike_mult: 0.25,
            max_strike_mult: 2.5,
        }
    }
}

impl PricingEngine<VarianceSwap> for AnalyticVarianceSwapEngine {
    fn price(&self, vs: &VarianceSwap, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        if vs.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = vs.day_count.year_fraction(ctx.valuation_date(), vs.maturity);
        if t <= 0.0 {
            return Ok(PricingResult::from_npv(0.0));
        }
        let spot = ctx.spot(&vs.spot_id)?;
        let disc = ctx.curve(&vs.discount_curve_id)?;
        let r = disc.zero_rate(t);
        let q = match &vs.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let df = (-r * t).exp();
        let fwd = spot * ((r - q) * t).exp();
        let vol_surf = ctx.vol_surface(&vs.vol_surface_id)?;

        let n = self.n_strikes.max(11);
        let k_min = (fwd * self.min_strike_mult).max(1e-6);
        let k_max = fwd * self.max_strike_mult;
        let ln_min = k_min.ln();
        let ln_max = k_max.ln();
        let mut strikes = Vec::with_capacity(n);
        let mut prices = Vec::with_capacity(n);
        for i in 0..n {
            let frac = i as f64 / (n - 1) as f64;
            let k = (ln_min + frac * (ln_max - ln_min)).exp();
            let sigma = vol_surf.implied_vol(k, t);
            let kind = if k < fwd {
                OptionKind::Put
            } else {
                OptionKind::Call
            };
            let px = black_scholes(kind, spot, k, r, q, sigma, t)?.price;
            strikes.push(k);
            prices.push(px);
        }

        let mut weights = Vec::with_capacity(n);
        for i in 0..n {
            let dk = if i == 0 {
                strikes[1] - strikes[0]
            } else if i == n - 1 {
                strikes[n - 1] - strikes[n - 2]
            } else {
                0.5 * (strikes[i + 1] - strikes[i - 1])
            };
            weights.push(dk * prices[i]);
        }

        let fair_var =
            quant_models::variance_swap::variance_swap_replication(&strikes, &weights, fwd, df, t)?;
        let npv = df * vs.notional * (fair_var - vs.strike_variance);
        Ok(PricingResult::from_npv(npv)
            .with_result("fair_variance", fair_var)
            .with_result("fair_vol", fair_var.max(0.0).sqrt()))
    }
}

/// Closed-form coin-margined European [`InverseOption`] engine (OKX / Deribit / Bybit convention).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticInverseOptionEngine;

impl PricingEngine<InverseOption> for AnalyticInverseOptionEngine {
    fn price(
        &self,
        opt: &InverseOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let fwd = match &opt.forward_id {
            Some(fid) => ctx.spot(fid)?,
            None => spot,
        };
        let r_coin = match &opt.coin_discount_curve_id {
            Some(cid) => ctx.curve(cid)?.zero_rate(t),
            None => 0.0,
        };
        let sigma = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let ig = quant_models::inverse_option::inverse_option_with_rates(
            opt.kind,
            spot,
            fwd,
            opt.strike,
            r_coin,
            sigma,
            t,
            opt.contract_size,
            opt.quantity,
        )?;
        let greeks = quant_models::Greeks {
            price: ig.price_coin,
            delta: ig.delta_coin,
            gamma: ig.gamma_coin,
            vega: ig.vega_coin,
            theta: ig.theta_coin,
            rho: -t * ig.price_coin,
            epsilon_q: 0.0,
            epsilon_discrete: 0.0,
        };
        Ok(PricingResult::from_greeks(greeks)
            .with_result("price_coin", ig.price_coin)
            .with_result("price_usd", ig.price_usd)
            .with_result("delta_adj", ig.delta_adj)
            .with_result("delta_usd", ig.delta_usd)
            .with_result("gamma_usd", ig.gamma_usd)
            .with_result("vanna_coin", ig.vanna_coin)
            .with_result("volga_coin", ig.volga_coin))
    }
}

/// Closed-form Reiner (1992) / QuantLib `QuantoEngine` for [`QuantoVanillaOption`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticQuantoEngine;

impl PricingEngine<QuantoVanillaOption> for AnalyticQuantoEngine {
    fn price(
        &self,
        opt: &QuantoVanillaOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let r_dom = ctx.curve(&opt.domestic_curve_id)?.zero_rate(t);
        let r_for = ctx.curve(&opt.foreign_curve_id)?.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let sigma_s = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let sigma_fx = ctx.vol_surface(&opt.fx_vol_surface_id)?.implied_vol(opt.fx_rate, t);
        let qg = quant_models::quanto::quanto_black_scholes(
            opt.kind,
            spot,
            opt.strike,
            r_dom,
            r_for,
            q,
            sigma_s,
            sigma_fx,
            opt.correlation,
            opt.fx_rate,
            t,
        )?;
        Ok(PricingResult::from_greeks(qg.into())
            .with_result("rho_dom", qg.rho_dom)
            .with_result("rho_for", qg.rho_for)
            .with_result("fx_vega", qg.fx_vega)
            .with_result("corr_sens", qg.corr_sens))
    }
}

/// Closed-form Ikeda-Kunitomo (1992) engine for continuous [`DoubleBarrierOption`].
#[derive(Debug, Clone, Copy)]
pub struct AnalyticDoubleBarrierEngine {
    pub n_terms: i32,
}

impl Default for AnalyticDoubleBarrierEngine {
    fn default() -> Self {
        Self { n_terms: 10 }
    }
}

impl PricingEngine<DoubleBarrierOption> for AnalyticDoubleBarrierEngine {
    fn price(
        &self,
        opt: &DoubleBarrierOption,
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
        let npv = quant_models::double_barrier::double_barrier_ikeda_kunitomo(
            opt.kind,
            opt.barrier_kind,
            spot,
            opt.strike,
            opt.lower_barrier,
            opt.upper_barrier,
            opt.rebate,
            r,
            q,
            sigma,
            t,
            self.n_terms,
        )?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// Longstaff-Schwartz (2001) Least-Squares Monte Carlo engine for [`AmericanOption`].
#[derive(Debug, Clone, Copy)]
pub struct McAmericanEngine {
    pub paths: usize,
    pub steps: usize,
    pub seed: u64,
}

impl Default for McAmericanEngine {
    fn default() -> Self {
        Self {
            paths: 20_000,
            steps: 50,
            seed: 42,
        }
    }
}

/// Solve 3x3 symmetric positive semi-definite linear system `A x = b` via Gaussian elimination.
fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut pivot = col;
        for row in (col + 1)..3 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() < 1e-14 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let inv = 1.0 / a[col][col];
        for row in (col + 1)..3 {
            let f = a[row][col] * inv;
            for j in col..3 {
                a[row][j] -= f * a[col][j];
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0; 3];
    for i in (0..3).rev() {
        let mut s = b[i];
        for j in (i + 1)..3 {
            s -= a[i][j] * x[j];
        }
        x[i] = s / a[i][i];
    }
    Some(x)
}

impl PricingEngine<AmericanOption> for McAmericanEngine {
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
        let intrinsic = |s: f64| match opt.kind {
            OptionKind::Call => (s - opt.strike).max(0.0),
            OptionKind::Put => (opt.strike - s).max(0.0),
        };
        if t <= 0.0 || sigma <= 0.0 {
            return Ok(PricingResult::from_npv(intrinsic(spot)));
        }

        let n_steps = self.steps.max(2);
        let half = (self.paths / 2).max(1);
        let n_paths = half * 2;
        let dt = t / n_steps as f64;
        let df = (-r * dt).exp();
        let drift = (r - q - 0.5 * sigma * sigma) * dt;
        let vol_sqrt_dt = sigma * dt.sqrt();

        // Simulate antithetic GBM paths: `spots[step * n_paths + p]`
        let mut spots = vec![0.0_f64; (n_steps + 1) * n_paths];
        for p in 0..n_paths {
            spots[p] = spot;
        }
        let mut state = self.seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut next_u01 = || -> f64 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ((state >> 11) as f64 * (1.0 / (1u64 << 53) as f64)).clamp(1e-12, 1.0 - 1e-12)
        };
        for p in 0..half {
            let mut s_pos = spot;
            let mut s_neg = spot;
            for step in 1..=n_steps {
                let u1 = next_u01();
                let u2 = next_u01();
                let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
                s_pos *= (drift + vol_sqrt_dt * z).exp();
                s_neg *= (drift - vol_sqrt_dt * z).exp();
                spots[step * n_paths + 2 * p] = s_pos;
                spots[step * n_paths + 2 * p + 1] = s_neg;
            }
        }

        // Terminal cashflows
        let mut cf: Vec<f64> = (0..n_paths)
            .map(|p| intrinsic(spots[n_steps * n_paths + p]))
            .collect();

        // Backward induction with Longstaff-Schwartz quadratic regression on normalized S / K
        let inv_k = 1.0 / opt.strike;
        for step in (1..n_steps).rev() {
            for v in &mut cf {
                *v *= df;
            }
            let row = &spots[step * n_paths..(step + 1) * n_paths];
            let mut ata = [[0.0_f64; 3]; 3];
            let mut atb = [0.0_f64; 3];
            let mut itm_count = 0usize;
            for p in 0..n_paths {
                let ex = intrinsic(row[p]);
                if ex > 0.0 {
                    itm_count += 1;
                    let x = row[p] * inv_k;
                    let b = [1.0, x, x * x];
                    let y = cf[p];
                    for i in 0..3 {
                        atb[i] += b[i] * y;
                        for j in 0..3 {
                            ata[i][j] += b[i] * b[j];
                        }
                    }
                }
            }
            if itm_count >= 4 {
                // Tiny ridge for numerical stability
                for i in 0..3 {
                    ata[i][i] += 1e-10;
                }
                if let Some(beta) = solve_3x3(ata, atb) {
                    for p in 0..n_paths {
                        let ex = intrinsic(row[p]);
                        if ex > 0.0 {
                            let x = row[p] * inv_k;
                            let cont = beta[0] + beta[1] * x + beta[2] * x * x;
                            if ex >= cont {
                                cf[p] = ex;
                            }
                        }
                    }
                }
            }
        }

        // Discount from step 1 to t = 0
        for v in &mut cf {
            *v *= df;
        }
        let mean = cf.iter().sum::<f64>() / n_paths as f64;
        let var = cf.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / (n_paths - 1).max(1) as f64;
        let std_err = (var / n_paths as f64).sqrt();
        let npv = mean.max(intrinsic(spot));
        Ok(PricingResult::from_npv(npv).with_result("std_error", std_err))
    }
}


// ── Wave 7 Option & Crypto Inverse Engines ───────────────────────────────────

/// Semi-analytic Bates (1996) stochastic-volatility + Merton jump engine for [`EuropeanOption`].
#[derive(Debug, Clone, Copy)]
pub struct AnalyticBatesEngine {
    pub params: quant_models::bates::BatesParams,
}

impl PricingEngine<EuropeanOption> for AnalyticBatesEngine {
    fn price(
        &self,
        opt: &EuropeanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let npv = quant_models::bates::bates_analytic_price(
            opt.kind,
            spot,
            opt.strike,
            r,
            q,
            t,
            &self.params,
        )?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// Closed-form Rubinstein (1991) / QuantLib `ForwardVanillaEngine` for [`ForwardStartOption`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticForwardStartEngine;

impl PricingEngine<ForwardStartOption> for AnalyticForwardStartEngine {
    fn price(
        &self,
        opt: &ForwardStartOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if opt.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t_reset = opt.day_count.year_fraction(val_date, opt.reset_date).max(0.0);
        let t_mat = opt.day_count.year_fraction(val_date, opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t_mat);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t_mat),
            None => 0.0,
        };
        let sigma = ctx
            .vol_surface(&opt.vol_surface_id)?
            .implied_vol(opt.moneyness * spot, (t_mat - t_reset).max(1e-6));
        let npv = quant_models::exotics::forward_start_option(
            opt.kind,
            spot,
            opt.moneyness,
            r,
            q,
            sigma,
            t_reset,
            t_mat,
        )?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// Closed-form Rubinstein (1991) / QuantLib `AnalyticSimpleChooserEngine` for [`ChooserOption`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticChooserEngine;

impl PricingEngine<ChooserOption> for AnalyticChooserEngine {
    fn price(
        &self,
        opt: &ChooserOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if opt.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t_choose = opt.day_count.year_fraction(val_date, opt.choose_date).max(0.0);
        let t_mat = opt.day_count.year_fraction(val_date, opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t_mat);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t_mat),
            None => 0.0,
        };
        let sigma = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t_mat);
        let npv = quant_models::exotics::simple_chooser_option(
            spot,
            opt.strike,
            r,
            q,
            sigma,
            t_choose,
            t_mat,
        )?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// Kirk (1995) analytical approximation engine for [`SpreadOption`].
#[derive(Debug, Clone, Copy, Default)]
pub struct KirkSpreadEngine;

impl PricingEngine<SpreadOption> for KirkSpreadEngine {
    fn price(
        &self,
        opt: &SpreadOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let s1 = ctx.spot(&opt.spot1_id)?;
        let s2 = ctx.spot(&opt.spot2_id)?;
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let f1 = s1 * (r * t).exp();
        let f2 = s2 * (r * t).exp();
        let sigma1 = ctx.vol_surface(&opt.vol1_surface_id)?.implied_vol(s1, t);
        let sigma2 = ctx.vol_surface(&opt.vol2_surface_id)?.implied_vol(s2, t);
        let npv = quant_models::exotics::kirk_spread_option(
            opt.kind,
            f1,
            f2,
            opt.strike,
            r,
            sigma1,
            sigma2,
            opt.correlation,
            t,
        )?;
        Ok(PricingResult::from_npv(npv))
    }
}

/// 1D Crank-Nicolson + PSOR finite-difference engine for [`DividendAmericanOption`]
/// with exact cash-dividend jump condition `V(S, t^-) = V(max(S - D, 0), t^+)` at each ex-date.
#[derive(Debug, Clone, Copy)]
pub struct FdDividendAmericanEngine {
    pub n_price: usize,
    pub n_time: usize,
    pub s_max_mult: f64,
}

impl Default for FdDividendAmericanEngine {
    fn default() -> Self {
        Self {
            n_price: 250,
            n_time: 200,
            s_max_mult: 4.0,
        }
    }
}

impl PricingEngine<DividendAmericanOption> for FdDividendAmericanEngine {
    fn price(
        &self,
        opt: &DividendAmericanOption,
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
        let intrinsic = |s: f64| match opt.kind {
            OptionKind::Call => (s - opt.strike).max(0.0),
            OptionKind::Put => (opt.strike - s).max(0.0),
        };
        if t <= 0.0 || sigma <= 0.0 {
            return Ok(PricingResult::from_npv(intrinsic(spot)));
        }

        let m = self.n_price.max(20);
        let n = self.n_time.max(20);
        let s_max = spot.max(opt.strike) * self.s_max_mult.max(2.5);
        let ds = s_max / m as f64;
        let dt = t / n as f64;

        // Map in-window discrete cash dividends to nearest time step `1..n`
        let mut step_divs = vec![0.0_f64; n + 1];
        for div in &opt.dividends {
            if div.time_years > 0.0 && div.time_years < t && div.amount > 0.0 {
                let idx = ((div.time_years / dt).round() as usize).clamp(1, n - 1);
                step_divs[idx] += div.amount;
            }
        }

        let mut v: Vec<f64> = (0..=m).map(|j| intrinsic(j as f64 * ds)).collect();
        let payoff: Vec<f64> = v.clone();

        // Implicit Euler + PSOR per step (unconditionally stable, exact early-exercise & div jumps)
        let sigma2 = sigma * sigma;
        let b = r - q;
        let omega = 1.3;
        for step in (0..n).rev() {
            // Apply cash-dividend jump condition V(S, t^-) = V(max(S - D, 0), t^+)
            let div_amt = step_divs[step + 1];
            if div_amt > 0.0 {
                let mut v_jumped = vec![0.0; m + 1];
                for j in 0..=m {
                    let s_after = (j as f64 * ds - div_amt).max(0.0);
                    let pos = s_after / ds;
                    let lo = (pos.floor() as usize).min(m - 1);
                    let w = (pos - lo as f64).clamp(0.0, 1.0);
                    v_jumped[j] = (1.0 - w) * v[lo] + w * v[lo + 1];
                }
                v = v_jumped;
            }

            let rhs = v.clone();
            // Boundary values at S = 0 and S = S_max
            v[0] = match opt.kind {
                OptionKind::Call => 0.0,
                OptionKind::Put => opt.strike,
            };
            v[m] = match opt.kind {
                OptionKind::Call => (s_max - opt.strike).max(0.0),
                OptionKind::Put => 0.0,
            };

            for _ in 0..80 {
                let mut max_diff = 0.0_f64;
                for j in 1..m {
                    let jf = j as f64;
                    let a_j = -0.5 * dt * (sigma2 * jf * jf - b * jf);
                    let c_j = -0.5 * dt * (sigma2 * jf * jf + b * jf);
                    let b_j = 1.0 + dt * (sigma2 * jf * jf + r);
                    let gs = (rhs[j] - a_j * v[j - 1] - c_j * v[j + 1]) / b_j;
                    let updated = ((1.0 - omega) * v[j] + omega * gs).max(payoff[j]);
                    max_diff = max_diff.max((updated - v[j]).abs());
                    v[j] = updated;
                }
                if max_diff < 1e-9 {
                    break;
                }
            }
        }

        let pos = (spot / ds).clamp(0.0, (m - 1) as f64);
        let lo = (pos.floor() as usize).min(m - 1);
        let w = pos - lo as f64;
        let npv = (1.0 - w) * v[lo] + w * v[lo + 1];
        Ok(PricingResult::from_npv(npv))
    }
}

/// Heston stochastic-volatility engine for coin-margined [`InverseOption`].
///
/// Prices `v_coin = exp(-r_coin * T) * Heston(F, K, r=0, q=0, T) / F` scaled by
/// `quantity * contract_size`, with central-difference coin delta and gamma.
#[derive(Debug, Clone, Copy)]
pub struct HestonInverseOptionEngine {
    pub params: quant_models::heston_analytic::HestonAnalyticParams,
}

impl PricingEngine<InverseOption> for HestonInverseOptionEngine {
    fn price(
        &self,
        opt: &InverseOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let fwd = match &opt.forward_id {
            Some(fid) => ctx.spot(fid)?,
            None => spot,
        };
        let r_coin = match &opt.coin_discount_curve_id {
            Some(cid) => ctx.curve(cid)?.zero_rate(t),
            None => 0.0,
        };
        let df_coin = (-r_coin * t).exp();
        let scale = opt.quantity * opt.contract_size;

        let eval_coin = |f: f64| -> Result<f64, EngineError> {
            let usd_px = quant_models::heston_analytic::heston_analytic_price(
                opt.kind,
                f,
                opt.strike,
                0.0,
                0.0,
                t,
                self.params,
            )?;
            Ok(scale * df_coin * usd_px / f)
        };

        let price_coin = eval_coin(fwd)?;
        let price_usd = spot * price_coin;
        let df_bump = (fwd * 1e-4).max(1e-4);
        let p_up = eval_coin(fwd + df_bump)?;
        let p_dn = eval_coin((fwd - df_bump).max(1e-6))?;
        let delta_coin = (p_up - p_dn) / (2.0 * df_bump);
        let gamma_coin = (p_up - 2.0 * price_coin + p_dn) / (df_bump * df_bump);

        let greeks = quant_models::Greeks {
            price: price_coin,
            delta: delta_coin,
            gamma: gamma_coin,
            vega: 0.0,
            theta: 0.0,
            rho: -t * price_coin,
            epsilon_q: 0.0,
            epsilon_discrete: 0.0,
        };
        Ok(PricingResult::from_greeks(greeks)
            .with_result("price_coin", price_coin)
            .with_result("price_usd", price_usd)
            .with_result("delta_adj", fwd * delta_coin))
    }
}

/// Analytic engine for coin-margined dated [`InverseFuture`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticInverseFutureEngine;

impl PricingEngine<InverseFuture> for AnalyticInverseFutureEngine {
    fn price(
        &self,
        fut: &InverseFuture,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let t = fut.day_count.year_fraction(ctx.valuation_date(), fut.expiry).max(0.0);
        let spot = ctx.spot(&fut.spot_id)?;
        let r_usd = ctx.curve(&fut.usd_curve_id)?.zero_rate(t);
        let r_coin = match &fut.coin_curve_id {
            Some(cid) => ctx.curve(cid)?.zero_rate(t),
            None => 0.0,
        };
        let fwd = spot * ((r_usd - r_coin) * t).exp();
        let res = quant_models::futures::inverse_future_valuation(
            fut.quantity,
            fut.contract_value_usd,
            fut.entry_price,
            fwd,
            spot,
        )?;
        let greeks = quant_models::Greeks {
            price: res.pnl_coin,
            delta: res.delta_coin,
            gamma: res.gamma_coin,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
            epsilon_q: 0.0,
            epsilon_discrete: 0.0,
        };
        Ok(PricingResult::from_greeks(greeks)
            .with_result("fair_forward", fwd)
            .with_result("pnl_coin", res.pnl_coin)
            .with_result("pnl_usd", res.pnl_usd)
            .with_result("delta_base", res.delta_base)
            .with_result("delta_usd", res.delta_usd))
    }
}

/// Analytic engine for coin-margined [`InversePerpetual`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticInversePerpetualEngine;

impl PricingEngine<InversePerpetual> for AnalyticInversePerpetualEngine {
    fn price(
        &self,
        perp: &InversePerpetual,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let spot = ctx.spot(&perp.spot_id)?;
        let accrued_funding = -perp.quantity * perp.contract_value_usd / spot
            * perp.funding_rate_per_interval
            * (1.0 - (perp.hours_to_next_funding / 8.0).clamp(0.0, 1.0));
        let input = quant_models::perp::CryptoPerpInput {
            kind: quant_models::perp::PerpContractKind::Inverse,
            quantity: perp.quantity,
            contract_size: perp.contract_value_usd,
            mark_price: spot,
            index_price: spot,
            entry_price: perp.entry_price,
            funding_accrued: accrued_funding,
            collateral_balance: 0.0,
        };
        let res = quant_models::perp::crypto_perp_price_and_greeks(&input)?;
        let greeks = quant_models::Greeks {
            price: res.pnl_settlement,
            delta: res.delta_coin,
            gamma: res.gamma_coin,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
            epsilon_q: 0.0,
            epsilon_discrete: 0.0,
        };
        Ok(PricingResult::from_greeks(greeks)
            .with_result("pnl_coin", res.pnl_settlement)
            .with_result("pnl_usd", res.pnl_usd)
            .with_result("delta_base", res.delta_base)
            .with_result("equity_delta_usd", res.equity_delta_usd))
    }
}

/// Exact change-of-numeraire closed-form engine for [`InverseBarrierOption`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyticInverseBarrierEngine;

impl PricingEngine<InverseBarrierOption> for AnalyticInverseBarrierEngine {
    fn price(
        &self,
        opt: &InverseBarrierOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        let fwd = match &opt.forward_id {
            Some(fid) => ctx.spot(fid)?,
            None => spot,
        };
        let r_coin = match &opt.coin_discount_curve_id {
            Some(cid) => ctx.curve(cid)?.zero_rate(t),
            None => 0.0,
        };
        let sigma = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let bkind = match opt.barrier_kind {
            BarrierKind::DownIn => barrier_full::BarrierType::DownIn,
            BarrierKind::DownOut => barrier_full::BarrierType::DownOut,
            BarrierKind::UpIn => barrier_full::BarrierType::UpIn,
            BarrierKind::UpOut => barrier_full::BarrierType::UpOut,
        };
        let price_coin = quant_models::inverse_exotics::inverse_barrier_option(
            opt.kind,
            bkind,
            fwd,
            opt.strike,
            opt.barrier,
            opt.rebate_coin,
            r_coin,
            sigma,
            t,
        )?;
        Ok(PricingResult::from_npv(price_coin)
            .with_result("price_coin", price_coin)
            .with_result("price_usd", spot * price_coin))
    }
}
