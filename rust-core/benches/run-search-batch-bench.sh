#!/usr/bin/env bash
# Host JVM benchmark for the search batch bridge.
#
# Builds the host release cdylib, compiles `SearchBatchBench.kt` against the
# generated UniFFI binding and runs it on the JVM, so every Rust number includes
# the real JNA/UniFFI bridge cost.
#
# Requirements: cargo, kotlinc (a JDK on PATH) and a `jna.jar`.
#   JNA_JAR=/path/to/jna.jar ./benches/run-search-batch-bench.sh 100 1000
#   KOTLINC=/path/to/kotlinc JNA_JAR=... ./benches/run-search-batch-bench.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RUST_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ROOT_DIR="$(cd "${RUST_DIR}/.." && pwd)"
BINDING="${ROOT_DIR}/app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt"
OUT_DIR="${RUST_DIR}/target/hostbench"

KOTLINC="${KOTLINC:-kotlinc}"
if ! command -v "${KOTLINC}" >/dev/null 2>&1; then
  echo "ERROR: kotlinc not found; set KOTLINC=/path/to/kotlinc" >&2
  exit 1
fi
if [[ -z "${JNA_JAR:-}" ]]; then
  echo "ERROR: set JNA_JAR=/path/to/jna.jar (the app pins JNA 5.19.1)" >&2
  exit 1
fi
if [[ ! -f "${BINDING}" ]]; then
  echo "ERROR: generated binding missing: ${BINDING}" >&2
  exit 1
fi

KOTLIN_STDLIB="$(dirname "$(dirname "$(command -v "${KOTLINC}")")")/lib/kotlin-stdlib.jar"

cd "${RUST_DIR}"
cargo build --release --locked --lib

mkdir -p "${OUT_DIR}"
"${KOTLINC}" \
  -cp "${JNA_JAR}" \
  "${SCRIPT_DIR}/SearchBatchBench.kt" \
  "${BINDING}" \
  -d "${OUT_DIR}/search-batch-bench.jar"

exec java \
  -Djna.library.path="${RUST_DIR}/target/release" \
  -cp "${OUT_DIR}/search-batch-bench.jar:${JNA_JAR}:${KOTLIN_STDLIB}" \
  SearchBatchBenchKt "$@"
