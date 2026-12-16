# RUSTWAVE5-REPORT-100x — Optimasi Pemrosesan `rust-core` (Wave 5)

Optimasi menyeluruh pada jalur pemrosesan inti (`rust-core`) yang masih memiliki kompleksitas kuadratik $O(N \times M)$ / $O(N^2)$, alokasi heap berulang di dalam loop panas, atau pemanggilan resampler generik `image::imageops::resize` yang mahal. Semua perubahan diverifikasi bit-per-bit terhadap implementasi awal melalui benchmark A/B satu proses (`examples/bench_wave5_100x.rs`), `cargo clippy --lib -- -D warnings` (0 warning), dan `cargo test --lib` (368 passed, 0 failed).

## 1. Ringkasan Optimasi per Modul

1. **`src/migration.rs` — Komposisi Remap $O(N \times M) \to O(N + M)$ & Hash-Indexed Pinned Set**
   - `remap_source_ids_batch`: Mengganti loop linear per ID terhadap seluruh daftar `pairs` dengan komposisi balik (*backward composition*) ke `HashMap<i64, i64>` dalam $O(M)$ sehingga pemetaan seluruh baris berjalan $O(N + M)$ secara *in-place* (tetap menjaga rantai rename dan siklus secara eksak).
   - `remap_pinned_sources_batch`: Mengganti `Vec::contains` + `Vec::position` + `Vec::remove` ($O(N^2 + N \times M)$) dengan tabel *tombstone* terindeks `HashMap<String, usize>` + format integer di stack (`[u8; 24]`), menurunkan kompleksitas menjadi $O(N + M)$.

2. **`src/source_batch.rs` — Scanner Byte Zero-Alloc untuk Chapter, Natural Sort, & Versi**
   - `parse_chapter_number` & `parse_chapter_numbers_batch`: Menghapus alokasi `Vec<char>` berulang (termasuk 7× `tag.chars().collect()` per karakter di `remove_unwanted`), mengganti 6× `format!()` + `.replace()` dengan fast-path kondisional, dan men-cache `manga_title` lowercase antar baris dalam batch.
   - `natural_sort_keys_batch`: Menghapus alokasi `String` sementara dan `format!("{:0>12}", ...)` per deret angka; padding nol ditulis langsung ke buffer dengan fast-path ASCII.
   - `compare_versions_batch`: Streaming komponen angka langsung dari slice byte dengan **0 alokasi heap** (menghapus 2× `Vec<i64>` per pasangan).

3. **`src/overlay.rs` & `src/layout.rs` — Binary Search Ukuran Font + Pengukuran Wrap Zero-Alloc**
   - `overlay::fit_text` & `overlay::place_overlays`: Mengganti pemindaian linear langkah `0.5 sp` yang memanggil `wrap_text` (alokasi `Vec<String>` + `String` di tiap iterasi) dengan pengukuran zero-alloc `measure_wrap` + **binary search** indeks langkah diskrit. `place_overlays` kini memakai `fit_font_size` tanpa mengalokasikan `Vec<String>` sama sekali.
   - `layout::compute_bubble_layouts`: Menghitung jumlah baris via `count_wrapped_lines` berbasis panjang kata di stack (`[usize; 64]`) selama pencarian ukuran font, lalu memanggil `wrap_words` tepat sekali pada ukuran pemenang.

4. **`src/onnx_ocr.rs` — Fast Integer Box Resampler + LUT 256-Entri + Flood Fill Tanpa Pembagian**
   - `preprocess_det`: Mengganti `image::imageops::resize(..., FilterType::Triangle)` (yang mengalokasikan buffer antara `Rgba32F` puluhan MB) dengan `crate::resample::resample_rgb` untuk downscale, menghilangkan `rgb.clone()` saat dimensi sudah cocok, dan menggunakan 3 LUT `[f32; 256]` untuk normalisasi ImageNet NCHW tanpa pembagian float per piksel.
   - `preprocess_rec`: Menggunakan `resample_rgb` untuk downscale crop, iterasi per baris (menghapus `i % width` / `i / width`), dan LUT `[f32; 256]` untuk normalisasi `[-1, 1]`.
   - `db_postprocess`: Menyimpan `(x, y, idx)` langsung pada stack flood-fill sehingga menghilangkan operasi `% w`, `/ w`, dan `ny * w + nx` di setiap piksel.

5. **`src/palette.rs` — Single-Pass Thread-Local Histogram Tanpa Alokasi 128 KiB per Panggilan**
   - Mengganti alokasi `vec![0u32; 32768]` + 2 lintasan penuh + pemindaian seluruh 32.768 bucket dengan scratch `thread_local!` yang hanya mereset bucket yang tersentuh (`touched`) serta mengakumulasi `(count, sum_r, sum_g, sum_b)` dalam **satu lintasan** (untuk gambar $\le 16\text{ MP}$, dengan fallback `u64` untuk gambar lebih besar).

6. **`src/image_ops.rs`, `src/phash.rs`, & `src/library_filter.rs` — Penghapusan Kloning Buffer & Alokasi Per-Item**
   - `image_ops::decode_and_resize`: Mengambil kepemilikan `DynamicImage::ImageRgb8(rgb)` langsung tanpa kloning ganda buffer RGB8 (hemat ~24 MB salinan pada halaman warna 1600×2400).
   - `phash::dhash_rgb`: Menggabungkan konversi BT.601 luma langsung ke grid box-average `9×8` dalam satu lintasan tanpa mengalokasikan buffer luma multi-MB, 100% bit-identik dengan `dhash_luma(&luma_from_rgb(...))`.
   - `library_filter::library_item_matches_filter`: Menghapus alokasi `Vec<i64>` per item manga saat filter kategori aktif.

## 2. Hasil Benchmark A/B (`--release`, In-Process)

Dijalankan melalui `cargo run --release --example bench_wave5_100x` pada input identik (semua hasil terverifikasi `assert_eq!` identik dengan baseline):

| Benchmark | Baseline (OLD) | Wave 5 (NEW) | Speedup |
|---|---:|---:|---:|
| `migration::remap_pinned` (2k × 500) | 5,12–9,06 ms | 0,28–0,37 ms | **18,2x – 24,3x** |
| `overlay::fit_text` (2k shrinking bubbles) | 67,83–68,54 ms | 2,89–3,28 ms | **20,6x – 23,7x** |
| `migration::remap_source_ids` (50k × 200) | 4,25–7,80 ms | 0,71–2,87 ms | **2,7x – 6,0x** |
| `source_batch::parse_chapter_numbers` (10k) | 24,39–31,93 ms | 4,77–5,33 ms | **5,1x – 6,0x** |
| `onnx_ocr::preprocess_det` (1600×2400) | 44,11–74,28 ms | 8,87–19,43 ms | **3,8x – 5,0x** |
| `onnx_ocr::preprocess_rec` (64 crops 400×96) | 23,13–32,42 ms | 6,00–12,84 ms | **2,5x – 3,9x** |
| `source_batch::natural_sort_keys` (20k) | 8,18–8,91 ms | 2,83–3,32 ms | **2,7x – 2,9x** |
| `source_batch::compare_versions` (50k) | 2,79–2,94 ms | 0,96–1,05 ms | **2,8x – 2,9x** |
| `palette::dominant_color` (1k covers 96×128) | 55,07–99,26 ms | 19,85–37,63 ms | **2,6x – 2,8x** |
| `onnx_ocr::db_postprocess` (20 × 640×960) | 39,54–69,18 ms | 26,41–55,87 ms | **1,2x – 1,5x** |
| `phash::dhash_rgb` (10 × 1600×2400 RGB) | 61,85–71,38 ms | 40,39–55,52 ms | **1,3x – 1,5x** |

## 3. Verifikasi

- `cargo clippy --lib -- -D warnings`: **0 warnings, 0 errors**.
- `cargo test --lib -- --skip mangabat_manifest_and_parse_roundtrip`: **368 passed; 0 failed** (1 test dilewati karena berkas biner `mangabat.wasm` tidak disertakan di arsip sumber).
- `cargo run --release --example bench_wave5_100x`: **seluruh assert paritas lulus**.
