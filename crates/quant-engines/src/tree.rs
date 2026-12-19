//! Binomial lattice pricing engine (Cox-Ross-Rubinstein, Jarrow-Rudd, Tian)
//! for `EuropeanOption` and `AmericanOption`.

use quant_instruments::{
    AmericanOption, EngineError, EuropeanOption, Instrument, PricingEngine, PricingResult,
};
use quant_market::MarketContext;
use quant_models::OptionKind;

/// Binomial tree parameterization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinomialTreeKind {
    CoxRossRubinstein,
    JarrowRudd,
    Tian,
}

/// Recombining binomial tree engine supporting European and American exercise.
#[derive(Debug, Clone, Copy)]
pub struct BinomialTreeEngine {
    pub kind: BinomialTreeKind,
    pub steps: usize,
}

impl BinomialTreeEngine {
    pub fn crr(steps: usize) -> Self {
        Self {
            kind: BinomialTreeKind::CoxRossRubinstein,
            steps,
        }
    }

    pub fn jarrow_rudd(steps: usize) -> Self {
        Self {
            kind: BinomialTreeKind::JarrowRudd,
            steps,
        }
    }

    pub fn tian(steps: usize) -> Self {
        Self {
            kind: BinomialTreeKind::Tian,
            steps,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn price_lattice(
        &self,
        kind: OptionKind,
        spot: f64,
        strike: f64,
        r: f64,
        q: f64,
        sigma: f64,
        t: f64,
        american: bool,
    ) -> Result<(f64, Option<quant_models::Greeks>), EngineError> {
        if self.steps == 0 {
            return Err(EngineError::InvalidInput("tree steps must be > 0".into()));
        }
        if spot <= 0.0 || strike <= 0.0 {
            return Err(EngineError::InvalidInput("non-positive spot or strike".into()));
        }
        let intrinsic = |s: f64| match kind {
            OptionKind::Call => (s - strike).max(0.0),
            OptionKind::Put => (strike - s).max(0.0),
        };
        if t <= 0.0 {
            return Ok((intrinsic(spot), None));
        }
        if sigma <= 0.0 {
            let fwd_intr = match kind {
                OptionKind::Call => (spot * (-q * t).exp() - strike * (-r * t).exp()).max(0.0),
                OptionKind::Put => (strike * (-r * t).exp() - spot * (-q * t).exp()).max(0.0),
            };
            let px = if american {
                intrinsic(spot).max(fwd_intr)
            } else {
                fwd_intr
            };
            return Ok((px, None));
        }

        let n = self.steps;
        let dt = t / n as f64;
        let growth = ((r - q) * dt).exp();
        let disc = (-r * dt).exp();

        let (u, d, p) = match self.kind {
            BinomialTreeKind::CoxRossRubinstein => {
                let u = (sigma * dt.sqrt()).exp();
                let d = 1.0 / u;
                let p = (growth - d) / (u - d);
                (u, d, p)
            }
            BinomialTreeKind::JarrowRudd => {
                let drift = (r - q - 0.5 * sigma * sigma) * dt;
                let vol_step = sigma * dt.sqrt();
                let u = (drift + vol_step).exp();
                let d = (drift - vol_step).exp();
                let p = (growth - d) / (u - d);
                (u, d, p)
            }
            BinomialTreeKind::Tian => {
                let v = (sigma * sigma * dt).exp();
                let s = (v * v + 2.0 * v - 3.0).sqrt();
                let u = 0.5 * growth * v * (v + 1.0 + s);
                let d = 0.5 * growth * v * (v + 1.0 - s);
                let p = (growth - d) / (u - d);
                (u, d, p)
            }
        };

        if !(0.0..=1.0).contains(&p) || !p.is_finite() {
            return Err(EngineError::Numerical(format!(
                "invalid risk-neutral probability p={p} (increase steps)"
            )));
        }

        let mut values = vec![0.0; n + 1];
        for (j, val) in values.iter_mut().enumerate() {
            let s_t = spot * u.powi(j as i32) * d.powi((n - j) as i32);
            *val = intrinsic(s_t);
        }

        let mut v_20 = 0.0;
        let mut v_21 = 0.0;
        let mut v_22 = 0.0;
        let mut v_10 = 0.0;
        let mut v_11 = 0.0;

        for i in (0..n).rev() {
            for j in 0..=i {
                let hold = disc * (p * values[j + 1] + (1.0 - p) * values[j]);
                values[j] = if american {
                    let s_ij = spot * u.powi(j as i32) * d.powi((i - j) as i32);
                    hold.max(intrinsic(s_ij))
                } else {
                    hold
                };
            }
            if i == 2 {
                v_20 = values[0];
                v_21 = values[1];
                v_22 = values[2];
            } else if i == 1 {
                v_10 = values[0];
                v_11 = values[1];
            }
        }

        let price = values[0];
        let greeks = if n >= 2 {
            let s_11 = spot * u;
            let s_10 = spot * d;
            let s_22 = spot * u * u;
            let s_21 = spot * u * d;
            let s_20 = spot * d * d;
            let delta = (v_11 - v_10) / (s_11 - s_10);
            let delta_up = (v_22 - v_21) / (s_22 - s_21);
            let delta_dn = (v_21 - v_20) / (s_21 - s_20);
            let gamma = (delta_up - delta_dn) / (0.5 * (s_22 - s_20));
            let theta = (v_21 - price) / (2.0 * dt);
            Some(quant_models::Greeks {
                price,
                delta,
                gamma,
                vega: 0.0,
                theta,
                rho: 0.0,
                epsilon_q: 0.0,
                epsilon_discrete: 0.0,
            })
        } else {
            None
        };

        Ok((price, greeks))
    }
}

impl PricingEngine<EuropeanOption> for BinomialTreeEngine {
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
        if t <= 0.0 {
            let intrinsic = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intrinsic));
        }
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let sigma = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let (npv, greeks) =
            self.price_lattice(opt.kind, spot, opt.strike, r, q, sigma, t, false)?;
        let mut res = PricingResult::from_npv(npv).with_result("tree_steps", self.steps as f64);
        res.greeks = greeks;
        Ok(res)
    }
}

impl PricingEngine<AmericanOption> for BinomialTreeEngine {
    fn price(
        &self,
        opt: &AmericanOption,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if opt.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t = opt.day_count.year_fraction(ctx.valuation_date(), opt.expiry);
        let spot = ctx.spot(&opt.spot_id)?;
        if t <= 0.0 {
            let intrinsic = match opt.kind {
                OptionKind::Call => (spot - opt.strike).max(0.0),
                OptionKind::Put => (opt.strike - spot).max(0.0),
            };
            return Ok(PricingResult::from_npv(intrinsic));
        }
        let r = ctx.curve(&opt.discount_curve_id)?.zero_rate(t);
        let q = match &opt.dividend_curve_id {
            Some(id) => ctx.curve(id)?.zero_rate(t),
            None => 0.0,
        };
        let sigma = ctx.vol_surface(&opt.vol_surface_id)?.implied_vol(opt.strike, t);
        let (npv, greeks) =
            self.price_lattice(opt.kind, spot, opt.strike, r, q, sigma, t, true)?;
        let mut res = PricingResult::from_npv(npv).with_result("tree_steps", self.steps as f64);
        res.greeks = greeks;
        Ok(res)
    }
}
