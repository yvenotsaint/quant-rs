use crate::basket_op::{basket_performance, BasketOp};
use crate::mechanics::geared_put::geared_put_redemption;
use crate::path_perf::{asset_keys, PricePath};
use crate::{Cashflow, DslError, Payoff};

pub fn evaluate_eki_guaranteed_coupon(
    coupon_dates: &[u32],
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
    ccy: &str,
    custom_weights: Option<&[f64]>,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let keys = asset_keys(n_assets);
    let mut cashflows = Vec::new();

    for &t in coupon_dates {
        cashflows.push(Cashflow {
            t,
            amount: notional * coupon_rate,
            ccy: ccy.to_string(),
        });
    }

    let barrier_perf = basket_performance(path, barrier_basket, &keys, final_t, custom_weights)?;
    let redemption = if barrier_perf < eki_barrier_pct {
        let downside_perf =
            basket_performance(path, downside_basket, &keys, final_t, custom_weights)?;
        geared_put_redemption(
            notional,
            gear_lambda,
            gear_strike_pct,
            downside_perf,
            floor_pct,
        )
    } else {
        notional
    };

    cashflows.push(Cashflow {
        t: final_t,
        amount: redemption,
        ccy: ccy.to_string(),
    });
    Ok(cashflows)
}

impl Payoff {
    pub(super) fn evaluate_eki_guaranteed_coupon(
        &self,
        path: &PricePath,
    ) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::EkiGuaranteedCoupon {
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
            } => evaluate_eki_guaranteed_coupon(
                coupon_dates,
                *coupon_rate,
                *notional,
                *n_assets,
                *eki_barrier_pct,
                *barrier_basket,
                *downside_basket,
                *gear_lambda,
                *floor_pct,
                *gear_strike_pct,
                *final_t,
                ccy,
                custom_weights.as_deref(),
                path,
            ),
            _ => unreachable!(),
        }
    }
}
