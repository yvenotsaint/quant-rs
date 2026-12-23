use crate::basket_op::AssetBasket;
use crate::mechanics::geared_put::GearedPut;
use crate::{Cashflow, DslError, Payoff, PricePath};

pub(crate) fn evaluate_eki_guaranteed_coupon(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::EkiGuaranteedCoupon {
        coupon_dates,
        coupon_rate,
        notional,
        n_assets,
        eki_barrier_pct,
        barrier_basket,
        downside_basket,
        gear_lambda,
        floor_pct,
        gear_strike_pct,
        final_t,
        ccy,
        custom_weights,
    } = payoff
    else {
        return Err(DslError::wrong_product("EKI guaranteed coupon"));
    };
    let basket = AssetBasket::new(path, *n_assets, custom_weights.as_deref());
    let mut cashflows: Vec<Cashflow> = coupon_dates
        .iter()
        .map(|&t| Cashflow::new(t, notional * coupon_rate, ccy))
        .collect();

    let redemption = if basket.perf(*barrier_basket, *final_t)? < *eki_barrier_pct {
        let put = GearedPut {
            notional: *notional,
            gear_lambda: *gear_lambda,
            strike_pct: *gear_strike_pct,
            floor_pct: *floor_pct,
        };
        put.redemption(basket.perf(*downside_basket, *final_t)?)
    } else {
        *notional
    };
    cashflows.push(Cashflow::new(*final_t, redemption, ccy));
    Ok(cashflows)
}
