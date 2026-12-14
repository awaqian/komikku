# Rust50 archive & cache

## Baseline dan rencana verifikasi

`616163ae`, checkpoint warisan `6f8b7123`, `cargo test --locked -q` 67 lulus. `source-local` LocalSource dan ArchivePageLoader memakai core/archive ArchiveReader (libarchive, enkripsi, stream). Archive.kt mendukung zip/cbz, rar/cbr, 7z/cb7, tar/cbt. ChapterCache (preferensi) dan PagePreviewCache (75 MiB) memakai DiskLruCache. Keduanya serta CoverCache memakai DiskUtil.hashKeyForDisk → Hash.md5.

- `rust-core/src/image_cache.rs` uji kunci UTF-8, ukuran ekstrem dan minimalitas prefix LRU.
- `rust-core/src/cbz.rs` uji daftar, traversal, round-trip dan integritas halaman.
- Per fungsi jalankan tes terarah dan clippy sebelum checkpoint. Uji seluruh crate, bangkitkan Kotlin UniFFI dan ukur release sebelum memutuskan aktivasi Android. Pertahankan jalur lama bila belum terbukti.
