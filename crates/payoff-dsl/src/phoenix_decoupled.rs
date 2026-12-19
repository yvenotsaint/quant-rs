use crate::basket_op::{basket_performance, BasketOp};
use crate::mechanics::memory_counter::coupon_amount;
use crate::mechanics::star_effect::star_triggered;
use crate::path_perf::{asset_keys, PricePath};
use crate::{Cashflow, DslError, Payoff};

pub fn evaluate_phoenix_decoupled(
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
    downside_barrier: f64,
    capital_floor: f64,
    final_maturity_t: u32,
    has_memory: bool,
    star_effect: bool,
    star_barrier_pct: f64,
    custom_weights: Option<&[f64]>,
    initial_memory_counter: u32,
    initial_had_payment: bool,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let keys = asset_keys(n_assets);
    let w = custom_weights;
    let mut cashflows = Vec::new();
    let mut m: u32 = initial_memory_counter;
    let mut had_payment = initial_had_payment;

    for (idx, &t) in observation_dates.iter().enumerate() {
        let n = (idx as u32) + 1;
        let wo_cpn = basket_performance(path, basket_op_coupon, &keys, t, w)?;

        if let Some(ac_bar) = autocall_triggers.get(idx).and_then(|o| *o) {
            if star_effect && star_triggered(path, &keys, t, star_barrier_pct, w)? {
                cashflows.push(Cashflow {
                    t,
                    amount: notional,
                    ccy: ccy.to_string(),
                });
                return Ok(cashflows);
            }

            let wo_ac = basket_performance(path, basket_op_autocall, &keys, t, w)?;
            if wo_ac >= ac_bar {
                let cd = coupon_amount(has_memory, m, n, had_payment, notional, coupon_rate);
                cashflows.push(Cashflow {
                    t,
                    amount: notional + cd,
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

    let wo_final = basket_performance(path, basket_op_coupon, &keys, final_maturity_t, w)?;
    let redemption = if wo_final < downside_barrier {
        let avg = basket_performance(path, basket_op_downside, &keys, final_maturity_t, w)?;
        notional * avg.max(capital_floor)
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
    pub(super) fn evaluate_phoenix_decoupled(&self, path: &PricePath) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::PhoenixDecoupled {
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
                downside_barrier,
                capital_floor,
                final_maturity_t,
                has_memory,
                star_effect,
                star_barrier_pct,
                custom_weights,
                memory_counter,
                had_payment,
            } => evaluate_phoenix_decoupled(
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
                *downside_barrier,
                *capital_floor,
                *final_maturity_t,
                *has_memory,
                *star_effect,
                *star_barrier_pct,
                custom_weights.as_deref(),
                *memory_counter,
                *had_payment,
                path,
            ),
            _ => unreachable!(),
        }
    }
}
