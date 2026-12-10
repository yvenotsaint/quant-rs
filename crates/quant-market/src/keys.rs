//! Strongly typed market identifiers used as keys in [`crate::MarketContext`] and [`crate::MarketGraph`].

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! string_key {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self(s.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_key!(
    /// Identifier for a discount, forwarding, or yield curve (e.g. `"rate:USD:SOFR"`).
    CurveId
);
string_key!(
    /// Identifier for an implied-volatility surface (e.g. `"vol:EQ:SPX"`).
    VolSurfaceId
);
string_key!(
    /// Identifier for an underlying spot price (e.g. `"SPX"`, `"SBER"`).
    SpotId
);
string_key!(
    /// Identifier for a credit hazard-rate curve (e.g. `"credit:SBER:RUB"`).
    HazardCurveId
);
string_key!(
    /// Identifier for an inflation term structure.
    InflationCurveId
);
string_key!(
    /// Identifier for a correlation matrix (e.g. `"corr:equity-basket"`).
    CorrelationId
);
string_key!(
    /// Identifier for an interest-rate or inflation index (e.g. `"RUONIA"`, `"SOFR"`).
    IndexId
);
string_key!(
    /// Identifier for a raw market quote in a [`crate::MarketGraph`] (e.g. `"swap:USD:SOFR:5Y"`).
    QuoteKey
);

/// Ordered FX currency pair (`base / quote`, e.g. `EUR/USD` = units of quote per 1 unit of base).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FxPair {
    pub base: String,
    pub quote: String,
}

impl FxPair {
    pub fn new(base: impl Into<String>, quote: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            quote: quote.into(),
        }
    }
}

impl fmt::Display for FxPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.base, self.quote)
    }
}
