# BATCH Report — Sektor `reader`

- **Cabang / Worktree:** `batch-reader` (berbasis `master` `5987d746`)
- **Skill terpilih:** `agy-dart` (paling spesifik di antara skill tersedia untuk operasi kode batch, pemeriksaan paralel cepat, dan inspeksi terukur pada workspace)
- **Status wiring produksi:** **0 jalur baru di-wire** — seluruh 6 API batch Rust + ekspor UniFFI + binding Kotlin selesai dibuat dan lulus uji properti, namun hasil benchmark host tidak membuktikan keunggulan terhadap jalur Kotlin produksi (lihat rincian angka dan alasan teknis di bawah). Tidak ada fitur Kotlin yang dihapus; perilaku produksi identik.

---

## 1. Baseline

Melanjutkan `RUST50-REPORT-reader.md` dan basis `master` (`5987d746`):

- **Jalur Rust produksi yang sudah aktif sebelumnya** (`app/src/main/java/eu/kanade/tachiyomi/core/rust/RustCoreBridge.kt`):
  - `hashPageBytes`, `translationCacheKey`, `decodeAndResize`, `detectBubbleCandidates`, `computeBubbleLayouts` (dipanggil oleh `TranslationOverlayLayer.kt:82`), dan antrean terjemahan (`enqueueChapter`, `reprioritizeChapter`, `nextJob`, `markDone`, `cancelChapter`, `progress` di `ChapterTranslationManager.kt`).
- **Jalur Kotlin reader yang tetap aktif sebagai baseline:**
  - **Prefetch:** `HttpPageLoader.kt:321` (`prefetchChapterPages`) melakukan iterasi indeks inklusif ter-clamp langsung pada `chapter.pages` untuk satu jendela halaman dan memasukkan halaman berstatus `Page.State.Queue` ke `PriorityBlockingQueue` (`PriorityPage.ADJACENT`). Dipanggil dari `ReaderViewModel.kt:712` dan `ChapterTranslationManager.kt:298`.
  - **Split double-page:** `ImageUtil` dan viewer menangani decode bitmap serta offset potongan per halaman secara on-demand.
  - **Overlay:** `TranslationOverlayLayer.kt:73–111` merender overlay per halaman aktif melalui Compose `remember`, memanggil `RustCoreBridge.computeBubbleLayouts` (dengan fallback Kotlin) untuk tata letak bubble, sementara drag, intip teks asli, dan render tetap di Compose.
  - **Pasca-OCR:** `PageOcrEngine.kt:110` memanggil `OcrRegionMerger.merge(...)` segera setelah ML Kit selesai memproses satu halaman pada worker `ChapterTranslationManager.kt:349`.
  - **Palette warna:** `MangaCoverMetadata.kt:114` dan `MangaScreenModel.kt:551` memakai AndroidX Palette per sampul manga (membutuhkan swatch vibrant/muted selain dominant).

---

## 2. Batch API yang Ditambahkan

Seluruh fungsi batch diimplementasikan sebagai lipatan tipis (*thin fold*) atas fungsi per-item yang sudah ada di `rust-core/src/{prefetch,overlay,ocr_post,palette}.rs` tanpa duplikasi logika, diekspor lewat `rust-core/src/uniffi_api.rs` (tanpa contoh UniFFI terpisah sehingga bebas duplikat simbol scaffolding), dan di-generate ke binding Kotlin `app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt`:

| Modul / Fungsi Rust (`rust-core/src/batch.rs`) | Ekspor UniFFI (`rust-core/src/uniffi_api.rs`) | Binding Kotlin (`komikku_rust_core.kt`) | Ringkasan Kontrak |
|---|---|---|---|
| `prefetch_plans(&[PrefetchRequest]) -> Vec<PrefetchPlan>` | `prefetch_plans_batch(Vec<BatchPrefetchRequest>) -> Vec<BatchPrefetchPlan>` | `prefetchPlansBatch` | Merencanakan jendela prefetch untuk seluruh daftar permintaan sekaligus. |
| `chapter_prefetch_order(u32, u32, u32, u32) -> Vec<u32>` | `chapter_prefetch_order(i32, i32, i32, i32) -> Vec<u32>` | `chapterPrefetchOrder` | Mengurutkan seluruh halaman chapter (terdekat di jendela dulu, lalu sisa maju naik dan sisa mundur turun; halaman aktif dikecualikan). |
| `half_starts(&[SplitRequest]) -> Vec<u32>` | `half_starts_batch(Vec<BatchSplitRequest>) -> Vec<u32>` | `halfStartsBatch` | Menghitung offset x potongan setengah halaman untuk seluruh daftar spread sekaligus. |
| `place_overlays_batch(&[OverlayRequest]) -> Vec<Vec<PlacedOverlay>>` | `place_overlays_batch(Vec<BatchOverlayRequest>) -> Vec<Vec<BatchPlacedOverlay>>` | `placeOverlaysBatch` | Menghitung penempatan overlay hasil terjemahan untuk seluruh halaman chapter sekaligus. |
| `merge_regions_batch(&[OcrMergeRequest]) -> Vec<Vec<OcrRegion>>` | `merge_regions_batch(Vec<BatchOcrMergeRequest>) -> Vec<Vec<BatchOcrRegion>>` | `mergeRegionsBatch` | Menggabungkan blok OCR dengan kandidat bubble untuk seluruh halaman chapter sekaligus. |
| `dominant_colors_batch(&[Vec<u32>]) -> Vec<Option<u32>>` | `dominant_colors_batch(Vec<Vec<u32>>) -> Vec<Option<u32>>` | `dominantColorsBatch` | Menghitung warna dominan ARGB untuk daftar buffer piksel sekaligus (`None` untuk buffer kosong/transparan). |

File yang disentuh di cabang `batch-reader`:
- `rust-core/src/batch.rs` (implementasi batch + property test + unit test)
- `rust-core/src/lib.rs` (registrasi `pub mod batch;`)
- `rust-core/src/uniffi_api.rs` (record DTO & 6 fungsi `#[uniffi::export]`)
- `rust-core/examples/batch_bench.rs` (harness benchmark release)
- `app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt` (binding Kotlin UniFFI hasil regenerasi; dikecualikan dari spotless di `app/build.gradle.kts:156`)
- `app/src/main/java/eu/kanade/tachiyomi/core/rust/RustCoreBridge.kt` (import batch sementara dari checkpoint `7d83d6d7` dibersihkan kembali karena tidak ada jalur yang di-wire, menjaga CI `spotlessCheck` bersih dari *unused imports*)

---

## 3. Hasil Benchmark (`batch_bench`, Release)

**Lingkungan eksekusi:** Host Linux x86_64 tanpa JDK/Android SDK (`rustc 1.100.1`, `cargo 1.100.1`), dijalankan dua kali secara berurutan dengan perintah:

```bash
cargo run --release --manifest-path rust-core/Cargo.toml --example batch_bench
```

**Catatan metodologi (penting untuk interpretasi):**
- Karena VM tidak memiliki JDK/kotlinc/Android SDK, harness mengukur panggilan langsung ke fungsi ekspor `komikku_rust_core::uniffi_api::*` di Rust (tanpa overhead jembatan JNA/UniFFI `RustBuffer` + boxing `List<UInt>` di JVM/ART).
- Untuk `prefetch`, `split`, `ocr merge`, `overlay`, dan `palette`, kolom *legacy* memanggil fungsi ekspor `*_batch(vec![item])` sebanyak `N` kali (mensimulasikan pola panggilan per-item).
- Untuk `chapter order`, kolom *legacy* adalah transkripsi Rust langsung dari loop Kotlin murni (`kotlin_like_chapter_order`, tanpa FFI dan tanpa alokasi `PrefetchPlan` perantara).
- Rasio `> 1.00x` berarti batch lebih cepat dari pembanding; `< 1.00x` berarti batch lebih lambat.

### Ukuran daftar `n = 100` item

| Operasi | Iterasi | Run 1 Batch (ns/batch) | Run 1 Legacy (ns/batch) | Rasio Run 1 | Run 2 Batch (ns/batch) | Run 2 Legacy (ns/batch) | Rasio Run 2 | Batch ns/item (R1 / R2) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `prefetch` (`prefetch_plans_batch`) | 20,000 | 5,898 | 10,066 | **1.71x** | 6,008 | 8,076 | **1.34x** | 59 / 60 |
| `chapter order` (`chapter_prefetch_order` vs Kotlin-like) | 20,000 | 257 | 225 | **0.87x** | 103 | 97 | **0.94x** | 3 / 1 |
| `split` (`half_starts_batch`) | 20,000 | 387 | 3,955 | **10.22x** | 199 | 3,659 | **18.39x** | 4 / 2 |
| `ocr merge` (`merge_regions_batch`) | 400 | 231,844 | 245,855 | **1.06x** | 217,944 | 149,663 | **0.69x** | 2,318 / 2,179 |
| `overlay` (`place_overlays_batch`) | 200 | 247,489 | 188,380 | **0.76x** | 292,116 | 197,952 | **0.68x** | 2,475 / 2,921 |
| `palette` (`dominant_colors_batch`, 4096 px/hal) | 150 | 9,382,477 | 8,174,638 | **0.87x** | 8,100,919 | 7,419,273 | **0.92x** | 93,825 / 81,009 |

### Ukuran daftar `n = 1000` item

| Operasi | Iterasi | Run 1 Batch (ns/batch) | Run 1 Legacy (ns/batch) | Rasio Run 1 | Run 2 Batch (ns/batch) | Run 2 Legacy (ns/batch) | Rasio Run 2 | Batch ns/item (R1 / R2) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `prefetch` (`prefetch_plans_batch`) | 4,000 | 77,603 | 98,396 | **1.27x** | 54,016 | 80,458 | **1.49x** | 78 / 54 |
| `chapter order` (`chapter_prefetch_order` vs Kotlin-like) | 4,000 | 857 | 805 | **0.94x** | 858 | 789 | **0.92x** | 1 / 1 |
| `split` (`half_starts_batch`) | 4,000 | 1,902 | 39,317 | **20.67x** | 1,912 | 36,084 | **18.87x** | 2 / 2 |
| `ocr merge` (`merge_regions_batch`) | 80 | 2,236,651 | 1,499,132 | **0.67x** | 2,215,094 | 1,681,684 | **0.76x** | 2,237 / 2,215 |
| `overlay` (`place_overlays_batch`) | 40 | 2,383,065 | 1,865,801 | **0.78x** | 2,432,446 | 1,943,488 | **0.80x** | 2,383 / 2,432 |
| `palette` (`dominant_colors_batch`, 4096 px/hal) | 30 | 84,932,864 | 77,144,305 | **0.91x** | 83,005,366 | 71,784,608 | **0.86x** | 84,933 / 83,005 |

### Analisis Penyebab Angka Benchmark

1. **Alokasi penuh dan cache locality pada batch besar (`ocr merge`, `overlay`, `palette`):** Fungsi ekspor UniFFI (`place_overlays_batch`, `merge_regions_batch`) mengonversi seluruh `Vec` DTO ke `Vec` internal terlebih dahulu sebelum memproses elemen pertama, dan `batch_bench` meng-clone seluruh input batch (`palette` n=1000 ≈ 16 MB buffer). Pada proses per-item, working set satu halaman tetap muat di L1/L2 cache sehingga lebih cepat daripada memindai buffer heap besar sekaligus.
2. **`chapter_prefetch_order` kalah terhadap loop Kotlin-like bahkan tanpa FFI (0.87x–0.94x):** Pembuatan struct `PrefetchPlan` perantara lalu salinan ke `Vec<u32>` lebih lambat daripada menulis indeks langsung ke satu `Vec`. Jika ditambah biaya panggilan JNA/UniFFI dan boxing `List<UInt>` di Kotlin/ART (orde mikrodetik per panggilan), jalur Rust akan jauh lebih lambat dari loop integer Kotlin murni.
3. **Kemenangan `prefetch` (1.27x–1.71x) dan `split` (10.22x–20.67x) hanya berlaku melawan *N panggilan FFI/Vec per item*, bukan melawan Kotlin murni:** Di produksi, Kotlin tidak memanggil FFI per item untuk prefetch ataupun split — keduanya adalah operasi integer mikro di JVM/ART (~nanodetik) tanpa serialisasi.

---

## 4. Yang Di-wire dan Yang Tidak Di-wire (+ Alasan)

- **Yang di-wire ke produksi:** **Tidak ada (0 jalur baru).** Seluruh jalur `RustCoreBridge` sebelumnya (`computeBubbleLayouts`, `detectBubbleCandidates`, `hashPageBytes`, `translationCacheKey`, `decodeAndResize`, dan `TranslationQueue`) tetap aktif apa adanya.
- **Yang tidak di-wire beserta alasan terukur:**
  1. **`prefetch_plans_batch` & `chapter_prefetch_order` (`HttpPageLoader.kt`, `ChapterTranslationManager.kt`):** `chapter_prefetch_order` sudah kalah (`0.87x–0.94x`) terhadap loop Kotlin-like sebelum overhead UniFFI. Selain itu `HttpPageLoader.prefetchChapterPages` hanya menjadwalkan satu jendela kecil (`preloadSize` atau 3 halaman) per peristiwa pindah halaman, bukan 100–1000 permintaan serentak.
  2. **`half_starts_batch` (`ImageUtil` / split viewer):** Perhitungan `reader_half_start` di Kotlin hanya cabang boolean + pembagian integer `width / 2` yang dieksekusi on-demand saat satu bitmap didekode. Mengumpulkan dan men-serialisasi `List<BatchSplitRequest>` melintasi UniFFI lebih mahal dan tidak cocok dengan alur decode per halaman.
  3. **`merge_regions_batch` (`PageOcrEngine.kt` / `OcrRegionMerger.kt`):** Benchmark menunjukkan perlambatan pada n=1000 (`0.67x–0.76x`) dan tidak konsisten pada n=100 (`0.69x–1.06x`). Secara arsitektur, `ChapterTranslationManager` menjalankan ML Kit per halaman secara asinkron lewat 2 worker agar halaman aktif segera tampil; menahan semua halaman untuk di-merge serentak akan memperburuk *time-to-first-page*.
  4. **`place_overlays_batch` (`TranslationOverlayLayer.kt`):** Benchmark lebih lambat di kedua ukuran (`0.68x–0.80x`). Compose merender satu halaman aktif per layar dan sudah memakai `RustCoreBridge.computeBubbleLayouts` dengan `remember(cacheKey, vwDp, vhDp, fontScale)`.
  5. **`dominant_colors_batch` (`MangaCoverMetadata.kt` / `MangaScreenModel.kt`):** Benchmark lebih lambat di kedua ukuran (`0.86x–0.92x`). Produksi menghitung palette AndroidX (termasuk vibrant/muted) per sampul manga tunggal; memindahkan piksel banyak halaman sebagai `List<List<UInt>>` melalui UniFFI juga berisiko menimbulkan tekanan memori/GC di Android.

---

## 5. Property Test dan Verifikasi

### Property Test (`rust-core/src/batch.rs`)

Semua 9 pengujian di modul `batch` (6 property test berbenih memakai `crate::prop::check` + 2 unit test + 1 sanity check di `batch_bench`) lulus:
- `prefetch_batch_matches_the_single_item_planner` (seed `0xBA_7C_11`): `prefetch_plans(xs)[i] == xs[i].plan()` untuk panjang daftar dan parameter acak.
- `chapter_order_starts_with_the_window_and_covers_every_other_page` (seed `0xBA_7C_22`): awalan persis sama dengan `plan_prefetch`, tanpa duplikasi, tidak memuat halaman aktif, dan tepat mencakup seluruh `0..page_count \ {current_index}` (serta kosong bila input di luar batas).
- `split_batch_matches_the_single_item_splitter` (seed `0xBA_7C_33`): `half_starts(xs)[i] == reader_half_start(xs[i])`.
- `overlay_batch_matches_the_single_item_placement` (seed `0xBA_7C_44`): `place_overlays_batch(xs)[i] == place_overlays(&xs[i])`.
- `ocr_batch_matches_the_single_item_merge` (seed `0xBA_7C_55`): `merge_regions_batch(xs)[i] == merge_regions(...)`.
- `palette_batch_matches_the_single_item_histogram` (seed `0xBA_7C_66`): `dominant_colors_batch(xs)[i] == dominant_color_argb(&xs[i])`.
- `empty_batches_stay_empty` dan `chapter_order_reads_nearest_first_then_the_rest_of_the_chapter`: verifikasi kasus batas kosong dan urutan deterministik.
- `batch_bench.rs` juga menjalankan `assert_eq!` kesetaraan batch vs per-item pada `n = 100` dan `n = 1000` sebelum setiap pengukuran.

### Verifikasi Perintah

| Perintah | Hasil |
|---|---|
| `cargo test -q --manifest-path rust-core/Cargo.toml` | **233 passed, 0 failed** (termasuk 9 test modul `batch`) |
| `cargo clippy -q --manifest-path rust-core/Cargo.toml --all-targets -- -D warnings` | **exit 0** (0 warning) |
| `cargo run --release --manifest-path rust-core/Cargo.toml --example batch_bench` | **exit 0** (2 kali eksekusi penuh, seluruh `assert_eq!` lulus) |
| Audit formatting file Kotlin (`RustCoreBridge.kt` tanpa unused imports & tanpa trailing whitespace; `komikku_rust_core.kt` dikecualikan di `app/build.gradle.kts`) | **bersih** (compile & `spotlessCheck` Kotlin diverifikasi di CI karena VM tanpa JDK/SDK) |

---

## 6. Risiko Tersisa

1. **Belum ada pengukuran end-to-end JVM/ART + JNA/UniFFI di perangkat arm64-v8a:** VM ini tidak memiliki JDK maupun Android SDK, sehingga biaya marshaling Kotlin `List` ↔ `RustBuffer` hanya diestimasi secara kualitatif (yang justru makin memperkuat keputusan konservatif untuk tidak mem-wire jalur yang sudah kalah di host Rust).
2. **Ukuran binding Kotlin bertambah:** Penambahan 6 fungsi ekspor batch dan DTO record memperluas `komikku_rust_core.kt` (+2,962 / -658 baris). Bila di masa depan API batch reader diputuskan tidak dipakai setelah pengukuran perangkat, ekspor ini dapat dipangkas oleh integrator agar ukuran `.so` dan DEX tetap ramping.
3. **Alokasi perantara di `uniffi_api.rs`:** Jika suatu saat `place_overlays_batch` atau `merge_regions_batch` ingin dioptimalkan untuk batch nyata di perangkat, konversi per-elemen secara streaming (tanpa mengalokasi `Vec<OverlayRequest>` / `Vec<OcrMergeRequest>` penuh di muka) serta `Vec::with_capacity` diperlukan agar lokalitas cache tidak turun pada `n = 1000`.
4. **Kompilasi Kotlin dan `spotlessCheck` bergantung pada CI:** Karena tidak ada JDK/Gradle lokal, kompilasi `komikku_rust_core.kt` yang diregenerasi dan `RustCoreBridge.kt` harus diverifikasi pada pipeline CI saat integrasi.
