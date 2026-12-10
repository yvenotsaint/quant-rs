use crate::basket_op::{basket_performance, BasketOp};
use crate::path_perf::{asset_keys, PricePath};
use crate::{Cashflow, DslError, Payoff};

pub fn evaluate_protected_principal_participation(
    final_t: u32,
    notional: f64,
    protection_pct: f64,
    participation_coeff: f64,
    participation_strike: f64,
    cap_pct: Option<f64>,
    basket_op: BasketOp,
    n_assets: usize,
    custom_weights: Option<&[f64]>,
    ccy: &str,
    path: &PricePath,
) -> Result<Vec<Cashflow>, DslError> {
    let keys = asset_keys(n_assets);
    let basket_perf = basket_performance(path, basket_op, &keys, final_t, custom_weights)?;
    let upside = (basket_perf - participation_strike).max(0.0);
    let raw = notional * (participation_strike + participation_coeff * upside);
    let capped = cap_pct
        .map(|c| raw.min(notional * c))
        .unwrap_or(raw);
    let redemption = capped.max(notional * protection_pct);

    Ok(vec![Cashflow {
        t: final_t,
        amount: redemption,
        ccy: ccy.to_string(),
    }])
}

impl Payoff {
    pub(super) fn evaluate_protected_principal_participation(
        &self,
        path: &PricePath,
    ) -> Result<Vec<Cashflow>, DslError> {
        match self {
            Payoff::ProtectedPrincipalParticipation {
                final_t,
                notional,
                protection_pct,
                participation_coeff,
                participation_strike,
                cap_pct,
                basket_op,
                n_assets,
                custom_weights,
                ccy,
            } => evaluate_protected_principal_participation(
                *final_t,
                *notional,
                *protection_pct,
                *participation_coeff,
                *participation_strike,
                *cap_pct,
                *basket_op,
                *n_assets,
                custom_weights.as_deref(),
                ccy,
                path,
            ),
            _ => unreachable!(),
        }
    }
}
