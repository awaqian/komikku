# RUSTWAVE3-REPORT-database

Sektor DATABASE gelombang terakhir Komikku full Rust. Basis master `ef6bca58`,
branch `rustwave3-database`, worktree `~/workspace/komikku-rustwave3-database`.
Tidak push. Data Kotlin vs Rust tidak dihapus. Minify/R8 tidak disentuh.

## Yang dipindah ke Rust

SQLite-nya sendiri tetap Android/SQLDelight (23 file `.sq`, `AndroidDatabaseHandler`,
`QueryPagingSource` tidak berubah). Yang pindah adalah logika murni di sekitarnya,
sebagai modul baru `rust-core/src/db_batch.rs`, semua batch-shaped (satu crossing
UniFFI per daftar, bukan per baris, karena marshalling UniFFI/JNA mendominasi
panggilan kecil — keluhan utama yang sudah dicatat untuk agy):

1. `sanitize_chapter_names_batch` — cermin persis `ChapterSanitizer.sanitize`
   (modul data): trim whitespace Kotlin, buang prefix judul manga, trim
   karakter pemisah `- _ , :` dan set whitespace Unicode yang sama persis
   dengan array Kotlin-nya.
2. `sanitize_queries_batch` — cermin persis `QuerySanitizer.sanitize`
   (core/common) termasuk penggantian karakter spesial
   (`’‘`→`'`, `“”`→`"`, `–—`→`-`, `…`→`...`).
3. `like_contains_patterns_batch` — perencanaan pola LIKE contains-match:
   escape `\`, `%`, `_` lalu bungkus `%...%`, siap dipasangkan dengan
   `ESCAPE '\'` di SQL. Query `.sq` saat ini (`mangas.sq`, `historyView.sq`)
   menginterpolasi input user mentah ke LIKE, jadi `%`/`_` dari user
   berfungsi sebagai wildcard; API ini menutup celah itu begitu query
   di-wire dengan klausa ESCAPE.
4. `plan_in_chunks` — perencanaan chunk `IN (...)` di bawah batas variabel
   SQLite (clamp 1..=900, menyisakan ruang parameter lain dari batas 999
   Android lama). Urutan dipertahankan, tidak ada id hilang/dobel.
5. `validate_identifiers_batch` — validasi identifier skema (nama tabel/kolom
   bentuk unquoted SQLite) plus deteksi duplikat case-insensitive seperti
   SQLite, untuk validasi skema/migrasi.

Ekspor UniFFI di `uniffi_api.rs`: `db_sanitize_chapter_names_batch`,
`db_sanitize_queries_batch`, `db_like_contains_patterns_batch`,
`db_plan_in_chunks_batch`, `db_validate_identifiers_batch`
(+ record `DbIdentifierReport`). Binding Kotlin diregenerasi.
Facade `RustCoreBridge.dbSanitizeChapterNames/dbSanitizeQueries/
dbLikeContainsPatterns/dbPlanInChunks/dbValidateIdentifiers`, semua
mengembalikan null bila native tidak termuat atau hasil tidak masuk akal
(ukuran tidak cocok), sehingga pemanggil jatuh ke jalur Kotlin lama.

## Wire produksi

- `SyncChaptersWithSource`: nama seluruh daftar chapter dari source
  disanitasi satu panggilan Rust sebelum mapping; fallback per-item
  `ChapterSanitizer` Kotlin persis seperti sebelumnya. Ini jalur yang
  benar-benar batch (ratusan chapter per manga), jadi marshalling
  teramortisasi.
- Belum di-wire (API siap): sanitasi query di paging source (per pencarian,
  batch ukuran 1 — kalah marshalling), pola LIKE (butuh perubahan `.sq`
  menambah `ESCAPE '\'`, disentuh integrator/CI agar SQLDelight codegen
  terverifikasi), chunk IN dan validasi identifier (belum ada pemanggil
  produksi yang butuh; disiapkan untuk migrasi/ekspor massal).

## Verifikasi

- `cargo test db_batch`: 8 tes lulus (5 unit cermin Kotlin/LIKE/chunk/
  identifier + 3 proptest: batch==per-item untuk ketiga fungsi string,
  chunk mempartisi id tanpa hilang/dobel, sanitasi idempoten).
  Total suite 316 tes (308 lama + 8 baru).
- `cargo clippy --all-targets -- -D warnings`: hijau, tanpa warning.
- Kotlin belum dikompilasi lokal (VM tanpa JDK); compile terbukti di CI
  saat integrasi. Binding hasil generate mungkin perlu spotless/ktlint
  oleh integrator seperti gelombang sebelumnya.
- Perilaku berubah: tidak ada pada jalur ter-wire (cermin persis, fallback
  identik). Catatan jujur: `trim()` Kotlin memakai `Char.isWhitespace`,
  Rust memakai `char::is_whitespace`; keduanya Unicode White_Space,
  setara untuk karakter yang relevan di nama chapter.

## Bench jujur

`rust-core/examples/db_bench.rs`, host release, batch vs per-item Rust
(bukan JVM, bukan arm64 HP — bench on-device tetap keluhan terbuka).
Run release tidak selesai (compile LTO antre di VM load ~15 dari gelombang
paralel, dihentikan setelah >20 menit); angka di bawah profil debug host,
berisik, hanya orde besaran: sanitize n=10 batch 41µs vs per-item 26µs,
n=100 244µs vs 1406µs, n=1000 4288µs vs 5000µs, n=5000 78748µs vs
27162µs (noise load, jangan dikutip sebagai rasio); plan_in_chunks
100.000 id → 112 chunk dalam 466µs. Di dalam Rust batch dan per-item
setara; keuntungan batch ada di sisi FFI (satu crossing vs n crossing),
yang tidak terukur di bench host ini.

## Sisa Kotlin di sektor database (sengaja)

- SQLite + SQLDelight codegen + `AndroidDatabaseHandler` (layanan Android).
- Mapper baris (`MangaMapper`, `ChapterMapper`, dll.) — pemetaan tipe
  SQLDelight ke domain, terikat codegen; logika murninya sudah tercakup
  sektor domain/dedup/filter gelombang sebelumnya.
- Query `.sq` itu sendiri adalah deklarasi SQL, bukan logika yang bisa
  dipindah tanpa mengganti SQLite.

## Catatan akhir

Binding diregenerasi dari cdylib debug (`uniffi-bindgen generate
--no-format`); diff terhadap binding lama hanya penambahan 179 baris
sektor database, tidak ada fungsi lama berubah. Tipe facade dicek manual
terhadap binding (`chunkSize: UInt`, `DbIdentifierReport.valid/
duplicateIndices`).
