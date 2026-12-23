use crate::path_perf::PricePath;
use crate::{Cashflow, DslError, Payoff};

pub(crate) fn evaluate_credit_linked_note(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::CreditLinkedNote {
        coupon_dates,
        coupon_rate,
        notional,
        hazard_path_keys,
        recovery_rates,
        notional_weights,
        is_first_to_default,
        final_t,
        ccy,
    } = payoff
    else {
        return Err(DslError::wrong_product("credit-linked note"));
    };
    let coupon = notional * coupon_rate;
    let (tau, name) = triggering_default(path, hazard_path_keys, *is_first_to_default)?;

    if tau <= f64::from(*final_t) {
        let default_day = first_day_on_or_after(tau, *final_t);
        let mut cashflows = coupons_until_default(coupon_dates, coupon, tau, default_day, ccy);
        let recovery = recovery_rates.get(name).copied().unwrap_or(0.0);
        let weight = notional_weights.get(name).copied().unwrap_or(1.0);
        let loss = weight * (1.0 - recovery) * notional;
        cashflows.push(Cashflow::new(default_day, (notional - loss).max(0.0), ccy));
        Ok(cashflows)
    } else {
        let mut cashflows: Vec<Cashflow> = coupon_dates
            .iter()
            .map(|&t| Cashflow::new(t, coupon, ccy))
            .collect();
        cashflows.push(Cashflow::new(*final_t, *notional, ccy));
        Ok(cashflows)
    }
}

/// Time and index of the default that ends the note; infinite if there is none.
fn triggering_default(
    path: &PricePath,
    hazard_path_keys: &[String],
    is_first_to_default: bool,
) -> Result<(f64, usize), DslError> {
    if !is_first_to_default {
        let tau = match hazard_path_keys.first() {
            Some(key) => path.hazard_time(key)?,
            None => f64::INFINITY,
        };
        return Ok((tau, 0));
    }
    let mut first = (f64::INFINITY, 0);
    for (i, key) in hazard_path_keys.iter().enumerate() {
        let tau = path.hazard_time(key)?;
        if tau < first.0 {
            first = (tau, i);
        }
    }
    Ok(first)
}

/// Full coupons before the default, then the accrued part of the current one.
fn coupons_until_default(
    coupon_dates: &[u32],
    coupon: f64,
    tau: f64,
    default_day: u32,
    ccy: &str,
) -> Vec<Cashflow> {
    let mut cashflows = Vec::new();
    let mut last_paid = 0.0_f64;
    for &t in coupon_dates {
        let coupon_time = f64::from(t);
        if tau > coupon_time {
            cashflows.push(Cashflow::new(t, coupon, ccy));
            last_paid = coupon_time;
        } else {
            let period = (coupon_time - last_paid).max(1.0);
            let accrued = coupon * ((tau - last_paid) / period).clamp(0.0, 1.0);
            if accrued > 0.0 {
                cashflows.push(Cashflow::new(default_day, accrued, ccy));
            }
            break;
        }
    }
    cashflows
}

/// The first whole day at or after `tau`, given that `last_day` is one.
fn first_day_on_or_after(tau: f64, last_day: u32) -> u32 {
    let (mut low, mut high) = (0_u32, last_day);
    while low < high {
        let mid = low.midpoint(high);
        if f64::from(mid) >= tau {
            high = mid;
        } else {
            low = mid.saturating_add(1);
        }
    }
    low
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_day_matches_the_rounded_up_cast() {
        for last_day in [0, 1, 7, 365, 36_500, u32::MAX] {
            let end = f64::from(last_day);
            let near = [end, end - 0.25, end - 1.0, end / 2.0, end / 3.0];
            for tau in [f64::NEG_INFINITY, -3.7, -0.0, 0.0, 1e-300, 0.5]
                .into_iter()
                .chain(near)
                .filter(|&tau| tau <= end)
            {
                let expected = tau.ceil() as u32;
                assert_eq!(first_day_on_or_after(tau, last_day), expected, "{tau}");
            }
        }
    }
}
