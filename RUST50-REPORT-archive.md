# Rust50 — arsip CBZ/ZIP dan cache gambar

**Keputusan integrasi.** Lima fungsi Rust tersedia lewat UniFFI opsional. Android masih memakai jalur lama sepenuhnya. Belum ada bukti percepatan end-to-end atau kesetaraan lintas bahasa untuk mengalihkan pembaca dan cache produksi.

## Baseline

Basis `616163ae` (origin/master). Checkpoint saat melanjutkan `a105bf30` sudah bersih, 74 tes lulus. Catatan awal agen sebelumnya menyebut 67 tes pada `6f8b7123`.

- `source-local` mengenali ZIP/CBZ, RAR/CBR, 7z/CB7 dan TAR/CBT melalui `io/Archive.kt`. `LocalSource`, `ChapterLoader` dan `DownloadPageLoader` menggunakan `core/archive` untuk metadata atau halaman. `ArchiveReader` melakukan mmap, memeriksa enkripsi dan menelusuri header lewat `ArchiveInputStream` (libarchive) sampai nama cocok. `ArchivePageLoader` menangani seleksi gambar serta mode file, memori dan disk.
- `app/.../data/cache/ChapterCache.kt` memakai batas preferensi, `PagePreviewCache.kt` 75 MiB. DiskLruCache mengelola jurnal, editor dan penggusuran. Keduanya serta `CoverCache` memakai `DiskUtil.hashKeyForDisk` → `Hash.md5`. Coil punya cache tersendiri.

## Implementasi dan invariant

`rust-core/src/cbz.rs` menerima byte di memori, tanpa membuka path. `open` membatasi input 64 MiB, indeks 4096 entri, nama 1024 byte dan keluaran 32 MiB per entri. Pemeriksaan mencakup rentang data, komponen path kosong, titik, induk, backslash, titik dua, NUL, symlink serta enkripsi.

| Rust → Kotlin | Kontrak dan bukti proptest |
|---|---|
| `cbz_entries` → `cbzEntries` | Urutan direktori pusat tanpa folder. `index` menguji nama bersarang dan arsip terpotong. `traversal` menguji lima bentuk awalan berbahaya. Daftar sukses belum menjamin CRC. |
| `cbz_page` → `cbzPage` | `round_trip` mengembalikan byte identik untuk Store/Deflate dan `None` bila nama hilang. `bad_crc` mengubah satu bit data Store dan mengharapkan kegagalan. |
| `cbz_valid` → `cbzValid` | Baca hingga EOF per entri terindeks, periksa panjang dan CRC dengan anggaran total 128 MiB. `validate_all` memastikan urutan dua halaman dan mendeteksi kerusakan halaman kedua sekalipun halaman pertama terbaca. |
| `image_cache_key` → `imageCacheKey` | `src/image_cache.rs` mempertahankan MD5 UTF-8 heksadesimal kecil. `lowercase_utf8` membandingkan format byte dari pustaka digest yang sama. `known_key` memberi vektor tetap `abc`. |
| `eviction_count` → `evictionCount` | Ukuran `u64` dari tertua ke terbaru. Kurangi anggaran dari belakang. `minimal_prefix` memeriksa dengan jumlah `u128` bahwa sisa ≤ batas dan mengembalikan satu entri lagi akan melampaui batas bila ada penggusuran. |

## Benchmark release

Dari `rust-core`, jalankan `cargo run --locked --release -q --example bench_archive`. Host x86_64, rustc 1.100.1, median tujuh batch sesudah pemanasan, `black_box`, tanpa I/O, JVM atau UniFFI. Arsip sintetis Store berisi 64 × 64 KiB. Angka satu eksekusi VM dapat bervariasi.

| Operasi | Iterasi/batch | ns/operasi |
|---|---:|---:|
| Daftar | 100 | 40 307 |
| Ekstrak `63.jpg` | 100 | 75 505 |
| Validasi penuh | 40 | 2 862 284 |
| Satu salinan buffer arsip | 40 | 662 010 |
| Kunci URL Unicode | 20 000 | 1 940 |
| LRU 4096 × 64 KiB, batas 75 MiB, keluarkan 2896 | 10 000 | 8 870 |

**Pembanding lama.** JDK, kotlinc dan SDK Android tidak tersedia di VM. Waktu Kotlin/libarchive dan Hash.md5 belum terukur. DiskLruCache tidak mengekspos fungsi kebijakan murni yang setara. Salinan buffer di atas hanya mengukur `Vec::clone` Rust. Biayanya sekitar 8,8 kali ekstraksi satu halaman pada sampel ini. Tidak ada klaim speedup Kotlin atau angka arm64.

## Verifikasi dan reproduksi

Di `rust-core` semua perintah berikut keluar 0. Suite mencakup 75 tes lulus, 0 gagal, termasuk tujuh property test wilayah ini dan satu vektor MD5. Generator menghasilkan lima tanda tangan Kotlin di `target/archive-kt`.

```sh
cargo test --locked -q
cargo clippy --locked -q -- -D warnings
cargo clippy --locked -q --example bench_archive -- -D warnings
cargo clippy --locked -q --features uniffi --example komikku_rust_core -- -D warnings
cargo build --locked -q --features uniffi --example komikku_rust_core
cargo run -q --locked --features uniffi --bin uniffi-bindgen -- generate --library target/debug/examples/libkomikku_rust_core.so --language kotlin --out-dir target/archive-kt --no-format
```

## Yang tetap di Kotlin dan risiko

- `examples/komikku_archive.rs` merupakan cdylib contoh terpisah dengan nama sama seperti pustaka JNI. Jangan menimpa pustaka aplikasi. Integrator perlu menyatukan ekspor, membangkitkan binding dan memeriksa runtime Kotlin, build arm64 serta pengukuran perangkat sebelum aktivasi. Tidak ada perubahan Kotlin aplikasi atau pengujian Gradle.
- SAF, UI, Coil, pembacaan streaming, penulisan, kata sandi, EPUB dan format lain tetap memakai implementasi lama. Interface `ByteArray` menyalin input sebelum batas Rust diperiksa dan membuka ulang indeks tiap panggilan. Batas entri diterapkan setelah parsing direktori. Ukur memori puncak dan waktu halaman awal/akhir termasuk FFI.
- `false`/`null` dapat berarti data rusak atau di luar subset. Validasi mencakup entri yang terlihat melalui pustaka ZIP. Nama duplikat, encoding lama dan kesesuaian header lokal dengan direktori belum dibuktikan setara dengan libarchive. CRC tidak mengautentikasi isi. Tidak ada ekstraksi ke filesystem.
- MD5 dipertahankan untuk kompatibilitas nama saja. Uji diferensial dengan `Hash.md5` diperlukan sebelum mengubah kunci aktif. Kebijakan LRU memerlukan snapshot konsisten dan urutan akses nyata. Menghapus langsung dari disk dapat merusak jurnal sehingga kepemilikan tetap di DiskLruCache.
