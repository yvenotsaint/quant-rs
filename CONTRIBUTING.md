# Contributing to quant-rs

1. **Zero `unsafe` in library crates:** All published library crates enforce `#![forbid(unsafe_code)]` (except explicit opt-in `simd` features where applicable).
2. **Pure-quant dependency boundary:** Run `./scripts/check-quant-boundaries.sh` before opening a PR — no async runtimes, network clients, or telemetry stacks in library crates.
3. **QuantLib C++ Parity:** New instruments, curves, or engines should add a matching test case to `crates/ql-parity-tests/tests/parity_suites.rs` with explicit numerical tolerances against QuantLib C++ v1.38.
4. **Formatting & Lints:** `cargo fmt --check && cargo clippy --workspace --all-targets`.
