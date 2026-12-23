//! Autocall and early-exit Phoenix notes driven by a [`Condition`] template.

use crate::mechanics::memory_counter::period_number;
use crate::{single, Cashflow, Condition, DslError, Payoff, PricePath};

pub(crate) fn evaluate_autocall(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::Autocall {
        observation_dates,
        trigger_template,
        coupon,
        coupon_ccy,
        maturity_payoff,
    } = payoff
    else {
        return Err(DslError::wrong_product("autocall"));
    };
    for &date in observation_dates {
        if trigger_template.at_date(date).evaluate(path)? {
            return Ok(single(date, *coupon, coupon_ccy));
        }
    }
    maturity_payoff.evaluate(path)
}

pub(crate) fn evaluate_phoenix(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::Phoenix {
        observation_dates,
        trigger_template,
        coupon,
        coupon_ccy,
        capital_barrier: _,
        maturity_payoff,
        use_legacy_memory,
    } = payoff
    else {
        return Err(DslError::wrong_product("phoenix"));
    };
    if *use_legacy_memory {
        return evaluate_legacy_phoenix(
            observation_dates,
            trigger_template,
            *coupon,
            coupon_ccy,
            maturity_payoff,
            path,
        );
    }
    for (idx, &date) in observation_dates.iter().enumerate() {
        if trigger_template.at_date(date).evaluate(path)? {
            // The note ends at its first trigger, so every period so far is still owed.
            let owed = f64::from(period_number(idx));
            return Ok(single(date, coupon * owed, coupon_ccy));
        }
    }
    maturity_payoff.evaluate(path)
}

/// Pre-cutover memory: the unpaid coupons are also paid if the note never triggers.
fn evaluate_legacy_phoenix(
    observation_dates: &[u32],
    trigger_template: &Condition,
    coupon: f64,
    coupon_ccy: &str,
    maturity_payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let mut cumulative_unpaid = 0.0;
    for &date in observation_dates {
        cumulative_unpaid += coupon;
        if trigger_template.at_date(date).evaluate(path)? {
            return Ok(single(date, cumulative_unpaid, coupon_ccy));
        }
    }
    let mut cashflows = maturity_payoff.evaluate(path)?;
    if let Some(&last) = observation_dates.last() {
        cashflows.push(Cashflow::new(last, cumulative_unpaid, coupon_ccy));
    }
    Ok(cashflows)
}
