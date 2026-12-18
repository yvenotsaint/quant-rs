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

    if tau <= final_t as f64 {
        let mut last_cpn_t = 0.0_f64;
        for &t in coupon_dates {
            if tau > t as f64 {
                let cpn = notional * coupon_rate;
                cashflows.push(Cashflow {
                    t,
                    amount: cpn,
                    ccy: ccy.to_string(),
                });
                last_cpn_t = t as f64;
            } else {
                // Accrual-on-default fraction of the current coupon period
                let period = (t as f64 - last_cpn_t).max(1.0);
                let frac = ((tau - last_cpn_t) / period).clamp(0.0, 1.0);
                let accr_cpn = notional * coupon_rate * frac;
                if accr_cpn > 0.0 {
                    cashflows.push(Cashflow {
                        t: tau.ceil() as u32,
                        amount: accr_cpn,
                        ccy: ccy.to_string(),
                    });
                }
                break;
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
