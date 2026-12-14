#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
LIBRARY_PATH="${1:-${SCRIPT_DIR}/target/debug/libkomikku_rust_core.so}"
KOTLIN_OUT_DIR="${ROOT_DIR}/app/src/main/java"

if [[ ! -f "${LIBRARY_PATH}" ]]; then
  echo "ERROR: UniFFI metadata library not found: ${LIBRARY_PATH}" >&2
  exit 1
fi

cargo run \
  --manifest-path "${SCRIPT_DIR}/Cargo.toml" \
  --locked \
  --features cli \
  --bin uniffi-bindgen \
  -- generate \
  --library "${LIBRARY_PATH}" \
  --language kotlin \
  --out-dir "${KOTLIN_OUT_DIR}" \
  --config "${SCRIPT_DIR}/uniffi.toml" \
  --no-format
