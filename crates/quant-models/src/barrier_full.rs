//! Full Reiner-Rubinstein (1991) barrier option pricing (all 8 combinations + rebate).
//!
//! Continuous-barrier European barrier options: up/down × in/out × call/put,
//! matching QuantLib's `AnalyticBarrierEngine` (Haug 2007, Section 4.17.1).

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

/// Price a continuous barrier option (with zero rebate) using the full Reiner-Rubinstein (1991)
/// formulae for all 8 combinations of (Call/Put) × (UpIn/UpOut/DownIn/DownOut).
pub fn barrier_price(bo: BarrierOption) -> Result<f64, ModelError> {
    barrier_price_with_rebate(bo, 0.0)
}

/// Price a continuous barrier option with rebate using Reiner-Rubinstein (1991).
///
/// Matches QuantLib `AnalyticBarrierEngine`:
/// - Knock-out rebates are paid at hit time (first-passage discounting via `F` term).
/// - Knock-in rebates are paid at expiry if the barrier is never hit (`E` term).
pub fn barrier_price_with_rebate(bo: BarrierOption, rebate: f64) -> Result<f64, ModelError> {
    if bo.spot <= 0.0 || bo.strike <= 0.0 || bo.barrier <= 0.0 {
        return Err(ModelError::BadInput);
    }
    let BarrierOption {
        kind,
        barrier_type,
        spot: s,
        strike: k,
        barrier: h,
        r,
        q,
        sigma,
        t,
    } = bo;

    // Check immediate barrier breach
    let is_down = matches!(barrier_type, BarrierType::DownIn | BarrierType::DownOut);
    let breached = if is_down { s <= h } else { s >= h };
    if breached {
        return match barrier_type {
            BarrierType::DownOut | BarrierType::UpOut => Ok(rebate.max(0.0)),
            BarrierType::DownIn | BarrierType::UpIn => {
                if t <= 0.0 {
                    let intr = match kind {
                        OptionKind::Call => (s - k).max(0.0),
                        OptionKind::Put => (k - s).max(0.0),
                    };
                    return Ok(intr);
                }
                Ok(black_scholes(kind, s, k, r, q, sigma, t)?.price)
            }
        };
    }

    if t <= 0.0 {
        return match barrier_type {
            BarrierType::DownOut | BarrierType::UpOut => {
                let intr = match kind {
                    OptionKind::Call => (s - k).max(0.0),
                    OptionKind::Put => (k - s).max(0.0),
                };
                Ok(intr)
            }
            BarrierType::DownIn | BarrierType::UpIn => Ok(rebate.max(0.0)),
        };
    }
    if sigma <= 0.0 {
        let df_r = (-r * t).exp();
        let fwd = s * ((r - q) * t).exp();
        let hit_at_end = if is_down { fwd <= h } else { fwd >= h };
        let pay = match kind {
            OptionKind::Call => (fwd - k).max(0.0) * df_r,
            OptionKind::Put => (k - fwd).max(0.0) * df_r,
        };
        return Ok(match barrier_type {
            BarrierType::DownOut | BarrierType::UpOut => {
                if hit_at_end { rebate * df_r } else { pay }
            }
            BarrierType::DownIn | BarrierType::UpIn => {
                if hit_at_end { pay } else { rebate * df_r }
            }
        });
    }

    let b = r - q;
    let sigma2 = sigma * sigma;
    let sqrt_t = t.sqrt();
    let vol_sqrt_t = sigma * sqrt_t;
    let mu = (b - 0.5 * sigma2) / sigma2;
    let lambda = (mu * mu + 2.0 * r / sigma2).max(0.0).sqrt();

    let x1 = (s / k).ln() / vol_sqrt_t + (1.0 + mu) * vol_sqrt_t;
    let x2 = (s / h).ln() / vol_sqrt_t + (1.0 + mu) * vol_sqrt_t;
    let y1 = (h * h / (s * k)).ln() / vol_sqrt_t + (1.0 + mu) * vol_sqrt_t;
    let y2 = (h / s).ln() / vol_sqrt_t + (1.0 + mu) * vol_sqrt_t;
    let z = (h / s).ln() / vol_sqrt_t + lambda * vol_sqrt_t;

    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    let hs = h / s;
    let hs_2mu2 = hs.powf(2.0 * (mu + 1.0));
    let hs_2mu = hs.powf(2.0 * mu);

    let term_a = |phi: f64| -> f64 {
        phi * s * df_q * norm_cdf(phi * x1)
            - phi * k * df_r * norm_cdf(phi * (x1 - vol_sqrt_t))
    };
    let term_b = |phi: f64| -> f64 {
        phi * s * df_q * norm_cdf(phi * x2)
            - phi * k * df_r * norm_cdf(phi * (x2 - vol_sqrt_t))
    };
    let term_c = |phi: f64, eta: f64| -> f64 {
        phi * s * df_q * hs_2mu2 * norm_cdf(eta * y1)
            - phi * k * df_r * hs_2mu * norm_cdf(eta * (y1 - vol_sqrt_t))
    };
    let term_d = |phi: f64, eta: f64| -> f64 {
        phi * s * df_q * hs_2mu2 * norm_cdf(eta * y2)
            - phi * k * df_r * hs_2mu * norm_cdf(eta * (y2 - vol_sqrt_t))
    };
    let term_e = |eta: f64| -> f64 {
        if rebate == 0.0 {
            return 0.0;
        }
        rebate
            * df_r
            * (norm_cdf(eta * (x2 - vol_sqrt_t))
                - hs_2mu * norm_cdf(eta * (y2 - vol_sqrt_t)))
    };
    let term_f = |eta: f64| -> f64 {
        if rebate == 0.0 {
            return 0.0;
        }
        rebate
            * (hs.powf(mu + lambda) * norm_cdf(eta * z)
                + hs.powf(mu - lambda) * norm_cdf(eta * (z - 2.0 * lambda * vol_sqrt_t)))
    };

    let price = match (kind, barrier_type) {
        // Call Down-and-In (phi=1, eta=1)
        (OptionKind::Call, BarrierType::DownIn) => {
            if k > h {
                term_c(1.0, 1.0) + term_e(1.0)
            } else {
                term_a(1.0) - term_b(1.0) + term_d(1.0, 1.0) + term_e(1.0)
            }
        }
        // Call Up-and-In (phi=1, eta=-1)
        (OptionKind::Call, BarrierType::UpIn) => {
            if k > h {
                term_a(1.0) + term_e(-1.0)
            } else {
                term_b(1.0) - term_c(1.0, -1.0) + term_d(1.0, -1.0) + term_e(-1.0)
            }
        }
        // Put Down-and-In (phi=-1, eta=1)
        (OptionKind::Put, BarrierType::DownIn) => {
            if k > h {
                term_b(-1.0) - term_c(-1.0, 1.0) + term_d(-1.0, 1.0) + term_e(1.0)
            } else {
                term_a(-1.0) + term_e(1.0)
            }
        }
        // Put Up-and-In (phi=-1, eta=-1)
        (OptionKind::Put, BarrierType::UpIn) => {
            if k > h {
                term_a(-1.0) - term_b(-1.0) + term_d(-1.0, -1.0) + term_e(-1.0)
            } else {
                term_c(-1.0, -1.0) + term_e(-1.0)
            }
        }
        // Call Down-and-Out (phi=1, eta=1)
        (OptionKind::Call, BarrierType::DownOut) => {
            if k > h {
                term_a(1.0) - term_c(1.0, 1.0) + term_f(1.0)
            } else {
                term_b(1.0) - term_d(1.0, 1.0) + term_f(1.0)
            }
        }
        // Call Up-and-Out (phi=1, eta=-1)
        (OptionKind::Call, BarrierType::UpOut) => {
            if k > h {
                term_f(-1.0)
            } else {
                term_a(1.0) - term_b(1.0) + term_c(1.0, -1.0) - term_d(1.0, -1.0) + term_f(-1.0)
            }
        }
        // Put Down-and-Out (phi=-1, eta=1)
        (OptionKind::Put, BarrierType::DownOut) => {
            if k > h {
                term_a(-1.0) - term_b(-1.0) + term_c(-1.0, 1.0) - term_d(-1.0, 1.0) + term_f(1.0)
            } else {
                term_f(1.0)
            }
        }
        // Put Up-and-Out (phi=-1, eta=-1)
        (OptionKind::Put, BarrierType::UpOut) => {
            if k > h {
                term_b(-1.0) - term_d(-1.0, -1.0) + term_f(-1.0)
            } else {
                term_a(-1.0) - term_c(-1.0, -1.0) + term_f(-1.0)
            }
        }
    };

    Ok(price.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_plus_out_equals_vanilla_all_combos() {
        for &(kind, s, k, h) in &[
            (OptionKind::Call, 100.0, 100.0, 110.0),
            (OptionKind::Call, 100.0, 95.0, 110.0),
            (OptionKind::Call, 100.0, 105.0, 85.0),
            (OptionKind::Call, 100.0, 80.0, 85.0),
            (OptionKind::Put, 100.0, 105.0, 85.0),
            (OptionKind::Put, 100.0, 80.0, 85.0),
            (OptionKind::Put, 100.0, 95.0, 115.0),
            (OptionKind::Put, 100.0, 120.0, 115.0),
        ] {
            let (bt_in, bt_out) = if h > s {
                (BarrierType::UpIn, BarrierType::UpOut)
            } else {
                (BarrierType::DownIn, BarrierType::DownOut)
            };
            let vanilla = black_scholes(kind, s, k, 0.05, 0.02, 0.2, 1.0).unwrap().price;
            let ki = barrier_price(BarrierOption {
                kind,
                barrier_type: bt_in,
                spot: s,
                strike: k,
                barrier: h,
                r: 0.05,
                q: 0.02,
                sigma: 0.2,
                t: 1.0,
            })
            .unwrap();
            let ko = barrier_price(BarrierOption {
                kind,
                barrier_type: bt_out,
                spot: s,
                strike: k,
                barrier: h,
                r: 0.05,
                q: 0.02,
                sigma: 0.2,
                t: 1.0,
            })
            .unwrap();
            assert!(
                (ki + ko - vanilla).abs() < 1e-10,
                "{kind:?} S={s} K={k} H={h}: ki={ki} ko={ko} vanilla={vanilla}"
            );
        }
    }

    #[test]
    fn already_knocked_out_is_rebate() {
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
        assert_eq!(barrier_price_with_rebate(ko, 5.0).unwrap(), 5.0);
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
        assert!((p - vanilla).abs() < 1e-10);
    }
}
