#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Match the single-threaded GPUI Kit 0.11 web examples; wasm_thread requires
# nightly even though this viewer does not use shared memory or workers.
toolchain=nightly-2026-10-31
version=$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/"/,"",$3); print $3; exit}' Cargo.lock)
if [[ "$(wasm-bindgen --version 2>/dev/null || true)" != "wasm-bindgen $version" ]]; then
  echo "Install wasm-bindgen-cli $version (cargo install wasm-bindgen-cli --version =$version --locked)." >&2
  exit 1
fi
target="${CARGO_TARGET_DIR:-target}"
cargo +"$toolchain" rustc --locked --release -p jlivertool-ui --lib \
  --target wasm32-unknown-unknown --crate-type cdylib -- -C link-arg=-zstack-size=8388608
wasm-bindgen --target web --no-typescript --out-name panel --out-dir target/mobile-panel \
  "$target/wasm32-unknown-unknown/release/jlivertool_ui.wasm"
