# A Rust QuantLib Guide (`quant-rs`)

Structured alongside Luigi Ballabio's *A QuantLib Guide* (`quantlibguide.com`), showing how each concept maps to idiomatic, lock-free Rust in `quant-rs`.

- [Chapter 1: A Taste of `quant-rs`](01-taste-of-quant-rs.md)
- Chapter 2: Dates, Calendars, Day-Count Conventions & Schedules (`pe-conventions`)
- Chapter 3: Immutable `MarketContext`, `BumpSpec` & Acyclic `MarketGraph` (`quant-market`)
- Chapter 4: Instruments & Pricing Engines (`quant-instruments`, `quant-engines`)
- Chapter 5: Interest-Rate Curves & `PiecewiseYieldCurve` Bootstrapping (`quant-curves`)
- Chapter 6: Bonds, Swaps, OIS & Historical Fixings (`quant-instruments::rates`, `quant-engines::rates`)
- Chapter 7: Numerical Greeks, Key-Rate DV01 & Parallel Scenarios (`quant-market::risk`)
- Chapter 8: Credit Curves & CDS (`quant-credit`)
- Chapter 9: Structured Products & Declarative Payoff DSL (`payoff-dsl`, `PayoffDslMcEngine`)
