# RUST50 — sync

Baseline 616163ae. Checkpoint warisan 55315936, ea3ceb27 dan f79934ba dipertahankan. Merge memakai panjang daftar asli seperti SyncService.kt:260 (seed 1511784451 kasus 8). URL duplikat bisa membuat sourceOrder berubah pada merge kedua, stabil pada ketiga. Diff menggunakan peta per URL.

## Rust boundary
- `rust-core/src/download_plan.rs` owns pure filtering, stable source-order scheduling, duplicate suppression, warning metrics and move-to-front. Filesystem, WorkManager and Download objects remain Kotlin.
- `rust-core/src/sync_diff.rs` owns URL-keyed chapter merge and minimal add/remove/update patch. Sync transport and model mutation remain Kotlin.
- `rust-core/src/tracker_payload.rs` owns AniList status/score mapping, GraphQL envelope, MAL ordered form pairs. HTTP, OAuth and date/timezone conversion remain Kotlin.
- `rust-core/sync-ffi` provides UniFFI scaffolding and a small `download_ids(String) -> Option<Vec<i64>>` boundary. Kotlin integration is intentionally deferred until generated bindings are wired in CI.

## Tests and measured evidence
- `cargo test -q` in root `rust-core`: 106 tests passed before the duplicate-URL correction, then the full suite was rerun after the correction.
- `cargo test -q sync_diff`: 14 tests passed after reproducing seed 1511784451 and matching Kotlin's raw list-length rule.
- `cargo clippy --all-targets -- -D warnings`: passed in the sync diff checkpoint.
- `cargo test -q --test download` in `rust-core/sync-ffi`: 1 proptest passed. Invariant covers stable descending order and no starvation of eligible chapters.
- UniFFI isolated crate builds offline. Generated Kotlin bindings and Android compilation require CI JDK/SDK.
- Dedicated before/after timing for this region is not claimed because the existing benchmark fixtures cover translation queue/image paths, and the VM was overloaded during the new fixture build. No Kotlin-to-Rust runtime speedup is asserted.

## Deliberate non-migrations
- Existing Kotlin `Downloader`, `SyncManager`/`SyncService`, AniList and MAL HTTP classes remain live and are the fallback. No behavior was removed.
- Full Kotlin adoption is deferred because this VM lacks the Android JDK/SDK and the shared JNI bridge has no generated UniFFI Kotlin artifact yet.

## Risks
- Duplicate URL merge semantics are subtle. Raw list length is now covered by a deterministic failing seed and property suite.
- `download_ids` returns `None` on malformed JSON, requiring Kotlin fallback handling when bindings are integrated.
- Benchmark numbers for this sector remain an evidence gap and should be collected in CI on a stable runner before switching production paths.
