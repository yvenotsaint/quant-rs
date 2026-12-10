use crate::basket_op::{basket_performance, BasketOp};
use crate::mechanics::avg_observation::avg_worst_of_performance;
use crate::mechanics::geared_put::geared_put_redemption;
use crate::path_perf::{asset_keys, PricePath};
use crate::{BarrierStyle, Cashflow, DslError, Payoff};

pub fn evaluate_wof_note(
    coupon_dates: &[u32],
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
    avg_observation_dates: Option<&[u32]>,
    ccy: &str,
    custom_weights: Option<&[f64]>,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let keys = asset_keys(n_assets);
    let mut cashflows = Vec::new();
    let mut running_min = f64::INFINITY;

    for &t in coupon_dates {
        let wo = basket_performance(path, coupon_basket, &keys, t, custom_weights)?;
        running_min = running_min.min(wo);
        if wo >= coupon_barrier_pct {
            cashflows.push(Cashflow {
                t,
                amount: notional * coupon_rate,
                ccy: ccy.to_string(),
            });
        }
    }

    let eki_triggered = match (eki_barrier_pct, barrier_style) {
        (None, _) => false,
        (Some(barrier), BarrierStyle::American) => running_min < barrier,
        (Some(barrier), _) => {
            let wo_final = basket_performance(path, coupon_basket, &keys, final_t, custom_weights)?;
            wo_final < barrier
        }
    };

    let redemption = if eki_triggered {
        let downside_perf = if use_average_observation {
            let dates = avg_observation_dates.unwrap_or(coupon_dates);
            avg_worst_of_performance(path, &keys, dates, custom_weights)?
        } else if matches!(barrier_style, BarrierStyle::American) {
            running_min
        } else {
            basket_performance(path, downside_basket, &keys, final_t, custom_weights)?
        };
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
    pub(super) fn evaluate_wof_note(&self, path: &PricePath) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::WofNote {
                coupon_dates,
                coupon_rate,
                coupon_barrier_pct,
                n_assets,
                coupon_basket,
                final_t,
                notional,
                eki_barrier_pct,
                barrier_style,
                downside_basket,
                gear_lambda,
                floor_pct,
                gear_strike_pct,
                use_average_observation,
                avg_observation_dates,
                ccy,
                custom_weights,
            } => evaluate_wof_note(
                coupon_dates,
                *coupon_rate,
                *coupon_barrier_pct,
                *n_assets,
                *coupon_basket,
                *final_t,
                *notional,
                *eki_barrier_pct,
                *barrier_style,
                *downside_basket,
                *gear_lambda,
                *floor_pct,
                *gear_strike_pct,
                *use_average_observation,
                avg_observation_dates.as_deref(),
                ccy,
                custom_weights.as_deref(),
                path,
            ),
            _ => unreachable!(),
        }
    }
}
