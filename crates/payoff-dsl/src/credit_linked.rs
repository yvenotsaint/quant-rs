use crate::path_perf::PricePath;
use crate::{Cashflow, DslError, Payoff};

const INFINITY: f64 = f64::INFINITY;

pub fn evaluate_credit_linked_note(
    coupon_dates: &[u32],
    coupon_rate: f64,
    notional: f64,
    hazard_path_keys: &[String],
    recovery_rates: &[f64],
    notional_weights: &[f64],
    is_first_to_default: bool,
    final_t: u32,
    ccy: &str,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let default_times: Vec<f64> = hazard_path_keys
        .iter()
        .map(|k| path.hazard_time(k))
        .collect::<Result<Vec<_>, _>>()?;

    let (tau, trigger_idx) = if is_first_to_default {
        let mut min_t = INFINITY;
        let mut idx = 0usize;
        for (i, &t) in default_times.iter().enumerate() {
            if t < min_t {
                min_t = t;
                idx = i;
            }
        }
        (min_t, idx)
    } else {
        (default_times.first().copied().unwrap_or(INFINITY), 0)
    };

    let mut cashflows = Vec::new();
    let mut accrued = 0.0;

    if tau <= final_t as f64 {
        for &t in coupon_dates {
            if tau > t as f64 {
                let cpn = notional * coupon_rate;
                accrued += cpn;
                cashflows.push(Cashflow {
                    t,
                    amount: cpn,
                    ccy: ccy.to_string(),
                });
            }
        }
        let recovery = recovery_rates.get(trigger_idx).copied().unwrap_or(0.0);
        let weight = notional_weights.get(trigger_idx).copied().unwrap_or(1.0);
        let loss = weight * (1.0 - recovery) * notional;
        let default_t = tau.ceil() as u32;
        cashflows.push(Cashflow {
            t: default_t,
            amount: (notional - loss).max(0.0),
            ccy: ccy.to_string(),
        });
        let _ = accrued;
    } else {
        for &t in coupon_dates {
            cashflows.push(Cashflow {
                t,
                amount: notional * coupon_rate,
                ccy: ccy.to_string(),
            });
        }
        cashflows.push(Cashflow {
            t: final_t,
            amount: notional,
            ccy: ccy.to_string(),
        });
    }

    Ok(cashflows)
}

impl Payoff {
    pub(super) fn evaluate_credit_linked_note(
        &self,
        path: &PricePath,
    ) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::CreditLinkedNote {
                coupon_dates,
                coupon_rate,
                notional,
                hazard_path_keys,
                recovery_rates,
                notional_weights,
                is_first_to_default,
                final_t,
                ccy,
            } => evaluate_credit_linked_note(
                coupon_dates,
                *coupon_rate,
                *notional,
                hazard_path_keys,
                recovery_rates,
                notional_weights,
                *is_first_to_default,
                *final_t,
                ccy,
                path,
            ),
            _ => unreachable!(),
        }
    }
}
