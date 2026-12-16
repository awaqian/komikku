# RUSTWAVE4-REPORT-100x — Komikku Rust-Core Wave 4 & Algorithmic Optimization

## 1. Realitas Arsitektur: Bisakah Komikku Android Menjadi 100% Pure Rust?

Setelah audit penuh terhadap repo `komikku-master` (1.448 file `.kt` / 212.125 LOC dan 69 file `.rs` / 22.093 LOC sebelumnya):

- **Sudah di Rust (`rust-core`, kini 38 modul)**: archive/CBZ, backup (AES-GCM + Argon2), search, library filter/sort/group, dedup, pHash, download queue/plan, image decode/resize/resample/overlay/palette/OCR post-processing, sync diff, tracker payload, migration, settings rules, DB sanitization, source chapter parsing, dan kini **ComicInfo.xml** + **EPUB** (Wave 4).
- **Wajib tetap Kotlin/Android di aplikasi Android ini**:
  1. **Loader Ekstensi APK Tachiyomi/Mihon (`DexClassLoader`)**: Ekstensi sumber manga berbentuk `.apk` DEX bytecode JVM/ART yang tidak dapat dieksekusi oleh binary Rust murni tanpa host JVM/Kotlin.
  2. **UI Jetpack Compose & Android Framework (~188k LOC di `app/` & `presentation-*`)**: Activity, Service, WorkManager, Glance Widget, WebView (Cloudflare bypass), SAF (`UniFile` / `ContentResolver`), dan Material 3.

Karena itu, jalur optimal di repo Android ini adalah **Rust-first Hybrid**: memindahkan seluruh logika murni yang masih tersisa di Kotlin ke `rust-core` (Wave 4) sekaligus mengoptimasi algoritma jalur panas yang masih $O(N^2)$ atau boros alokasi di `rust-core`.

---

## 2. Modul Baru yang Dipindahkan ke Rust (Wave 4)

1. **`rust-core/src/comicinfo.rs`** (migrasi `core-metadata/.../ComicInfo.kt`):
   - Parser & serializer `ComicInfo.xml` v2.0 + ekstensi namespace Tachiyomi/Mihon/SY (`ty:PublishingStatusTachiyomi`, `ty:Categories`, `mh:SourceMihon`, `tysy:PaddingTachiyomiSY`) tanpa dependensi XML eksternal maupun refleksi.
   - Mendukung komentar XML, CDATA, entitas standar & numerik, mapping `ComicInfoPublishingStatus` ↔ `SManga.status`, serta `comicinfo_to_manga_patch` yang identik dengan `SManga.copyFromComicInfo`.
   - Ekspor UniFFI batch: `comicinfo_parse_xml`, `comicinfo_parse_batch`, `comicinfo_parse_patches_batch`, `comicinfo_serialize_xml`.
2. **`rust-core/src/epub.rs`** (migrasi `EpubReader.kt` & `EpubReaderExtensions.kt`):
   - Membaca `META-INF/container.xml`, metadata OPF (`dc:title`, `dc:creator`, `dc:publisher`, `dc:description`, `dc:date`, `meta[property=dcterms:modified]`), parser tanggal ISO-8601 ke UTC epoch ms (menggantikan `SimpleDateFormat` + Jsoup), serta resolusi daftar gambar terurut dari `<manifest>` + `<spine>`.
   - Ekspor UniFFI: `epub_parse_bytes`.

---

## 3. Optimasi Algoritma & Sistem pada `rust-core`

1. **`src/phash.rs` — Exact Multi-Index Hashing (MIH) untuk `duplicate_groups`**:
   - Mengganti loop brute-force $O(N^2)$ dengan deduplikasi hash identik $O(N)$ + **Exact Multi-Index Hashing** berbasis 4 tabel CSR 16-bit (`max_distance <= 3`: 0-bit exact; `4..=7`: 1-bit neighborhood; `8..=11`: 2-bit neighborhood).
   - 100% eksak secara matematis (prinsip pigeonhole, nol *false negative* / *false positive*), terverifikasi identik bit-per-bit terhadap baseline $O(N^2)$.
2. **`src/search.rs` — Myers' Bit-Parallel Levenshtein + O(1) Length Pruning**:
   - `normalize_search_text`: diganti dari 5 pass `.replace()` menjadi single-pass dengan ASCII fast-path.
   - `score_title_similarities` & `rank_search_candidates`: menggunakan algoritma **Myers bit-parallel `u64`** ($O(N)$ operasi bit, nol alokasi heap untuk pola $\le 64$ unit) + pruning batas panjang $O(1)$ pada `rank_search_candidates`.
3. **`src/library_filter.rs` — Zero-Alloc ASCII Search & Schwartzian Index Sort**:
   - `contains_ci`: fast-path ASCII byte-level tanpa alokasi `String` (fallback Unicode hanya jika ada byte non-ASCII).
   - `library_search_batch`: pra-kompilasi komponen query sekali di luar loop + evaluasi *short-circuit* pada field murah sebelum memindai `Vec` tag/genre.
   - `library_sort_batch`: transformasi Schwartzian + sort indeks ringan `(usize, String)` menggantikan pemindahan struct `LibraryFilterItem` (~400 byte) dan alokasi `to_lowercase()` di setiap komparasi $O(N \log N)$.

---

## 4. Hasil Verifikasi & Benchmark A/B (`--release`, In-Process)

- **`cargo test --lib`**: `347 passed; 0 failed; 0 ignored`
- **`cargo clippy --lib -- -D warnings`**: `0 warnings, 0 errors`
- **`cargo run --release --example bench_wave4`**:

| Benchmark | Baseline (OLD) | Wave 4 (NEW) | Speedup / Throughput |
|---|---:|---:|---:|
| `phash::duplicate_groups` (N=25.000, d≤3) | 378,07 ms | 5,17 ms | **73,2x** |
| `phash::duplicate_groups` (N=10.000, d≤3) | 63,09 ms | 2,03 ms | **31,0x** |
| `phash::duplicate_groups` (N=10.000, d≤6) | 59,79 ms | 3,95 ms | **15,1x** |
| `phash::duplicate_groups` (N=10.000, d≤10) | 57,01 ms | 22,22 ms | **2,6x** |
| `search::rank_search_candidates` (N=10.000) | 15,38 ms | 0,49 ms | **31,6x** |
| `search::score_title_similarities` (N=10.000) | 18,25 ms | 4,04 ms | **4,5x** |
| `library_filter::library_sort_batch` (N=10.000) | 22,20 ms | 7,45 ms | **3,0x** |
| `comicinfo::parse_patches_batch` (N=10.000) | — | 12,55 ms | **797.110 docs/detik** |
| `epub::parse_epub_bytes` (N=1.000) | — | 14,75 ms | **67.792 epubs/detik** |

*(Catatan: `library_search_batch` menerima `Vec<LibraryFilterItem>` by-value sehingga waktu `drop(items)` pada 10.000 struct mendominasi ~6 ms di akhir fungsi, sementara beban pencarian internalnya sendiri telah dipangkas tanpa alokasi `to_lowercase()` per field.)*
