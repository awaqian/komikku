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

# Featherlight ARM64 linker flags: dead-section GC, identical code folding, 16KB page alignment
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,--gc-sections -C link-arg=-Wl,--icf=all -C link-arg=-Wl,-z,max-page-size=16384"

cargo ndk \
  -t arm64-v8a \
  --platform 26 \
  -o "${OUT_DIR}" \
  build --release --locked --lib

# Extra strip pass for minimal .so footprint
SO_PATH="${OUT_DIR}/arm64-v8a/libkomikku_rust_core.so"
if command -v llvm-strip >/dev/null 2>&1 && [[ -f "${SO_PATH}" ]]; then
  llvm-strip --strip-all "${SO_PATH}" || true
fi

# Release strips the symbol table required by bindgen; build debug lib for metadata extraction.
cargo build --locked --lib
"${SCRIPT_DIR}/generate-bindings.sh"

echo "Built featherlight libkomikku_rust_core.so and generated Kotlin UniFFI bindings"
