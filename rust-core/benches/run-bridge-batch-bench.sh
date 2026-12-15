#!/usr/bin/env bash
# Host JVM benchmark for the UniFFI batch bridge.
#
# Builds the host release cdylib, compiles the real `RustCoreBridge.kt` facade
# plus the generated UniFFI binding against Android/Kotlin stubs, and runs the
# benchmark on a JVM. Every Rust number therefore includes the real
# JNA -> UniFFI -> Rust crossing cost, and every "legacy" number is the pure
# Kotlin path the batch replaces.
#
# Requirements: cargo, kotlinc (a JDK on PATH) and a `jna.jar`.
#   JNA_JAR=/path/to/jna.jar ./benches/run-bridge-batch-bench.sh 100 1000
#   KOTLINC=/path/to/kotlinc JNA_JAR=... ./benches/run-bridge-batch-bench.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RUST_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ROOT_DIR="$(cd "${RUST_DIR}/.." && pwd)"
BINDING="${ROOT_DIR}/app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt"
FACADE="${ROOT_DIR}/app/src/main/java/eu/kanade/tachiyomi/core/rust/RustCoreBridge.kt"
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
if [[ ! -f "${FACADE}" ]]; then
  echo "ERROR: facade missing: ${FACADE}" >&2
  exit 1
fi

KOTLIN_STDLIB="$(dirname "$(dirname "$(command -v "${KOTLINC}")")")/lib/kotlin-stdlib.jar"
ANDROID_JAR="${ANDROID_JAR:-${OUT_DIR}/android.jar}"
SERIALIZATION_PLUGIN="${SERIALIZATION_PLUGIN:-${OUT_DIR}/kotlin-serialization-compiler-plugin-embeddable.jar}"
SERIALIZATION_CORE="${SERIALIZATION_CORE:-${OUT_DIR}/kotlinx-serialization-core-jvm.jar}"

cd "${RUST_DIR}"
cargo build --release --locked --lib

# The facade references Android Bitmap/BitmapFactory and Compose's @Immutable.
# On the host those are stubbed: the batch paths this benchmark exercises never
# touch the Android framework (they are pure Rust + JNA), while the Kotlin
# fallback path is exercised through the pure-Kotlin helpers instead.
STUB_DIR="${OUT_DIR}/app/src/main/java"
mkdir -p "${STUB_DIR}/androidx/compose/runtime" "${STUB_DIR}/eu/kanade/tachiyomi/core/rust/uniffi"
cat >"${OUT_DIR}/Immutable.kt" <<'STUB'
package androidx.compose.runtime
annotation class Immutable
STUB
cp "${BINDING}" "${STUB_DIR}/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt"

mkdir -p "${OUT_DIR}/classes"
"${KOTLINC}" \
  -cp "${JNA_JAR}:${ANDROID_JAR}:${SERIALIZATION_CORE}" \
  -Xplugin="${SERIALIZATION_PLUGIN}" \
  "${SCRIPT_DIR}/BatchBridgeBench.kt" \
  "${FACADE}" \
  "${OUT_DIR}/Immutable.kt" \
  "${STUB_DIR}/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt" \
  -d "${OUT_DIR}/classes"

exec java \
  -Djna.library.path="${RUST_DIR}/target/release" \
  -cp "${OUT_DIR}/classes:${JNA_JAR}:${ANDROID_JAR}:${KOTLIN_STDLIB}:${SERIALIZATION_CORE}" \
  BatchBridgeBenchKt "$@"
