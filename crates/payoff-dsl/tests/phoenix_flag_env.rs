//! `STRP_PHOENIX_FIXED` env plumbing for [`payoff_dsl::strp_phoenix_fixed_enabled`].
//!
//! Deliberately the only test in this file. Each integration-test file is its own
//! binary, hence its own process, so mutating the process-global env var here cannot
//! race anything, which it would in a binary with sibling tests, since
//! `Payoff::Phoenix::use_legacy_memory` resolves the flag through a serde default.
//!
//! Value resolution itself is covered by the pure `phoenix_fixed_from_value` unit
//! tests; this only pins the env → flag wiring.

#[test]
fn env_var_overrides_flag_default() {
    std::env::remove_var("STRP_PHOENIX_FIXED");
    assert!(payoff_dsl::strp_phoenix_fixed_enabled());
    assert!(!payoff_dsl::phoenix_default_use_legacy_memory());

    std::env::set_var("STRP_PHOENIX_FIXED", "0");
    assert!(!payoff_dsl::strp_phoenix_fixed_enabled());
    assert!(payoff_dsl::phoenix_default_use_legacy_memory());

    std::env::remove_var("STRP_PHOENIX_FIXED");
    assert!(payoff_dsl::strp_phoenix_fixed_enabled());
    assert!(!payoff_dsl::phoenix_default_use_legacy_memory());
}
