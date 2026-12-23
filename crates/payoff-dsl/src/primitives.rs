//! Composable condition and payoff evaluators powering all structured-note primary types.

use crate::basket_op::{basket_performance, BasketOp};
use crate::mechanics::memory_counter::period_number;
use crate::{single, Cashflow, Condition, DslError, Payoff, PricePath};

/// A basket named by explicit asset keys.
struct KeyedBasket<'a> {
    path: &'a PricePath,
    keys: &'a [String],
    op: BasketOp,
    weights: Option<&'a [f64]>,
}

impl KeyedBasket<'_> {
    fn perf(&self, t: u32) -> Result<f64, DslError> {
        if self.keys.is_empty() {
            return Err(DslError::Message(
                "composable basket condition/payoff requires at least one key".into(),
            ));
        }
        basket_performance(self.path, self.op, self.keys, t, self.weights)
    }

    /// Whether `hit` holds on any of `dates`, stopping at the first.
    fn any_perf(&self, dates: &[u32], hit: impl Fn(f64) -> bool) -> Result<bool, DslError> {
        for &t in dates {
            if hit(self.perf(t)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Condition {
    fn keyed_basket<'a>(&'a self, path: &'a PricePath) -> Result<KeyedBasket<'a>, DslError> {
        let (Condition::BasketPerfGreaterEq {
            keys,
            basket_op,
            weights,
            ..
        }
        | Condition::BasketPerfLess {
            keys,
            basket_op,
            weights,
            ..
        }
        | Condition::AnyObservationBelow {
            keys,
            basket_op,
            weights,
            ..
        }
        | Condition::AnyObservationAbove {
            keys,
            basket_op,
            weights,
            ..
        }) = self
        else {
            return Err(DslError::Message("not a basket condition".into()));
        };
        Ok(KeyedBasket {
            path,
            keys,
            op: *basket_op,
            weights: weights.as_deref(),
        })
    }

    pub fn evaluate(&self, path: &PricePath) -> Result<bool, DslError> {
        match self {
            Condition::GreaterEq {
                underlier,
                t,
                threshold,
            } => Ok(path.get(underlier, *t)? >= *threshold),
            Condition::LessEq {
                underlier,
                t,
                threshold,
            } => Ok(path.get(underlier, *t)? <= *threshold),
            Condition::And(cs) => {
                for c in cs {
                    if !c.evaluate(path)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Condition::Or(cs) => {
                for c in cs {
                    if c.evaluate(path)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Condition::Not(inner) => Ok(!inner.evaluate(path)?),
            Condition::BasketPerfGreaterEq { t, threshold, .. } => {
                Ok(self.keyed_basket(path)?.perf(*t)? >= *threshold)
            }
            Condition::BasketPerfLess { t, threshold, .. } => {
                Ok(self.keyed_basket(path)?.perf(*t)? < *threshold)
            }
            Condition::AnyObservationBelow {
                observation_dates,
                barrier,
                ..
            } => (self.keyed_basket(path)?).any_perf(observation_dates, |perf| perf < *barrier),
            Condition::AnyObservationAbove {
                observation_dates,
                barrier,
                ..
            } => (self.keyed_basket(path)?).any_perf(observation_dates, |perf| perf > *barrier),
            Condition::Always => Ok(true),
        }
    }

    /// This condition observed on `date` instead of its own single dates.
    pub(crate) fn at_date(&self, date: u32) -> Condition {
        let mut dated = self.clone();
        dated.set_date(date);
        dated
    }

    fn set_date(&mut self, date: u32) {
        match self {
            Condition::GreaterEq { t, .. }
            | Condition::LessEq { t, .. }
            | Condition::BasketPerfGreaterEq { t, .. }
            | Condition::BasketPerfLess { t, .. } => *t = date,
            Condition::And(cs) | Condition::Or(cs) => {
                for c in cs {
                    c.set_date(date);
                }
            }
            Condition::Not(inner) => inner.set_date(date),
            Condition::AnyObservationBelow { .. }
            | Condition::AnyObservationAbove { .. }
            | Condition::Always => {}
        }
    }
}

pub(crate) fn evaluate_basket_redemption(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::BasketPerformanceRedemption {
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
    } = payoff
    else {
        return Err(DslError::wrong_product("basket performance redemption"));
    };
    let basket = KeyedBasket {
        path,
        keys,
        op: *basket_op,
        weights: custom_weights.as_deref(),
    };
    let perf = basket.perf(*t)?;
    let raw_move = if *abs_move_upside {
        (perf - upside_strike_pct).abs()
    } else {
        (perf - upside_strike_pct).max(0.0)
    };
    let capped_move = match upside_cap_pct {
        Some(cap) => raw_move.min((cap - upside_strike_pct).max(0.0)),
        None => raw_move,
    };
    let downside = (downside_strike_pct - perf).max(0.0);
    let ratio = (base_pct + upside_participation * capped_move - downside_gear * downside)
        .max(*min_redemption_pct);
    Ok(single(*t, notional * ratio, ccy))
}

pub(crate) fn evaluate_schedule_coupons(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::ScheduleCoupons {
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
    } = payoff
    else {
        return Err(DslError::wrong_product("scheduled coupons"));
    };
    let basket = KeyedBasket {
        path,
        keys,
        op: *basket_op,
        weights: custom_weights.as_deref(),
    };
    let mut cashflows = Vec::new();
    let mut unpaid_periods = *memory_counter;
    let mut paid_ever = *had_payment;

    for (idx, &t) in payment_dates.iter().enumerate() {
        let trigger = triggers.get(idx).copied().unwrap_or(0.0);
        if trigger <= 0.0 || basket.perf(t)? >= trigger {
            let periods = match (*has_memory, paid_ever) {
                (true, true) => unpaid_periods.saturating_add(1),
                (true, false) => period_number(idx).saturating_add(*memory_counter),
                (false, _) => 1,
            };
            unpaid_periods = 0;
            paid_ever = true;
            let amount = notional * coupon_rate * f64::from(periods);
            cashflows.push(Cashflow::new(t, amount, ccy));
        } else {
            unpaid_periods = unpaid_periods.saturating_add(1);
        }
    }
    Ok(cashflows)
}
