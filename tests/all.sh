#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --quiet --locked --all-targets -- -D warnings
cargo test --quiet --locked
shellcheck tests/*.sh plugin/bin/talk
cargo build --quiet --locked
tests/run.sh
