use crate::basket_op::{basket_performance, BasketOp};
use crate::mechanics::geared_put::geared_put_redemption;
use crate::mechanics::memory_counter::coupon_amount;
use crate::path_perf::{asset_keys, PricePath};
use crate::{BarrierStyle, Cashflow, DslError, Payoff};

pub fn evaluate_participation_autocall(
    observation_dates: &[u32],
    coupon_triggers: &[f64],
    autocall_triggers: &[Option<f64>],
    coupon_rate: f64,
    notional: f64,
    ccy: &str,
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
    custom_weights: Option<&[f64]>,
    initial_memory_counter: u32,
    initial_had_payment: bool,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let keys = asset_keys(n_assets);
    let mut cashflows = Vec::new();
    let mut m: u32 = initial_memory_counter;
    let mut had_payment = initial_had_payment;
    let mut running_min = f64::INFINITY;

    for (idx, &t) in observation_dates.iter().enumerate() {
        let n = (idx as u32) + 1;
        let wo_cpn = basket_performance(path, basket_op_coupon, &keys, t, custom_weights)?;
        running_min = running_min.min(wo_cpn);

        if let Some(ac_bar) = autocall_triggers.get(idx).and_then(|o| *o) {
            let wo_ac = basket_performance(path, basket_op_autocall, &keys, t, custom_weights)?;
            if wo_ac >= ac_bar {
                let cd = coupon_amount(has_memory, m, n, had_payment, notional, coupon_rate);
                let mut redeem = notional + cd;
                if star_effect {
                    let best = basket_performance(path, BasketOp::BestOf, &keys, t, custom_weights)?;
                    if best >= star_barrier_pct {
                        redeem += star_participation_coeff
                            * (best - ac_bar).max(0.0)
                            * notional;
                    }
                }
                let perf_part = basket_performance(
                    path,
                    participation_basket,
                    &keys,
                    t,
                    custom_weights,
                )?;
                redeem += participation_coeff
                    * (perf_part - participation_strike).max(0.0)
                    * notional;
                if let Some(cap) = participation_cap_pct {
                    redeem = redeem.min(notional * cap);
                }
                cashflows.push(Cashflow {
                    t,
                    amount: redeem,
                    ccy: ccy.to_string(),
                });
                return Ok(cashflows);
            }
        }

        let cpn_bar = coupon_triggers
            .get(idx)
            .copied()
            .ok_or_else(|| DslError::Message(format!("missing coupon trigger for row {n}")))?;
        if wo_cpn >= cpn_bar {
            let cd = coupon_amount(has_memory, m, n, had_payment, notional, coupon_rate);
            cashflows.push(Cashflow {
                t,
                amount: cd,
                ccy: ccy.to_string(),
            });
            had_payment = true;
            m = 0;
        } else {
            m += 1;
        }
    }

    let eki_triggered = match barrier_style {
        BarrierStyle::American => running_min < eki_barrier_pct,
        _ => {
            let wo_final =
                basket_performance(path, basket_op_coupon, &keys, final_maturity_t, custom_weights)?;
            wo_final < eki_barrier_pct
        }
    };

    let redemption = if eki_triggered {
        let downside_perf = basket_performance(
            path,
            basket_op_downside,
            &keys,
            final_maturity_t,
            custom_weights,
        )?;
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
        t: final_maturity_t,
        amount: redemption,
        ccy: ccy.to_string(),
    });
    Ok(cashflows)
}

impl Payoff {
    pub(super) fn evaluate_participation_autocall(
        &self,
        path: &PricePath,
    ) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::ParticipationAutocall {
                observation_dates,
                coupon_triggers,
                autocall_triggers,
                coupon_rate,
                notional,
                ccy,
                n_assets,
                basket_op_coupon,
                basket_op_autocall,
                basket_op_downside,
                has_memory,
                star_effect,
                star_barrier_pct,
                star_participation_coeff,
                eki_barrier_pct,
                barrier_style,
                participation_coeff,
                participation_strike,
                participation_cap_pct,
                participation_basket,
                gear_lambda,
                floor_pct,
                gear_strike_pct,
                final_maturity_t,
                custom_weights,
                memory_counter,
                had_payment,
            } => evaluate_participation_autocall(
                observation_dates,
                coupon_triggers,
                autocall_triggers,
                *coupon_rate,
                *notional,
                ccy,
                *n_assets,
                *basket_op_coupon,
                *basket_op_autocall,
                *basket_op_downside,
                *has_memory,
                *star_effect,
                *star_barrier_pct,
                *star_participation_coeff,
                *eki_barrier_pct,
                *barrier_style,
                *participation_coeff,
                *participation_strike,
                *participation_cap_pct,
                *participation_basket,
                *gear_lambda,
                *floor_pct,
                *gear_strike_pct,
                *final_maturity_t,
                custom_weights.as_deref(),
                *memory_counter,
                *had_payment,
                path,
            ),
            _ => unreachable!(),
        }
    }
}
