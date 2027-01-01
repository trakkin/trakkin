#!/usr/bin/env bash
set -euo pipefail

out=${1:?Specify the release asset directory}
mkdir -p "$out"

# The checker has no native dependencies. Both musl targets can use Rust's bundled linker.
cargo build --locked --release --manifest-path crates/Cargo.toml \
    -p trakkin-provider-sdk --features testing --bin trakkin-provider-conformance \
    --target-dir target --target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl \
    --config 'target.x86_64-unknown-linux-musl.linker="rust-lld"' \
    --config 'target.aarch64-unknown-linux-musl.linker="rust-lld"'

cp target/x86_64-unknown-linux-musl/release/trakkin-provider-conformance "$out/trakkin-provider-conformance-linux-amd64"
cp target/aarch64-unknown-linux-musl/release/trakkin-provider-conformance "$out/trakkin-provider-conformance-linux-arm64"
