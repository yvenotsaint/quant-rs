# payoff-dsl

Structured product payoff tree evaluated against simulated [`PricePath`](src/path_perf.rs) paths.

## Phoenix variants

| Variant | Use |
|---------|-----|
| `Phoenix` | Early-exit on trigger; memory coupon `coupon * (m+1)`. Set `use_legacy_memory: true` for pre-Phase-3 cumulative-unpaid semantics (shadow / parity). |
| `PhoenixDecoupled` | CIB-style `phoenix_autocall`: worst-of coupon/autocall, continuing coupon cashflows, avg-basket maturity loss. |

`BasketOp::Custom` is a weighted sum of asset performances; set `custom_weights` on `PhoenixDecoupled` (or pass weights into `basket_performance`).

Barriers in `PhoenixDecoupled` are **performance fractions** (0.90 = 90% of initial).

## Compile from pricing_schema

```bash
cargo test -p payoff-dsl --features strp-compile
```

```rust
use payoff_dsl::phoenix_decoupled_from_record;
```

## Asset keys

Multi-asset paths use `asset_1` … `asset_n`. Set `S(0)` via `insert(_, 0, s0)` or `set_initial`.
