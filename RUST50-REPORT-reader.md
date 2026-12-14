# Rust50 reader — laporan akhir

## Baseline dan keputusan

Basis `616163ae`, cabang `rust50-reader`. Pekerjaan terdahulu dipertahankan sampai `56d8edc3`, diverifikasi ulang dan diperbaiki di `34fc721e`. Empat modul komputasi terdaftar di `rust-core/src/lib.rs`. Lima operasi diekspor oleh **contoh UniFFI terpisah** `rust-core/examples/reader_ffi.rs`. Jumlah jalur Android baru yang dialihkan ke Rust pada cabang ini **0**. Belum ada bukti rasio 50/50 saat aplikasi berjalan. Tidak ada fitur Kotlin yang dihapus.

| Area | Baseline Kotlin dan alasan tetap aktif | Perhitungan Rust |
|---|---|---|
| Prefetch | `HttpPageLoader.kt:321` mulai dari indeks inklusif yang diklem, hanya `Queue`, prioritas `ADJACENT`. Mengganti langsung berisiko melewatkan halaman pertama. | `prefetch.rs` merencanakan tetangga dari halaman aktif eksklusif, maju lalu mundur. Status dan antrean tetap di loader. |
| Split | `ImageUtil` menangani bitmap. Pemilihan pasangan double page, decode dan transformasi tetap di Android karena bergantung pada status halaman dan bitmap. | `reader_half_start` memilih offset x menurut RTL, halaman sisipan dan inversi. Biaya panggilan lintas bahasa untuk operasi sekecil ini perlu diukur. |
| Overlay | `TranslationOverlayLayer.kt:73–111` sudah memanggil `RustCoreBridge.computeBubbleLayouts` (JNI `layout.rs` dengan fallback Kotlin), mengatur lebar target 76–260 dp dan posisi di Compose. | `overlay.rs` menghitung posisi, batas bubble dan viewport, padding, pembungkusan serta penyusutan font. Pengukuran glyph asli, drag, intip teks dan render tetap Compose. |
| Pasca-OCR | `PageOcrEngine.kt:110` memakai `OcrRegionMerger.kt`. ML Kit tetap Android. Belum ada pengukuran biaya serialisasi halaman. | `ocr_post.rs` menggabungkan blok ke bubble pertama berdasarkan pusat atau IoU, mempertahankan narasi dan mengurutkan enam kelompok baris sesuai RTL/LTR. |
| Warna | `MangaCoverMetadata.kt:114`, `MangaScreenModel.kt:551` memakai AndroidX Palette. `Utils.kt` juga menilai vibrant dan muted. | `palette.rs` menghitung histogram ARGB, luminans dan warna judul. UniFFI hanya mengembalikan warna dominan opsional. Perbedaan kuantisasi dan filter dapat mengubah warna UI. |

## Benchmark release

Host Linux x86_64, rustc 1.100.1, `Instant` dan `black_box`. Rata-rata bilangan bulat ns/operasi dari satu eksekusi per versi. Kolom awal adalah Rust warisan sebelum perbaikan overlay. Kotlin/ART belum diukur untuk kelima baris karena VM tanpa Java, kotlinc dan SDK. Tidak ada klaim percepatan. Variasi besar pada operasi yang kodenya sama menunjukkan pengaruh beban host.

| Operasi dan input | Iterasi | Rust awal | Rust setelah perbaikan |
|---|---:|---:|---:|
| Prefetch 50/100, maju 10, mundur 0 | 100000 | 896 | 86 |
| Split RTL 1081 px | 1000000 | 3 | 1 |
| OCR satu blok dan satu bubble | 10000 | 2202 | 2119 |
| Overlay 360×640 satu bubble Halo dunia | 10000 | 8212 | 4607 |
| Palette 4096 piksel seragam termasuk clone | 1000 | 421177 | 125290 |

Pengukuran memanggil fungsi pembungkus langsung di Rust, termasuk JSON OCR dan overlay. Tidak mencakup marshaling UniFFI, JVM, decode maupun rendering. Helper internal diuji dalam operasi induk. Untuk keputusan aktivasi, bandingkan Kotlin dan binding UniFFI pada arm64-v8a dengan masukan sama, pemanasan, p50/p95 dan alokasi termasuk salinan piksel. Uji juga halaman padat dan sampul multicolor serta bandingkan hasil visual.

## Properti dan regresi

`rust-core/src/reader_checks.rs`, modul masing-masing dan contoh memakai proptest serta pengujian acak berbenih dan unit test.

- Prefetch dibandingkan dengan urutan indeks referensi. Maksimum 32 per arah, terdekat dahulu dalam tiap arah, tanpa duplikasi atau halaman aktif. Indeks tidak valid menghasilkan rencana kosong.
- Split untuk lebar 2 sampai `u32::MAX` menghasilkan dua potongan sepanjang `width/2` tanpa tumpang tindih dan tetap dalam batas. Piksel tengah dilewati pada lebar ganjil.
- `adjacent_boxes_stay_separate` gagal sebelum perbaikan pada `cut=0.05`, horizontal. Lebar minimum dapat menutupi tetangga dan tinggi sebelumnya mencapai dasar layar. Setelah pemotongan dengan pembulatan batas bersama, pasangan horizontal dan vertikal tetap positif dan terpisah pada rentang uji. Luas untuk font memakai dimensi hasil klip dibagi density. `fit_bounds` memeriksa lebar dan tinggi estimasi jika muat, font minimum jika gagal dan monoton terhadap ruang vertikal. Uji tambahan memeriksa penambahan kata serta batas font 512.
- OCR menguji panjang UTF-16 karakter suplementer, konsumsi sekali, sisa blok, urutan stabil dan idempotensi. Pembanding algoritme Kotlin ditulis ulang dalam Rust, belum diverifikasi lintas runtime.
- Palette menguji pembalikan urutan, ambang alpha 125, input kosong, warna rata dan kontras judul. Probe juga memeriksa payload OCR kosong dan batas viewport.

## Verifikasi dan integrasi

Salin `rust-core/{Cargo.toml,Cargo.lock,src,examples}` ke direktori sementara dan jalankan dari sana dengan `CARGO_NET_OFFLINE=true` bila dependensi tersedia. `CARGO_TARGET_DIR` menunjuk ke `rust-core/target` di worktree. Lockfile bersama tetap milik integrator. Muse perlu menyegarkan `Cargo.lock` sesudah menyatukan dev-dependencies `proptest` dan `uniffi` sebelum build `--locked`.

| Perintah | Hasil |
|---|---|
| `cargo test -q` | 114 pustaka + 5 contoh lulus, 0 gagal, 1 pengukuran diabaikan secara default |
| `cargo clippy -q --all-targets -- -D warnings` | exit 0 |
| `cargo build -q --release --example reader_ffi` | exit 0, `nm -D` menunjukkan lima ekspor `reader_*` di `libreader_ffi.so` |
| `cargo test -q --release --example reader_ffi -- --ignored --nocapture` | 1 pengukuran lulus, 0 gagal |

## Risiko tersisa

Kotak sumber yang sejak awal beririsan tetap dapat beririsan. Bubble sangat kecil bisa kosong setelah klip. `fits` adalah estimasi berdasarkan jumlah karakter dan rasio tinggi, sehingga font proporsional, emoji dan pemenggalan CJK membutuhkan pemeriksaan Compose. JSON rusak bisa menghasilkan daftar kosong yang menyerupai halaman tanpa teks. Biaya pencocokan OCR naik dengan hasil kali jumlah bubble dan blok. Binding Kotlin, pengemasan contoh ke APK dan pengujian perangkat belum dilakukan. Target contoh memakai dev-dependency, sehingga build pustaka aplikasi biasa tetap memakai jembatan lama. Jalur produksi dipertahankan sampai ada bukti kesetaraan serta keuntungan terukur.
