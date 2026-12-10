//! Full Reiner-Rubinstein barrier option pricing (all 8 combinations).
//!
//! Continuous-barrier European barrier options: up/down × in/out × call/put.

use crate::{black_scholes, norm_cdf, ModelError, OptionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarrierType {
    UpIn,
    UpOut,
    DownIn,
    DownOut,
}

#[derive(Debug, Clone, Copy)]
pub struct BarrierOption {
    pub kind: OptionKind,
    pub barrier_type: BarrierType,
    pub spot: f64,
    pub strike: f64,
    pub barrier: f64,
    pub r: f64,
    pub q: f64,
    pub sigma: f64,
    pub t: f64,
}

/// Price a barrier option using the full Reiner-Rubinstein (1991) formulae.
pub fn barrier_price(bo: BarrierOption) -> Result<f64, ModelError> {
    if bo.spot <= 0.0 || bo.strike <= 0.0 || bo.barrier <= 0.0 {
        return Err(ModelError::BadInput);
    }
    if bo.t <= 0.0 || bo.sigma <= 0.0 {
        return Ok(0.0);
    }

    let BarrierOption {
        kind,
        barrier_type,
        spot,
        strike,
        barrier,
        r,
        q,
        sigma,
        t,
    } = bo;

    match (kind, barrier_type) {
        (OptionKind::Call, _) => barrier_call(spot, strike, barrier, r, q, sigma, t, barrier_type),
        (OptionKind::Put, _) => barrier_call(
            strike,
            spot,
            barrier,
            q,
            r,
            sigma,
            t,
            swap_barrier(barrier_type),
        ),
    }
}

fn swap_barrier(bt: BarrierType) -> BarrierType {
    match bt {
        BarrierType::UpIn => BarrierType::DownIn,
        BarrierType::UpOut => BarrierType::DownOut,
        BarrierType::DownIn => BarrierType::UpIn,
        BarrierType::DownOut => BarrierType::UpOut,
    }
}

fn barrier_call(
    spot: f64,
    strike: f64,
    barrier: f64,
    r: f64,
    q: f64,
    sigma: f64,
    t: f64,
    bt: BarrierType,
) -> Result<f64, ModelError> {
    let vanilla = black_scholes(OptionKind::Call, spot, strike, r, q, sigma, t)?.price;

    let ki = match bt {
        BarrierType::DownIn => down_in_call(spot, strike, barrier, r, q, sigma, t),
        BarrierType::UpIn => up_in_call(spot, strike, barrier, r, q, sigma, t),
        BarrierType::DownOut => {
            return Ok((vanilla - down_in_call(spot, strike, barrier, r, q, sigma, t)).max(0.0))
        }
        BarrierType::UpOut => {
            return Ok((vanilla - up_in_call(spot, strike, barrier, r, q, sigma, t)).max(0.0))
        }
    };

    Ok(ki.max(0.0))
}

fn down_in_call(spot: f64, strike: f64, barrier: f64, r: f64, q: f64, sigma: f64, t: f64) -> f64 {
    if spot <= barrier {
        return black_scholes(OptionKind::Call, spot, strike, r, q, sigma, t)
            .map(|g| g.price)
            .unwrap_or(0.0);
    }

    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let nu = r - q + 0.5 * sigma2;
    let lam = (r - q) / sigma2 + 0.5;
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    let bp = barrier / spot;

    if strike >= barrier {
        let x = ((barrier * barrier / (spot * strike)).ln() + nu * t) / (sigma * sqrt_t);
        let bp2l = bp.powf(2.0 * lam);
        let bp2lm2 = bp.powf(2.0 * lam - 2.0);
        spot * df_q * bp2l * norm_cdf(x) - strike * df_r * bp2lm2 * norm_cdf(x - sigma * sqrt_t)
    } else {
        let x1 = ((spot / barrier).ln() + nu * t) / (sigma * sqrt_t);
        let y = ((barrier * barrier / (spot * strike)).ln() + nu * t) / (sigma * sqrt_t);
        let bp2l = bp.powf(2.0 * lam);
        let bp2lm2 = bp.powf(2.0 * lam - 2.0);

        let a = spot * df_q * norm_cdf(x1) - strike * df_r * norm_cdf(x1 - sigma * sqrt_t);
        let b = spot * df_q * bp2l * norm_cdf(y)
            - strike * df_r * bp2lm2 * norm_cdf(y - sigma * sqrt_t);
        a - b
    }
}

fn up_in_call(spot: f64, strike: f64, barrier: f64, r: f64, q: f64, sigma: f64, t: f64) -> f64 {
    if spot >= barrier {
        return black_scholes(OptionKind::Call, spot, strike, r, q, sigma, t)
            .map(|g| g.price)
            .unwrap_or(0.0);
    }

    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let nu = r - q + 0.5 * sigma2;
    let lam = (r - q) / sigma2 + 0.5;
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    let bp = barrier / spot;
    let bp2l = bp.powf(2.0 * lam);
    let bp2lm2 = bp.powf(2.0 * lam - 2.0);

    if strike >= barrier {
        let y = ((barrier * barrier / (spot * strike)).ln() + nu * t) / (sigma * sqrt_t);
        spot * df_q * bp2l * norm_cdf(y) - strike * df_r * bp2lm2 * norm_cdf(y - sigma * sqrt_t)
    } else {
        let d1 = ((spot / strike).ln() + nu * t) / (sigma * sqrt_t);
        let y = ((barrier * barrier / (spot * strike)).ln() + nu * t) / (sigma * sqrt_t);
        let z = ((barrier / spot).ln() + nu * t) / (sigma * sqrt_t);

        let term1 = spot * df_q * norm_cdf(d1) - strike * df_r * norm_cdf(d1 - sigma * sqrt_t);
        let term2 = spot * df_q * bp2l * norm_cdf(y)
            - strike * df_r * bp2lm2 * norm_cdf(y - sigma * sqrt_t);
        let term3 = spot * df_q * bp2l * norm_cdf(z)
            - strike * df_r * bp2lm2 * norm_cdf(z - sigma * sqrt_t);

        term1 - term2 + term3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bo(kind: OptionKind, bt: BarrierType) -> BarrierOption {
        BarrierOption {
            kind,
            barrier_type: bt,
            spot: 100.0,
            strike: 100.0,
            barrier: 110.0,
            r: 0.05,
            q: 0.0,
            sigma: 0.2,
            t: 1.0,
        }
    }

    #[test]
    fn in_plus_out_equals_vanilla_call() {
        let ki = bo(OptionKind::Call, BarrierType::UpIn);
        let ko = bo(OptionKind::Call, BarrierType::UpOut);
        let vanilla = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.0, 0.2, 1.0)
            .unwrap()
            .price;
        let ki_price = barrier_price(ki).unwrap();
        let ko_price = barrier_price(ko).unwrap();
        assert!(
            (ki_price + ko_price - vanilla).abs() < 1e-6,
            "ki={ki_price} ko={ko_price} vanilla={vanilla}"
        );
    }

    #[test]
    fn down_in_plus_down_out_equals_vanilla_put() {
        let di = BarrierOption {
            kind: OptionKind::Put,
            barrier_type: BarrierType::DownIn,
            spot: 100.0,
            strike: 100.0,
            barrier: 90.0,
            r: 0.05,
            q: 0.0,
            sigma: 0.2,
            t: 1.0,
        };
        let d_o = BarrierOption {
            kind: OptionKind::Put,
            barrier_type: BarrierType::DownOut,
            spot: 100.0,
            strike: 100.0,
            barrier: 90.0,
            r: 0.05,
            q: 0.0,
            sigma: 0.2,
            t: 1.0,
        };
        let vanilla = black_scholes(OptionKind::Put, 100.0, 100.0, 0.05, 0.0, 0.2, 1.0)
            .unwrap()
            .price;
        let ki_price = barrier_price(di).unwrap();
        let ko_price = barrier_price(d_o).unwrap();
        assert!(
            (ki_price + ko_price - vanilla).abs() < 1e-6,
            "ki={ki_price} ko={ko_price} vanilla={vanilla}"
        );
    }

    #[test]
    fn already_knocked_out_is_zero() {
        let ko = BarrierOption {
            kind: OptionKind::Call,
            barrier_type: BarrierType::UpOut,
            spot: 115.0,
            strike: 100.0,
            barrier: 110.0,
            r: 0.05,
            q: 0.0,
            sigma: 0.2,
            t: 1.0,
        };
        assert_eq!(barrier_price(ko).unwrap(), 0.0);
    }

    #[test]
    fn already_knocked_in_equals_vanilla() {
        let ki = BarrierOption {
            kind: OptionKind::Call,
            barrier_type: BarrierType::UpIn,
            spot: 115.0,
            strike: 100.0,
            barrier: 110.0,
            r: 0.05,
            q: 0.0,
            sigma: 0.2,
            t: 1.0,
        };
        let vanilla = black_scholes(OptionKind::Call, 115.0, 100.0, 0.05, 0.0, 0.2, 1.0)
            .unwrap()
            .price;
        let p = barrier_price(ki).unwrap();
        assert!((p - vanilla).abs() < 1e-6);
    }

    #[test]
    fn up_out_call_le_vanilla() {
        let ko_price = barrier_price(bo(OptionKind::Call, BarrierType::UpOut)).unwrap();
        let vanilla = black_scholes(OptionKind::Call, 100.0, 100.0, 0.05, 0.0, 0.2, 1.0)
            .unwrap()
            .price;
        assert!(
            ko_price <= vanilla + 1e-10,
            "ko={ko_price} vanilla={vanilla}"
        );
    }

    #[test]
    fn barrier_price_non_negative() {
        for bt in [
            BarrierType::UpIn,
            BarrierType::UpOut,
            BarrierType::DownIn,
            BarrierType::DownOut,
        ] {
            for kind in [OptionKind::Call, OptionKind::Put] {
                let p = barrier_price(bo(kind, bt)).unwrap();
                assert!(p >= -1e-10, "{kind:?} {bt:?} gave {p}");
            }
        }
    }
}
