# FULL100 UI-2 — Browse, Extensions, Search, History, Updates, Feed ke UI Rust Slint

Basis: branch `sub` commit `2c64eb0c` (integrasi full100: WASM Mangabat,
HTTP+JS Rust, ONNX OCR, prototipe UI Slint Library/Browse/Reader).
Worktree `~/workspace/komikku-full100-ui2`, branch `full100-ui2`.
Tidak push master, master tetap kosong menunggu 100% Rust. Data Kotlin vs
Rust (laporan bench, BATCH/RUSTWAVE, worktree/branch sektor) tidak dihapus.
Minify/R8 tidak disentuh. Kode Kotlin tidak diubah sama sekali.

## Yang diporting

Enam layar Compose dipindah jadi view-model Rust murni di
`rust-ui/src/lib.rs` (409 baris, +190 dari UI-1) plus layar Slint di
`rust-ui/slint/ui/app.slint` (343 baris) dan wiring demo di
`rust-ui/slint/src/lib.rs` (74 baris). Pola sama UI-1: view-model tanpa
dependensi, teruji tanpa display, seam untuk batch API rust-core yang
sudah ada; shell Slint crate terpisah karena crates.io tidak terunduh
dari VM, jadi shell compile-verified di CI, bukan di sini.

- **Browse** — tab Sources/Extensions (`BrowseTab`, `browse-tab` di
  AppWindow). Sources tetap `BrowseModel` UI-1: pinned dulu lalu alfabet.
- **Extensions** — `ExtensionsModel`: terpasang dulu, yang ada update
  di depan, lalu alfabet; query menyaring nama/bahasa; NSFW disembunyikan
  kecuali `show_nsfw`; `pending_updates()` menghitung update terpasang.
  Layar Slint: nama, bahasa, versi, penanda update, Install/Installed.
- **Search** — `SearchModel`: hasil dikelompokkan per source urutan
  first-seen, hit yang sudah di library di depan tiap grup, query kosong
  tidak menghasilkan grup. Layar: kotak query + daftar hit + source.
- **History** — `HistoryModel`: terbaru dulu, `remove(manga)` untuk
  hapus riwayat. Layar: manga, chapter, persen progres, klik lanjut baca.
- **Updates** — `UpdatesModel`: terbaru dulu (seri diurut nama manga),
  `not_downloaded()` menghitung yang belum terunduh. Layar: manga,
  chapter, penanda downloaded.
- **Feed** — `FeedModel`: terbaru dulu, filter per source opsional.
  Layar: manga, source, chapter.

Bottom bar sekarang tujuh tab: Library, Browse, Reader, Search,
History, Updates, Feed. Klik baris Search/History/Updates/Feed membuka
Reader, sama seperti Library.

## Verifikasi

- `cargo test --offline` di `rust-ui/`: **10 lulus, 0 gagal**
  (5 tes UI-1 + 5 tes UI-2 baru: urutan extensions + NSFW + query,
  grouping search, history order/remove, updates order/pending,
  feed filter/order + default tab).
- `cargo clippy --offline --all-targets -- -D warnings`: hijau
  (sort_by_key + is_none_or diperbaiki iteratif).
- Shell Slint belum terkompilasi lokal — blocker sama UI-1: crates.io
  tidak bisa diunduh dari VM dan tidak ada crate Slint di cache.
  Struct/property/callback Slint ditulis mengikuti pola UI-1 yang
  sudah ada; nama property berstrip (`update-available`, `in-library`,
  `progress-pct`, `search-hits`, `browse-tab`) terpetakan ke field
  Rust underscore oleh codegen Slint. Integrator wajib compile shell
  di CI sebelum klaim hijau.

## Jujur yang belum

- Data masih demo rows; belum terhubung ke database/source asli.
  Seam-nya view-model: Extensions dari katalog ekstensi + WASM,
  Search dari batch search rust-core, History/Updates/Feed dari
  query database yang logikanya sudah Rust (gelombang database).
- Belum ada gambar sampul, ikon source, pull-to-refresh, pagination,
  filter chip, atau dialog konfirmasi — itu paritas visual berikutnya.
- Layar Compose yang belum terporting sesudah UI-2: Home, Manga detail,
  Settings (seluruhnya), Backup, Migrate, Stats, Onboarding, WebView,
  login, dan reader asli (zoom/mode baca/overlay translate).
- Delta ukuran APK belum terukur (VM tanpa target arm64/NDK); selama
  transisi APK membesar sampai Compose benar-benar dibuang.

## Berikutnya

Integrator merge `full100-ui2` ke `sub`, compile shell Slint di CI,
lalu swarm UI-3: Home, Manga detail, Settings. Master tetap kosong
sampai 100% Rust terbukti, sesuai aturan user.
