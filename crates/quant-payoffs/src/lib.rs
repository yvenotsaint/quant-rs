//! quant-payoffs: declarative payoff DSL.
//!
//! Payoffs are expressed as a small enum the pricing engines can evaluate.
//! MC/PDE/closed-form share this representation so adding a new payoff
//! doesn't mean writing it three times.
//!
//! Phase 2: multi-step path evaluation, IR walk for payoff-dsl integration,
//! extended payoff variants (Asian, Phoenix, Basket, WorstOf).

#![forbid(unsafe_code)]
// CR-RUST-STD lock: these lints have zero findings, so production code may never regress.
// Kept here because the Cargo.toml table would bind the test targets too.
#![deny(static_mut_refs, unreachable_pub)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::await_holding_lock,
        clippy::cognitive_complexity,
        clippy::else_if_without_else,
        clippy::expect_used,
        clippy::float_cmp,
        clippy::host_endian_bytes,
        clippy::indexing_slicing,
        clippy::iter_over_hash_type,
        clippy::large_futures,
        clippy::large_stack_arrays,
        clippy::let_underscore_future,
        clippy::let_underscore_must_use,
        clippy::mem_forget,
        clippy::panic,
        clippy::shadow_unrelated,
        clippy::todo,
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm,
        clippy::wildcard_imports,
    )
)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum CallPut {
    Call,
    Put,
}

impl CallPut {
    fn intrinsic(self, s: f64, strike: f64) -> f64 {
        match self {
            CallPut::Call => (s - strike).max(0.0),
            CallPut::Put => (strike - s).max(0.0),
        }
    }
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
            Payoff::Vanilla { kind, strike } | Payoff::AsianArithmetic { kind, strike, .. } => {
                kind.intrinsic(s, *strike)
            }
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
            } => barrier_payoff(s >= *barrier, *is_knockout, kind.intrinsic(s, *strike)),
            Payoff::Autocallable {
                barrier, coupon, ..
            } => {
                if s >= *barrier {
                    *coupon
                } else {
                    0.0
                }
            }
            Payoff::PhoenixAutocall { redemption, .. } => *redemption,
            Payoff::Basket {
                kind,
                weights,
                strike,
            }
            | Payoff::WorstOf {
                kind,
                weights,
                strike,
            } => kind.intrinsic(s * weights.iter().sum::<f64>(), *strike),
        }
    }

    /// Evaluate against a full price path (multi-step).
    /// `path`: observed prices at each time step (including t=0).
    /// `observation_indices`: which path indices are observation dates.
    /// `r`: continuously compounded rate over the whole path, so the annual rate times the
    /// length of the path in years. Every cash flow is discounted from its date to `path[0]`.
    pub fn evaluate_path(&self, path: &[f64], observation_indices: &[usize], r: f64) -> f64 {
        let last_step = path.len().saturating_sub(1);
        let n_steps = count_to_f64(last_step.max(1));
        let df_at = |idx: usize| -> f64 {
            if r == 0.0 {
                1.0
            } else {
                (-r * (count_to_f64(idx) / n_steps)).exp()
            }
        };
        let df_end = df_at(last_step);
        let terminal = last_price(path);
        match self {
            Payoff::Vanilla { kind, strike } => kind.intrinsic(terminal, *strike) * df_end,
            Payoff::AsianArithmetic {
                kind,
                strike,
                averaging_start,
            } => average_from(path, *averaging_start)
                .map_or(0.0, |avg| kind.intrinsic(avg, *strike) * df_end),
            Payoff::Barrier {
                kind,
                strike,
                barrier,
                is_knockout,
            } => {
                let intrinsic = kind.intrinsic(terminal, *strike);
                barrier_payoff(is_breached(path, *barrier), *is_knockout, intrinsic) * df_end
            }
            Payoff::PhoenixAutocall {
                barriers,
                coupon_rates,
                memory,
                knock_in_level,
                redemption,
            } => Phoenix {
                barriers,
                coupon_rates,
                memory: *memory,
                knock_in_level: *knock_in_level,
                redemption: *redemption,
            }
            .evaluate(path, observation_indices, df_at),
            Payoff::WorstOf { kind, strike, .. } => kind.intrinsic(terminal, *strike) * df_end,
            Payoff::DigitalCashOrNothing { .. }
            | Payoff::Autocallable { .. }
            | Payoff::Basket { .. } => self.evaluate_terminal(terminal) * df_end,
        }
    }

    /// Evaluate against multi-asset paths for Basket/WorstOf payoffs.
    /// `multi_paths`: one path per underlier, each of same length.
    ///
    /// Other payoff types use the first path. Nothing is discounted. Returns 0.0 without paths.
    pub fn evaluate_multi_asset_path(
        &self,
        multi_paths: &[Vec<f64>],
        observation_indices: &[usize],
    ) -> f64 {
        let Some(first) = multi_paths.first() else {
            return 0.0;
        };
        match self {
            Payoff::Basket {
                kind,
                weights,
                strike,
            } => {
                let basket: f64 = multi_paths
                    .iter()
                    .zip(weights)
                    .map(|(path, weight)| last_price(path) * weight)
                    .sum();
                kind.intrinsic(basket, *strike)
            }
            Payoff::WorstOf {
                kind,
                weights,
                strike,
            } => {
                let weights = weights.iter().copied().chain(std::iter::repeat(1.0));
                let worst = multi_paths
                    .iter()
                    .zip(weights)
                    .map(|(path, weight)| weight * (last_price(path) / initial_price(path)))
                    .fold(f64::INFINITY, f64::min);
                let eff_strike = if *strike > 0.0 { *strike } else { 1.0 };
                kind.intrinsic(worst, eff_strike)
            }
            Payoff::Vanilla { .. }
            | Payoff::DigitalCashOrNothing { .. }
            | Payoff::Barrier { .. }
            | Payoff::Autocallable { .. }
            | Payoff::AsianArithmetic { .. }
            | Payoff::PhoenixAutocall { .. } => self.evaluate_path(first, observation_indices, 0.0),
        }
    }
}

/// The terms of [`Payoff::PhoenixAutocall`].
struct Phoenix<'a> {
    barriers: &'a [f64],
    coupon_rates: &'a [f64],
    memory: bool,
    knock_in_level: f64,
    redemption: f64,
}

impl Phoenix<'_> {
    /// Present value on one path. `df_at` gives the discount factor at a path index.
    fn evaluate(
        &self,
        path: &[f64],
        observation_indices: &[usize],
        df_at: impl Fn(usize) -> f64,
    ) -> f64 {
        let mut coupons = 0.0;
        let mut unpaid = 0.0;
        let mut knocked_in = false;
        for (i, &idx) in observation_indices.iter().enumerate() {
            let Some(&s) = path.get(idx) else {
                break;
            };
            if s < self.knock_in_level {
                knocked_in = true;
            }
            let coupon = self.coupon_rates.get(i).copied().unwrap_or(0.0);
            if self.barriers.get(i).is_some_and(|&barrier| s >= barrier) {
                let payable = if self.memory { coupon + unpaid } else { coupon };
                let df = df_at(idx);
                coupons += payable * df;
                return self.redemption * df + coupons;
            }
            if self.memory {
                unpaid += coupon;
            }
        }

        let principal = if knocked_in {
            self.redemption * (last_price(path) / initial_price(path)).min(1.0)
        } else {
            self.redemption
        };
        principal * df_at(path.len().saturating_sub(1)) + coupons
    }
}

/// The value of a barrier option at expiry, given whether the barrier was hit.
fn barrier_payoff(breached: bool, is_knockout: bool, intrinsic: f64) -> f64 {
    if breached == is_knockout {
        0.0
    } else {
        intrinsic
    }
}

/// Whether the path touches the barrier. It is an up-barrier if it starts at or above the
/// first price, otherwise a down-barrier.
fn is_breached(path: &[f64], barrier: f64) -> bool {
    let s0 = path.first().copied().unwrap_or(0.0);
    if barrier >= s0 {
        path.iter().any(|&s| s >= barrier)
    } else {
        path.iter().any(|&s| s <= barrier)
    }
}

/// The mean price from index `start` on, or `None` if the path ends before it.
fn average_from(path: &[f64], start: usize) -> Option<f64> {
    let averaged = path.get(start..).filter(|prices| !prices.is_empty())?;
    Some(averaged.iter().sum::<f64>() / count_to_f64(averaged.len()))
}

/// The last price, or 0 for an empty path.
fn last_price(path: &[f64]) -> f64 {
    path.last().copied().unwrap_or(0.0)
}

/// The first price as a positive divisor, or 1 for an empty path.
fn initial_price(path: &[f64]) -> f64 {
    path.first().copied().unwrap_or(1.0).max(1e-12)
}

/// `n` as a float, rounded to nearest exactly as an `as f64` cast would.
fn count_to_f64(n: usize) -> f64 {
    u32::try_from(n).map_or_else(
        |_| {
            // Both halves are exact, so the sum is the only rounding.
            let wide = u64::try_from(n).unwrap_or(u64::MAX);
            let high = u32::try_from(wide >> 32).unwrap_or(u32::MAX);
            let low = u32::try_from(wide & 0xFFFF_FFFF).unwrap_or(u32::MAX);
            f64::from(high) * 4_294_967_296.0 + f64::from(low)
        },
        f64::from,
    )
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
    fn count_to_f64_matches_the_cast() {
        for n in [
            0,
            1,
            4_294_967_296,
            (1 << 53) + 1,
            (1 << 60) + 129,
            usize::MAX,
        ] {
            assert_eq!(count_to_f64(n).to_bits(), (n as f64).to_bits(), "{n}");
        }
    }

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

    /// Payoffs that depend only on the last price are worth its payoff, discounted.
    #[test]
    fn terminal_payoffs_are_discounted() {
        let kind = CallPut::Call;
        let strike = 100.0;
        let payoffs = [
            Payoff::Vanilla { kind, strike },
            Payoff::DigitalCashOrNothing {
                kind,
                strike,
                rebate: 7.0,
            },
            Payoff::Autocallable {
                barrier: 105.0,
                coupon: 0.08,
                memory: false,
            },
            Payoff::Basket {
                kind,
                weights: vec![0.6, 0.4],
                strike,
            },
            Payoff::WorstOf {
                kind,
                weights: vec![0.5, 0.5],
                strike,
            },
        ];
        for payoff in payoffs {
            let undiscounted = payoff.evaluate_terminal(120.0);
            assert!(undiscounted > 0.0);
            for r in [0.0, 0.1, -0.02] {
                let pv = payoff.evaluate_path(&[100.0, 90.0, 120.0], &[1, 2], r);
                let expected = undiscounted * (-r).exp();
                assert!((pv - expected).abs() < 1e-12, "{payoff:?} at {r}: {pv}");
            }
        }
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
