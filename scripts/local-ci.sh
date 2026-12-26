#!/usr/bin/env bash
# local-ci.sh: the gate to run before opening or merging a PR. It runs the commands of
# .github/workflows/ci.yml plus the two CR-RUST-STD ratchets.
#
# Usage:
#   CR_SCRIPTS=<dir> scripts/local-ci.sh              # full gate
#   CR_SCRIPTS=<dir> scripts/local-ci.sh --offline    # use the local cargo cache only
#
# CR_SCRIPTS is the directory that holds check-cr-ratchet.py and check-conventions.sh.
# Counts may only fall; lower a baseline with `--ratchet-down`.

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1

# The compiler the baselines were measured with.
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-1.91.1}"

CARGO_EXTRA=()
while [ $# -gt 0 ]; do
    case "$1" in
        --offline) CARGO_EXTRA+=("--offline") ;;
        -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
        *) echo "unknown flag: $1" >&2; exit 2 ;;
    esac
    shift
done

fail=0
run_gate() {
    local name=$1
    shift
    printf '\n==> [local-ci] %s\n' "$name"
    if "$@"; then
        echo "PASS: $name"
    else
        echo "FAIL: $name" >&2
        fail=1
    fi
}

NO_ORACLE=(--exclude quantlib-sys --exclude ql-parity-tests)

run_gate "pure-quant dependency boundaries" \
    bash scripts/check-quant-boundaries.sh ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"}

run_gate "clock and lock ban" \
    bash scripts/check-quant-bans.sh ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"} --locked

# A gate that skips itself reads as a pass, so missing scripts are a failure.
if [ -f "${CR_SCRIPTS:-}/check-cr-ratchet.py" ] && [ -f "${CR_SCRIPTS:-}/check-conventions.sh" ]; then
    run_gate "CR-RUST-STD clippy ratchet" python3 "$CR_SCRIPTS/check-cr-ratchet.py" \
        --repo "$ROOT" --lib-only ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"}
    run_gate "CR-RUST-STD conventions ratchet" bash "$CR_SCRIPTS/check-conventions.sh" \
        --repo "$ROOT" --baseline cr-conventions-baseline.json
else
    echo "FAIL: check-cr-ratchet.py and check-conventions.sh not found; set CR_SCRIPTS" >&2
    fail=1
fi

run_gate "tests" cargo test ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"} --locked --workspace \
    --features quant-market/parallel "${NO_ORACLE[@]}"
run_gate "parity invariants" cargo test ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"} --locked -p ql-parity-tests
run_gate "clippy" cargo clippy ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"} --locked --workspace "${NO_ORACLE[@]}"
run_gate "docs" cargo doc ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"} --locked --workspace --no-deps "${NO_ORACLE[@]}"

echo
if [ "$fail" -eq 0 ]; then
    echo "local-ci: PASS"
else
    echo "local-ci: FAIL (do not merge)" >&2
fi
exit "$fail"
