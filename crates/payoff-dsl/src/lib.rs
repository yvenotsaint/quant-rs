//! payoff-dsl: structured-product payoff DSL.
//!
//! Percent barriers in `PhoenixDecoupled` are **performance fractions** (0.90 = 90%).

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

mod basket_op;
mod credit_linked;
mod eki_guaranteed;
mod mechanics;
mod participation_autocall;
mod path_perf;
mod phoenix;
mod phoenix_decoupled;
pub mod phoenix_flag;
mod ppn;
mod primitives;
mod vanilla;
mod wof_note;

pub use basket_op::{basket_performance, BasketOp};
pub use path_perf::{asset_keys, PricePath};
pub use mechanics::coupon_amount;
pub use phoenix_flag::{
    phoenix_default_use_legacy_memory, phoenix_fixed_from_value, strp_phoenix_fixed_enabled,
};

/// Phoenix memory state seeded from realized past observations (forward pricing).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhoenixRealizedState {
    pub memory_counter: u32,
    pub had_payment: bool,
}

use serde::{Deserialize, Serialize};

/// Barrier observation style for EKI / WoF notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarrierStyle {
    #[default]
    European,
    American,
}
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DslError {
    #[error("unknown underlier `{0}` in path")]
    UnknownUnderlier(String),
    #[error("observation date {0} not found in path")]
    MissingObservation(u32),
    #[error("{0}")]
    Message(String),
}

impl DslError {
    fn wrong_product(expected: &str) -> Self {
        DslError::Message(format!("payoff is not a {expected} node"))
    }
}

/// Condition nodes: return a boolean when evaluated on a path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Condition {
    GreaterEq {
        underlier: String,
        t: u32,
        threshold: f64,
    },
    LessEq {
        underlier: String,
        t: u32,
        threshold: f64,
    },
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
    BasketPerfGreaterEq {
        keys: Vec<String>,
        basket_op: BasketOp,
        #[serde(default)]
        weights: Option<Vec<f64>>,
        t: u32,
        threshold: f64,
    },
    BasketPerfLess {
        keys: Vec<String>,
        basket_op: BasketOp,
        #[serde(default)]
        weights: Option<Vec<f64>>,
        t: u32,
        threshold: f64,
    },
    AnyObservationBelow {
        keys: Vec<String>,
        basket_op: BasketOp,
        #[serde(default)]
        weights: Option<Vec<f64>>,
        observation_dates: Vec<u32>,
        barrier: f64,
    },
    AnyObservationAbove {
        keys: Vec<String>,
        basket_op: BasketOp,
        #[serde(default)]
        weights: Option<Vec<f64>>,
        observation_dates: Vec<u32>,
        barrier: f64,
    },
    Always,
}

/// A cashflow produced by the payoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cashflow {
    pub t: u32,
    pub amount: f64,
    pub ccy: String,
}

impl Cashflow {
    fn new(t: u32, amount: f64, ccy: &str) -> Self {
        Self {
            t,
            amount,
            ccy: ccy.to_string(),
        }
    }
}

fn single(t: u32, amount: f64, ccy: &str) -> Vec<Cashflow> {
    vec![Cashflow::new(t, amount, ccy)]
}

/// The payoff tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Payoff {
    Fixed { t: u32, amount: f64, ccy: String },
    Call {
        t: u32,
        underlier: String,
        notional: f64,
        strike: f64,
        ccy: String,
    },
    Put {
        t: u32,
        underlier: String,
        notional: f64,
        strike: f64,
        ccy: String,
    },
    IfThenElse {
        condition: Condition,
        then_payoff: Box<Payoff>,
        else_payoff: Box<Payoff>,
    },
    All(Vec<Payoff>),
    Autocall {
        observation_dates: Vec<u32>,
        trigger_template: Condition,
        coupon: f64,
        coupon_ccy: String,
        maturity_payoff: Box<Payoff>,
    },
    WorstOf {
        t: u32,
        underliers: Vec<String>,
        notionals: Vec<f64>,
        strikes: Vec<f64>,
        ccy: String,
    },
    Basket {
        t: u32,
        underliers: Vec<String>,
        weights: Vec<f64>,
        strikes: Vec<f64>,
        notional: f64,
        ccy: String,
    },
    /// Early-exit phoenix with memory coupon on trigger (`coupon * (m+1)`).
    Phoenix {
        observation_dates: Vec<u32>,
        trigger_template: Condition,
        coupon: f64,
        coupon_ccy: String,
        capital_barrier: f64,
        maturity_payoff: Box<Payoff>,
        /// When true, use pre-Phase-3 cumulative_unpaid semantics (shadow / legacy).
        #[serde(default = "phoenix_default_use_legacy_memory")]
        use_legacy_memory: bool,
    },
    /// CIB-style phoenix_autocall: decoupled baskets, continuing coupons, autocall termination.
    PhoenixDecoupled {
        observation_dates: Vec<u32>,
        coupon_triggers: Vec<f64>,
        autocall_triggers: Vec<Option<f64>>,
        coupon_rate: f64,
        notional: f64,
        ccy: String,
        n_assets: usize,
        basket_op_coupon: BasketOp,
        basket_op_autocall: BasketOp,
        basket_op_downside: BasketOp,
        downside_barrier: f64,
        capital_floor: f64,
        final_maturity_t: u32,
        has_memory: bool,
        /// Required when any `basket_op_*` is [`BasketOp::Custom`].
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
        #[serde(default)]
        star_effect: bool,
        #[serde(default = "default_star_barrier")]
        star_barrier_pct: f64,
        /// Memory counter entering the first future observation (from realized history).
        #[serde(default)]
        memory_counter: u32,
        /// Whether any coupon was paid on a realized past observation.
        #[serde(default)]
        had_payment: bool,
    },
    EkiGuaranteedCoupon {
        coupon_dates: Vec<u32>,
        coupon_rate: f64,
        notional: f64,
        n_assets: usize,
        eki_barrier_pct: f64,
        barrier_basket: BasketOp,
        downside_basket: BasketOp,
        gear_lambda: f64,
        floor_pct: f64,
        gear_strike_pct: f64,
        final_t: u32,
        ccy: String,
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
    },
    CreditLinkedNote {
        coupon_dates: Vec<u32>,
        coupon_rate: f64,
        notional: f64,
        hazard_path_keys: Vec<String>,
        recovery_rates: Vec<f64>,
        notional_weights: Vec<f64>,
        is_first_to_default: bool,
        final_t: u32,
        ccy: String,
    },
    ProtectedPrincipalParticipation {
        final_t: u32,
        notional: f64,
        protection_pct: f64,
        participation_coeff: f64,
        participation_strike: f64,
        cap_pct: Option<f64>,
        basket_op: BasketOp,
        n_assets: usize,
        ccy: String,
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
    },
    WofNote {
        coupon_dates: Vec<u32>,
        coupon_rate: f64,
        coupon_barrier_pct: f64,
        n_assets: usize,
        coupon_basket: BasketOp,
        final_t: u32,
        notional: f64,
        eki_barrier_pct: Option<f64>,
        barrier_style: BarrierStyle,
        downside_basket: BasketOp,
        gear_lambda: f64,
        floor_pct: f64,
        gear_strike_pct: f64,
        use_average_observation: bool,
        #[serde(default)]
        avg_observation_dates: Option<Vec<u32>>,
        ccy: String,
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
    },
    ParticipationAutocall {
        observation_dates: Vec<u32>,
        coupon_triggers: Vec<f64>,
        autocall_triggers: Vec<Option<f64>>,
        coupon_rate: f64,
        notional: f64,
        ccy: String,
        n_assets: usize,
        basket_op_coupon: BasketOp,
        basket_op_autocall: BasketOp,
        basket_op_downside: BasketOp,
        has_memory: bool,
        star_effect: bool,
        star_barrier_pct: f64,
        star_participation_coeff: f64,
        eki_barrier_pct: f64,
        barrier_style: BarrierStyle,
        participation_coeff: f64,
        participation_strike: f64,
        participation_cap_pct: Option<f64>,
        participation_basket: BasketOp,
        gear_lambda: f64,
        floor_pct: f64,
        gear_strike_pct: f64,
        final_maturity_t: u32,
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
        #[serde(default)]
        memory_counter: u32,
        #[serde(default)]
        had_payment: bool,
    },
    /// Composable capped/floored basket participation redemption primitive.
    BasketPerformanceRedemption {
        t: u32,
        keys: Vec<String>,
        basket_op: BasketOp,
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
        notional: f64,
        base_pct: f64,
        upside_participation: f64,
        upside_strike_pct: f64,
        #[serde(default)]
        upside_cap_pct: Option<f64>,
        downside_gear: f64,
        downside_strike_pct: f64,
        min_redemption_pct: f64,
        #[serde(default)]
        abs_move_upside: bool,
        ccy: String,
    },
    /// Composable scheduled coupon strip (unconditional or conditional with optional memory).
    ScheduleCoupons {
        payment_dates: Vec<u32>,
        triggers: Vec<f64>,
        keys: Vec<String>,
        basket_op: BasketOp,
        #[serde(default)]
        custom_weights: Option<Vec<f64>>,
        coupon_rate: f64,
        notional: f64,
        has_memory: bool,
        #[serde(default)]
        memory_counter: u32,
        #[serde(default)]
        had_payment: bool,
        ccy: String,
    },
}

fn default_star_barrier() -> f64 {
    1.0
}

impl Payoff {
    pub fn evaluate(&self, path: &PricePath) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::Fixed { t, amount, ccy } => Ok(single(*t, *amount, ccy)),
            Payoff::Call { .. } => vanilla::evaluate_call(self, path),
            Payoff::Put { .. } => vanilla::evaluate_put(self, path),
            Payoff::IfThenElse {
                condition,
                then_payoff,
                else_payoff,
            } => {
                if condition.evaluate(path)? {
                    then_payoff.evaluate(path)
                } else {
                    else_payoff.evaluate(path)
                }
            }
            Payoff::All(children) => {
                let mut out = Vec::new();
                for c in children {
                    out.extend(c.evaluate(path)?);
                }
                Ok(out)
            }
            Payoff::Autocall { .. } => phoenix::evaluate_autocall(self, path),
            Payoff::WorstOf { .. } => vanilla::evaluate_worst_of(self, path),
            Payoff::Basket { .. } => vanilla::evaluate_basket(self, path),
            Payoff::Phoenix { .. } => phoenix::evaluate_phoenix(self, path),
            Payoff::PhoenixDecoupled { .. } => {
                phoenix_decoupled::evaluate_phoenix_decoupled(self, path)
            }
            Payoff::EkiGuaranteedCoupon { .. } => {
                eki_guaranteed::evaluate_eki_guaranteed_coupon(self, path)
            }
            Payoff::CreditLinkedNote { .. } => {
                credit_linked::evaluate_credit_linked_note(self, path)
            }
            Payoff::ProtectedPrincipalParticipation { .. } => {
                ppn::evaluate_protected_principal_participation(self, path)
            }
            Payoff::WofNote { .. } => wof_note::evaluate_wof_note(self, path),
            Payoff::ParticipationAutocall { .. } => {
                participation_autocall::evaluate_participation_autocall(self, path)
            }
            Payoff::BasketPerformanceRedemption { .. } => {
                primitives::evaluate_basket_redemption(self, path)
            }
            Payoff::ScheduleCoupons { .. } => primitives::evaluate_schedule_coupons(self, path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_path() -> PricePath {
        let mut p = PricePath::new();
        p.insert("SPX", 0, 5000.0);
        p.insert("SPX", 365, 5500.0);
        p.insert("SPX", 730, 5200.0);
        p.insert("SPX", 1095, 4800.0);
        p
    }

    #[test]
    fn fixed_cashflow_evaluates() {
        let p = Payoff::Fixed {
            t: 365,
            amount: 1000.0,
            ccy: "USD".into(),
        };
        let cfs = p.evaluate(&demo_path()).unwrap();
        assert_eq!(cfs[0].amount, 1000.0);
    }

    #[test]
    fn call_pays_positive_when_itm() {
        let p = Payoff::Call {
            t: 365,
            underlier: "SPX".into(),
            notional: 1.0,
            strike: 5000.0,
            ccy: "USD".into(),
        };
        let cfs = p.evaluate(&demo_path()).unwrap();
        assert_eq!(cfs[0].amount, 500.0);
    }

    #[test]
    fn autocall_knocks_out_on_first_trigger() {
        let p = Payoff::Autocall {
            observation_dates: vec![365, 730, 1095],
            trigger_template: Condition::GreaterEq {
                underlier: "SPX".into(),
                t: 0,
                threshold: 5300.0,
            },
            coupon: 100.0,
            coupon_ccy: "USD".into(),
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 1095,
                amount: 0.0,
                ccy: "USD".into(),
            }),
        };
        let cfs = p.evaluate(&demo_path()).unwrap();
        assert_eq!(cfs.len(), 1);
        assert_eq!(cfs[0].t, 365);
        assert_eq!(cfs[0].amount, 100.0);
    }

    #[test]
    fn autocall_survives_to_maturity_when_never_triggered() {
        let p = Payoff::Autocall {
            observation_dates: vec![365, 730],
            trigger_template: Condition::GreaterEq {
                underlier: "SPX".into(),
                t: 0,
                threshold: 99999.0,
            },
            coupon: 100.0,
            coupon_ccy: "USD".into(),
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 1095,
                amount: -500.0,
                ccy: "USD".into(),
            }),
        };
        let cfs = p.evaluate(&demo_path()).unwrap();
        assert_eq!(cfs[0].t, 1095);
        assert_eq!(cfs[0].amount, -500.0);
    }

    #[test]
    fn json_round_trip() {
        let p = Payoff::Fixed {
            t: 100,
            amount: 42.0,
            ccy: "USD".into(),
        };
        let s = serde_json::to_string(&p).unwrap();
        let _: Payoff = serde_json::from_str(&s).unwrap();
    }

    #[test]
    fn worst_of_pays_zero_when_all_below_strike() {
        let mut p = PricePath::new();
        p.insert("AAPL", 0, 100.0);
        p.insert("AAPL", 365, 120.0);
        p.insert("MSFT", 0, 100.0);
        p.insert("MSFT", 365, 90.0);
        let payoff = Payoff::WorstOf {
            t: 365,
            underliers: vec!["AAPL".into(), "MSFT".into()],
            notionals: vec![1.0],
            strikes: vec![1.0],
            ccy: "USD".into(),
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert_eq!(cfs[0].amount, 0.0);
    }

    #[test]
    fn worst_of_pays_when_all_above_strike() {
        let mut p = PricePath::new();
        p.insert("A", 0, 100.0);
        p.insert("A", 365, 110.0);
        p.insert("B", 0, 100.0);
        p.insert("B", 365, 105.0);
        let payoff = Payoff::WorstOf {
            t: 365,
            underliers: vec!["A".into(), "B".into()],
            notionals: vec![1000.0],
            strikes: vec![0.95],
            ccy: "USD".into(),
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert!((cfs[0].amount - 100.0).abs() < 1e-10);
    }

    #[test]
    fn basket_call_pays_on_weighted_return() {
        let mut p = PricePath::new();
        p.insert("SPX", 0, 5000.0);
        p.insert("SPX", 365, 5500.0);
        p.insert("NKY", 0, 30000.0);
        p.insert("NKY", 365, 31500.0);
        let payoff = Payoff::Basket {
            t: 365,
            underliers: vec!["SPX".into(), "NKY".into()],
            weights: vec![0.5, 0.5],
            strikes: vec![5000.0, 30000.0],
            notional: 1000.0,
            ccy: "USD".into(),
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert!((cfs[0].amount - 75.0).abs() < 1e-10);
    }

    #[test]
    fn phoenix_memory_pays_on_trigger() {
        let mut p = PricePath::new();
        p.insert("SPX", 0, 5000.0);
        p.insert("SPX", 365, 4800.0);
        p.insert("SPX", 730, 5500.0);
        let payoff = Payoff::Phoenix {
            observation_dates: vec![365, 730],
            trigger_template: Condition::GreaterEq {
                underlier: "SPX".into(),
                t: 0,
                threshold: 5300.0,
            },
            coupon: 50.0,
            coupon_ccy: "USD".into(),
            capital_barrier: 0.7,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 730,
                amount: 0.0,
                ccy: "USD".into(),
            }),
            use_legacy_memory: false,
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert_eq!(cfs[0].t, 730);
        assert!((cfs[0].amount - 100.0).abs() < 1e-10);
    }

    #[test]
    fn phoenix_no_trigger_pays_maturity_only() {
        let mut p = PricePath::new();
        p.insert("SPX", 0, 5000.0);
        p.insert("SPX", 365, 4000.0);
        p.insert("SPX", 730, 4200.0);
        let payoff = Payoff::Phoenix {
            observation_dates: vec![365, 730],
            trigger_template: Condition::GreaterEq {
                underlier: "SPX".into(),
                t: 0,
                threshold: 99999.0,
            },
            coupon: 50.0,
            coupon_ccy: "USD".into(),
            capital_barrier: 0.7,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 730,
                amount: -500.0,
                ccy: "USD".into(),
            }),
            use_legacy_memory: false,
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert_eq!(cfs.len(), 1);
        assert_eq!(cfs[0].amount, -500.0);
    }

    #[test]
    fn test_phoenix_memory_counter_case_b() {
        let mut p = PricePath::new();
        p.insert("U", 0, 100.0);
        p.insert("U", 10, 110.0);
        let payoff = Payoff::Phoenix {
            observation_dates: vec![10],
            trigger_template: Condition::GreaterEq {
                underlier: "U".into(),
                t: 0,
                threshold: 105.0,
            },
            coupon: 10.0,
            coupon_ccy: "RUB".into(),
            capital_barrier: 0.0,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 10,
                amount: 0.0,
                ccy: "RUB".into(),
            }),
            use_legacy_memory: false,
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert!((cfs[0].amount - 10.0).abs() < 1e-9);
    }

    #[test]
    fn test_phoenix_memory_counter_case_a() {
        let mut p = PricePath::new();
        p.insert("U", 0, 100.0);
        p.insert("U", 10, 90.0);
        p.insert("U", 20, 90.0);
        p.insert("U", 30, 110.0);
        let payoff = Payoff::Phoenix {
            observation_dates: vec![10, 20, 30],
            trigger_template: Condition::GreaterEq {
                underlier: "U".into(),
                t: 0,
                threshold: 105.0,
            },
            coupon: 10.0,
            coupon_ccy: "RUB".into(),
            capital_barrier: 0.0,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 30,
                amount: 0.0,
                ccy: "RUB".into(),
            }),
            use_legacy_memory: false,
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert!((cfs[0].amount - 30.0).abs() < 1e-9);
    }

    #[test]
    fn test_memory_counter_zero_after_first_payment() {
        assert!((coupon_amount(true, 1, 2, true, 1000.0, 0.09) - 180.0).abs() < 1e-9);
    }

    #[test]
    fn test_phoenix_legacy_memory_pays_cumulative_on_trigger() {
        let mut p = PricePath::new();
        p.insert("U", 0, 100.0);
        p.insert("U", 10, 90.0);
        p.insert("U", 20, 110.0);
        let payoff = Payoff::Phoenix {
            observation_dates: vec![10, 20],
            trigger_template: Condition::GreaterEq {
                underlier: "U".into(),
                t: 0,
                threshold: 105.0,
            },
            coupon: 10.0,
            coupon_ccy: "RUB".into(),
            capital_barrier: 0.0,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 20,
                amount: 0.0,
                ccy: "RUB".into(),
            }),
            use_legacy_memory: true,
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert_eq!(cfs.len(), 1);
        assert_eq!(cfs[0].t, 20);
        assert!((cfs[0].amount - 20.0).abs() < 1e-9);
    }

    #[test]
    fn test_phoenix_legacy_survival_adds_cumulative_at_final_obs() {
        let mut p = PricePath::new();
        p.insert("U", 0, 100.0);
        p.insert("U", 10, 90.0);
        p.insert("U", 20, 92.0);
        let payoff = Payoff::Phoenix {
            observation_dates: vec![10, 20],
            trigger_template: Condition::GreaterEq {
                underlier: "U".into(),
                t: 0,
                threshold: 200.0,
            },
            coupon: 10.0,
            coupon_ccy: "RUB".into(),
            capital_barrier: 0.0,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 20,
                amount: 1000.0,
                ccy: "RUB".into(),
            }),
            use_legacy_memory: true,
        };
        let cfs = payoff.evaluate(&p).unwrap();
        assert_eq!(cfs.len(), 2);
        assert!((cfs[0].amount - 1000.0).abs() < 1e-9);
        assert_eq!(cfs[0].t, 20);
        assert!((cfs[1].amount - 20.0).abs() < 1e-9);
        assert_eq!(cfs[1].t, 20);
    }

    #[test]
    fn test_phoenix_legacy_differs_from_fixed_memory_on_survival() {
        let mut p = PricePath::new();
        p.insert("U", 0, 100.0);
        p.insert("U", 10, 90.0);
        p.insert("U", 20, 92.0);
        let base = |legacy: bool| Payoff::Phoenix {
            observation_dates: vec![10, 20],
            trigger_template: Condition::GreaterEq {
                underlier: "U".into(),
                t: 0,
                threshold: 200.0,
            },
            coupon: 10.0,
            coupon_ccy: "RUB".into(),
            capital_barrier: 0.0,
            maturity_payoff: Box::new(Payoff::Fixed {
                t: 20,
                amount: 1000.0,
                ccy: "RUB".into(),
            }),
            use_legacy_memory: legacy,
        };
        let legacy = base(true).evaluate(&p).unwrap();
        let modern = base(false).evaluate(&p).unwrap();
        assert_eq!(legacy.len(), 2);
        assert_eq!(modern.len(), 1);
        assert!((modern[0].amount - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn worst_of_json_round_trip() {
        let p = Payoff::WorstOf {
            t: 365,
            underliers: vec!["A".into(), "B".into()],
            notionals: vec![1.0],
            strikes: vec![1.0],
            ccy: "USD".into(),
        };
        let s = serde_json::to_string(&p).unwrap();
        let _: Payoff = serde_json::from_str(&s).unwrap();
    }
}
