#!/usr/bin/env bash
# check-quant-boundaries.sh: enforce pure-quant crate dependency boundaries.
#
# Verifies that the pure-quant library crates have ZERO normal (non-dev)
# dependencies on async/network/telemetry runtimes (tokio, tonic, sqlx, redis,
# async-nats, prometheus, axum, reqwest, hyper).
#
# Usage:
#   scripts/check-quant-boundaries.sh              # normal run
#   scripts/check-quant-boundaries.sh --offline    # pass extra flags to cargo tree

set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

PURE_QUANT_CRATES=(
  pe-conventions
  quant-math
  quant-curves
  quant-surfaces
  quant-market
  quant-instruments
  quant-engines
  quant-models
  quant-mc
  quant-pde
  quant-calib
  quant-credit
  quant-rates-models
  quant-payoffs
  quant-risk
  payoff-dsl
)

BANNED_PATTERN='^(tokio|tonic|sqlx|redis|async-nats|prometheus|axum|reqwest|hyper)[[:space:]]'

failures=0

for crate in "${PURE_QUANT_CRATES[@]}"; do
  tree_out=$(cargo tree "$@" -e normal --prefix none -p "$crate")
  hits=$(printf '%s\n' "$tree_out" | grep -E "$BANNED_PATTERN" || true)
  if [[ -n "$hits" ]]; then
    echo "FAIL: pure-quant crate '$crate' depends on banned platform/runtime crate(s):" >&2
    printf '  %s\n' "$hits" >&2
    failures=$((failures + 1))
  else
    echo "OK: $crate"
  fi
done

if [[ "$failures" -gt 0 ]]; then
  echo "FAILED: ${failures} pure-quant crate(s) violated dependency boundaries." >&2
  exit 1
fi

echo "All ${#PURE_QUANT_CRATES[@]} pure-quant crates satisfy dependency boundaries."
