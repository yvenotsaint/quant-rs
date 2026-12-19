//! Credit and structured-product pricing engines (`MidpointCdsEngine`, `PayoffDslMcEngine`).

use payoff_dsl::PricePath;
use quant_credit::cds_pv;
use quant_instruments::{
    CashFlow, CdsOption, CreditDefaultSwap, EngineError, FixedRateBond, Instrument,
    NthToDefaultBasket, PricingEngine, PricingResult, ProtectionSide, StructuredNote, SyntheticCdo,
};
use quant_market::MarketContext;
use quant_mc::euler_maruyama::GbmPathParams;

/// Midpoint hazard-rate CDS pricing engine wrapping `quant_credit::cds_pv`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MidpointCdsEngine;

impl PricingEngine<CreditDefaultSwap> for MidpointCdsEngine {
    fn price(
        &self,
        cds: &CreditDefaultSwap,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if cds.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let tenor = cds.day_count.year_fraction(ctx.valuation_date(), cds.maturity_date);
        let disc = ctx.curve(&cds.discount_curve_id)?;
        let hazard = ctx.hazard_curve(&cds.hazard_curve_id)?;

        let freq = cds.premium_frequency.max(1);
        // `cds_pv` returns protection_leg - spread * premium_leg for unit notional.
        let unit_buyer_pv = cds_pv(
            hazard,
            |t| disc.zero_rate(t),
            cds.running_spread,
            tenor,
            cds.recovery_rate,
            freq,
        );
        // Extract protection leg (s = 0) and unit risky annuity (s = 0 vs s = 1)
        let unit_prot = cds_pv(hazard, |t| disc.zero_rate(t), 0.0, tenor, cds.recovery_rate, freq);
        let unit_pv_at_1 = cds_pv(hazard, |t| disc.zero_rate(t), 1.0, tenor, cds.recovery_rate, freq);
        let unit_annuity = (unit_prot - unit_pv_at_1).max(0.0);
        let fair_spread = if unit_annuity > 1e-12 {
            unit_prot / unit_annuity
        } else {
            0.0
        };
        let sign = match cds.side {
            ProtectionSide::Buyer => 1.0,
            ProtectionSide::Seller => -1.0,
        };
        Ok(PricingResult::from_npv(sign * cds.notional * unit_buyer_pv)
            .with_result("fair_spread", fair_spread)
            .with_result("protection_leg_npv", cds.notional * unit_prot)
            .with_result(
                "premium_leg_npv",
                cds.notional * cds.running_spread * unit_annuity,
            ))
    }
}

/// ISDA 20th-IMM schedule Midpoint CDS engine matching QuantLib's `MidPointCdsEngine`
/// with `DateGeneration::TwentiethIMM` and midpoint accrual-on-default.
#[derive(Debug, Clone, Copy, Default)]
pub struct IsdaCdsEngine;

impl PricingEngine<CreditDefaultSwap> for IsdaCdsEngine {
    fn price(
        &self,
        cds: &CreditDefaultSwap,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val = ctx.valuation_date();
        if cds.is_expired(val) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc = ctx.curve(&cds.discount_curve_id)?;
        let hazard = ctx.hazard_curve(&cds.hazard_curve_id)?;
        let periods = pe_conventions::generate_imm_schedule(val, cds.maturity_date, cds.day_count)
            .map_err(|e| EngineError::InvalidInput(e.to_string()))?;

        let mut unit_prot = 0.0;
        let mut unit_annuity = 0.0;
        for p in &periods {
            if p.payment_date <= val {
                continue;
            }
            let start = p.accrual_start.max(val);
            let end = p.accrual_end;
            let days = (end - start).num_days();
            let mid_date = start + chrono::Duration::days(days / 2);

            let t_s = cds.day_count.year_fraction(val, start);
            let t_e = cds.day_count.year_fraction(val, end);
            let t_mid = cds.day_count.year_fraction(val, mid_date);
            let tau = p.accrual_fraction;

            let q_s = hazard.survival(t_s);
            let q_e = hazard.survival(t_e);
            let p_def = (q_s - q_e).max(0.0);

            let df_e = disc.discount_factor(t_e);
            let df_mid = disc.discount_factor(t_mid);

            unit_prot += (1.0 - cds.recovery_rate) * p_def * df_mid;
            unit_annuity += tau * q_e * df_e + 0.5 * tau * p_def * df_mid;
        }

        let fair_spread = if unit_annuity > 1e-12 {
            unit_prot / unit_annuity
        } else {
            0.0
        };
        let unit_buyer_pv = unit_prot - cds.running_spread * unit_annuity;
        let sign = match cds.side {
            ProtectionSide::Buyer => 1.0,
            ProtectionSide::Seller => -1.0,
        };
        Ok(PricingResult::from_npv(sign * cds.notional * unit_buyer_pv)
            .with_result("fair_spread", fair_spread)
            .with_result("protection_leg_npv", cds.notional * unit_prot)
            .with_result(
                "premium_leg_npv",
                cds.notional * cds.running_spread * unit_annuity,
            ))
    }
}

/// Correlated multi-asset Monte Carlo engine for declarative `payoff-dsl` [`StructuredNote`]s.
#[derive(Debug, Clone, Copy)]
pub struct PayoffDslMcEngine {
    pub paths: usize,
    pub seed: u64,
}

impl Default for PayoffDslMcEngine {
    fn default() -> Self {
        Self {
            paths: 20_000,
            seed: 42,
        }
    }
}

impl PricingEngine<StructuredNote> for PayoffDslMcEngine {
    fn price(
        &self,
        note: &StructuredNote,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        if note.is_expired(ctx.valuation_date()) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let n_assets = note.underlyings.len();
        if n_assets == 0 || note.vol_surfaces.len() != n_assets {
            return Err(EngineError::InvalidInput(
                "structured note requires matching non-empty underlyings and vol_surfaces".into(),
            ));
        }

        let val_date = ctx.valuation_date();
        let disc = ctx.curve(&note.discount_curve_id)?;

        let future_dates: Vec<chrono::NaiveDate> = note
            .observation_dates
            .iter()
            .copied()
            .filter(|&d| d > val_date)
            .collect();
        if future_dates.is_empty() {
            return Ok(PricingResult::from_npv(0.0));
        }

        let mut future_dates = future_dates;
        future_dates.sort_unstable();
        future_dates.dedup();

        let obs_times: Vec<f64> = future_dates
            .iter()
            .map(|&d| note.day_count.year_fraction(val_date, d))
            .collect();
        let obs_days: Vec<u32> = future_dates
            .iter()
            .map(|&d| (d - val_date).num_days().max(0) as u32)
            .collect();
        let Some(&t_mat) = obs_times.last() else {
            return Ok(PricingResult::from_npv(0.0));
        };
        let r_mat = disc.zero_rate(t_mat);

        let n_steps = obs_times.len().max(1);
        let mut asset_params = Vec::with_capacity(n_assets);
        for i in 0..n_assets {
            let s0 = ctx.spot(&note.underlyings[i])?;
            let vol = ctx
                .vol_surface(&note.vol_surfaces[i])?
                .implied_vol(s0, t_mat);
            asset_params.push(GbmPathParams {
                s0,
                drift: r_mat,
                vol,
                maturity: t_mat,
                steps: n_steps,
            });
        }

        // Build n_assets x n_assets correlation matrix (identity if none supplied).
        let corr: Vec<Vec<f64>> = if let Some(corr_id) = &note.correlation_id {
            let mat = ctx.correlation(corr_id)?;
            (0..n_assets)
                .map(|i| {
                    (0..n_assets)
                        .map(|j| {
                            mat.get_by_name(note.underlyings[i].as_str(), note.underlyings[j].as_str())
                                .unwrap_or(if i == j { 1.0 } else { 0.0 })
                        })
                        .collect()
                })
                .collect()
        } else {
            (0..n_assets)
                .map(|i| (0..n_assets).map(|j| if i == j { 1.0 } else { 0.0 }).collect())
                .collect()
        };

        let paths = quant_mc::multi_asset::correlated_gbm_paths_on_grid(
            &asset_params,
            &corr,
            &obs_times,
            self.paths,
            self.seed,
        )
        .map_err(|e| EngineError::Numerical(e.to_string()))?;

        let n_paths = paths.len() as f64;
        let mut sum = 0.0;
        let mut sum_sq = 0.0;

        for path in &paths {
            let mut price_path = PricePath::new();
            for (asset_idx, spot_id) in note.underlyings.iter().enumerate() {
                price_path.insert(spot_id.as_str(), 0, asset_params[asset_idx].s0);
                for (step_idx, &day) in obs_days.iter().enumerate() {
                    price_path.insert(spot_id.as_str(), day, path[asset_idx][step_idx + 1]);
                }
            }
            let cfs = note
                .payoff
                .evaluate(&price_path)
                .map_err(|e| EngineError::Numerical(e.to_string()))?;
            let mut path_pv = 0.0;
            for cf in cfs {
                let cf_date = val_date + chrono::Duration::days(cf.t as i64);
                let t_cf = note.day_count.year_fraction(val_date, cf_date);
                path_pv += cf.amount * disc.discount_factor(t_cf);
            }
            sum += path_pv;
            sum_sq += path_pv * path_pv;
        }

        let mean = sum / n_paths;
        let var = ((sum_sq / n_paths) - mean * mean).max(0.0);
        let std_err = (var / n_paths).sqrt();

        Ok(PricingResult::from_npv(mean)
            .with_result("std_error", std_err)
            .with_result("paths", n_paths))
    }
}


// ── Wave 6A & 6B Credit Engines ──────────────────────────────────────────────

/// Semi-analytic Gaussian Large Homogeneous Portfolio (Vasicek LHP) engine for [`SyntheticCdo`].
#[derive(Debug, Clone, Copy)]
pub struct GaussianLhpCdoEngine {
    pub quad_points: usize,
}

impl Default for GaussianLhpCdoEngine {
    fn default() -> Self {
        Self { quad_points: 64 }
    }
}

impl PricingEngine<SyntheticCdo> for GaussianLhpCdoEngine {
    fn price(&self, cdo: &SyntheticCdo, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if cdo.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let tenor = cdo.day_count.year_fraction(val_date, cdo.maturity_date);
        let disc = ctx.curve(&cdo.discount_curve_id)?;
        let hazard = ctx.hazard_curve(&cdo.hazard_curve_id)?;
        let (prot_pv, prem_annuity) = quant_credit::cdo::cdo_tranche_pv_lhp(
            hazard,
            cdo.correlation,
            cdo.attachment,
            cdo.detachment,
            tenor,
            |t| disc.discount_factor(t),
            cdo.recovery_rate,
            cdo.payment_frequency.max(1),
        );
        let pv_buyer = cdo.notional * (prot_pv - cdo.running_spread * prem_annuity);
        let fair_spread = if prem_annuity > 1e-14 {
            prot_pv / prem_annuity
        } else {
            0.0
        };
        let sign = match cdo.side {
            ProtectionSide::Buyer => 1.0,
            ProtectionSide::Seller => -1.0,
        };
        Ok(PricingResult::from_npv(sign * pv_buyer)
            .with_result("fair_spread", fair_spread)
            .with_result("protection_leg_pv", cdo.notional * prot_pv)
            .with_result("premium_leg_annuity", cdo.notional * prem_annuity)
            .with_result("tranche_width", cdo.detachment - cdo.attachment))
    }
}

/// Black-76 CDS Option engine (QuantLib `BlackCdsOptionEngine`).
///
/// Prices a European option on a single-name CDS by computing the forward par CDS spread `s_fwd`,
/// forward risky PV01 `RPV01_fwd`, optional front-end protection adjustment `FEP`
/// (`(1 - R) * (1 - S(T_exp)) * DF(T_exp)` when `!knock_out_on_default`), and applying Black-76.
#[derive(Debug, Clone, Copy, Default)]
pub struct BlackCdsOptionEngine;

impl PricingEngine<CdsOption> for BlackCdsOptionEngine {
    fn price(&self, opt: &CdsOption, ctx: &MarketContext) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if opt.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let t_exp = opt.day_count.year_fraction(val_date, opt.option_expiry);
        let t_mat = opt.day_count.year_fraction(val_date, opt.cds_maturity);
        if t_exp <= 0.0 || t_mat <= t_exp {
            return Err(EngineError::InvalidInput(
                "cds_maturity must be strictly after option_expiry".into(),
            ));
        }
        let disc = ctx.curve(&opt.discount_curve_id)?;
        let hazard = ctx.hazard_curve(&opt.hazard_curve_id)?;
        let vol_surf = ctx.vol_surface(&opt.vol_surface_id)?;

        let freq = opt.payment_frequency.max(1);
        let dt = 1.0 / freq as f64;
        let n_steps = ((t_mat - t_exp) * freq as f64).round().max(1.0) as usize;
        let step_dt = (t_mat - t_exp) / n_steps as f64;

        // Forward risky PV01 and forward protection leg PV (as of valuation date)
        let mut rpv01 = 0.0;
        let mut prot_pv = 0.0;
        let lgd = 1.0 - opt.recovery_rate;
        let mut t_prev = t_exp;
        let mut s_prev = hazard.survival(t_exp);
        for k in 1..=n_steps {
            let t_curr = t_exp + k as f64 * step_dt;
            let s_curr = hazard.survival(t_curr);
            let df_curr = disc.discount_factor(t_curr);
            let df_mid = disc.discount_factor(0.5 * (t_prev + t_curr));
            rpv01 += step_dt * s_curr * df_curr + 0.5 * step_dt * (s_prev - s_curr) * df_mid;
            prot_pv += lgd * (s_prev - s_curr) * df_mid;
            t_prev = t_curr;
            s_prev = s_curr;
        }
        if rpv01 <= 1e-14 {
            return Ok(PricingResult::from_npv(0.0));
        }

        let df_exp = disc.discount_factor(t_exp);
        let s_exp = hazard.survival(t_exp);
        let fep = if opt.knock_out_on_default {
            0.0
        } else {
            lgd * (1.0 - s_exp) * df_exp
        };
        let fwd_spread = (prot_pv + fep) / rpv01;
        let sigma = vol_surf.implied_vol(opt.strike_spread, t_exp);
        let kind = match opt.side {
            ProtectionSide::Buyer => quant_models::OptionKind::Call,
            ProtectionSide::Seller => quant_models::OptionKind::Put,
        };
        // Discounting is already embedded in `rpv01`, so pass `r = 0.0` to Black-76.
        let b76 = quant_models::black_76(kind, fwd_spread, opt.strike_spread, 0.0, sigma, t_exp)?;
        let npv = opt.notional * rpv01 * b76.price;
        let _ = dt;

        Ok(PricingResult::from_npv(npv)
            .with_result("forward_spread", fwd_spread)
            .with_result("risky_pv01", rpv01)
            .with_result("front_end_protection", fep))
    }
}


// ── Wave 7 Credit Engines (`RiskyBondEngine`, `GaussianCopulaNthToDefaultEngine`) ──

/// Survival-weighted risky fixed-rate bond engine (QuantLib `RiskyBondEngine`).
///
/// Values a [`FixedRateBond`] by weighting each coupon/redemption cashflow by `S(t_i)`
/// and adding the recovery-on-default leg `R * face * sum_k DF(t_mid) * (S(t_{k-1}) - S(t_k))`.
#[derive(Debug, Clone)]
pub struct RiskyBondEngine {
    pub hazard_curve_id: quant_market::HazardCurveId,
    pub recovery_rate: f64,
    pub recovery_steps_per_year: usize,
}

impl PricingEngine<FixedRateBond> for RiskyBondEngine {
    fn price(
        &self,
        bond: &FixedRateBond,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if bond.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let disc = ctx.curve(&bond.discount_curve_id)?;
        let hazard = ctx.hazard_curve(&self.hazard_curve_id)?;
        let dc = bond.day_count;

        let mut risky_cf_pv = 0.0;
        let mut rf_cf_pv = 0.0;
        let mut t_max = 0.0_f64;
        for cf in &bond.cashflows {
            let pay = cf.payment_date();
            if pay <= val_date {
                continue;
            }
            let t = dc.year_fraction(val_date, pay);
            t_max = t_max.max(t);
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
            let df = disc.discount_factor(t);
            rf_cf_pv += amt * df;
            risky_cf_pv += amt * df * hazard.survival(t);
        }

        let steps = ((t_max * self.recovery_steps_per_year.max(4) as f64).ceil() as usize).max(4);
        let dt = t_max / steps as f64;
        let mut recovery_pv = 0.0;
        let mut s_prev = 1.0;
        for k in 1..=steps {
            let t_curr = k as f64 * dt;
            let t_mid = (k as f64 - 0.5) * dt;
            let s_curr = hazard.survival(t_curr);
            recovery_pv +=
                self.recovery_rate * bond.face_value * disc.discount_factor(t_mid) * (s_prev - s_curr);
            s_prev = s_curr;
        }

        let npv = risky_cf_pv + recovery_pv;
        Ok(PricingResult::from_npv(npv)
            .with_result("risky_cf_pv", risky_cf_pv)
            .with_result("recovery_pv", recovery_pv)
            .with_result("risk_free_pv", rf_cf_pv)
            .with_result("credit_valuation_adjustment", rf_cf_pv - npv))
    }
}

/// Heterogeneous single-factor Gaussian copula engine for [`NthToDefaultBasket`].
///
/// Integrates over the common market factor `Z ~ N(0, 1)` via 32-point Gauss-Hermite/midpoint
/// quadrature and evaluates exact conditional `P(defaults(t) >= nth | Z)` using a dynamic-programming
/// Poisson-binomial distribution across all heterogeneous names in the basket.
#[derive(Debug, Clone, Copy)]
pub struct GaussianCopulaNthToDefaultEngine {
    pub quad_points: usize,
}

impl Default for GaussianCopulaNthToDefaultEngine {
    fn default() -> Self {
        Self { quad_points: 41 }
    }
}

impl PricingEngine<NthToDefaultBasket> for GaussianCopulaNthToDefaultEngine {
    fn price(
        &self,
        basket: &NthToDefaultBasket,
        ctx: &MarketContext,
    ) -> Result<PricingResult, EngineError> {
        let val_date = ctx.valuation_date();
        if basket.is_expired(val_date) {
            return Ok(PricingResult::from_npv(0.0));
        }
        let n_names = basket.hazard_curve_ids.len();
        if n_names == 0 || basket.nth == 0 || basket.nth > n_names {
            return Err(EngineError::InvalidInput(
                "nth must be in 1..=hazard_curve_ids.len()".into(),
            ));
        }

        let tenor = basket.day_count.year_fraction(val_date, basket.maturity_date);
        let disc = ctx.curve(&basket.discount_curve_id)?;
        let mut hazards = Vec::with_capacity(n_names);
        for hid in &basket.hazard_curve_ids {
            hazards.push(ctx.hazard_curve(hid)?);
        }

        let rho = basket.correlation.clamp(1e-6, 1.0 - 1e-6);
        let sqrt_rho = rho.sqrt();
        let sqrt_1mr = (1.0 - rho).sqrt();

        // Uniform quantile grid over Z in [-5.5, 5.5] weighted by standard normal PDF
        let n_q = self.quad_points.max(21);
        let z_min = -5.5_f64;
        let z_max = 5.5_f64;
        let dz = (z_max - z_min) / n_q as f64;
        let z_nodes: Vec<(f64, f64)> = (0..n_q)
            .map(|i| {
                let z = z_min + (i as f64 + 0.5) * dz;
                let w = dz * quant_models::norm_pdf(z);
                (z, w)
            })
            .collect();

        // Compute unconditional survival probability P(defaults(t) < nth)
        let basket_survival = |t: f64| -> f64 {
            if t <= 0.0 {
                return 1.0;
            }
            let mut thresholds = Vec::with_capacity(n_names);
            for h in &hazards {
                let pd = (1.0 - h.survival(t)).clamp(1e-12, 1.0 - 1e-12);
                thresholds.push(quant_credit::inv_norm_cdf(pd));
            }
            let mut surv = 0.0;
            let mut dp = vec![0.0_f64; basket.nth + 1];
            for &(z, w) in &z_nodes {
                dp.fill(0.0);
                dp[0] = 1.0;
                for &c_i in &thresholds {
                    let p_i = quant_models::norm_cdf((c_i - sqrt_rho * z) / sqrt_1mr);
                    for k in (1..=basket.nth).rev() {
                        dp[k] = dp[k] * (1.0 - p_i) + dp[k - 1] * p_i;
                    }
                    dp[0] *= 1.0 - p_i;
                }
                let p_surv_z: f64 = dp[..basket.nth].iter().sum();
                surv += w * p_surv_z;
            }
            surv.clamp(0.0, 1.0)
        };

        let freq = basket.payment_frequency.max(1);
        let n_steps = ((tenor * freq as f64).round() as usize).max(1);
        let dt = tenor / n_steps as f64;
        let lgd = 1.0 - basket.recovery_rate;

        let mut prot_pv = 0.0;
        let mut prem_annuity = 0.0;
        let mut s_prev = 1.0;
        for k in 1..=n_steps {
            let t_curr = k as f64 * dt;
            let t_mid = (k as f64 - 0.5) * dt;
            let s_curr = basket_survival(t_curr);
            let ds = (s_prev - s_curr).max(0.0);
            let df_curr = disc.discount_factor(t_curr);
            let df_mid = disc.discount_factor(t_mid);
            prot_pv += lgd * ds * df_mid;
            prem_annuity += dt * s_curr * df_curr + 0.5 * dt * ds * df_mid;
            s_prev = s_curr;
        }

        let fair_spread = if prem_annuity > 1e-14 {
            prot_pv / prem_annuity
        } else {
            0.0
        };
        let pv_buyer = basket.notional * (prot_pv - basket.running_spread * prem_annuity);
        let sign = match basket.side {
            ProtectionSide::Buyer => 1.0,
            ProtectionSide::Seller => -1.0,
        };
        Ok(PricingResult::from_npv(sign * pv_buyer)
            .with_result("fair_spread", fair_spread)
            .with_result("protection_leg_pv", basket.notional * prot_pv)
            .with_result("premium_leg_annuity", basket.notional * prem_annuity))
    }
}
