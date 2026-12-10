//! Flat-yield compounding conventions for bond discounting and YTM.
//!
//! The quoted annual yield `y` is interpreted per convention when mapping
//! cashflow time `t` (in years, caller-defined day-count) to a discount factor.
//! Widely used in banks and funds: simple (money-market style), periodic
//! compounding (annual / semi / monthly / …), and continuous (exponential).

use serde::{Deserialize, Serialize};

use crate::ModelError;

/// How a **nominal annual** flat yield `y` maps to discount factors `DF(t)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum YieldCompounding {
    /// \(DF(t) = e^{-y t}\): exponential / continuously compounded.
    #[default]
    Continuous,
    /// \(DF(t) = 1 / (1 + y t)\): simple interest on the horizon `t`.
    Simple,
    /// \(DF(t) = (1 + y)^{-t}\): compounded once per year (`m = 1`).
    Annual,
    /// \(DF(t) = (1 + y/2)^{-2t}\): US bond street convention for coupons.
    Semiannual,
    /// \(DF(t) = (1 + y/4)^{-4t}\).
    Quarterly,
    /// \(DF(t) = (1 + y/12)^{-12t}\).
    Monthly,
    /// \(DF(t) = (1 + y/52)^{-52t}\).
    Weekly,
    /// \(DF(t) = (1 + y/365)^{-365t}\): daily on a 365-day year basis.
    Daily365,
    /// \(DF(t) = (1 + y/360)^{-360t}\): daily on a 360-day year (money-market style).
    Daily360,
}

impl YieldCompounding {
    /// Compounding periods per year, when the mode is discrete periodic.
    #[inline]
    pub fn periods_per_year(self) -> Option<f64> {
        match self {
            YieldCompounding::Continuous | YieldCompounding::Simple => None,
            YieldCompounding::Annual => Some(1.0),
            YieldCompounding::Semiannual => Some(2.0),
            YieldCompounding::Quarterly => Some(4.0),
            YieldCompounding::Monthly => Some(12.0),
            YieldCompounding::Weekly => Some(52.0),
            YieldCompounding::Daily365 => Some(365.0),
            YieldCompounding::Daily360 => Some(360.0),
        }
    }

    /// Discount factor from settlement to time `t` at quoted flat yield `y`.
    pub fn discount_factor(self, y: f64, t: f64) -> Result<f64, ModelError> {
        if t < 0.0 {
            return Err(ModelError::BadVariance);
        }
        if t == 0.0 {
            return Ok(1.0);
        }
        match self {
            YieldCompounding::Continuous => Ok((-y * t).exp()),
            YieldCompounding::Simple => {
                let denom = 1.0 + y * t;
                if denom <= 0.0 {
                    return Err(ModelError::BadInput);
                }
                Ok(1.0 / denom)
            }
            YieldCompounding::Annual
            | YieldCompounding::Semiannual
            | YieldCompounding::Quarterly
            | YieldCompounding::Monthly
            | YieldCompounding::Weekly
            | YieldCompounding::Daily365
            | YieldCompounding::Daily360 => {
                let m = self.periods_per_year().expect("discrete");
                let base = 1.0 + y / m;
                if base <= 0.0 {
                    return Err(ModelError::BadInput);
                }
                Ok(base.powf(-m * t))
            }
        }
    }

    /// ∂DF/∂y for sensitivities (modified duration, convexity).
    pub fn d_discount_factor_dy(self, y: f64, t: f64) -> Result<f64, ModelError> {
        if t < 0.0 {
            return Err(ModelError::BadVariance);
        }
        if t == 0.0 {
            return Ok(0.0);
        }
        match self {
            YieldCompounding::Continuous => Ok(-t * (-y * t).exp()),
            YieldCompounding::Simple => {
                let denom = 1.0 + y * t;
                if denom <= 0.0 {
                    return Err(ModelError::BadInput);
                }
                Ok(-t / (denom * denom))
            }
            YieldCompounding::Annual
            | YieldCompounding::Semiannual
            | YieldCompounding::Quarterly
            | YieldCompounding::Monthly
            | YieldCompounding::Weekly
            | YieldCompounding::Daily365
            | YieldCompounding::Daily360 => {
                let m = self.periods_per_year().expect("discrete");
                let u = 1.0 + y / m;
                if u <= 0.0 {
                    return Err(ModelError::BadInput);
                }
                Ok(-t * u.powf(-m * t - 1.0))
            }
        }
    }

    /// ∂²DF/∂y².
    pub fn d2_discount_factor_dy2(self, y: f64, t: f64) -> Result<f64, ModelError> {
        if t < 0.0 {
            return Err(ModelError::BadVariance);
        }
        if t == 0.0 {
            return Ok(0.0);
        }
        match self {
            YieldCompounding::Continuous => Ok(t * t * (-y * t).exp()),
            YieldCompounding::Simple => {
                let denom = 1.0 + y * t;
                if denom <= 0.0 {
                    return Err(ModelError::BadInput);
                }
                Ok(2.0 * t * t / (denom * denom * denom))
            }
            YieldCompounding::Annual
            | YieldCompounding::Semiannual
            | YieldCompounding::Quarterly
            | YieldCompounding::Monthly
            | YieldCompounding::Weekly
            | YieldCompounding::Daily365
            | YieldCompounding::Daily360 => {
                let m = self.periods_per_year().expect("discrete");
                let u = 1.0 + y / m;
                if u <= 0.0 {
                    return Err(ModelError::BadInput);
                }
                let exp = -m * t - 2.0;
                Ok(t * (m * t + 1.0) * u.powf(exp) / m)
            }
        }
    }

    /// Map a quoted flat yield under `self` to a **constant** continuously-compounded
    /// zero that matches discounting at the **same** `t` (used for reporting).
    ///
    /// For simple compounding, a single equivalent continuous rate only matches
    /// one maturity; here `t_ref` should be a representative horizon (e.g. last
    /// cashflow time).
    pub fn to_continuous_equivalent(self, y_quoted: f64, t_ref: f64) -> Result<f64, ModelError> {
        if t_ref <= 0.0 {
            return Ok(y_quoted);
        }
        let df = self.discount_factor(y_quoted, t_ref)?;
        if df <= 0.0 {
            return Err(ModelError::BadInput);
        }
        Ok(-df.ln() / t_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discrete_matches_continuous_in_limit() {
        let y = 0.05;
        let t = 2.0;
        let df_c = YieldCompounding::Continuous.discount_factor(y, t).unwrap();
        let df_d = YieldCompounding::Daily365.discount_factor(y, t).unwrap();
        assert!((df_c - df_d).abs() < 5e-5, "df_c={df_c} df_d={df_d}");
    }

    #[test]
    fn simple_df_inverse() {
        let y = 0.04;
        let t = 1.5;
        let df = YieldCompounding::Simple.discount_factor(y, t).unwrap();
        assert!((df * (1.0 + y * t) - 1.0).abs() < 1e-12);
    }
}
