# BATCH — normalisasi + ranking batch pencarian & rekomendasi

## Ringkasan eksekusi

- Baseline: `5987d746`, branch `batch-search`.
- Batch API yang tersedia/terverifikasi: `normalize_search_texts`, `score_title_similarities`, `score_title_similarities_multi`, `rank_recommendation_urls_multi`.
- Wiring produksi: `BaseSmartSearchEngine.kt` memakai `scoreTitleSimilaritiesMulti` dengan fallback Kotlin `NormalizedLevenshtein`; perilaku pencarian dipertahankan dan dibungkus marker `// KMK -->` / `// KMK <--`.
- `RecommendationSearchHelper.kt` tetap memakai implementasi Kotlin lama. Wiring URL batch sudah direvert di `3ee27ab4` karena batch URL lebih lambat daripada Kotlin pada benchmark equal-work.
- Verifikasi Rust: `cargo fmt --check`, `cargo test --locked -q search::` (16 passed, 0 failed), `cargo clippy --locked --all-targets -- -D warnings` lulus.
- Verifikasi Gradle: `./gradlew --offline spotlessCheck` dan `:app:compileDebugKotlin` belum dapat dijalankan di host ini karena wrapper meminta unduhan `gradle-9.9.4-bin.zip` dan tidak ada jaringan/cache lokal; detail ada di bagian Risiko.

## Baseline dan commit checkpoint

Baseline wave ini adalah `5987d746` pada branch `batch-search`. Commit checkpoint agen sebelumnya dipertahankan apa adanya, lalu pekerjaan search dilanjutkan per fungsi:

| Commit | Isi |
|---|---|
| `74c546e8` | checkpoint kerja terdahulu: rustfmt crate + ekspor batch search |
| `13d8401e` | checkpoint kerja terdahulu: `score_title_similarities_multi` + `SmartSearchQuery` |
| `9fcd8a57` | checkpoint kerja terdahulu: binding batch + host bench |
| `98f33c22` | rustfmt `search.rs` + script bench executable |
| `5666718c` | checkpoint kerja terdahulu: `RecommendationSearchHelper` + `search_batch_micro` |
| `630c34bf` | checkpoint kerja terdahulu: wiring `BaseSmartSearchEngine` apa adanya |
| `3c6cc200` | perbaikan `RecommendationSearchHelper`: `batchRankedMap` dan `firstIndex` |
| `3ee27ab4` | revert wiring URL batch setelah benchmark menunjukkan batch lebih lambat |
| `7f8b5c94` | bench pembanding equal-work `score-kotlin-5q` |
| `16815c86` | wiring final `BaseSmartSearchEngine` + marker KMK + fallback |

Catatan: commit checkpoint awal (`74c546e8` dan sekitarnya) memang sudah ada di worktree sebelum wave ini dilanjutkan dan tidak ditulis ulang. Perubahan search wave ini terpusat di `rust-core/src/search.rs`, `rust-core/benches/SearchBatchBench.kt`, `rust-core/benches/run-search-batch-bench.sh`, `rust-core/examples/search_batch_micro.rs`, dan `app/src/main/java/mihon/feature/migration/list/search/BaseSmartSearchEngine.kt`.

## Batch API

Semua ekspor berada di `rust-core/src/search.rs` dan otomatis tersedia lewat binding UniFFI `komikku_rust_core.kt`.

| Fungsi | Semantik | Kesetaraan yang diuji |
|---|---|---|
| `normalize_search_texts(Vec<String>) -> Vec<String>` (baris 75) | Normalisasi seluruh daftar dalam satu panggilan; hasil berurutan sesuai input. | `batch_normalization_matches_per_item`: batch == pemanggilan `normalize_search_text` per item. `normalization_is_idempotent`: normalisasi idempoten. |
| `score_title_similarities(query, Vec<String>) -> Vec<f64>` (baris 106) | Skor Normalized Levenshtein untuk satu query terhadap seluruh kandidat; urutan tetap. | `batch_scores_match_per_item_and_reference`: skor batch == referensi UTF-16 Kotlin dan == panggilan satu judul; selisih absolut `< 1e-12`; skor dalam `[0,1]`. `scoring_is_case_sensitive_and_normalization_free`: tidak ada case folding. |
| `score_title_similarities_multi(Vec<SmartSearchQuery>) -> Vec<Vec<f64>>` (baris 120) | Banyak query, masing-masing dengan daftar judul, satu kali lintas bridge. | `batch_multi_scores_match_single_query_calls`: hasil multi == `score_title_similarities` per query; buffer scratch tidak bocor antar query. |
| `rank_recommendation_urls_multi(Vec<Vec<String>>) -> Vec<Vec<RecommendationCount>>` (baris 257) | Ranking frekuensi URL per grup dalam satu panggilan; urutan total `count` menurun lalu `first_index` menaik. | `batch_multi_ranking_matches_per_list`: batch == `rank_recommendation_urls` per daftar. `recommendation_counts_preserve_total_occurrences`: jumlah count == jumlah URL dan tie-break stabil. |

Kontrak skor dipertahankan sama dengan Kotlin `com.aallam.similarity.NormalizedLevenshtein`: unit kode UTF-16, case-sensitive, `1 - distance / max(len_a, len_b)`. `score_titles_into` (baris 132) memakai `encode_utf16`; `normalized_levenshtein_utf16` (baris 218) berjalan atas unit UTF-16 dengan baris scratch yang dipakai ulang. `rank_search_candidates` dan `rank_recommendation_urls` tetap menjadi API per-item; versi multi hanya membungkus pemanggilan berulang dalam satu lintas bridge.

## Wiring produksi

### `BaseSmartSearchEngine.kt`

Lokasi: `app/src/main/java/mihon/feature/migration/list/search/BaseSmartSearchEngine.kt`.

- `regularSearch` dan `deepSearch` sekarang memanggil `baseSearch(searchAction, queries, scoreQuery) { titleForScore(it) }`.
  - `regularSearch`: `scoreQuery = title`, `titleForScore = getTitle`.
  - `deepSearch`: `scoreQuery = cleanedTitle`, `titleForScore = cleanDeepSearchTitle(getTitle(it))`.
- `baseSearch` mengumpulkan kandidat per query dalam urutan query yang sama, lalu memanggil `scoreTitleSimilaritiesMulti` satu kali untuk semua query/kandidat.
- Syarat batch: `RustCoreBridge.isNativeLoaded && (queries.size > 1 || candidatesByQuery.any { it.size > 1 })`.
- Fallback: jika native tidak aktif atau panggilan batch melempar `Throwable`, setiap kandidat dihitung dengan `normalizedLevenshtein.similarity(scoreQuery, titleForScore(candidate))` seperti kode lama.
- Kasus satu query + satu kandidat tetap memberi jarak `1.0` tanpa memanggil native.
- Filter `distance >= eligibleThreshold` dan pemilihan akhir `maxByOrNull { it.distance }` dipertahankan; urutan kandidat dipertahankan sehingga tie-break first-max tetap sama.
- Semua perubahan Kotlin dibungkus `// KMK -->` / `// KMK <--`.

Subclass yang ikut memakai jalur batch melalui inheritance:

- `exh/smartsearch/SmartLibrarySearchEngine.kt` (threshold 0.7).
- `mihon/feature/migration/list/search/SmartSourceSearchEngine.kt`.

### `RecommendationSearchHelper.kt`

Tidak di-wire. File dikembalikan ke isi baseline `5987d746` (`git diff 5987d746 -- app/src/main/java/exh/recs/batch/RecommendationSearchHelper.kt` kosong). Alasan: `rank_recommendation_urls_multi` lebih lambat daripada `groupingBy().eachCount()` Kotlin pada semua ukuran benchmark equal-work (lihat bagian Benchmark). Sesuai aturan keputusan, wiring dilewati dan angka exact dicatat di laporan ini.

## Benchmark batch vs Kotlin

### Metode

- Runner: `rust-core/benches/run-search-batch-bench.sh`.
- Benchmark: `rust-core/benches/SearchBatchBench.kt` di JVM host, memanggil binding UniFFI hasil generate melalui JNA ke `libkomikku_rust_core.so` release.
- Parameter final: `SOURCES=5`, `QUERIES=5`, ukuran `100` dan `1000`, `WARMUP=200`, `SAMPLES=31`, `OPS=10`.
- Setiap ukuran menjalankan parity gate sebelum timing:
  - URL batch == per-group == ranking Kotlin.
  - Skor batch == per-item == referensi Kotlin untuk setiap query.
  - Log final menunjukkan `parity ok at size=100` dan `parity ok at size=1000`.
- Metrik ditampilkan sebagai median dan min `ns/op`. Host dipakai bersama proses build lain, sehingga min dipakai untuk membandingkan; median tetap dicantumkan.
- Perbandingan equal-work:
  - `urls-rust-batch` (5 grup × `size`) vs `urls-kotlin` (5 grup × `size`).
  - `urls-rust-per-group` dan `urls-rust-flat` memproses jumlah elemen yang sama dengan batch.
  - `score-rust-batch-5q` (5 query × `size` kandidat) vs `score-kotlin-5q` (5 query × `size` kandidat).
  - `score-rust-batch-1q` (1 query × `size`) vs `score-kotlin` (1 query × `size`).
  - `score-rust-per-item` adalah satu panggilan bridge per kandidat untuk 1 query, dibandingkan dengan `score-kotlin` 1 query.
- Perintah yang menghasilkan angka final:

```bash
export JAVA_HOME=/home/hatch/toolchain/jdk17
export PATH="$JAVA_HOME/bin:/home/hatch/.cargo/bin:$PATH"
export KOTLINC=/home/hatch/toolchain/kotlinc/kotlinc/bin/kotlinc
export JNA_JAR=/home/hatch/tools/jars/jna.jar
rust-core/benches/run-search-batch-bench.sh > /tmp/search-batch-bench-final.log 2>&1
```

### Angka final (`/tmp/search-batch-bench-final.log`)

Satuan `ns/op`, format `median / min`.

| Operasi | size=100 | size=1000 |
|---|---:|---:|
| `urls-rust-batch` | 196388 / 185259 | 1982603 / 1913712 |
| `urls-rust-per-group` | 228578 / 222703 | 1952422 / 1885819 |
| `urls-rust-flat` | 193244 / 185393 | 1948433 / 1901796 |
| `urls-kotlin` | 47306 / 42868 | 199909 / 192697 |
| `score-rust-batch-5q` | 893953 / 876824 | 9442843 / 9154079 |
| `score-rust-batch-1q` | 187088 / 181310 | 1837224 / 1813641 |
| `score-rust-per-item` | 1427871 / 1182550 | 32247440 / 15234040 |
| `score-kotlin-5q` | 1310081 / 1200038 | 13177416 / 11841085 |
| `score-kotlin` | 262445 / 238386 | 2464170 / 2345103 |
| `bridge-noop-url` | 9575 / 8588 | 10538 / 8372 |
| `bridge-noop-score` | 17243 / 14225 | 12061 / 11270 |

### Rasio batch vs Kotlin

Rasio waktu `batch / Kotlin`; nilai `< 1` berarti batch lebih cepat.

| Perbandingan equal-work | size=100 median / min | size=1000 median / min |
|---|---:|---:|
| `urls-rust-batch` vs `urls-kotlin` | 4.15x / 4.32x lebih lambat | 9.92x / 9.93x lebih lambat |
| `urls-rust-per-group` vs `urls-kotlin` | 4.83x / 5.20x lebih lambat | 9.77x / 9.79x lebih lambat |
| `urls-rust-flat` vs `urls-kotlin` | 4.08x / 4.32x lebih lambat | 9.75x / 9.87x lebih lambat |
| `score-rust-batch-5q` vs `score-kotlin-5q` | 0.68x / 0.73x (batch 1.47x / 1.37x lebih cepat) | 0.72x / 0.77x (batch 1.40x / 1.29x lebih cepat) |
| `score-rust-batch-1q` vs `score-kotlin` | 0.71x / 0.76x (batch 1.40x / 1.31x lebih cepat) | 0.75x / 0.77x (batch 1.34x / 1.29x lebih cepat) |
| `score-rust-per-item` vs `score-kotlin` | 5.44x / 4.96x lebih lambat | 13.09x / 6.50x lebih lambat |
| `score-rust-batch-5q` vs 5× `score-rust-per-item` | 7.99x / 6.74x lebih cepat | 17.08x / 8.32x lebih cepat |

Interpretasi:

- Ranking URL Rust lambat karena biaya menyalin/membangun buffer daftar string melalui JNA/UniFFI; `groupingBy().eachCount()` Kotlin jauh lebih murah. Batch tidak menyelamatkan biaya tersebut, bahkan pada 5×100 dan 5×1000 URL. Karena itu `RecommendationSearchHelper` tidak di-wire.
- Scoring judul Rust bersifat compute-bound dan mengalahkan Kotlin untuk pekerjaan equal-work, baik 1 query maupun 5 query. Batch multi-query mengalahkan pemanggilan per-item Rust sekitar 7–17x, dan parity gate memastikan hasil identik dengan Kotlin.
- Biaya lintas bridge no-op sekitar 8–17 µs; batch scoring mengamortisasi biaya ini untuk daftar kandidat yang cukup besar.

## Property test dan bukti verifikasi

Perintah final:

```bash
cd rust-core
cargo fmt --check
cargo test --locked -q search::
cargo clippy --locked --all-targets -- -D warnings
```

Hasil:

- `cargo fmt --check`: lulus.
- `cargo test --locked -q search::`: `16 passed; 0 failed; 0 ignored` (213 test lain difilter).
- `cargo clippy --locked --all-targets -- -D warnings`: lulus.
- Sebelumnya full suite `cargo test --locked -q`: `229 passed; 0 failed`.
- Parity gate benchmark: lulus untuk `size=100` dan `size=1000`.

Property test utama di `rust-core/src/search.rs`:

- `batch_normalization_matches_per_item`
- `batch_scores_match_per_item_and_reference`
- `batch_multi_scores_match_single_query_calls`
- `scoring_is_case_sensitive_and_normalization_free`
- `batch_multi_ranking_matches_per_list`
- `normalization_is_idempotent`
- `ranking_is_deterministic_and_stable`
- `recommendation_counts_preserve_total_occurrences`

Test unit tambahan mencakup `chapter_aggregation_sums_each_side`, `reading_aggregation_is_consistent`, `reading_aggregation_sums_duplicate_dates_and_computes_streaks`, `ranking_keeps_input_order_for_equal_scores`, `recommendation_ranking_counts_duplicates_and_stably_breaks_ties`, dan `normalization_maps_punctuation_and_trims_canonical_separators`.

## Pemanggil yang belum di-wire dan alasannya

| Lokasi | Status | Alasan |
|---|---|---|
| `app/src/main/java/exh/recs/batch/RecommendationSearchHelper.kt` | Tidak di-wire; kembali ke baseline | `rank_recommendation_urls_multi` 4.1–9.9x lebih lambat dari Kotlin `groupingBy().eachCount()` pada benchmark final. |
| `exh/smartsearch/SmartLibrarySearchEngine.kt`, `mihon/feature/migration/list/search/SmartSourceSearchEngine.kt` | Sudah memakai batch lewat inheritance | Keduanya subclass `BaseSmartSearchEngine`; tidak perlu perubahan langsung. |
| `exh/search/*` | Tidak di-wire | Berisi parsing query, request jaringan, dan state pencarian; bukan jalur skor judul/kandidat yang menjadi target batch ini. |
| `exh/recs/BrowseRecommendsScreenModel.kt`, `RecommendsScreenModel.kt`, `RecommendationSearchBottomSheetDialog.kt`, `RecommendationSearchProgressDialog.kt` | Tidak di-wire | Orkestrasi UI/network rekomendasi; ranking URL tetap memakai helper Kotlin lama. |
| `ui/browse/source/globalsearch/*`, `ui/browse/migration/search/*`, `exh/ui/smartsearch/*` | Tidak di-wire | Layar/state machine pencarian; tidak ada daftar kandidat yang perlu scoring batch di luar `BaseSmartSearchEngine`. |
| `normalize_search_texts` | Belum ada pemanggil produksi | Tidak ditemukan call site Kotlin untuk normalisasi batch di sektor search; API tersedia untuk pemakaian berikutnya. |
| `rank_search_candidates` / `rank_recommendation_urls_multi` | Tidak ada pemanggil produksi baru | `rank_search_candidates` tetap API Rust; `rank_recommendation_urls_multi` tidak di-wire karena hasil benchmark URL. |

## Risiko dan blocker

1. **Gradle/Spotless belum tervalidasi lokal.** `JAVA_HOME=/home/hatch/toolchain/jdk-21.0.5+11 ./gradlew --offline spotlessCheck` keluar dengan exit 1 karena Gradle wrapper mencoba mengunduh `gradle-9.9.4-bin.zip`; koneksi SSL gagal (`Broken pipe`) dan cache lokal hanya berisi Gradle 8.5/8.11.1 tanpa ktlint. Akibatnya `spotlessCheck` dan `:app:compileDebugKotlin` belum bisa dijalankan di host ini. Perubahan Kotlin sudah diperiksa manual terhadap `.editorconfig` (indent 4, import alfabetis, tanpa trailing whitespace, newline akhir) dan dibungkus marker KMK, tetapi CI tetap perlu menjalankan `spotlessCheck` dan compile.
2. **Benchmark host bersama.** Angka benchmark dipengaruhi beban proses lain; laporan memakai min untuk rasio dan menyertakan median. Arah kesimpulan konsisten di log run sebelumnya (`/tmp/search-batch-bench.log`, `/tmp/search-batch-bench-2.log`): batch URL lebih lambat, batch score lebih cepat.
3. **Perubahan checkpoint awal non-search.** Commit checkpoint agen sebelumnya (`74c546e8` dan sekitarnya) menyertakan perubahan rustfmt di beberapa file crate lain. Commit tersebut tidak ditulis ulang sesuai instruksi; integrator perlu memisahkan atau mereview perubahan tersebut saat menggabungkan branch.
4. **Fallback error bersifat luas.** `catch (_: Throwable)` di `BaseSmartSearchEngine` menelan error native dan kembali ke Kotlin. Ini menjaga perilaku pencarian saat native gagal, tetapi error native tidak tercatat; bila dibutuhkan observability, logging dapat ditambahkan di wave berikutnya tanpa mengubah hasil.
5. **Tie-break dan threshold.** Wiring mempertahankan urutan kandidat dan `maxByOrNull`, serta filter threshold. Property test mencakup stabilitas ranking Rust dan parity skor; belum ada test JVM Android yang menjalankan `BaseSmartSearchEngine` dengan native aktif karena keterbatasan Gradle di host ini.
