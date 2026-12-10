//! Explicit, composable, zero-copy market bumps and scenario decorators.
//!
//! Applying a [`BumpSpec`] to a [`MarketContext`] clones only map metadata and wraps
//! or replaces the targeted market object — all unaffected `Arc` entries remain
//! pointer-equal (`Arc::ptr_eq`) with the base context.

use chrono::Duration;
use quant_credit::HazardCurve;
use quant_curves::Curve;
use quant_surfaces::VolSurface;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::context::MarketContext;
use crate::error::MarketError;
use crate::keys::{CurveId, FxPair, HazardCurveId, SpotId, VolSurfaceId};

/// Scalar shift mode for spots, FX rates, and quotes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Shift {
    /// Multiplicative bump: `base * (1.0 + rel)`. E.g. `0.01` = `+1%`.
    Relative(f64),
    /// Additive bump: `base + abs`.
    Absolute(f64),
}

impl Shift {
    #[inline]
    pub fn apply(self, base: f64) -> f64 {
        match self {
            Shift::Relative(r) => base * (1.0 + r),
            Shift::Absolute(a) => base + a,
        }
    }
}

/// Interpolation kernel for key-rate DV01 buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BucketKernel {
    /// Piecewise-linear triangular hat peaking at `1.0` on `pillar_tenor` and `0.0` at neighbors.
    Triangular,
    /// Constant `1.0` inside the midpoint interval around `pillar_tenor`.
    Step,
}

/// How market objects evolve when rolling `valuation_date` forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RollMode {
    /// Advance `valuation_date`; keep spots, vol surfaces, and curves constant.
    ConstantSpotAndCurve,
    /// Advance `valuation_date` and roll yield curves forward along implied forward rates
    /// (`DF_rolled(t) = DF(t + dt) / DF(dt)`).
    RollDownForward,
    /// Advance `valuation_date` solely for pure time-decay (Theta) calculation.
    ThetaOnly,
}

/// Composable, serializable market perturbation specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BumpSpec {
    SpotBump {
        id: SpotId,
        shift: Shift,
    },
    FxBump {
        pair: FxPair,
        shift: Shift,
    },
    /// Parallel shift of a yield curve's continuously-compounded zero rate in basis points (`1 bp = 1e-4`).
    CurveParallelBump {
        id: CurveId,
        bp: f64,
    },
    /// Localized key-rate shift of a yield curve around `pillar_tenor` in basis points.
    CurveKeyRateBump {
        id: CurveId,
        pillar_tenor: f64,
        prev_tenor: Option<f64>,
        next_tenor: Option<f64>,
        bp: f64,
        kernel: BucketKernel,
    },
    /// Parallel additive shift of implied volatility (e.g. `0.01` = `+1 vol point`).
    VolParallelBump {
        id: VolSurfaceId,
        abs_vol: f64,
    },
    /// Localized additive volatility shift inside `[strike_min, strike_max] x [expiry_min, expiry_max]`.
    VolBucketBump {
        id: VolSurfaceId,
        strike_min: f64,
        strike_max: f64,
        expiry_min: f64,
        expiry_max: f64,
        abs_vol: f64,
    },
    /// Parallel shift of all hazard-rate pillars in basis points (clamped >= 0).
    HazardParallelBump {
        id: HazardCurveId,
        bp: f64,
    },
    /// Roll `valuation_date` forward (or backward) by `days` calendar days.
    TimeRoll {
        days: i64,
        roll_mode: RollMode,
    },
    /// Sequential composition of multiple bumps.
    CompositeScenario(Vec<BumpSpec>),
}

// ── Zero-copy Curve & VolSurface decorators ──────────────────────────────────

/// Curve wrapper adding a parallel shift `shift_rate` (decimal, e.g. `1e-4` for +1bp) to `zero_rate(t)`.
pub struct ParallelShiftedCurve {
    base: Arc<dyn Curve>,
    shift_rate: f64,
}

impl Curve for ParallelShiftedCurve {
    fn zero_rate(&self, t: f64) -> f64 {
        self.base.zero_rate(t) + self.shift_rate
    }
}

/// Curve wrapper applying a localized key-rate bump around `pillar_tenor`.
pub struct KeyRateShiftedCurve {
    base: Arc<dyn Curve>,
    pillar_tenor: f64,
    prev_tenor: Option<f64>,
    next_tenor: Option<f64>,
    shift_rate: f64,
    kernel: BucketKernel,
}

impl KeyRateShiftedCurve {
    fn weight(&self, t: f64) -> f64 {
        match self.kernel {
            BucketKernel::Triangular => {
                if (t - self.pillar_tenor).abs() < 1e-12 {
                    return 1.0;
                }
                if t < self.pillar_tenor {
                    match self.prev_tenor {
                        None => 1.0,
                        Some(prev) if t <= prev => 0.0,
                        Some(prev) => (t - prev) / (self.pillar_tenor - prev),
                    }
                } else {
                    match self.next_tenor {
                        None => 1.0,
                        Some(next) if t >= next => 0.0,
                        Some(next) => (next - t) / (next - self.pillar_tenor),
                    }
                }
            }
            BucketKernel::Step => {
                let lo = self
                    .prev_tenor
                    .map(|p| 0.5 * (p + self.pillar_tenor))
                    .unwrap_or(f64::NEG_INFINITY);
                let hi = self
                    .next_tenor
                    .map(|n| 0.5 * (self.pillar_tenor + n))
                    .unwrap_or(f64::INFINITY);
                if t >= lo && t <= hi {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

impl Curve for KeyRateShiftedCurve {
    fn zero_rate(&self, t: f64) -> f64 {
        self.base.zero_rate(t) + self.shift_rate * self.weight(t)
    }
}

/// Curve wrapper implementing forward roll-down: `DF_rolled(t) = DF(t + dt) / DF(dt)`.
pub struct RolledCurve {
    base: Arc<dyn Curve>,
    dt_years: f64,
}

impl Curve for RolledCurve {
    fn zero_rate(&self, t: f64) -> f64 {
        if t <= 1e-12 {
            return self.base.zero_rate(self.dt_years.max(0.0));
        }
        let df = self.discount_factor(t).max(1e-15);
        -df.ln() / t
    }

    fn discount_factor(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 1.0;
        }
        let dt = self.dt_years.max(0.0);
        let df_dt = self.base.discount_factor(dt);
        if df_dt <= 0.0 {
            return self.base.discount_factor(t);
        }
        self.base.discount_factor(t + dt) / df_dt
    }
}

/// VolSurface wrapper adding a parallel shift `shift` (clamped >= 1e-8).
pub struct ParallelShiftedVolSurface {
    base: Arc<dyn VolSurface>,
    shift: f64,
}

impl VolSurface for ParallelShiftedVolSurface {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        (self.base.implied_vol(strike, expiry) + self.shift).max(1e-8)
    }
}

/// VolSurface wrapper shifting implied vol inside a `(strike, expiry)` rectangle.
pub struct BucketShiftedVolSurface {
    base: Arc<dyn VolSurface>,
    strike_min: f64,
    strike_max: f64,
    expiry_min: f64,
    expiry_max: f64,
    shift: f64,
}

impl VolSurface for BucketShiftedVolSurface {
    fn implied_vol(&self, strike: f64, expiry: f64) -> f64 {
        let base_vol = self.base.implied_vol(strike, expiry);
        if strike >= self.strike_min
            && strike <= self.strike_max
            && expiry >= self.expiry_min
            && expiry <= self.expiry_max
        {
            (base_vol + self.shift).max(1e-8)
        } else {
            base_vol
        }
    }
}

// ── MarketContext::apply_bump ────────────────────────────────────────────────

impl MarketContext {
    /// Apply a [`BumpSpec`] to produce a new immutable [`MarketContext`].
    ///
    /// Unaffected `Arc` curves, surfaces, and stores are shared directly with `self`.
    pub fn apply_bump(&self, spec: &BumpSpec) -> Result<MarketContext, MarketError> {
        match spec {
            BumpSpec::SpotBump { id, shift } => {
                let base = self.spot(id)?;
                let bumped = shift.apply(base);
                if !bumped.is_finite() {
                    return Err(MarketError::InvalidBump(format!(
                        "non-finite bumped spot for {id}"
                    )));
                }
                Ok(self.with_spot(id.clone(), bumped))
            }
            BumpSpec::FxBump { pair, shift } => {
                let base = self.fx_rate(pair)?;
                let bumped = shift.apply(base);
                if !bumped.is_finite() || bumped <= 0.0 {
                    return Err(MarketError::InvalidBump(format!(
                        "invalid bumped FX rate {bumped} for {pair}"
                    )));
                }
                Ok(self.with_fx(pair.clone(), bumped))
            }
            BumpSpec::CurveParallelBump { id, bp } => {
                let base = self.curve_arc(id)?;
                let wrapped: Arc<dyn Curve> = Arc::new(ParallelShiftedCurve {
                    base,
                    shift_rate: *bp * 1e-4,
                });
                Ok(self.with_curve(id.clone(), wrapped))
            }
            BumpSpec::CurveKeyRateBump {
                id,
                pillar_tenor,
                prev_tenor,
                next_tenor,
                bp,
                kernel,
            } => {
                let base = self.curve_arc(id)?;
                let wrapped: Arc<dyn Curve> = Arc::new(KeyRateShiftedCurve {
                    base,
                    pillar_tenor: *pillar_tenor,
                    prev_tenor: *prev_tenor,
                    next_tenor: *next_tenor,
                    shift_rate: *bp * 1e-4,
                    kernel: *kernel,
                });
                Ok(self.with_curve(id.clone(), wrapped))
            }
            BumpSpec::VolParallelBump { id, abs_vol } => {
                let base = self.vol_surface_arc(id)?;
                let wrapped: Arc<dyn VolSurface> = Arc::new(ParallelShiftedVolSurface {
                    base,
                    shift: *abs_vol,
                });
                Ok(self.with_vol_surface(id.clone(), wrapped))
            }
            BumpSpec::VolBucketBump {
                id,
                strike_min,
                strike_max,
                expiry_min,
                expiry_max,
                abs_vol,
            } => {
                let base = self.vol_surface_arc(id)?;
                let wrapped: Arc<dyn VolSurface> = Arc::new(BucketShiftedVolSurface {
                    base,
                    strike_min: *strike_min,
                    strike_max: *strike_max,
                    expiry_min: *expiry_min,
                    expiry_max: *expiry_max,
                    shift: *abs_vol,
                });
                Ok(self.with_vol_surface(id.clone(), wrapped))
            }
            BumpSpec::HazardParallelBump { id, bp } => {
                let base = self.hazard_curve(id)?;
                let shift = *bp * 1e-4;
                let bumped_hazards: Vec<f64> =
                    base.hazards.iter().map(|&h| (h + shift).max(0.0)).collect();
                let bumped = HazardCurve::new(base.tenors.clone(), bumped_hazards)
                    .map_err(|e| MarketError::InvalidBump(e.to_string()))?;
                Ok(self.with_hazard_curve(id.clone(), Arc::new(bumped)))
            }
            BumpSpec::TimeRoll { days, roll_mode } => {
                let new_date = self.valuation_date() + Duration::days(*days);
                let mut next = self.with_valuation_date(new_date);
                if matches!(roll_mode, RollMode::RollDownForward) && *days > 0 {
                    let dt_years = *days as f64 / 365.0;
                    for (id, base) in self.curves() {
                        let rolled: Arc<dyn Curve> = Arc::new(RolledCurve {
                            base: Arc::clone(base),
                            dt_years,
                        });
                        next = next.with_curve(id.clone(), rolled);
                    }
                }
                Ok(next)
            }
            BumpSpec::CompositeScenario(specs) => {
                let mut ctx = self.clone();
                for s in specs {
                    ctx = ctx.apply_bump(s)?;
                }
                Ok(ctx)
            }
        }
    }
}
