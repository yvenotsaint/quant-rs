# QuantLib Submodule

This directory contains the QuantLib git submodule when the `build-ql` feature is enabled.

## Setup

```bash
cd pricing-engine/crates/quantlib-sys
git submodule add https://github.com/lballabio/QuantLib.git vendor/quantlib
cd vendor/quantlib
git checkout QuantLib-v1.37
cd ../..
```

## Build

```bash
# Build with QuantLib FFI (requires cmake >= 3.15, C++17 compiler)
cargo build -p quantlib-sys --features build-ql

# Build with stubs only (no cmake/C++ required)
cargo build -p quantlib-sys
```

## Architecture

- `src/lib.rs` — Rust API + `#[cxx::bridge]` (gated on `build-ql`)
- `src/ql_bridge.h` — C++ declarations for the cxx bridge
- `src/ql_bridge.cc` — cxx bridge implementation (links to QuantLib)
- `src/ql_wrapper.cc` — Higher-level QuantLib wrappers (built by cmake)
- `CMakeLists.txt` — Builds QuantLib as a static library

## Thread Safety

QuantLib uses a process-global `Settings::instance()`. The `QuantLibContext`
type enforces per-thread isolation — each thread gets its own evaluation
date. Handle types (`QlYtsHandle`, `QlVtsHandle`) are `!Send` to prevent
cross-thread usage.
