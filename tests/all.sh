#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
shellcheck tests/*.sh plugin/bin/talk
cargo clippy --quiet --locked --all-targets -- -D warnings
cargo test --quiet --locked --no-run
cargo build --quiet --locked
cargo test --quiet --locked &
unit=$!
tests/run.sh &
end_to_end=$!
failed=0
wait "$unit" || failed=1
wait "$end_to_end" || failed=1
exit "$failed"
