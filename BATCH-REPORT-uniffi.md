# BATCH-REPORT — wilayah jembatan (UniFFI bridge)

Branch: `batch-uniffi` (worktree `komikku-batch-uniffi`)
Baseline: `5987d746` (`integrator: reader_ffi example di balik feature cli`)
Status: selesai, tree bersih, tanpa `git push`.

## 1. Baseline

Audit 12 export UniFFI live di `rust-core/src/uniffi_api.rs` dan pemanggil Kotlin:

| Export | Pemanggil Kotlin | Pola |
|---|---|---|
| `coreVersion` | `RustCoreBridge` (`isNativeLoaded`) | sekali per proses |
| `pageBytesHash` | `ChapterTranslationManager.processPageJob` | 1 panggilan per halaman |
| `translationCacheKey` | `ChapterTranslationManager.processPageJob` | 1 panggilan per halaman |
| `decodeAndResize` | reader image pipeline | 1 gambar per panggilan |
| `detectBubbleCandidates` | `PageOcrEngine.extractRegionsOnDevice` | 1 halaman per panggilan |
| `layoutBubbles` | `TranslationOverlayLayer` | 1 halaman per komposisi |
| `queueEnqueueChapter` | `ChapterTranslationManager` | 1 list per chapter (sudah list) |
| `queueReprioritize` | `ChapterTranslationManager` | 1 panggilan per chapter |
| `queueNextJob` | `ChapterTranslationManager.launchWorkersIfNeeded` | 1 panggilan per halaman |
| `queueMarkDone` | `ChapterTranslationManager.launchWorkersIfNeeded` | 1 panggilan per halaman |
| `queueCancelChapter` | `ChapterTranslationManager.stopWorkersAndCancelQueue` | 1 panggilan per chapter |
| `queueProgress` | `ChapterTranslationManager.refreshProgressFromRust` | 1 panggilan per halaman |

Baseline RUST50 (ns/op, host bench) menunjukkan overhead UniFFI/JNI lebih mahal dari Kotlin untuk 6 dari 7 operasi yang diukur; `layoutBubbles` satu-satunya yang menang. Bench BATCH ini mengukur jalur batch lengkap (termasuk overhead UniFFI) terhadap jalur Kotlin lama.

## 2. Batch API yang ditambahkan

Semua di `rust-core/src/uniffi_api.rs`, satu panggilan UniFFI per list/dokumen, urutan hasil = urutan request:

| Export | Signature | Menggantikan |
|---|---|---|
| `page_hashes_batch` | `Vec<Vec<u8>> -> Vec<String>` | N x `pageBytesHash` |
| `cache_keys_batch` | `Vec<CacheKeyRequest> -> Vec<String>` | N x `translationCacheKey` |
| `prepare_page_keys_batch` | `Vec<PageKeyRequest> -> Vec<PageKeyResult>` | N x (`pageBytesHash` + `translationCacheKey`) dalam 1 crossing |
| `detect_bubbles_batch` | `Vec<PageDetectRequest> -> Vec<PageDetectResult>` | N x `detectBubbleCandidates` |
| `layout_bubbles_batch` | `Vec<PageLayoutRequest> -> Vec<PageLayoutResult>` | N x `layoutBubbles` |
| `queue_next_jobs` | `i32 -> Vec<TranslationJobSpec>` | N x `queueNextJob` (satu snapshot) |
| `queue_mark_done_batch` | `Vec<JobOutcome> -> Vec<TranslationProgress>` | N x `queueMarkDone` + progress |
| `queue_progress_batch` | `Vec<i64> -> Vec<TranslationProgress>` | N x `queueProgress` |
| `queue_tick` | `(next_limit, Vec<JobOutcome>, Vec<i64>) -> QueueBatchTick` | markDone + progress + nextJob per halaman dalam 1 crossing |

`queue_tick` memakai urutan snapshot `mark_done -> progress -> next_jobs` agar progress yang dilaporkan adalah progress setelah job selesai dan sebelum job berikutnya diambil.

Facade `RustCoreBridge.kt` (di dalam `// KMK -->`):

- `pageKeys(List<RustPageKeyRequest>): List<RustPageKey>` — native memanggil `preparePageKeysBatch`, fallback Kotlin memanggil `hashPageBytes` + `translationCacheKey` per item.
- `pageKey(...)` — delegasi ke `pageKeys(listOf(...)).first()`.
- `tickQueue(done, nextLimit = 1, progressChapters = emptyList()): RustQueueTick` — native memanggil `queueTick`, fallback `FallbackQueue` meniru urutan markDone -> snapshot progress -> nextJob, dibatasi `MAX_BATCH_LIMIT = 64`.

## 3. Wiring ke pemanggil produksi

**TIDAK ADA wiring produksi.** Sesuai aturan eksplisit: bila bench menunjukkan batch masih lebih lambat dari Kotlin, jangan wire — laporkan angkanya.

File produksi yang tidak diubah:

- `ChapterTranslationManager.kt` (page key + queue worker)
- `TranslationOverlayLayer.kt` (layout 1 halaman per komposisi, tidak ada loop list)
- `PageOcrEngine.kt` (detect 1 halaman per panggilan, tidak ada loop list)

Facade batch tersedia dan teruji, tetapi belum dipakai pemanggil produksi.

## 4. Bench: batch Rust (termasuk overhead UniFFI) vs Kotlin lama

Harness: `rust-core/benches/BatchBridgeBench.kt` + `rust-core/benches/run-bridge-batch-bench.sh`.
Host JVM JDK 17, native library release (`cargo build --release --locked --lib`), JNA + UniFFI overhead termasuk di dalam angka. Halaman 65.536 byte, `target_lang=ja`, `model_id=model:on-device-ltr`, `prompt_version=2`. Warmup 2, median 5 sampel. Setup/cleanup queue (enqueue, reprioritize, cancel) di luar region timed; yang diukur hanya loop worker per halaman. `queue.batchRust` memanggil `tickQueue` per halaman (done 1 job + progress chapter + nextLimit 1), karena itu bentuk wiring yang mempertahankan perilaku worker/progress yang ada.

Perintah:

```bash
PATH="$HOME/.cargo/bin:/home/hatch/toolchain/jdk17/bin:$PATH" \
KOTLINC=/home/hatch/tools/kotlinc/bin/kotlinc \
JNA_JAR=/home/hatch/tools/jars/jna.jar \
bash rust-core/benches/run-bridge-batch-bench.sh 100 1000
```

Tiga run berturut-turut (ms/list; ns/item = ms/list * 1e6 / items):

| Label | items | Run A | Run B | Run C |
|---|---:|---:|---:|---:|
| pageKeys.legacyKotlin | 100 | 11.057 | 13.032 | 9.441 |
| pageKeys.singularRust | 100 | 30.556 | 34.642 | 33.786 |
| pageKeys.batchRust | 100 | 24.454 | 24.738 | 25.690 |
| queue.legacyKotlin | 100 | 0.109 | 0.195 | 0.105 |
| queue.singularRust | 100 | 3.636 | 1.655 | 3.256 |
| queue.batchRust | 100 | 2.771 | 2.229 | 3.679 |
| pageKeys.legacyKotlin | 1000 | 73.164 | 74.187 | 79.138 |
| pageKeys.singularRust | 1000 | 267.714 | 278.002 | 307.569 |
| pageKeys.batchRust | 1000 | 282.644 | 317.384 | 303.036 |
| queue.legacyKotlin | 1000 | 3.152 | 0.887 | 1.055 |
| queue.singularRust | 1000 | 33.417 | 39.622 | 24.241 |
| queue.batchRust | 1000 | 22.742 | 43.626 | 31.026 |

Kesimpulan bench:

- **pageKeys**: batch 1 halaman = 1 crossing menggantikan 2 crossing, jadi batch ~20-30% lebih cepat dari singular Rust pada 100 item, tetapi tetap **2-4x lebih lambat dari Kotlin lama** (24-26 ms vs 9-13 ms per 100; 282-317 ms vs 73-79 ms per 1000).
- **queue**: `tickQueue` per halaman memangkas 3 crossing menjadi 1 sehingga ~20-40% lebih cepat dari singular Rust pada 1000 item, tetapi tetap **7-45x lebih lambat dari Kotlin lama** (2.2-3.7 ms vs 0.10-0.20 ms per 100; 23-44 ms vs 0.9-3.2 ms per 1000).
- Kontrak harness lolos: `pageKeys batch == singularRust`; urutan job queue sama dengan `LegacyQueue` dan progress akhir `total=32, completed=32, failed=0, pending=0`.
- Catatan memori: batch 1000 halaman 64 KiB berarti satu RustBuffer ~64 MiB; halaman reader nyata bisa lebih besar, jadi batch penuh per chapter berisiko lonjakan memori.

## 5. Property test

Di `rust-core/src/uniffi_api.rs` + seed regresi `rust-core/proptest-regressions/uniffi_api.txt` (8 baris seed, termasuk `cc58f342`, `cc58eda5`):

- `hashes_and_cache_keys_batch_match_per_item_results`
- `layout_bubbles_batch_matches_per_item_results_and_keeps_order`
- `detect_bubbles_batch_matches_per_item_results`
- `queue_next_jobs_batch_pops_exactly_like_repeated_single_pops`
- `queue_mark_done_batch_matches_per_item_results_and_reports_each_chapter`
- `queue_tick_snapshots_progress_before_the_next_handout`
- proptest `batch_page_keys_equal_per_item_results`
- proptest `batch_layout_equal_per_item_results`
- proptest `batch_queue_equal_per_item_results` (memakai `queue_test_guard()` untuk mengosongkan queue global)

Semua menguji `batch([x...]) == [per_item(x)...]` dalam Rust, urutan terjaga, dan error/clamp konsisten.

## 6. Yang tidak di-wire dan alasannya

| Kandidat | Alasan |
|---|---|
| `ChapterTranslationManager` page key -> `pageKeys` | Batch masih 2-4x lebih lambat dari Kotlin lama di 100/1000 item; payload batch besar (~64 MiB untuk 1000 x 64 KiB). |
| `ChapterTranslationManager` worker queue -> `tickQueue` | Per halaman masih 7-45x lebih lambat dari Kotlin lama. Chunking beberapa job per tick akan mengubah granularitas update progress dan paralelisme 2 worker, jadi tidak identik. |
| `TranslationOverlayLayer` -> `layoutBubblesBatch` | Pemanggil saat ini 1 halaman per komposisi; tidak ada loop list untuk di-batch. |
| `PageOcrEngine` -> `detectBubblesBatch` | Pemanggil saat ini 1 halaman per panggilan; tidak ada loop list untuk di-batch. |
| `RustCoreBridge.pageKey` -> pemanggil produksi | API singular fusi sudah ada, tetapi tetap kalah dari Kotlin lama; aturan bench-gate berlaku sama. |

## 7. Risiko

- **Hash fallback beda algoritma (pre-existing RUST50)**: fallback Kotlin memakai SHA-256 hex, native memakai BLAKE3 hex. Cache key bersifat opaque; property test hanya menjamin batch == per-item di dalam Rust, bukan kesetaraan lintas jalur fallback/native.
- **Checksum binding**: `komikku_rust_core.kt` di-regenerate untuk export batch; `queue_tick` sempat punya checksum lama `43095`, sudah disinkronkan ke `11208` (commit `aa46d5f7`). Regenerasi penuh juga menarik export `search.rs` dan backup yang sudah ada di crate serta mengurutkan ulang record; diff binding besar dan berpotensi bentrok dengan agen lain — integrator perlu resolve.
- **Memori batch**: `Vec<PageKeyRequest>` menyalin semua byte halaman ke RustBuffer; batasi ukuran batch di produksi bila nanti dipakai.
- **Queue global**: `queue_tick` dan batch queue lain memakai state global yang sama dengan export singular; property test memakai guard, tetapi test paralel baru bisa saling mempengaruhi.
- **Kotlin production tidak diubah**, jadi spotless/compile Kotlin tidak terpengaruh selain file binding hasil regenerasi (sudah dikompilasi di host bench).

## 8. Verifikasi

```bash
cd rust-core
PATH="$HOME/.cargo/bin:$PATH" cargo test --locked -q
# test result: ok. 235 passed; 0 failed; 0 ignored

PATH="$HOME/.cargo/bin:$PATH" cargo clippy --locked --all-targets --all-features -q -- -D warnings
# exit 0, tanpa warning
```

Bench host JVM: lihat bagian 4 (exit 0, kontrak batch/singular/legacy lolos).

## 9. Commit checkpoint

- `48108149` batch UniFFI exports (hash/key/layout/detect/queue) + property tests
- `c495f068` regenerate binding batch + fix property test queue
- `26a4cc06` facade batch di `RustCoreBridge` + fix urutan snapshot `queue_tick`
- `aa46d5f7` sinkronisasi checksum `queue_tick` di binding Kotlin
- `7d721bec` harness bench host JVM batch vs Kotlin lama
- commit laporan ini

## 10. Pola untuk agen lain

1. Tambah export batch hanya di `rust-core/src/uniffi_api.rs` (jangan sentuh export agen lain).
2. Pastikan urutan hasil = urutan request dan tulis property test `batch([..]) == [per_item(..)]`.
3. Regenerate binding dengan debug lib (release lib tanpa metadata UniFFI), lalu sinkronkan checksum.
4. Bungkus di `RustCoreBridge` dengan fallback Kotlin dalam `// KMK -->` / `// KMK <--`.
5. Bench batch lengkap vs Kotlin lama di 100/1000 item; wire hanya bila menang, catat angka bila kalah.
