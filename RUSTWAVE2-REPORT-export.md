# RUSTWAVE2-REPORT-export — ekspor/impor library ke Rust

Sektor EXPORT gelombang Rust 2, basis `a6db3df0`, branch `rustwave2-export`.
Tujuan user: Komikku full Rust kecuali yang tidak bisa diganti, dan
impor/ekspor backup versi Kotlin dan Rust **cross-compatible dua arah**.

## Yang dibangun

`rust-core/src/export_proto.rs` — codec wire protobuf untuk payload
backup library (model `Backup`, kotlinx-serialization ProtoBuf,
di-gzip sektor backup saat di disk):

- `parse_message` / `encode_message`: parser wire generik (varint,
  fixed64, length-delimited, fixed32), urutan field dan **unknown
  field dipertahankan**, re-encode kanonik varint minimal.
- `build_backup(manga, categories)`: builder typed yang mengeluarkan
  nomor field dan wire type persis skema `@ProtoNumber` Kotlin
  (`BackupManga` 1/2/3/16/17/100, `BackupChapter` 1/2/4/5/6,
  `BackupCategory` 1/2/3/900, top-level manga=1, kategori=2).
- `summarize_backup` / `summarize_backup_batch`: ringkasan impor satu
  panggilan per daftar — hitungan manga/kategori/source/preference/
  extension store/saved search/feed/chapter, judul manga, hitungan
  unknown field, error per item terisolasi.
- `reencode_backup_batch`: parse + re-encode kanonik banyak payload
  sekali panggil, error per item.
- Ekspor UniFFI `ffi_backup_summarize_batch` + record
  `BackupSummaryRecord`, binding Kotlin diregenerasi
  (`--no-format`, +135 baris), facade
  `RustCoreBridge.backupSummarizeBatch` fallback null.

## Cross-compat Kotlin <-> Rust (syarat user)

- **Kotlin -> Rust**: byte gaya kotlinx ProtoBuf (fixture dibangun
  persis skema: manga field 1 berisi source/url/title/favorite)
  ter-parse dan re-encode **byte-identik**
  (`kotlin_style_bytes_roundtrip_identical`). Unknown field masa
  depan (field 999/1234) selamat roundtrip, tidak dibuang.
- **Rust -> Kotlin**: `build_backup` memakai nomor field/wire type
  skema Kotlin, jadi kotlinx ProtoBuf men-decode backup buatan Rust
  sebagai `Backup` normal; dibuktikan `rust_built_backup_summarizes`
  dan proptest build->summarize (judul/kategori/hitungan cocok).
- Property test wire: field acak (nomor 1..2000, semua wire type)
  encode->parse identik dan re-encode identik; batch == per-item
  untuk summarize pada payload acak termasuk yang rusak.
- Input terpotong/rusak menghasilkan error, bukan panic.

Catatan jujur: bukti silang di sini di level wire-format + skema,
belum menjalankan decoder kotlinx sungguhan di JVM (VM tanpa JDK).
Tes live perangkat sesudah integrasi adalah vonis akhirnya: buat
backup, restore, dan silang dengan file backup Kotlin lama.

## Wire produksi

`BackupDecoder.decode`: sesudah unpack native/Okio, payload
di-cross-check `backupSummarizeBatch`; payload yang tidak bisa
di-parse Rust sebagai protobuf ditolak dengan pesan
`invalid_backup_file_unknown` yang sama seperti kegagalan Kotlin.
Native absen atau ringkasan bersih -> decoder Kotlin jalan persis
seperti sebelumnya (fallback penuh, perilaku tidak berubah untuk
file valid).

Belum di-wire: builder `build_backup` ke `BackupCreator` (creator
masih menyusun `Backup` Kotlin lalu ProtoBuf; menggantinya butuh
memetakan seluruh model termasuk preference/tracking/metadata),
dan UI preview impor memakai ringkasan (API + facade siap).

## Bench (host release, VM bersama berisik)

`rust-core/examples/export_bench.rs`, 10 payload x 20 iterasi:

| manga | byte | batch | per-item | re-encode 20x |
|---|---|---|---|---|
| 10 | 5.730 | 8,86 ms | 3,18 ms | 33,8 µs |
| 100 | 57.480 | 89,5 ms | 90,5 ms | 451,5 µs |
| 1000 | 577.652 | 586 ms | 700 ms | 21,6 ms |

Batch menang di ukuran besar (satu penyeberangan untuk daftar),
kalah di kecil karena alokasi; re-encode kanonik murah. Bench JVM
vs Kotlin tidak jalan (tanpa JDK), rasio arm64 perlu konfirmasi
perangkat. Angka absolut berisik karena load VM paralel.

## Verifikasi

- `cargo test --lib`: **288 lulus** (7 baru sektor ini, 3 proptest).
- `cargo clippy --all-targets -- -D warnings`: hijau.
- Kotlin belum dikompilasi lokal (tanpa JDK) — risiko ktlint import
  dan format binding `--no-format` untuk integrator/CI, pola sama
  sektor sebelumnya.
- Data Kotlin vs Rust tidak dihapus; tidak push.
