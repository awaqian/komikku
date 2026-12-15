# BATCH domain — laporan

Cabang `batch-domain`, basis `5987d746` (`master`). Laporan baseline ada di
`RUST50-REPORT-domain.md`.

## Keputusan

- API batch untuk enam aturan domain sudah dibuat di
  `rust-core/src/domain_batch.rs` dan diekspor lewat UniFFI: satu panggilan
  menerima seluruh daftar/record satu dokumen, memproses semuanya di Rust, lalu
  mengembalikan seluruh hasil.
- Benchmark host membuktikan jalur batch **tetap lebih lambat** daripada jalur
  Kotlin lama untuk keenam aturan dan untuk `domain_plan` gabungan pada semua
  ukuran uji (10, 50, 100, 1000 item). Rasio kecepatan Kotlin/Rust berkisar
  **0,02x–0,38x**.
- Sesuai kontrak wave ini, pemanggil produksi Kotlin **tidak di-wire** ketika
  batch masih kalah. Status aktivasi: **0/6 aturan**. `RustCoreBridge` dan
  seluruh call site produksi tidak berubah; perilaku aplikasi identik.
- Penyebab utama: biaya lintas UniFFI tidak teramortisasi untuk record skalar
  kecil, dan aturan berbasis string membayar encoder UTF-8/`ByteArray` per
  string di binding hasil generate.

## API batch

Ekspor UniFFI di `rust-core/src/uniffi_api.rs`:

| Fungsi Rust | Input | Output | Padanan Kotlin |
|---|---|---|---|
| `batch_schedule` | `Vec<DomainScheduleInput>` + `window_lower`, `window_upper` | `Vec<DomainScheduleOutput>` | `FetchInterval.calculateNextUpdate` + `increaseInterval` |
| `batch_retry_delays` | `Vec<DomainRetryAttempt>` | `Vec<DomainRetryDelay>` | `RetryBackoff.delayMs` + pemilihan `retryAfterMs ?: backoff` |
| `batch_cache_names` | `Vec<String>` | `Vec<String>` | `TranslationCacheKeys.sanitize` |
| `batch_response_slices` | `Vec<String>` | `Vec<Option<String>>` | `TranslationResponseParser.extractJsonArraySlice` |
| `batch_read_indices` | `Vec<DomainChapterReadFlag>` + mode | `Vec<i64>` | `applyFilter(unreadFilter) { !chapter.read }` |
| `batch_category_ids` | `Vec<i64>` | `Vec<i64>` | `fastFilterNot { it == UNCATEGORIZED_ID }` |
| `batch_domain_plan` | `DomainBatchRequest` (seluruh payload satu dokumen) | `DomainBatchResponse` | gabungan keenam aturan dalam satu lintasan |

Record: `DomainScheduleInput`, `DomainScheduleOutput`,
`DomainRetryAttempt`, `DomainRetryDelay`, `DomainChapterReadFlag`,
`DomainBatchRequest`, `DomainBatchResponse`. Konstanta mode baca:
`READ_MODE_ALL = 0`, `READ_MODE_KEEP_UNREAD = 1`, `READ_MODE_KEEP_READ = 2`.
Batas/konstanta lain mengikuti produksi: `MAX_INTERVAL = 28`,
`INCREASE_WHEN_OVER = 10`, `RETRY_BASE_MS = 600`,
`RETRY_MAX_DELAY_MS = 8000`, `RETRY_MAX_SHIFT = 4`,
`RETRY_MAX_ATTEMPTS = 3`, `CACHE_READABLE_PREFIX = 48`.

Binding Kotlin hasil generate ada di
`app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt`
(wrapper publik `batchSchedule`, `batchRetryDelays`, `batchCacheNames`,
`batchResponseSlices`, `batchReadIndices`, `batchCategoryIds`,
`batchDomainPlan`).

## Metodologi benchmark

- Host: Linux x86_64, Zulu JRE 17.0.21.1, Kotlin 2.1.20, JNA 5.16.0,
  kotlinx.serialization 1.8.0, Rust release. Angka Rust mencakup biaya penuh
  UniFFI/JNA (`List`/record/string masuk-keluar).
- Harness: `rust-core/domain-rules/bench/DomainBatchBench.kt`.
- Pemanasan per ukuran: `max(50, 50_000 / n)` panggilan berpasangan Kotlin dan
  Rust. Lalu 9 sampel bergantian (Kotlin lalu Rust) untuk menghindari efek
  frekuensi CPU; hasil adalah median ns per **seluruh daftar**.
- Repetisi per sampel: 100 (`n < 100`), 30 (`n >= 100`), 10 (`n >= 1000`).
- Ukuran daftar: 10, 50, 100, 1000. Sebelum pengukuran, setiap aturan
  memeriksa kesetaraan persis hasil Rust dan Kotlin pada input yang sama.
- Angka Kotlin memakai helper produksi (`RetryBackoff`, `TranslationCacheKeys`,
  `TranslationResponseParser`) atau replika aritmetika persis untuk jadwal,
  filter baca, filter kategori, dan `domain_plan`. Baseline `RUST50` mengukur
  per operasi dengan 2000 operasi tanpa pemanasan terpisah, sehingga angka
  absolut Kotlin berbeda harness; perbandingan yang sah adalah Kotlin vs Rust
  di dalam harness yang sama.

Perintah ulang (dari root worktree, setelah `cargo build --locked --release
--manifest-path rust-core/Cargo.toml`):

```bash
export PATH=/home/hatch/toolchain/jdk17/bin:$PATH
D=/tmp/domain-bench-deps
/home/hatch/tools/kotlinc/bin/kotlinc \
  -cp "$D/jna.jar:$D/android.jar:$D/kotlinx-serialization-core-jvm.jar:$D/kotlinx-serialization-json-jvm.jar" \
  -Xplugin="$D/kotlin-serialization-compiler-plugin-embeddable.jar" \
  app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt \
  app/src/main/java/eu/kanade/tachiyomi/ui/reader/translator/RetryBackoff.kt \
  app/src/main/java/eu/kanade/tachiyomi/ui/reader/translator/TranslationCacheKeys.kt \
  app/src/main/java/eu/kanade/tachiyomi/ui/reader/translator/TranslationResponseParser.kt \
  rust-core/domain-rules/bench/DomainBatchBench.kt \
  -d /tmp/domain-bench-classes
/home/hatch/toolchain/jdk17/bin/java \
  -Djna.library.path="$PWD/rust-core/target/release" \
  -cp "/tmp/domain-bench-classes:$D/jna.jar:$D/android.jar:$D/kotlin-stdlib.jar:$D/kotlinx-serialization-core-jvm.jar:$D/kotlinx-serialization-json-jvm.jar" \
  DomainBatchBenchKt 10 50 100 1000
```

## Hasil benchmark

Satuan µs per seluruh daftar; `K` = Kotlin lama, `R` = batch Rust melalui
UniFFI. Speedup = K/R (di bawah 1,00x berarti Kotlin lebih cepat).

| Aturan | n=10 K / R | n=50 K / R | n=100 K / R | n=1000 K / R | Speedup n=1000 |
|---|---:|---:|---:|---:|---:|
| `schedule` | 0,41 / 23,26 | 2,18 / 9,68 | 2,18 / 17,79 | 14,81 / 50,90 | 0,29x |
| `retry` | 0,43 / 18,32 | 1,11 / 8,97 | 0,57 / 11,10 | 5,70 / 36,94 | 0,15x |
| `cache_names` | 7,62 / 35,24 | 14,89 / 82,28 | 29,34 / 158,18 | 409,33 / 1869,17 | 0,22x |
| `response_slices` | 27,80 / 85,93 | 155,50 / 479,52 | 281,23 / 754,57 | 2985,02 / 7811,47 | 0,38x |
| `read_indices` | 0,36 / 7,87 | 0,44 / 8,16 | 0,80 / 9,67 | 7,88 / 28,61 | 0,28x |
| `category_ids` | 0,33 / 8,44 | 0,29 / 8,25 | 0,57 / 9,72 | 5,53 / 27,17 | 0,20x |
| `domain_plan` | 36,39 / 116,89 | 176,18 / 521,03 | 310,02 / 918,03 | 3478,26 / 9900,11 | 0,35x |

### Analisis biaya

- **Record kecil**: bahkan pada `n=10`, panggilan batch sudah memakan
  7,9–23,3 µs (lantai biaya UniFFI/JNA + konversi sequence), sedangkan Kotlin
  0,33–0,43 µs. Pada `n=1000`, `read_indices` dan `category_ids` tetap
  27–29 µs vs 5,5–7,9 µs karena setiap elemen harus dibungkus/dikonversi
  melewati binding dan list Kotlin dialokasikan ulang.
- **String**: probe lintas terpisah untuk `batchCacheNames` n=1000 memberi
  median 2053 µs (string 60 B), 2690 µs (120 B), 7196 µs (350 B), 13406 µs
  (700 B). `FfiConverterString.lower` membuat `CharsetEncoder` +
  `ByteBuffer` baru per string, dan `lift` mengalokasikan `ByteArray` lalu
  mendekode UTF-8. `response_slices` mengirim/menerima sekitar 2000 string
  ~350 B; biaya lintas saja sekitar 7,2 ms, sudah lebih besar dari total
  Kotlin 2,99 ms. `cache_names` juga didominasi string masuk/keluar.
- **Implikasi kontrak**: agar batch bisa menang untuk aturan string, payload
  harus melewati bridge sebagai satu `ByteArray`/buffer terpadu (format
  panjang+byte yang dipaketkan di Kotlin atau Rust) dan hasil dikembalikan
  sebagai buffer terpadu, bukan `List<String>`. Itu mengubah kontrak batch dan
  memerlukan binding/format baru; bukan bagian wave ini. Untuk record skalar,
  biaya konversi urutan tetap membuat Kotlin in-process lebih murah pada
  ukuran yang diuji.

## Wiring pemanggil Kotlin

Tidak ada pemanggil produksi yang di-wire, sesuai kontrak: wire hanya jika
benchmark menunjukkan batch lebih cepat. Rincian:

| Aturan | Pemanggil produksi lama | Status | Alasan |
|---|---|---|---|
| Jadwal | `FetchInterval.toMangaUpdate` / `calculateNextUpdate` | tidak di-wire | 0,12x–0,29x |
| Retry | `RetryBackoff.delayMs` / `OpenAiCompatibleTranslator` | tidak di-wire | 0,02x–0,15x |
| Nama cache | `TranslationCacheKeys.sanitize` / `TranslationCacheStore` | tidak di-wire | 0,18x–0,22x |
| Slice JSON | `TranslationResponseParser.extractJsonArraySlice` / translator | tidak di-wire | 0,32x–0,38x |
| Filter baca | `ChapterFilter.applyFilters` | tidak di-wire | 0,05x–0,28x |
| Filter kategori | `LibraryScreenModel.setMangaCategories` | tidak di-wire | 0,04x–0,20x |

`RustCoreBridge` tidak diubah; jalur fallback `isNativeLoaded` + `runCatching`
tetap seperti semula. Tidak ada fitur yang dihapus dan tidak ada perubahan
perilaku produksi. Satu-satunya perubahan pada file Kotlin aplikasi adalah
perbaikan komentar doc hasil generate di `komikku_rust_core.kt` (commit
`92695a2a`) agar converter sequence tidak tertelan komentar.

## Property test dan paritas

- `rust-core/src/domain_batch.rs` berisi 14 test: 8 unit test dan 6 proptest
  (256 kasus per proptest):
  `schedule_batch_matches_per_item`, `retry_batch_matches_per_item`,
  `cache_batch_matches_per_item`, `slice_batch_matches_per_item`,
  `read_and_category_batches_match_per_item`,
  `plan_matches_the_individual_batches`.
- Proptest membandingkan output batch dengan pemanggilan fungsi per item pada
  input acak; `plan_matches_the_individual_batches` membandingkan setiap field
  `batch_plan` dengan enam output batch individual.
- Benchmark host menambahkan 28 pemeriksaan kesetaraan persis (7 aturan × 4
  ukuran) sebelum pengukuran; semuanya lulus.
- Test properti Kotlin yang sudah ada (`RetryBackoffPropertyTest`,
  `TranslationCacheKeyPropertyTest`, `TranslationResponseParserPropertyTest`,
  `OcrRegionMergerPropertyTest`, `PageWaitPollingPropertyTest`) tidak diubah.

## Perbedaan kontrak dan risiko

- `fetch_interval == 0` atau `i32::MIN`: Kotlin melempar di `floorDiv`,
  sedangkan `batch_schedule` mengembalikan `day: None`. `FetchInterval`
  produksi membatasi interval ke `1..=28` atau mempertahankan nilai manual
  negatif, sehingga 0 tidak mencapai bridge.
- Dialek JSON: predikat Kotlin memakai kotlinx.serialization
  (`isLenient = false`), Rust memakai `serde_json::from_str`. Keduanya
  menerima tepat satu nilai JSON ketat; balasan produksi belum menunjukkan
  dialek yang berbeda. Bila nanti di-wire, parser Kotlin tetap perlu menjadi
  fallback untuk respons rusak/anggaran parsing habis.
- Nama cache batch mengikuti `TranslationCacheKeys.sanitize` (awalan 48
  karakter + CRC32), berbeda dari port wave-A lama (20 karakter + BLAKE3).
  Jangan mencampur kedua format cache.
- Jadwal batch mengikuti semantik produksi (misalnya 10 hari dengan interval 1
  menghasilkan hari 6), berbeda dari port wave-A lama yang menghasilkan hari
  12. Benchmark mengunci hasil produksi.
- Retry membatasi jitter 0–249 ms, perkalian jenuh, dan `Retry-After`
  500–10000 ms; perilaku ini diuji terhadap helper Kotlin.
- Filter baca dan kategori mempertahankan urutan asli; hanya ID kategori 0
  yang dibuang, duplikat lain dipertahankan.
- Pengukuran hanya di host x86_64 dengan JNA. Latensi Android/arm64, alokasi
  ART, dan biaya JNI/UniFFI nyata belum diukur; angka tidak boleh dianggap
  prediksi perangkat.
- Verifikasi Gradle (`spotlessCheck`, `assembleDebug`,
  `testDebugUnitTest`) tidak dijalankan pada sesi ini: distribusi Gradle
  9.9.4 belum ada di cache dan unduhan ke services.gradle.org gagal
  (`SSLException: Unsupported or unrecognized SSL message`). JDK 21 dan
  Android SDK tersedia, tetapi wrapper tidak dapat mengunduh distribusi.
  `rustfmt --check` hanya dijalankan pada file Rust baru; drift format
  repo-wide yang sudah ada tidak disentuh.

## Verifikasi

- `cargo test --locked --manifest-path rust-core/Cargo.toml`:
  **238 passed, 0 failed** (27,58 dtk; 0 test dokumen).
- `cargo clippy --locked --manifest-path rust-core/Cargo.toml --all-targets -- -D warnings`:
  selesai tanpa error (exit 0).
- `rustfmt --edition 2021 --check rust-core/src/domain_batch.rs`: lulus.
- Kompilasi host `kotlinc` dan eksekusi `DomainBatchBenchKt 10 50 100 1000`
  lulus; output tersimpan di `/tmp/domain-batch-bench.out`.
- `cargo test --locked domain_batch` sebelumnya: 14 passed (224 filtered).

## Berkas dan commit

Berkas yang berubah terhadap `5987d746`:

- `rust-core/src/domain_batch.rs` (baru, 753 baris)
- `rust-core/src/lib.rs` (+3)
- `rust-core/src/uniffi_api.rs` (+59, ekspor batch)
- `app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt`
  (+681, binding hasil generate + perbaikan komentar)
- `rust-core/domain-rules/bench/DomainBatchBench.kt` (baru, 303 baris)
- `BATCH-REPORT-domain.md` (laporan ini)

Commit lokal di `batch-domain`:

- `9c7ca76c` checkpoint WIP `batch.rs` dari agen sebelumnya (dipertahankan)
- `2248c19e` API batch inti di `rust-core`
- `e5f5b9a0` regenerate binding untuk ekspor batch
- `61e2f8b7` hapus `rust-core/domain-rules/src/batch.rs` duplikat mati
- `92695a2a` perbaiki komentar doc sebelum converter sequence
- `3e4892fb` benchmark host batch vs Kotlin + proptest `plan == batch`
