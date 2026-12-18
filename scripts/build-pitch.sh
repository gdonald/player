#!/usr/bin/env bash
# Trunk post-build hook: builds the pitch shifter the audio worklet runs and
# puts it beside the client as pitch.wasm. It always builds in release mode,
# because it runs on the audio thread every 128 samples. Its own target
# directory keeps it apart from the client's builds. Its tests run natively.
set -euo pipefail

root="$TRUNK_SOURCE_DIR/../.."

cargo build --manifest-path "$root/Cargo.toml" -p player-pitch \
  --release --target wasm32-unknown-unknown --target-dir "$root/target/pitch"

cp "$root/target/pitch/wasm32-unknown-unknown/release/player_pitch.wasm" "$TRUNK_STAGING_DIR/pitch.wasm"
