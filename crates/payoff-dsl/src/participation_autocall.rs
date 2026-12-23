use crate::basket_op::{AssetBasket, BasketOp};
use crate::mechanics::geared_put::GearedPut;
use crate::mechanics::memory_counter::{period_number, MemoryCoupon};
use crate::mechanics::trigger_for_row;
use crate::{BarrierStyle, Cashflow, DslError, Payoff, PricePath};

const PRODUCT: &str = "participation autocall";

pub(crate) fn evaluate_participation_autocall(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::ParticipationAutocall {
        observation_dates,
        coupon_triggers,
        autocall_triggers,
        coupon_rate,
        notional,
        ccy,
        n_assets,
        basket_op_coupon,
        has_memory,
        final_maturity_t,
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
    let mut running_min = f64::INFINITY;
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
        running_min = running_min.min(coupon_perf);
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

    let redemption = final_redemption(payoff, &basket, running_min)?;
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
    let Payoff::ParticipationAutocall {
        notional,
        basket_op_autocall,
        star_effect,
        star_barrier_pct,
        star_participation_coeff,
        participation_coeff,
        participation_strike,
        participation_cap_pct,
        participation_basket,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    let called = basket.perf(*basket_op_autocall, t)? >= trigger;
    if !called {
        return Ok(None);
    }
    let mut redeem = notional + coupon_due;
    if *star_effect {
        let best = basket.perf(BasketOp::BestOf, t)?;
        if best >= *star_barrier_pct {
            redeem += star_participation_coeff * (best - trigger).max(0.0) * notional;
        }
    }
    let perf = basket.perf(*participation_basket, t)?;
    redeem += participation_coeff * (perf - participation_strike).max(0.0) * notional;
    Ok(Some(match participation_cap_pct {
        Some(cap) => redeem.min(notional * cap),
        None => redeem,
    }))
}

fn final_redemption(
    payoff: &Payoff,
    basket: &AssetBasket<'_>,
    running_min: f64,
) -> Result<f64, DslError> {
    let Payoff::ParticipationAutocall {
        notional,
        basket_op_coupon,
        basket_op_downside,
        eki_barrier_pct,
        barrier_style,
        gear_lambda,
        floor_pct,
        gear_strike_pct,
        final_maturity_t,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    let observed = match barrier_style {
        BarrierStyle::American => running_min,
        BarrierStyle::European => basket.perf(*basket_op_coupon, *final_maturity_t)?,
    };
    if observed < *eki_barrier_pct {
        let put = GearedPut {
            notional: *notional,
            gear_lambda: *gear_lambda,
            strike_pct: *gear_strike_pct,
            floor_pct: *floor_pct,
        };
        Ok(put.redemption(basket.perf(*basket_op_downside, *final_maturity_t)?))
    } else {
        Ok(*notional)
    }
}
