//! Composable condition and payoff evaluators powering all structured-note primary types.

use crate::basket_op::{basket_performance, BasketOp};
use crate::{Cashflow, Condition, DslError, Payoff, PricePath};

pub(crate) fn compute_basket_perf(
    path: &PricePath,
    keys: &[String],
    basket_op: BasketOp,
    weights: Option<&[f64]>,
    t: u32,
) -> Result<f64, DslError> {
    if keys.is_empty() {
        return Err(DslError::Message(
            "composable basket condition/payoff requires at least one key".into(),
        ));
    }
    basket_performance(path, basket_op, keys, t, weights)
}

pub(crate) fn evaluate_composable_condition(
    c: &Condition,
    path: &PricePath,
) -> Result<Option<bool>, DslError> {
    match c {
        Condition::BasketPerfGreaterEq {
            keys,
            basket_op,
            weights,
            t,
            threshold,
        } => {
            let perf = compute_basket_perf(path, keys, *basket_op, weights.as_deref(), *t)?;
            Ok(Some(perf >= *threshold))
        }
        Condition::BasketPerfLess {
            keys,
            basket_op,
            weights,
            t,
            threshold,
        } => {
            let perf = compute_basket_perf(path, keys, *basket_op, weights.as_deref(), *t)?;
            Ok(Some(perf < *threshold))
        }
        Condition::AnyObservationBelow {
            keys,
            basket_op,
            weights,
            observation_dates,
            barrier,
        } => {
            for &obs_t in observation_dates {
                let perf =
                    compute_basket_perf(path, keys, *basket_op, weights.as_deref(), obs_t)?;
                if perf < *barrier {
                    return Ok(Some(true));
                }
            }
            Ok(Some(false))
        }
        Condition::AnyObservationAbove {
            keys,
            basket_op,
            weights,
            observation_dates,
            barrier,
        } => {
            for &obs_t in observation_dates {
                let perf =
                    compute_basket_perf(path, keys, *basket_op, weights.as_deref(), obs_t)?;
                if perf > *barrier {
                    return Ok(Some(true));
                }
            }
            Ok(Some(false))
        }
        Condition::Not(inner) => Ok(Some(!inner.evaluate(path)?)),
        _ => Ok(None),
    }
}

pub(crate) fn evaluate_composable_payoff(
    payoff: &Payoff,
    path: &PricePath,
) -> Option<Result<Vec<Cashflow>, DslError>> {
    match payoff {
        Payoff::BasketPerformanceRedemption {
            t,
            keys,
            basket_op,
            custom_weights,
            notional,
            base_pct,
            upside_participation,
            upside_strike_pct,
            upside_cap_pct,
            downside_gear,
            downside_strike_pct,
            min_redemption_pct,
            abs_move_upside,
            ccy,
        } => Some(eval_basket_redemption(
            *t,
            keys,
            *basket_op,
            custom_weights.as_deref(),
            *notional,
            *base_pct,
            *upside_participation,
            *upside_strike_pct,
            *upside_cap_pct,
            *downside_gear,
            *downside_strike_pct,
            *min_redemption_pct,
            *abs_move_upside,
            ccy,
            path,
        )),
        Payoff::ScheduleCoupons {
            payment_dates,
            triggers,
            keys,
            basket_op,
            custom_weights,
            coupon_rate,
            notional,
            has_memory,
            memory_counter,
            had_payment,
            ccy,
        } => Some(eval_schedule_coupons(
            payment_dates,
            triggers,
            keys,
            *basket_op,
            custom_weights.as_deref(),
            *coupon_rate,
            *notional,
            *has_memory,
            *memory_counter,
            *had_payment,
            ccy,
            path,
        )),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_basket_redemption(
    t: u32,
    keys: &[String],
    basket_op: BasketOp,
    custom_weights: Option<&[f64]>,
    notional: f64,
    base_pct: f64,
    upside_participation: f64,
    upside_strike_pct: f64,
    upside_cap_pct: Option<f64>,
    downside_gear: f64,
    downside_strike_pct: f64,
    min_redemption_pct: f64,
    abs_move_upside: bool,
    ccy: &str,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let perf = compute_basket_perf(path, keys, basket_op, custom_weights, t)?;
    let raw_move = if abs_move_upside {
        (perf - upside_strike_pct).abs()
    } else {
        (perf - upside_strike_pct).max(0.0)
    };
    let capped_move = match upside_cap_pct {
        Some(cap) => {
            let max_excess = (cap - upside_strike_pct).max(0.0);
            raw_move.min(max_excess)
        }
        None => raw_move,
    };
    let downside = (downside_strike_pct - perf).max(0.0);
    let ratio = (base_pct + upside_participation * capped_move - downside_gear * downside)
        .max(min_redemption_pct);
    Ok(vec![Cashflow {
        t,
        amount: notional * ratio,
        ccy: ccy.to_string(),
    }])
}

#[allow(clippy::too_many_arguments)]
fn eval_schedule_coupons(
    payment_dates: &[u32],
    triggers: &[f64],
    keys: &[String],
    basket_op: BasketOp,
    custom_weights: Option<&[f64]>,
    coupon_rate: f64,
    notional: f64,
    has_memory: bool,
    memory_counter: u32,
    had_payment: bool,
    ccy: &str,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let mut cfs = Vec::new();
    let mut unpaid_periods = memory_counter;
    let mut paid_ever = had_payment;

    for (idx, &t) in payment_dates.iter().enumerate() {
        let trigger = triggers.get(idx).copied().unwrap_or(0.0);
        let paid = if trigger <= 0.0 {
            true
        } else {
            let perf = compute_basket_perf(path, keys, basket_op, custom_weights, t)?;
            perf >= trigger
        };
        if paid {
            let periods = if has_memory && paid_ever {
                unpaid_periods + 1
            } else if has_memory {
                (idx as u32) + 1 + memory_counter
            } else {
                1
            };
            unpaid_periods = 0;
            paid_ever = true;
            cfs.push(Cashflow {
                t,
                amount: notional * coupon_rate * (periods as f64),
                ccy: ccy.to_string(),
            });
        } else if has_memory {
            unpaid_periods += 1;
        }
    }

    Ok(cfs)
}
