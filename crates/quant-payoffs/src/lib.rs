//! quant-payoffs: declarative payoff DSL.
//!
//! Payoffs are expressed as a small enum the pricing engines can evaluate.
//! MC/PDE/closed-form share this representation so adding a new payoff
//! doesn't mean writing it three times.
//!
//! Phase 2: multi-step path evaluation, IR walk for payoff-dsl integration,
//! extended payoff variants (Asian, Phoenix, Basket, WorstOf).

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum CallPut {
    Call,
    Put,
}

/// Core payoff nodes. Extend this enum when adding a product class; the
/// evaluator is a single `match` so drift is a compile error.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Payoff {
    Vanilla {
        kind: CallPut,
        strike: f64,
    },
    DigitalCashOrNothing {
        kind: CallPut,
        strike: f64,
        rebate: f64,
    },
    Barrier {
        kind: CallPut,
        strike: f64,
        barrier: f64,
        is_knockout: bool,
    },
    Autocallable {
        barrier: f64,
        coupon: f64,
        memory: bool,
    },
    AsianArithmetic {
        kind: CallPut,
        strike: f64,
        averaging_start: usize,
    },
    PhoenixAutocall {
        barriers: Vec<f64>,
        coupon_rates: Vec<f64>,
        memory: bool,
        knock_in_level: f64,
        redemption: f64,
    },
    Basket {
        kind: CallPut,
        weights: Vec<f64>,
        strike: f64,
    },
    WorstOf {
        kind: CallPut,
        weights: Vec<f64>,
        strike: f64,
    },
}

impl Payoff {
    pub fn evaluate_terminal(&self, s: f64) -> f64 {
        match self {
            Payoff::Vanilla { kind, strike } => match kind {
                CallPut::Call => (s - strike).max(0.0),
                CallPut::Put => (strike - s).max(0.0),
            },
            Payoff::DigitalCashOrNothing {
                kind,
                strike,
                rebate,
            } => {
                let hit = match kind {
                    CallPut::Call => s >= *strike,
                    CallPut::Put => s <= *strike,
                };
                if hit {
                    *rebate
                } else {
                    0.0
                }
            }
            Payoff::Barrier {
                kind,
                strike,
                barrier,
                is_knockout,
            } => {
                let intrinsic = match kind {
                    CallPut::Call => (s - strike).max(0.0),
                    CallPut::Put => (strike - s).max(0.0),
                };
                let breached = s >= *barrier;
                if *is_knockout {
                    if breached {
                        0.0
                    } else {
                        intrinsic
                    }
                } else if breached {
                    intrinsic
                } else {
                    0.0
                }
            }
            Payoff::Autocallable {
                barrier, coupon, ..
            } => {
                if s >= *barrier {
                    *coupon
                } else {
                    0.0
                }
            }
            Payoff::AsianArithmetic { kind, strike, .. } => {
                let avg = s;
                match kind {
                    CallPut::Call => (avg - strike).max(0.0),
                    CallPut::Put => (strike - avg).max(0.0),
                }
            }
            Payoff::PhoenixAutocall { redemption, .. } => *redemption,
            Payoff::Basket {
                kind,
                weights,
                strike,
            } => {
                let basket = s * weights.iter().sum::<f64>();
                match kind {
                    CallPut::Call => (basket - strike).max(0.0),
                    CallPut::Put => (strike - basket).max(0.0),
                }
            }
            Payoff::WorstOf {
                kind,
                weights,
                strike,
            } => {
                let basket = s * weights.iter().sum::<f64>();
                match kind {
                    CallPut::Call => (basket - strike).max(0.0),
                    CallPut::Put => (strike - basket).max(0.0),
                }
            }
        }
    }

    /// Evaluate against a full price path (multi-step).
    /// `path`: observed prices at each time step (including t=0).
    /// `observation_indices`: which path indices are observation dates.
    /// `r`: risk-free rate for discounting.
    pub fn evaluate_path(&self, path: &[f64], observation_indices: &[usize], r: f64) -> f64 {
        let n_steps = path.len().saturating_sub(1).max(1) as f64;
        let df_at = |idx: usize| -> f64 {
            if r == 0.0 {
                1.0
            } else {
                (-r * (idx as f64 / n_steps)).exp()
            }
        };
        let df_end = df_at(path.len().saturating_sub(1));
        match self {
            Payoff::Vanilla { kind, strike } => {
                let s = *path.last().unwrap_or(&0.0);
                let payoff = match kind {
                    CallPut::Call => (s - strike).max(0.0),
                    CallPut::Put => (strike - s).max(0.0),
                };
                payoff * df_end
            }
            Payoff::AsianArithmetic {
                kind,
                strike,
                averaging_start,
            } => {
                let start = (*averaging_start).min(path.len());
                let avg_slice = &path[start..];
                if avg_slice.is_empty() {
                    return 0.0;
                }
                let avg: f64 = avg_slice.iter().sum::<f64>() / avg_slice.len() as f64;
                let payoff = match kind {
                    CallPut::Call => (avg - strike).max(0.0),
                    CallPut::Put => (strike - avg).max(0.0),
                };
                payoff * df_end
            }
            Payoff::Barrier {
                kind,
                strike,
                barrier,
                is_knockout,
            } => {
                let s0 = *path.first().unwrap_or(&0.0);
                let intrinsic = {
                    let s = *path.last().unwrap_or(&0.0);
                    match kind {
                        CallPut::Call => (s - strike).max(0.0),
                        CallPut::Put => (strike - s).max(0.0),
                    }
                };
                // Infer up-barrier vs down-barrier from barrier relative to initial spot s0
                let is_up = *barrier >= s0;
                let breached = if is_up {
                    path.iter().any(|&s| s >= *barrier)
                } else {
                    path.iter().any(|&s| s <= *barrier)
                };
                let payoff = if *is_knockout {
                    if breached { 0.0 } else { intrinsic }
                } else if breached {
                    intrinsic
                } else {
                    0.0
                };
                payoff * df_end
            }
            Payoff::PhoenixAutocall {
                barriers,
                coupon_rates,
                memory,
                knock_in_level,
                redemption,
            } => {
                let mut pv_coupons = 0.0;
                let mut cumulative_unpaid = 0.0;
                let mut knocked_out = false;
                let mut autocall_df = df_end;
                let mut knocked_in = false;

                for (i, &idx) in observation_indices.iter().enumerate() {
                    if idx >= path.len() {
                        break;
                    }
                    let s = path[idx];
                    if s < *knock_in_level {
                        knocked_in = true;
                    }
                    if i < barriers.len() && s >= barriers[i] {
                        let coupon = coupon_rates.get(i).copied().unwrap_or(0.0);
                        let payable = if *memory {
                            coupon + cumulative_unpaid
                        } else {
                            coupon
                        };
                        autocall_df = df_at(idx);
                        pv_coupons += payable * autocall_df;
                        knocked_out = true;
                        break;
                    } else if *memory {
                        let missed = coupon_rates.get(i).copied().unwrap_or(0.0);
                        cumulative_unpaid += missed;
                    }
                }

                if knocked_out {
                    *redemption * autocall_df + pv_coupons
                } else {
                    let terminal = *path.last().unwrap_or(&0.0);
                    let s0 = path.first().copied().unwrap_or(1.0).max(1e-12);
                    let principal = if knocked_in {
                        *redemption * (terminal / s0).min(1.0)
                    } else {
                        *redemption
                    };
                    principal * df_end + pv_coupons
                }
            }
            Payoff::Basket {
                kind,
                weights,
                strike,
            } => {
                let terminal = *path.last().unwrap_or(&0.0);
                let basket = terminal * weights.iter().sum::<f64>();
                match kind {
                    CallPut::Call => (basket - strike).max(0.0),
                    CallPut::Put => (strike - basket).max(0.0),
                }
            }
            Payoff::WorstOf {
                kind,
                weights: _,
                strike,
            } => {
                let terminal = *path.last().unwrap_or(&0.0);
                match kind {
                    CallPut::Call => (terminal - strike).max(0.0),
                    CallPut::Put => (strike - terminal).max(0.0),
                }
            }
            _ => self.evaluate_terminal(*path.last().unwrap_or(&0.0)),
        }
    }

    /// Evaluate against multi-asset paths for Basket/WorstOf payoffs.
    /// `multi_paths`: one path per underlier, each of same length.
    /// Returns 0.0 for non-multi-asset payoff types.
    pub fn evaluate_multi_asset_path(
        &self,
        multi_paths: &[Vec<f64>],
        observation_indices: &[usize],
    ) -> f64 {
        match self {
            Payoff::Basket {
                kind,
                weights,
                strike,
            } => {
                if multi_paths.is_empty() {
                    return 0.0;
                }
                let terminals: Vec<f64> = multi_paths
                    .iter()
                    .map(|p| *p.last().unwrap_or(&0.0))
                    .collect();
                let basket: f64 = terminals
                    .iter()
                    .zip(weights.iter())
                    .map(|(t, w)| t * w)
                    .sum();
                match kind {
                    CallPut::Call => (basket - strike).max(0.0),
                    CallPut::Put => (strike - basket).max(0.0),
                }
            }
            Payoff::WorstOf {
                kind,
                weights,
                strike,
            } => {
                if multi_paths.is_empty() {
                    return 0.0;
                }
                let returns: Vec<f64> = multi_paths
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let t = *p.last().unwrap_or(&0.0);
                        let s0 = p.first().copied().unwrap_or(1.0).max(1e-12);
                        let w = weights.get(i).copied().unwrap_or(1.0);
                        w * (t / s0)
                    })
                    .collect();
                let worst = returns.iter().cloned().fold(f64::INFINITY, f64::min);
                let eff_strike = if *strike > 0.0 { *strike } else { 1.0 };
                match kind {
                    CallPut::Call => (worst - eff_strike).max(0.0),
                    CallPut::Put => (eff_strike - worst).max(0.0),
                }
            }
            _ => {
                // Fall back to single-path evaluation using first path
                if let Some(first) = multi_paths.first() {
                    self.evaluate_path(first, observation_indices, 0.0)
                } else {
                    0.0
                }
            }
        }
    }
}

/// Walk a payoff-dsl::Payoff tree against a multi-step MC path.
/// Returns the discounted cashflow sum.
pub fn walk_dsl_payoff(
    payoff: &payoff_dsl::Payoff,
    path: &payoff_dsl::PricePath,
    discount: impl Fn(u32) -> f64,
) -> f64 {
    match payoff.evaluate(path) {
        Ok(cashflows) => cashflows.iter().map(|cf| cf.amount * discount(cf.t)).sum(),
        Err(_) => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_call_intrinsic() {
        let p = Payoff::Vanilla {
            kind: CallPut::Call,
            strike: 100.0,
        };
        assert_eq!(p.evaluate_terminal(120.0), 20.0);
        assert_eq!(p.evaluate_terminal(80.0), 0.0);
    }

    #[test]
    fn asian_arithmetic_call() {
        let p = Payoff::AsianArithmetic {
            kind: CallPut::Call,
            strike: 100.0,
            averaging_start: 0,
        };
        let path = vec![100.0, 105.0, 95.0, 110.0];
        let result = p.evaluate_path(&path, &[], 0.0);
        // Average = (100+105+95+110)/4 = 102.5
        assert!((result - 2.5).abs() < 1e-10);
    }

    #[test]
    fn barrier_knockout_path() {
        let p = Payoff::Barrier {
            kind: CallPut::Call,
            strike: 100.0,
            barrier: 130.0,
            is_knockout: true,
        };
        let path = vec![100.0, 110.0, 135.0, 105.0];
        // Barrier breached at step 2
        assert_eq!(p.evaluate_path(&path, &[], 0.0), 0.0);
    }

    #[test]
    fn barrier_no_breach() {
        let p = Payoff::Barrier {
            kind: CallPut::Call,
            strike: 100.0,
            barrier: 130.0,
            is_knockout: true,
        };
        let path = vec![100.0, 110.0, 120.0, 125.0];
        // No breach, terminal intrinsic = 125-100 = 25
        assert_eq!(p.evaluate_path(&path, &[], 0.0), 25.0);
    }

    #[test]
    fn walk_dsl_payoff_sums_discounted() {
        let dsl_payoff = payoff_dsl::Payoff::Fixed {
            t: 365,
            amount: 100.0,
            ccy: "USD".into(),
        };
        let path = payoff_dsl::PricePath::new();
        let result = walk_dsl_payoff(&dsl_payoff, &path, |_t| 0.95);
        assert!((result - 95.0).abs() < 1e-10);
    }

    #[test]
    fn phoenix_memory_accumulates_unpaid_coupons() {
        let p = Payoff::PhoenixAutocall {
            barriers: vec![100.0, 105.0, 110.0],
            coupon_rates: vec![0.02, 0.03, 0.04],
            memory: true,
            knock_in_level: 70.0,
            redemption: 1.0,
        };
        // Path: doesn't trigger at obs 0 (s=95 < 100), triggers at obs 2 (s=115 >= 110)
        let path = vec![100.0, 95.0, 98.0, 115.0];
        let obs = vec![1, 2, 3];
        let result = p.evaluate_path(&path, &obs, 0.0);
        // obs[0]: s=95 < 100, no trigger, missed coupon 0.02 → cumulative_unpaid = 0.02
        // obs[1]: s=98 < 105, no trigger, missed coupon 0.03 → cumulative_unpaid = 0.05
        // obs[2]: s=115 >= 110, trigger! payable = 0.04 + 0.05 = 0.09
        assert!((result - 1.09).abs() < 1e-10, "memory result: {result}");
    }

    #[test]
    fn phoenix_no_memory_skips_missed() {
        let p = Payoff::PhoenixAutocall {
            barriers: vec![100.0, 105.0, 110.0],
            coupon_rates: vec![0.02, 0.03, 0.04],
            memory: false,
            knock_in_level: 70.0,
            redemption: 1.0,
        };
        let path = vec![100.0, 95.0, 98.0, 115.0];
        let obs = vec![1, 2, 3];
        let result = p.evaluate_path(&path, &obs, 0.0);
        // obs[0]: s=95 < 100, no trigger
        // obs[1]: s=98 < 105, no trigger
        // obs[2]: s=115 >= 110, trigger! payable = 0.04 (no accumulation)
        assert!((result - 1.04).abs() < 1e-10, "no-memory result: {result}");
    }

    #[test]
    fn basket_multi_asset_weighted_terminal() {
        let p = Payoff::Basket {
            kind: CallPut::Call,
            weights: vec![0.5, 0.3, 0.2],
            strike: 100.0,
        };
        let paths = vec![
            vec![100.0, 110.0], // asset 0: terminal = 110
            vec![100.0, 105.0], // asset 1: terminal = 105
            vec![100.0, 90.0],  // asset 2: terminal = 90
        ];
        let result = p.evaluate_multi_asset_path(&paths, &[]);
        // basket = 110*0.5 + 105*0.3 + 90*0.2 = 55 + 31.5 + 18 = 104.5
        // payoff = (104.5 - 100).max(0) = 4.5
        assert!((result - 4.5).abs() < 1e-10, "basket result: {result}");
    }

    #[test]
    fn worst_of_multi_asset_worst_performer() {
        let p = Payoff::WorstOf {
            kind: CallPut::Call,
            weights: vec![],
            strike: 0.0, // strike unused for return-based worst-of
        };
        let paths = vec![
            vec![100.0, 110.0], // +10%
            vec![100.0, 95.0],  // -5% (worst)
            vec![100.0, 105.0], // +5%
        ];
        let result = p.evaluate_multi_asset_path(&paths, &[]);
        // worst return = 95/100 - 1 = -0.05
        // Call payoff = (-0.05).max(0) = 0
        assert_eq!(result, 0.0);
    }

    #[test]
    fn worst_of_multi_asset_all_positive() {
        let p = Payoff::WorstOf {
            kind: CallPut::Put,
            weights: vec![],
            strike: 0.0,
        };
        let paths = vec![
            vec![100.0, 110.0], // +10%
            vec![100.0, 95.0],  // -5% (worst)
            vec![100.0, 105.0], // +5%
        ];
        let result = p.evaluate_multi_asset_path(&paths, &[]);
        // worst return = -0.05
        // Put payoff = (-(-0.05)).max(0) = 0.05
        assert!((result - 0.05).abs() < 1e-10, "worst-of put: {result}");
    }
}
