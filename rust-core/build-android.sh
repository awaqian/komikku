#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="${SCRIPT_DIR}/../app/src/main/jniLibs"

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "ERROR: cargo-ndk not found on PATH."
  echo "Install with: cargo install cargo-ndk"
  exit 1
fi

if [[ -z "${ANDROID_NDK_HOME:-}" && -z "${NDK_HOME:-}" ]]; then
  echo "ERROR: ANDROID_NDK_HOME (or NDK_HOME) is not set."
  echo "Install Android NDK (e.g. 27.x/28.x) and export ANDROID_NDK_HOME before building .so libraries."
  exit 1
fi

mkdir -p "${OUT_DIR}"
cd "${SCRIPT_DIR}"

cargo ndk \
  -t arm64-v8a \
  --platform 26 \
  -o "${OUT_DIR}" \
  build --release --locked --lib

# Release strips the symbol table required by bindgen.
cargo build --locked --lib
"${SCRIPT_DIR}/generate-bindings.sh"

echo "Built libkomikku_rust_core.so and generated Kotlin UniFFI bindings"
