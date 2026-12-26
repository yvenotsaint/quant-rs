#!/usr/bin/env bash
# check-quant-bans.sh: fails on a clock read or a blocking lock in library code. The list is
# in clippy.toml; test code may read the clock. Extra flags go to cargo clippy.

set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1

# A build failure must not read as zero findings.
if ! OUTPUT=$(cargo clippy "$@" --workspace --exclude quantlib-sys --exclude ql-parity-tests --lib 2>&1); then
    printf '%s\n' "$OUTPUT" | tail -n 25 >&2
    echo "FAIL: cargo clippy did not complete" >&2
    exit 1
fi

if printf '%s\n' "$OUTPUT" | grep -A3 'use of a disallowed' >&2; then
    exit 1
fi
echo "no clock reads or locks in library code"
