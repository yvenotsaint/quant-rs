use crate::basket_op::AssetBasket;
use crate::mechanics::avg_observation::avg_worst_of_performance;
use crate::mechanics::geared_put::GearedPut;
use crate::{BarrierStyle, Cashflow, DslError, Payoff, PricePath};

const PRODUCT: &str = "worst-of note";

pub(crate) fn evaluate_wof_note(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::WofNote {
        coupon_dates,
        coupon_rate,
        coupon_barrier_pct,
        n_assets,
        coupon_basket,
        final_t,
        notional,
        eki_barrier_pct,
        barrier_style,
        ccy,
        custom_weights,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    let basket = AssetBasket::new(path, *n_assets, custom_weights.as_deref());
    let mut cashflows = Vec::new();
    let mut running_min = f64::INFINITY;

    for &t in coupon_dates {
        let perf = basket.perf(*coupon_basket, t)?;
        running_min = running_min.min(perf);
        if perf >= *coupon_barrier_pct {
            cashflows.push(Cashflow::new(t, notional * coupon_rate, ccy));
        }
    }

    let knocked_in = match (eki_barrier_pct, barrier_style) {
        (None, _) => false,
        (Some(barrier), BarrierStyle::American) => running_min < *barrier,
        (Some(barrier), BarrierStyle::European) => {
            basket.perf(*coupon_basket, *final_t)? < *barrier
        }
    };
    let redemption = if knocked_in {
        knocked_in_redemption(payoff, &basket, running_min)?
    } else {
        *notional
    };
    cashflows.push(Cashflow::new(*final_t, redemption, ccy));
    Ok(cashflows)
}

fn knocked_in_redemption(
    payoff: &Payoff,
    basket: &AssetBasket<'_>,
    running_min: f64,
) -> Result<f64, DslError> {
    let Payoff::WofNote {
        coupon_dates,
        final_t,
        notional,
        barrier_style,
        downside_basket,
        gear_lambda,
        floor_pct,
        gear_strike_pct,
        use_average_observation,
        avg_observation_dates,
        ..
    } = payoff
    else {
        return Err(DslError::wrong_product(PRODUCT));
    };
    let downside_perf = if *use_average_observation {
        let dates = avg_observation_dates.as_deref().unwrap_or(coupon_dates);
        avg_worst_of_performance(basket, dates)?
    } else {
        match barrier_style {
            BarrierStyle::American => running_min,
            BarrierStyle::European => basket.perf(*downside_basket, *final_t)?,
        }
    };
    let put = GearedPut {
        notional: *notional,
        gear_lambda: *gear_lambda,
        strike_pct: *gear_strike_pct,
        floor_pct: *floor_pct,
    };
    Ok(put.redemption(downside_perf))
}
