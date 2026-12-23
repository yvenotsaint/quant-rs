//! Calls, puts and simple multi-asset options.

use crate::{single, Cashflow, DslError, Payoff, PricePath};

pub(crate) fn evaluate_call(payoff: &Payoff, path: &PricePath) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::Call {
        t,
        underlier,
        notional,
        strike,
        ccy,
    } = payoff
    else {
        return Err(DslError::wrong_product("call"));
    };
    let s = path.get(underlier, *t)?;
    Ok(single(*t, notional * (s - strike).max(0.0), ccy))
}

pub(crate) fn evaluate_put(payoff: &Payoff, path: &PricePath) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::Put {
        t,
        underlier,
        notional,
        strike,
        ccy,
    } = payoff
    else {
        return Err(DslError::wrong_product("put"));
    };
    let s = path.get(underlier, *t)?;
    Ok(single(*t, notional * (strike - s).max(0.0), ccy))
}

pub(crate) fn evaluate_worst_of(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::WorstOf {
        t,
        underliers,
        notionals,
        strikes,
        ccy,
    } = payoff
    else {
        return Err(DslError::wrong_product("worst-of"));
    };
    let mut min_return = f64::INFINITY;
    for ul in underliers {
        let s0 = path.get(ul, 0)?;
        let s_t = path.get(ul, *t)?;
        let ret = if s0 > 0.0 { s_t / s0 } else { 0.0 };
        if ret < min_return {
            min_return = ret;
        }
    }
    let notional = notionals.first().copied().unwrap_or(1.0);
    let strike = strikes.first().copied().unwrap_or(1.0);
    Ok(single(*t, notional * (min_return - strike).max(0.0), ccy))
}

pub(crate) fn evaluate_basket(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::Basket {
        t,
        underliers,
        weights,
        strikes,
        notional,
        ccy,
    } = payoff
    else {
        return Err(DslError::wrong_product("basket"));
    };
    let mut basket = 0.0;
    for (i, ul) in underliers.iter().enumerate() {
        let s0 = path.get(ul, 0)?;
        let s_t = path.get(ul, *t)?;
        let w = weights.get(i).copied().unwrap_or(0.0);
        let strike = strikes.get(i).copied().unwrap_or(1.0);
        let perf = if strike > 0.0 {
            s_t / strike
        } else {
            s_t / s0.max(1e-12)
        };
        basket += w * perf;
    }
    Ok(single(*t, notional * (basket - 1.0).max(0.0), ccy))
}
