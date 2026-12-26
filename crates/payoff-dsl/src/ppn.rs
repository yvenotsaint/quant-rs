use crate::basket_op::AssetBasket;
use crate::{single, Cashflow, DslError, Payoff, PricePath};

pub(crate) fn evaluate_protected_principal_participation(
    payoff: &Payoff,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let Payoff::ProtectedPrincipalParticipation {
        final_t,
        notional,
        protection_pct,
        participation_coeff,
        participation_strike,
        cap_pct,
        basket_op,
        n_assets,
        ccy,
        custom_weights,
    } = payoff
    else {
        return Err(DslError::wrong_product("protected principal participation"));
    };
    let basket = AssetBasket::new(path, *n_assets, custom_weights.as_deref());
    // Below the strike the redemption follows the basket down until the protection level binds.
    let move_from_strike = basket.perf(*basket_op, *final_t)? - participation_strike;
    let raw = notional * (participation_strike + participation_coeff * move_from_strike);
    let capped = cap_pct.map_or(raw, |cap| raw.min(notional * cap));
    let redemption = capped.max(notional * protection_pct);
    Ok(single(*final_t, redemption, ccy))
}
