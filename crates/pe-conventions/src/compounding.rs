//! Interest-rate compounding and discounting conventions.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::ConventionError;

/// Canonical interest-rate / yield compounding conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Compounding {
    /// `DF(t) = 1 / (1 + r * t)`.
    Simple,
    /// `DF(t) = exp(-r * t)`.
    #[default]
    Continuous,
    /// `DF(t) = (1 + r)^(-t)`.
    Annual,
    /// `DF(t) = (1 + r/2)^(-2t)`.
    Semiannual,
    /// `DF(t) = (1 + r/4)^(-4t)`.
    Quarterly,
    /// `DF(t) = (1 + r/12)^(-12t)`.
    Monthly,
    /// `DF(t) = (1 + r/52)^(-52t)`.
    Weekly,
    /// `DF(t) = (1 + r/365)^(-365t)`.
    Daily365,
    /// `DF(t) = (1 + r/360)^(-360t)`.
    Daily360,
    /// `DF(t) = (1 + r/252)^(-252t)`.
    Daily252,
}

impl Compounding {
    #[inline]
    pub fn periods_per_year(self) -> Option<f64> {
        match self {
            Self::Simple | Self::Continuous => None,
            Self::Annual => Some(1.0),
            Self::Semiannual => Some(2.0),
            Self::Quarterly => Some(4.0),
            Self::Monthly => Some(12.0),
            Self::Weekly => Some(52.0),
            Self::Daily365 => Some(365.0),
            Self::Daily360 => Some(360.0),
            Self::Daily252 => Some(252.0),
        }
    }

    pub fn from_label(label: &str) -> Result<Self, ConventionError> {
        let norm: String = label
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect();
        match norm.as_str() {
            "SIMPLE" => Ok(Self::Simple),
            "CONTINUOUS" | "CONT" => Ok(Self::Continuous),
            "ANNUAL" | "ANNUALLY" | "EFFECTIVE" => Ok(Self::Annual),
            "SEMIANNUAL" | "SEMI" | "SA" => Ok(Self::Semiannual),
            "QUARTERLY" | "Q" => Ok(Self::Quarterly),
            "MONTHLY" | "M" => Ok(Self::Monthly),
            "WEEKLY" | "W" => Ok(Self::Weekly),
            "DAILY365" | "DAILY" => Ok(Self::Daily365),
            "DAILY360" => Ok(Self::Daily360),
            "DAILY252" => Ok(Self::Daily252),
            _ => Err(ConventionError::UnsupportedCompounding(
                label.trim().to_string(),
            )),
        }
    }

    /// Discount factor `DF(t)` at nominal rate `r` for horizon `t` years.
    pub fn discount_factor(self, r: f64, t: f64) -> Result<f64, ConventionError> {
        if !r.is_finite() || !t.is_finite() || t < 0.0 {
            return Err(ConventionError::InvalidTimeOrRate);
        }
        if t == 0.0 {
            return Ok(1.0);
        }
        match self {
            Self::Continuous => Ok((-r * t).exp()),
            Self::Simple => {
                let denom = 1.0 + r * t;
                if denom <= 0.0 {
                    return Err(ConventionError::InvalidTimeOrRate);
                }
                Ok(1.0 / denom)
            }
            _ => {
                let m = self.periods_per_year().expect("discrete compounding");
                let base = 1.0 + r / m;
                if base <= 0.0 {
                    return Err(ConventionError::InvalidTimeOrRate);
                }
                Ok(base.powf(-m * t))
            }
        }
    }

    /// Compounding factor `CF(t) = 1 / DF(t)`.
    pub fn compound_factor(self, r: f64, t: f64) -> Result<f64, ConventionError> {
        let df = self.discount_factor(r, t)?;
        Ok(1.0 / df)
    }

    /// First derivative `d(DF)/dr`.
    pub fn d_discount_factor_dr(self, r: f64, t: f64) -> Result<f64, ConventionError> {
        if !r.is_finite() || !t.is_finite() || t < 0.0 {
            return Err(ConventionError::InvalidTimeOrRate);
        }
        if t == 0.0 {
            return Ok(0.0);
        }
        match self {
            Self::Continuous => Ok(-t * (-r * t).exp()),
            Self::Simple => {
                let denom = 1.0 + r * t;
                if denom <= 0.0 {
                    return Err(ConventionError::InvalidTimeOrRate);
                }
                Ok(-t / (denom * denom))
            }
            _ => {
                let m = self.periods_per_year().expect("discrete compounding");
                let u = 1.0 + r / m;
                if u <= 0.0 {
                    return Err(ConventionError::InvalidTimeOrRate);
                }
                Ok(-t * u.powf(-m * t - 1.0))
            }
        }
    }

    /// Second derivative `d^2(DF)/dr^2`.
    pub fn d2_discount_factor_dr2(self, r: f64, t: f64) -> Result<f64, ConventionError> {
        if !r.is_finite() || !t.is_finite() || t < 0.0 {
            return Err(ConventionError::InvalidTimeOrRate);
        }
        if t == 0.0 {
            return Ok(0.0);
        }
        match self {
            Self::Continuous => Ok(t * t * (-r * t).exp()),
            Self::Simple => {
                let denom = 1.0 + r * t;
                if denom <= 0.0 {
                    return Err(ConventionError::InvalidTimeOrRate);
                }
                Ok(2.0 * t * t / (denom * denom * denom))
            }
            _ => {
                let m = self.periods_per_year().expect("discrete compounding");
                let u = 1.0 + r / m;
                if u <= 0.0 {
                    return Err(ConventionError::InvalidTimeOrRate);
                }
                Ok(t * (m * t + 1.0) * u.powf(-m * t - 2.0) / m)
            }
        }
    }

    /// Implied nominal rate `r` corresponding to discount factor `df` at horizon `t > 0`.
    pub fn implied_rate(self, df: f64, t: f64) -> Result<f64, ConventionError> {
        if !df.is_finite() || df <= 0.0 || !t.is_finite() || t <= 0.0 {
            return Err(ConventionError::InvalidTimeOrRate);
        }
        match self {
            Self::Continuous => Ok(-df.ln() / t),
            Self::Simple => Ok((1.0 / df - 1.0) / t),
            _ => {
                let m = self.periods_per_year().expect("discrete compounding");
                Ok(m * (df.powf(-1.0 / (m * t)) - 1.0))
            }
        }
    }

    /// Convert a rate `r` from `self` compounding to `target` compounding at horizon `t_ref`.
    pub fn convert_rate(
        self,
        r: f64,
        target: Compounding,
        t_ref: f64,
    ) -> Result<f64, ConventionError> {
        if self == target {
            return Ok(r);
        }
        if t_ref <= 0.0 {
            return Err(ConventionError::InvalidTimeOrRate);
        }
        let df = self.discount_factor(r, t_ref)?;
        target.implied_rate(df, t_ref)
    }

    /// Equivalent continuously compounded rate at horizon `t_ref`.
    pub fn to_continuous_equivalent(self, r: f64, t_ref: f64) -> Result<f64, ConventionError> {
        if t_ref <= 0.0 {
            return Ok(r);
        }
        self.convert_rate(r, Self::Continuous, t_ref)
    }
}

impl FromStr for Compounding {
    type Err = ConventionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_label(s)
    }
}

impl fmt::Display for Compounding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Simple => "SIMPLE",
            Self::Continuous => "CONTINUOUS",
            Self::Annual => "ANNUAL",
            Self::Semiannual => "SEMIANNUAL",
            Self::Quarterly => "QUARTERLY",
            Self::Monthly => "MONTHLY",
            Self::Weekly => "WEEKLY",
            Self::Daily365 => "DAILY_365",
            Self::Daily360 => "DAILY_360",
            Self::Daily252 => "DAILY_252",
        };
        f.write_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_conversion_roundtrip_all_modes() {
        let modes = [
            Compounding::Simple,
            Compounding::Continuous,
            Compounding::Annual,
            Compounding::Semiannual,
            Compounding::Quarterly,
            Compounding::Monthly,
            Compounding::Weekly,
            Compounding::Daily365,
            Compounding::Daily360,
            Compounding::Daily252,
        ];
        for from in modes {
            for to in modes {
                let r1 = 0.08;
                let t = 2.5;
                let r2 = from.convert_rate(r1, to, t).unwrap();
                let back = to.convert_rate(r2, from, t).unwrap();
                assert!((r1 - back).abs() < 1e-12, "from={from} to={to}");
            }
        }
    }

    #[test]
    fn derivatives_match_finite_differences() {
        let eps1 = 1e-6;
        let eps2 = 1e-5;
        let r = 0.065;
        let t = 3.25;
        for mode in [
            Compounding::Simple,
            Compounding::Continuous,
            Compounding::Annual,
            Compounding::Semiannual,
            Compounding::Daily365,
        ] {
            let df_up = mode.discount_factor(r + eps1, t).unwrap();
            let df_dn = mode.discount_factor(r - eps1, t).unwrap();
            let fd1 = (df_up - df_dn) / (2.0 * eps1);
            let d1 = mode.d_discount_factor_dr(r, t).unwrap();

            let d1_up = mode.d_discount_factor_dr(r + eps2, t).unwrap();
            let d1_dn = mode.d_discount_factor_dr(r - eps2, t).unwrap();
            let fd2 = (d1_up - d1_dn) / (2.0 * eps2);
            let d2 = mode.d2_discount_factor_dr2(r, t).unwrap();
            assert!((fd1 - d1).abs() < 1e-7, "mode={mode} fd1={fd1} d1={d1}");
            assert!((fd2 - d2).abs() < 1e-6, "mode={mode} fd2={fd2} d2={d2}");
        }
    }
}
