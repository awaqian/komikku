# RUSTWAVE3-REPORT-source — API source ke Rust (gelombang terakhir)

Basis: master `ef6bca58`, branch `rustwave3-source`, worktree
`~/workspace/komikku-rustwave3-source`. Perintah user: Komikku full Rust
kecuali yang tidak bisa diganti; semua gelombang selesai baru tes live.
Tidak push, minify/R8 tidak diaktifkan, data Kotlin vs Rust tidak dihapus.

## Yang dipindah ke Rust

Modul baru `rust-core/src/source_batch.rs` (murni, tanpa dependensi regex —
scanner tangan meniru pola Kotlin):

- `parse_chapter_number` / `parse_chapter_numbers_batch` — cermin persis
  `ChapterRecognition.parseChapterNumber` (domain): known number -2/>-1
  menang, judul manga dibuang dari nama chapter, koma/strip jadi titik,
  whitespace sebelum extra/special/omake dibuang, tag unwanted
  (v/ver/vol/version/volume/season/s + angka) dibuang bila >1 angka,
  kasus `ch.xx` didahulukan, desimal sub-chapter, alpha postfix
  (extra .99, omake .98, special .97, a=.1 … i=.9). Ini logika API source
  paling panas: setiap sync chapter dari source mana pun melewatinya.
- `natural_sort_keys_batch` — kunci urut natural case-insensitive (digit
  run di-zero-pad) untuk daftar folder/chapter source lokal; perbandingan
  string biasa = urutan natural.
- `validate_urls_batch` — validasi+normalisasi URL http(s) source/base
  (host wajib ada dan bertitik, trailing slash dibuang, invalid = "").
- `compare_versions_batch` — banding versi dotted -1/0/1 untuk cek update.
- `format_sizes_batch` — teks ukuran manusiawi B/KB/MB/GB/TB.
- `notification_lines_batch` — baris ringkasan notifikasi
  "Judul — N new chapter(s)".

Yang tetap Kotlin/Android (tidak bisa diganti Rust): pemuat ekstensi APK,
WebView, HTTP client OkHttp + cookie jar, filesystem source lokal
(UniFile/SAF), parsing ComicInfo XML dan details.json (details.json sudah
punya jalur Rust dari gelombang parsing), Compose UI, layanan Android.

## UniFFI + binding + wire

- Ekspor UniFFI di `uniffi_api.rs`: `source_parse_chapter_numbers_batch`
  (record `ChapterNameRow`, known null dikodekan NaN),
  `source_natural_sort_keys_batch`, `source_validate_urls_batch`,
  `source_format_sizes_batch`. Binding Kotlin diregenerasi dengan
  `rust-core/generate-bindings.sh` (`--no-format`, perlu spotless saat
  integrasi seperti gelombang sebelumnya).
- Facade `RustCoreBridge.sourceParseChapterNumbers(rows)` — null bila
  native tidak termuat / hasil tidak seukuran input.
- Wire produksi: `SyncChaptersWithSource` menghitung nomor seluruh daftar
  chapter source dalam satu panggilan Rust sebelum loop, fallback
  `ChapterRecognition` Kotlin per item. Penjaga kesetaraan: hasil Rust
  hanya dipakai bila nama chapter tidak berubah oleh `prepareNewChapter`
  (`chapter.name == sourceChapter.name`); bila berubah, jalur Kotlin lama
  yang jalan. Perilaku tidak berubah.
- Belum di-wire (API siap): natural sort ke LocalSource (modul
  source-local tidak bisa depend bridge app, perlu injeksi seperti
  legacyDetailsParser), validasi URL, format ukuran, banding versi,
  teks notifikasi — dicatat untuk integrator/gelombang kecil berikutnya.

## Verifikasi

- Unit test kasus ChapterRecognition dari dokumentasi Kotlin:
  `Vol.1 Ch. 4` → 4, `Bleach 567` → 567, tag volume bertumpuk → 12,
  `12 special` → 12.97, `10.5`, `10a` → 10.1, tanpa angka → -1,
  known -2 dipertahankan.
- Property test proptest: batch == per-item untuk parse chapter number
  (nama acak), panjang output natural-sort/validate-url == panjang input.
- `cargo test` penuh: **310 lulus**, 0 gagal.
- `cargo clippy --all-targets -- -D warnings`: hijau.
- Kotlin belum dikompilasi lokal (VM tanpa JDK) — compile terbukti di CI
  saat integrasi; risiko ktlint import bridge/binding untuk integrator.

## Bench jujur

`rust-core/examples/source_bench.rs`, profil debug host, VM load tinggi
(~14, banyak sektor compile bersamaan), release tidak selesai antre
compile. Angka per panggilan batch vs loop per-item Rust yang sama:

- n=10: batch 3,56 ms vs per-item 0,66 ms (noise load; batch kalah)
- n=100: batch 10,98 ms vs per-item 9,59 ms
- n=1000: batch 45,52 ms vs per-item 35,95 ms
- n=5000: batch 203,23 ms vs per-item 215,84 ms (batch menang tipis)

Jujur: di host debug berisik ini batch tidak menunjukkan keunggulan
konsisten; keunggulan produksi yang diharapkan adalah satu panggilan
UniFFI untuk seluruh daftar chapter menggantikan N panggilan regex JVM,
dan itu hanya terbukti di bench on-device arm64 (keluhan lama, belum
dikerjakan). Biaya absolut per sync chapter (ratusan item) jauh di bawah
ambang terasa. Baseline Kotlin/JVM tidak diukur (tanpa JDK).

## Sisa / catatan integrator

- Spotless binding hasil generate + layout import bridge (IntelliJ).
- Wire lanjutan API siap di atas bila diinginkan.
- Tes live akhir sesudah integrasi semua gelombang: ekstensi Keiyoushi,
  scroll/baca, unduh, backup cross Kotlin↔Rust, translate Sub2API SubQ.
