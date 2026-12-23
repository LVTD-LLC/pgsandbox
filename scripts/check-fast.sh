#!/usr/bin/env bash
# Feedback on the selected features, using the checked-in query metadata.
set -euo pipefail
cd "$(dirname "$0")/.."
# The image must build with the compiler that CI and local builds use.
grep -q "^FROM rust:$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)-" Dockerfile ||
    { echo "Dockerfile and rust-toolchain.toml name different Rust versions" >&2; exit 1; }
cargo fmt --all --check
node --test app/tests/*.test.cjs
SQLX_OFFLINE=true cargo clippy --locked --workspace --all-targets -- -D warnings
