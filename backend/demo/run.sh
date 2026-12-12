#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target"
target="$(uname -m)-unknown-linux-musl"
RUSTFLAGS="-C strip=symbols" cargo build --locked --manifest-path crates/Cargo.toml --target "$target" -p trakkin-fixtures --examples
export TRAKKIN_FIXTURE_BINARIES="$CARGO_TARGET_DIR/$target/debug/examples"
exec cargo run --locked --manifest-path backend/Cargo.toml --features bundled --example demo -- "$@"
