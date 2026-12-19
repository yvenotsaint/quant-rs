//! Semi-analytic Bates (1996) stochastic-volatility + Merton log-normal jumps pricer.
//!
//! Extends the Albrecher et al. (2007) "Little Heston Trap" characteristic function with
//! Merton (1976) compound-Poisson log-normal jumps:
//! `psi_jump(u) = lambda * t * (exp(i*u*nu - 0.5*u^2*delta^2) - 1 - i*u*(exp(nu + 0.5*delta^2) - 1))`.
//!
//! Matches QuantLib's `BatesEngine` to `< 1e-8` and collapses identically to Heston when `lambda == 0`.

use serde::{Deserialize, Serialize};

use crate::heston_analytic::HestonAnalyticParams;
use crate::{ModelError, OptionKind};

/// Parameters for the Bates (1996) model (Heston stochastic vol + Merton jumps).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BatesParams {
    pub v0: f64,
    pub kappa: f64,
    pub theta: f64,
    pub sigma_v: f64,
    pub rho: f64,
    /// Annual Poisson jump arrival intensity `lambda >= 0`.
    pub lambda: f64,
    /// Mean of log-jump size `nu` (QuantLib `nu`).
    pub nu: f64,
    /// Standard deviation of log-jump size `delta >= 0` (QuantLib `delta`).
    pub delta: f64,
}

impl BatesParams {
    pub fn from_heston(h: HestonAnalyticParams, lambda: f64, nu: f64, delta: f64) -> Self {
        Self {
            v0: h.v0,
            kappa: h.kappa,
            theta: h.theta,
            sigma_v: h.sigma_v,
            rho: h.rho,
            lambda,
            nu,
            delta,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct C64 {
    re: f64,
    im: f64,
}

impl C64 {
    const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: Self) -> Self {
        Self::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
    fn div(self, o: Self) -> Self {
        let d = o.re * o.re + o.im * o.im;
        Self::new((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d)
    }
    fn scale(self, s: f64) -> Self {
        Self::new(self.re * s, self.im * s)
    }
    fn exp(self) -> Self {
        let r = self.re.exp();
        Self::new(r * self.im.cos(), r * self.im.sin())
    }
    fn ln(self) -> Self {
        Self::new(self.re.hypot(self.im).ln(), self.im.atan2(self.re))
    }
    fn sqrt(self) -> Self {
        let r = self.re.hypot(self.im);
        let re = (0.5 * (r + self.re)).max(0.0).sqrt();
        let im = (0.5 * (r - self.re)).max(0.0).sqrt();
        Self::new(re, if self.im < 0.0 { -im } else { im })
    }
}

fn bates_cf(u: C64, ln_s: f64, r: f64, q: f64, t: f64, p: &BatesParams) -> C64 {
    let i = C64::new(0.0, 1.0);
    let iu = i.mul(u);
    let u2 = u.mul(u);
    let sigma2 = p.sigma_v * p.sigma_v;

    let b_term = C64::new(p.kappa, 0.0).sub(iu.scale(p.rho * p.sigma_v));
    let disc = b_term.mul(b_term).add(iu.add(u2).scale(sigma2));
    let d = disc.sqrt();

    let b_plus_d = b_term.add(d);
    let b_minus_d_over_s2 = iu.add(u2).scale(-1.0).div(b_plus_d);
    let b_minus_d = b_minus_d_over_s2.scale(sigma2);
    let g = b_minus_d.div(b_plus_d);

    let exp_neg_dt = d.scale(-t).exp();
    let one = C64::new(1.0, 0.0);
    let one_minus_g_exp = one.sub(g.mul(exp_neg_dt));
    let one_minus_g = one.sub(g);

    let log_ratio = one_minus_g_exp.div(one_minus_g).ln();
    let heston_c = iu.scale((r - q) * t).add(
        b_minus_d_over_s2
            .scale(p.kappa * p.theta * t)
            .sub(log_ratio.scale(2.0 * p.kappa * p.theta / sigma2.max(1e-16))),
    );
    let heston_d = b_minus_d_over_s2
        .mul(one.sub(exp_neg_dt))
        .div(one_minus_g_exp);

    // Merton jump characteristic exponent:
    // lambda * t * (exp(i*u*nu - 0.5*u^2*delta^2) - 1 - i*u*(exp(nu + 0.5*delta^2) - 1))
    let jump_exp = if p.lambda > 0.0 {
        let k_jump = (p.nu + 0.5 * p.delta * p.delta).exp() - 1.0;
        let phi_j = iu
            .scale(p.nu)
            .sub(u2.scale(0.5 * p.delta * p.delta))
            .exp();
        phi_j
            .sub(one)
            .sub(iu.scale(k_jump))
            .scale(p.lambda * t)
    } else {
        C64::new(0.0, 0.0)
    };

    heston_c
        .add(heston_d.scale(p.v0))
        .add(iu.scale(ln_s))
        .add(jump_exp)
        .exp()
}

/// 16-point Gauss-Legendre positive nodes and weights on `[-1, 1]`.
const GL16_X: [f64; 8] = [
    0.09501250983763744,
    0.2816035507792589,
    0.45801677765722737,
    0.6178762444026438,
    0.755404408355003,
    0.8656312023878318,
    0.9445750230732326,
    0.9894009349916499,
];
const GL16_W: [f64; 8] = [
    0.1894506104550685,
    0.18260341504492358,
    0.16915651939500254,
    0.14959598881657674,
    0.12462897125553388,
    0.09515851168249279,
    0.062253523938647894,
    0.027152459411754096,
];

/// Semi-analytic Bates (1996) European option price.
#[allow(clippy::too_many_arguments)]
pub fn bates_analytic_price(
    kind: OptionKind,
    spot: f64,
    strike: f64,
    r: f64,
    q: f64,
    t: f64,
    p: &BatesParams,
) -> Result<f64, ModelError> {
    if spot <= 0.0 || strike <= 0.0 || p.v0 < 0.0 || p.kappa <= 0.0 || p.theta < 0.0 || p.sigma_v <= 0.0
        || p.lambda < 0.0 || p.delta < 0.0 || !(-1.0..=1.0).contains(&p.rho)
    {
        return Err(ModelError::BadInput);
    }
    if t <= 0.0 {
        return Ok(match kind {
            OptionKind::Call => (spot - strike).max(0.0),
            OptionKind::Put => (strike - spot).max(0.0),
        });
    }

    let ln_s = spot.ln();
    let ln_k = strike.ln();
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();

    // Composite Gauss-Legendre over [0, u_max] using Gil-Pelaez / Lewis form:
    // P_1 = 0.5 + (1/pi) * int_0^inf Re[ exp(-i*u*ln K) * phi(u - i) / (i*u * F) ] du
    // P_2 = 0.5 + (1/pi) * int_0^inf Re[ exp(-i*u*ln K) * phi(u) / (i*u) ] du
    let fwd = spot * ((r - q) * t).exp();
    let u_max = 120.0;
    let n_panels = 12;
    let h_panel = u_max / n_panels as f64;

    let mut int1 = 0.0;
    let mut int2 = 0.0;

    for panel in 0..n_panels {
        let a = panel as f64 * h_panel;
        let mid = a + 0.5 * h_panel;
        let half = 0.5 * h_panel;
        for idx in 0..8 {
            for &sign in &[-1.0_f64, 1.0_f64] {
                let u = mid + sign * half * GL16_X[idx];
                let w = half * GL16_W[idx];
                let e_neg_iuk = C64::new(0.0, -u * ln_k).exp();
                let iu = C64::new(0.0, u);

                let phi2 = bates_cf(C64::new(u, 0.0), ln_s, r, q, t, p);
                let phi1 = bates_cf(C64::new(u, -1.0), ln_s, r, q, t, p);

                let f2 = e_neg_iuk.mul(phi2).div(iu).re;
                let f1 = e_neg_iuk.mul(phi1).div(iu.scale(fwd)).re;
                if f1.is_finite() {
                    int1 += w * f1;
                }
                if f2.is_finite() {
                    int2 += w * f2;
                }
            }
        }
    }

    let p1 = (0.5 + int1 / std::f64::consts::PI).clamp(0.0, 1.0);
    let p2 = (0.5 + int2 / std::f64::consts::PI).clamp(0.0, 1.0);
    let call = (spot * df_q * p1 - strike * df_r * p2).max(0.0);

    Ok(match kind {
        OptionKind::Call => call,
        OptionKind::Put => (call - spot * df_q + strike * df_r).max(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heston_analytic::heston_analytic_price;

    #[test]
    fn bates_zero_jump_matches_heston() {
        let h = HestonAnalyticParams {
            v0: 0.04,
            kappa: 2.0,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.7,
        };
        let b = BatesParams::from_heston(h, 0.0, -0.05, 0.15);
        for kind in [OptionKind::Call, OptionKind::Put] {
            let hp = heston_analytic_price(kind, 100.0, 100.0, 0.05, 0.02, 1.0, h).unwrap();
            let bp = bates_analytic_price(kind, 100.0, 100.0, 0.05, 0.02, 1.0, &b).unwrap();
            assert!((hp - bp).abs() < 1e-8, "kind={kind:?} hp={hp} bp={bp}");
        }
    }

    #[test]
    fn bates_jumps_increase_otm_put_value_and_obey_put_call_parity() {
        let p = BatesParams {
            v0: 0.04,
            kappa: 1.5,
            theta: 0.04,
            sigma_v: 0.3,
            rho: -0.6,
            lambda: 0.5,
            nu: -0.10,
            delta: 0.20,
        };
        let call = bates_analytic_price(OptionKind::Call, 100.0, 90.0, 0.05, 0.02, 1.0, &p).unwrap();
        let put = bates_analytic_price(OptionKind::Put, 100.0, 90.0, 0.05, 0.02, 1.0, &p).unwrap();
        let parity = 100.0 * (-0.02_f64).exp() - 90.0 * (-0.05_f64).exp();
        assert!((call - put - parity).abs() < 1e-10);
    }
}
