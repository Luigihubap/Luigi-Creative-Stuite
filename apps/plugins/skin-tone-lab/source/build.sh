#!/bin/sh
# Builds the Skin Tone Lab plug-in (needs Rust with the wasm32 target: rustup target add wasm32-unknown-unknown)
set -eu
cd "$(dirname "$0")"
cargo test --release
cargo build --release --target wasm32-unknown-unknown --lib
cp target/wasm32-unknown-unknown/release/skin_tone_lab.wasm org.luigi.skin-tone-lab.wasm
echo "built org.luigi.skin-tone-lab.wasm ($(wc -c < org.luigi.skin-tone-lab.wasm) bytes)"
