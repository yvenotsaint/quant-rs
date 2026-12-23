use crate::basket_op::AssetBasket;
use crate::mechanics::memory_counter::{period_number, MemoryCoupon};
use crate::mechanics::star_effect::star_triggered;
use crate::mechanics::trigger_for_row;
use crate::{Cashflow, DslError, Payoff, PricePath};

const PRODUCT: &str = "decoupled phoenix";

pub(crate) fn evaluate_phoenix_decoupled(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::PhoenixDecoupled {
        observation_dates,
        coupon_triggers,
        autocall_triggers,
        coupon_rate,
        notional,
        ccy,
        n_assets,
        basket_op_coupon,
        final_maturity_t,
        has_memory,
        custom_weights,
        memory_counter,
        had_payment,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    let basket = AssetBasket::new(path, *n_assets, custom_weights.as_deref());
    let mut cashflows = Vec::new();
    let mut coupon = MemoryCoupon {
        has_memory: *has_memory,
        missed: *memory_counter,
        had_payment: *had_payment,
        notional: *notional,
        rate: *coupon_rate,
    };

    for (idx, &t) in observation_dates.iter().enumerate() {
        let n = period_number(idx);
        let coupon_perf = basket.perf(*basket_op_coupon, t)?;
        if let Some(trigger) = autocall_triggers.get(idx).copied().flatten() {
            let due = coupon.amount(n);
            if let Some(amount) = autocall_redemption(payoff, &basket, t, trigger, due)? {
                cashflows.push(Cashflow::new(t, amount, ccy));
                return Ok(cashflows);
            }
        }
        if coupon_perf >= trigger_for_row(coupon_triggers, idx)? {
            cashflows.push(Cashflow::new(t, coupon.pay(n), ccy));
        } else {
            coupon.miss();
        }
    }

    let redemption = final_redemption(payoff, &basket)?;
    cashflows.push(Cashflow::new(*final_maturity_t, redemption, ccy));
    Ok(cashflows)
}

/// The amount paid if the note is called on `t`, or `None` if it continues.
fn autocall_redemption(
    payoff: &Payoff,
    basket: &AssetBasket<'_>,
    t: u32,
    trigger: f64,
    coupon_due: f64,
) -> Result<Option<f64>, DslError> {
    let Payoff::PhoenixDecoupled {
        notional,
        basket_op_autocall,
        star_effect,
        star_barrier_pct,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    if *star_effect && star_triggered(basket, t, *star_barrier_pct)? {
        return Ok(Some(*notional));
    }
    let called = basket.perf(*basket_op_autocall, t)? >= trigger;
    Ok(called.then_some(notional + coupon_due))
}

fn final_redemption(payoff: &Payoff, basket: &AssetBasket<'_>) -> Result<f64, DslError> {
    let Payoff::PhoenixDecoupled {
        notional,
        basket_op_coupon,
        basket_op_downside,
        downside_barrier,
        capital_floor,
        final_maturity_t,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    if basket.perf(*basket_op_coupon, *final_maturity_t)? < *downside_barrier {
        let downside_perf = basket.perf(*basket_op_downside, *final_maturity_t)?;
        Ok(notional * downside_perf.max(*capital_floor))
    } else {
        Ok(*notional)
    }
}
