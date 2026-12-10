//! Phoenix memory-counter cutover flag (plan §2.1, risk register §7).
//!
//! When enabled, legacy `Payoff::Phoenix` uses the corrected memory semantics
//! (`use_legacy_memory = false`). Schema-driven pricing always compiles to
//! `PhoenixDecoupled`, which implements the fixed counter.

/// Returns true when the fixed Phoenix memory path is active.
///
/// Precedence: `STRP_PHOENIX_FIXED` env (1/true/on = enabled, 0/false/off = disabled),
/// then compile-time `strp_phoenix_fixed` feature, else default **enabled** (post-cutover).
pub fn strp_phoenix_fixed_enabled() -> bool {
    phoenix_fixed_from_value(std::env::var("STRP_PHOENIX_FIXED").ok().as_deref())
}

/// Resolve the flag from a raw `STRP_PHOENIX_FIXED` value; `None` means unset.
///
/// Pure counterpart of [`strp_phoenix_fixed_enabled`]. Tests assert on this instead
/// of mutating the env: the var is process-global, and `Payoff::Phoenix` reads the
/// flag through a serde default, so a test that flips it changes how sibling tests
/// running in parallel deserialize and price Phoenix notes.
pub fn phoenix_fixed_from_value(value: Option<&str>) -> bool {
    if let Some(v) = value {
        let v = v.trim();
        if v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off") {
            return false;
        }
        if v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on") {
            return true;
        }
    }
    cfg!(feature = "strp_phoenix_fixed") || default_phoenix_fixed()
}

#[inline]
fn default_phoenix_fixed() -> bool {
    // Post shadow-pricing cutover: fixed memory is the production default.
    true
}

/// Default for `Payoff::Phoenix::use_legacy_memory` when the field is omitted in JSON.
pub fn phoenix_default_use_legacy_memory() -> bool {
    !strp_phoenix_fixed_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_enabled_when_unset() {
        assert!(phoenix_fixed_from_value(None));
    }

    #[test]
    fn off_values_disable_fixed() {
        for v in ["0", "false", "FALSE", "off", "OFF", " off "] {
            assert!(!phoenix_fixed_from_value(Some(v)), "{v:?} should disable");
        }
    }

    #[test]
    fn on_values_enable_fixed() {
        for v in ["1", "true", "TRUE", "on", "ON", " on "] {
            assert!(phoenix_fixed_from_value(Some(v)), "{v:?} should enable");
        }
    }

    #[test]
    fn unrecognized_value_falls_back_to_default() {
        assert!(phoenix_fixed_from_value(Some("maybe")));
        assert!(phoenix_fixed_from_value(Some("")));
    }
}
