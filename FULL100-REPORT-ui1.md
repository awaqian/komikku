# FULL100 UI-1 — Home, Library, Manga detail, Reader asli ke Rust/Slint

Basis: `sub` `2c64eb0c`. Branch: `full100-ui1`. Worktree:
`~/workspace/komikku-full100-ui1`. Master tidak disentuh (tetap kosong
menunggu 100% Rust), data Kotlin vs Rust tidak dihapus, minify/R8
tidak diaktifkan, kode Kotlin tidak diubah sama sekali — layar Rust
hidup berdampingan Compose sampai paritas terbukti per layar.

## Yang diporting

### View-model Rust murni (`rust-ui/src/screens.rs`, baru)
- **Home** (`HomeModel`): continue-reading urut terakhir dibaca,
  chapter selesai dibuang, progress permille, daftar updates +
  badge jumlah chapter baru, total unread library.
- **Library** (`LibraryScreenModel`, memperluas `LibraryModel` lama):
  kategori (dedup case-insensitive, urut alfabet), filter
  query/kategori/unread-only/downloaded-only, sort alfabet/
  last-read/unread/total chapter/latest chapter dua arah, mode
  tampilan comfortable grid/compact grid/list dengan hitung kolom
  dari lebar layar, seleksi multi (toggle).
- **Manga detail** (`MangaDetailModel`): metadata
  judul/author/artist/deskripsi/genre/status/source, favorite toggle,
  daftar chapter dengan filter all/unread/downloaded/bookmarked,
  sort nomor/tanggal dua arah, status unduhan per chapter
  (not-downloaded/queued/downloading/downloaded/error), bookmark,
  hitung unread, target tombol continue (unread pertama urut nomor,
  fallback chapter terakhir), mark-all-read.
- **Reader asli** (`ReaderScreenModel`, memperluas `ReaderModel`
  lama): mode baca LTR/RTL/vertical/webtoon/continuous-vertical,
  arti zona tap per mode (RTL kiri = maju), double-page (langkah 2,
  halaman terlihat 2 kecuali akhir), zoom 100–500% dengan pan
  ter-clamp sebanding zoom, double-tap zoom toggle, reset zoom saat
  pindah halaman, progress permille, jendela prefetch mengecualikan
  halaman terlihat, overlay translate: bubble per halaman dengan
  koordinat permille ter-clamp di dalam halaman, hanya tampil bila
  translate aktif dan teks terjemahan tidak kosong.

### Shell Slint (`rust-ui/slint/ui/app.slint`, ditulis ulang)
Lima layar: Home (continue-reading + progress bar + badge updates),
Library (search + kategori + kartu), Browse (tetap), Manga detail
(header favorite, metadata, daftar chapter read/bookmark/downloaded,
tombol back), Reader (mode label, toggle translate, bubble overlay
di posisi permille, double-click zoom, progress bar). Navigasi:
bottom bar Home/Library/Browse; Library → Detail → Reader;
Home resume → Reader; back berjenjang. Wiring demo data di
`rust-ui/slint/src/lib.rs` dari `demo_home/demo_detail/demo_reader`.

## Verifikasi
- `cargo test --offline` di `rust-ui`: **9 lulus** (5 lama + 4 baru:
  home continue/updates, library kategori/sort/filter/seleksi/kolom,
  detail filter/sort/continue/favorite, reader mode/zoom/double-page/
  overlay). 
- `cargo clippy --all-targets -- -D warnings`: hijau.
- `cargo fmt` diterapkan pada file yang diubah; churn format di
  `examples/bench.rs` dikembalikan.

## Jujur belum terbukti / belum dikerjakan
- Shell Slint **belum terkompilasi**: crates.io tidak terunduh dari
  VM (blocker sama seperti sektor UI sebelumnya), jadi sintaks
  `.slint` dan wiring `slint/src/lib.rs` baru terbukti di CI.
  Risiko: nama property hasil generate (`progress_permille` dari
  `progress-permille` dll.) dan `double-clicked` TouchArea perlu
  dicek saat build CI pertama.
- Data masih demo; seam ke rust-core batch API (library filter,
  reader prefetch, translate overlay) dan ke database belum
  disambungkan — itu langkah integrasi berikutnya, bukan UI-1.
- Gambar cover/halaman belum dirender (kotak placeholder); decode
  gambar Rust sudah ada di sektor image, belum di-wire ke Slint
  `Image`.
- Layar lain Compose (Extensions, Search, History, Updates, Feed,
  Backup, Migrate, Stats, Onboarding, Settings, WebView, login)
  belum terporting — antrean UI-2 dst.
- Belum tes perangkat; APK tidak berubah karena UI Rust belum
  masuk jalur produksi Android.

## File berubah
- `rust-ui/src/screens.rs` (baru, view-model + tes)
- `rust-ui/src/lib.rs` (ekspor modul screens)
- `rust-ui/slint/ui/app.slint` (5 layar)
- `rust-ui/slint/src/lib.rs` (wiring demo home/detail/reader)
- `FULL100-REPORT-ui1.md` (laporan ini)
