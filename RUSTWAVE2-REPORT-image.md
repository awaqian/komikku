# RUSTWAVE2-REPORT-image — pipeline pemuat gambar reader ke Rust

Sektor image gelombang Rust 2, basis `a6db3df0` (wire-all), branch
`rustwave2-image`, worktree `~/workspace/komikku-rustwave2-image`.
Tujuan: full Rust kecuali yang tidak bisa diganti. Bitmap decode sendiri
tetap Android/Coil; yang dipindah adalah *perencanaan* pipeline-nya:
sample-size decode, rect split halaman lebar, dan prioritas prefetch.

## Yang sudah ada sebelumnya (tidak diduplikasi)

- `image_cache.rs`: cache key MD5 DiskUtil batch + rencana eviksi LRU,
  sudah ekspor UniFFI (`image_cache_keys_batch`, `eviction_counts_batch`,
  `plan_cache_eviction`).
- `image_ops.rs`: probe dimensi, decode+resize, deteksi bubble.
- `prefetch.rs`: jendela prefetch + half-start split, ter-wire.
- Bridge: `cacheKeysBatch`, `prefetchPlansBatch`, `halfStartsBatch`.

## Baru di sektor ini

Modul `rust-core/src/image_plan.rs`:

- `plan_decode` / `plan_decode_batch` — satu panggilan seluruh daftar
  halaman: sample-size pangkat dua, dimensi hasil decode, `is_wide`,
  rect split kiri/kanan (dengan `side_padding`), estimasi byte ARGB.
  Aturan sample meniru persis loop Kotlin lama di OCR
  (`while w/(2s) >= target_w || h/(2s) >= target_h`), ditambah cap
  `max_dimension` opsional (0 = tanpa cap, perilaku lama).
- `plan_prefetch_priority` / `plan_prefetch_priority_batch` — urutan
  prefetch beberapa pool sekaligus: missing sebelum error, maju sebelum
  mundur, lebih dekat dulu, tiebreak indeks; halaman ready/queued/current
  dibuang; berhenti di `max_count` dan `budget_bytes` (halaman pertama
  selalu diambil agar budget kecil tidak mematikan prefetch).

Ekspor UniFFI `image_decode_plans_batch` +
`image_prefetch_priority_batch` di `uniffi_api.rs`, binding Kotlin
diregenerasi dengan `rust-core/generate-bindings.sh` (kedua fungsi ada di
`komikku_rust_core.kt`).

Facade `RustCoreBridge.imageDecodePlansBatch` /
`imagePrefetchPriorityBatch` dengan fallback Kotlin yang meniru aturan
yang sama persis; hasil native divalidasi (ukuran sama, sample pangkat
dua, indeks unik dan berasal dari pool) sebelum dipakai.

## Wire produksi

- `PageOcrEngine`: loop sample-size Kotlin diganti
  `imageDecodePlansBatch` target 1600x2400. Fallback bridge menghasilkan
  sample yang sama dengan loop lama (ditegaskan unit test Rust
  `mirrors_legacy_ocr_sample_loop`).
- `HttpPageLoader.preloadNextPages`: urutan offer halaman Queue di
  jendela preload kini dari `imagePrefetchPriorityBatch` (maju, lebih
  dekat dulu — sama dengan urutan lama untuk jendela maju murni).
  Fallback Kotlin urutan sama.

Belum di-wire: rect split ke viewer pager/webtoon (split bitmap tetap
`ImageUtil.splitInHalf` Android; rect Rust siap, `halfStartsBatch` sudah
ter-wire sebelumnya), budget byte prefetch (pemanggil belum punya
estimasi ukuran halaman, budget 0 = tanpa batas), cache key batch ke
`ChapterCache` (masih `DiskUtil.hashKeyForDisk` per item; API batch
sudah ada dari gelombang sebelumnya).

## Property test

Di `image_plan.rs`, 5 tes baru:

- proptest `decode_batch_matches_per_item`: batch == per-item untuk
  input acak penuh (termasuk dimensi 0, cap, split, padding), sample
  selalu pangkat dua, `est_bytes == w*h*4`.
- proptest `prefetch_batch_matches_per_item`: batch == per-item.
- unit: cermin loop OCR lama, rect split menutup halaman, urutan
  prefetch + budget.

`cargo test`: **286 lulus, 0 gagal** (281 lama + 5 baru).
Clippy `--all-targets -D warnings`: hijau (exit 0).

## Bench (jujur)

`rust-core/examples/image_plan_bench.rs`, profil debug host x86, VM
bersama load ~12 dari sektor paralel — angka absolut berisik, release
bench tidak selesai dalam waktu wajar karena antre compile. Baseline
"legacy kotlin-loop port" adalah port 1:1 loop Kotlin lama di Rust,
bukan JVM; bench JVM vs Kotlin tidak jalan (VM tanpa JDK).

| n | decode batch | decode per-item | legacy loop port | prefetch priority |
|---|---|---|---|---|
| 10 | 8,67 µs | 1,09 µs | 0,44 µs | 14,44 µs |
| 100 | 28,80 µs | 22,10 µs | 8,76 µs | 150,05 µs |
| 1000 | 243,16 µs | 259,15 µs | 49,42 µs | 3.202,22 µs |

Catatan: plan decode menghitung lebih banyak daripada loop lama
(rect, estimasi, cap `max_dimension=4096` di bench — itu sebabnya
akumulator sample n=1000 beda dari legacy), jadi perbandingan langsung
tidak setara; yang relevan: satu penyeberangan UniFFI untuk seluruh
daftar halaman, dan biaya absolut per chapter (puluhan halaman)
jauh di bawah 0,1 ms bahkan di profil debug. Prefetch priority
didominasi sort O(n log n); pool produksi adalah jendela preload
(puluhan), bukan 1000.

## Risiko integrator

- Binding hasil generate `--no-format`; spotless/ktlint perlu dicek
  saat integrasi (pola sektor sebelumnya).
- Kotlin belum dikompilasi lokal (VM tanpa JDK); nama fungsi/record
  binding diverifikasi ada di file hasil generate, compile terbukti
  di CI.
- Data Kotlin vs Rust tidak dihapus; laporan ini dan bench dipertahankan.
