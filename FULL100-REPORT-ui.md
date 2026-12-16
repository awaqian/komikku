# FULL100 Report — UI Rust (Slint) prototype

Basis: branch `sub` commit `1a1ac648` (wave4), worktree
`~/workspace/komikku-full100-ui`, branch `full100-ui`. Compose tetap UI
produksi; prototipe ini berdampingan, tidak menyentuh kode Kotlin sama
sekali. Minify/R8 tidak diaktifkan. Data Kotlin vs Rust tidak dihapus.

## Yang dibangun

Crate baru `rust-ui/` dua lapis:

1. **`rust-ui/` (view-model murni Rust, tanpa dependensi)** —
   `LibraryModel` (filter pencarian case-insensitive tanpa alokasi per
   judul, total unread), `BrowseModel` (pinned dulu lalu alfabet),
   `ReaderModel` (navigasi halaman ter-clamp, jendela prefetch).
   Ini seam tempat batch API rust-core yang sudah ada
   (`library_filter`, parsing source, prefetch reader) nanti memberi data
   asli menggantikan baris demo.
2. **`rust-ui/slint/` (shell Slint)** — `ui/app.slint` (179 baris) berisi
   tiga layar inti plus bottom bar: **Library** (kotak cari + daftar kartu
   manga unread/downloaded), **Browse** (daftar source pinned/lang),
   **Reader** (halaman, tap kiri/kanan prev/next, indikator n/total).
   `src/lib.rs` mengikat view-model ke model Slint; entry Android
   `android_main` di belakang feature `android`
   (`slint/backend-android-activity-06`).

## Verifikasi (jujur)

- `cargo test --release --offline`: **5 tes lulus** (filter library,
  total unread negatif, urutan browse pinned, clamp navigasi reader,
  jendela prefetch).
- `cargo clippy --release --all-targets -- -D warnings`: hijau.
- Binary host jalan: mencetak state library/browse/reader dari
  view-model yang sama yang dirender Slint.
- **Shell Slint belum terkompilasi di VM ini**: crates.io tidak bisa
  diunduh (proxy macet, transfer 0 byte/30 dtk, dicoba dua kali termasuk
  `CARGO_HTTP_TIMEOUT=600`), dan tidak ada crate UI (slint/egui/iced/
  dioxus) di cache lokal. Karena itu shell dipisah crate sendiri supaya
  view-model tetap teruji offline; shell harus dibuild di CI yang punya
  jaringan (`cargo build --release` di `rust-ui/slint/`). Risiko nyata:
  API Slint 1.x di `app.slint`/`lib.rs` bisa butuh penyesuaian kecil saat
  pertama kali dikompilasi.
- **Belum ada APK**: VM hanya punya target x86_64, tidak ada
  aarch64-linux-android/NDK, jadi ukuran APK dan kecepatan di HP belum
  terukur. Angka di bawah estimasi host, bukan vonis perangkat.

## Ukuran & kecepatan (host x86_64, release, stripped)

- Binary view-model: **356.344 byte**; `.so` 313.648 byte. Startup
  proses: **±2 ms**.
- Bench view-model (`examples/bench.rs`, rata-rata 100 run):
  - filter library n=100: 572 µs (noise run pertama), n=1.000: **15 µs**,
    n=10.000: **389 µs** (sebelum optimasi tanpa-alokasi: 2,49 ms —
    6,4× lebih cepat).
  - total unread n=10.000: 3,1 µs.
  - urut browse n=1.731 (jumlah ekstensi Keiyoushi): **1,25–1,70 ms**.
- Estimasi delta APK: shell Slint (renderer + font + backend
  android-activity) umumnya menambah beberapa MB `.so` arm64; angka
  pastinya hanya bisa dari build CI arm64. APK debug sekarang
  89.407.727 byte, jadi delta UI Rust harus diukur lawan itu sebelum
  Compose dibuang — Compose sendiri baru hilang dari APK sesudah semua
  layar pindah, selama transisi APK justru membesar.

## Inventaris layar Compose yang belum terporting

Di basis ini: **137 nama Screen/ScreenModel unik** di `app/src/main`
(161 file `*Screen*.kt`), **320 file** mengandung `@Composable`,
total Kotlin ±215.099 baris. Yang terporting prototipe ini: 3 layar inti
(library, browse/sources, reader) sebatas tampilan dasar.

Belum terporting (kelompok besar): Home/Tabbed/More, Manga detail +
MangaScreenModel, Extensions + ExtensionDetails/Stores/Filter,
GlobalSearch/SmartSearch/Search, History, Updates/ComingUpdates/
Upcoming, Feed/SourceFeed, Categories, DownloadQueue, Backup
(Create/Restore/Schema), Migrate (Manga/Source/Search/Config/List),
Stats, Onboarding, WebView, login (Discord/EH), dan seluruh Settings
(Main/Appearance/Library/Browse/Reader/Download/Data/Tracking/
Translate/Security/Advanced/Debug/Discord/MangaDex/EH/Connection/
Search) plus About/Licenses/ReleaseNotes/WhatsNew/Crash/DeepLink/
Biometric/Unlock. Reader Compose asli juga jauh lebih kaya dari
prototipe (zoom, mode baca, overlay translate, gesture) — itu pekerjaan
terbesar, bukan sekadar daftar.

## Langkah berikut yang disarankan

1. Build `rust-ui/slint` di CI (jaringan crates.io), perbaiki API bila
   perlu, ukur `.so` arm64 + delta APK sebenarnya.
2. Sambungkan view-model ke data asli rust-core/DB, tampilkan di HP
   berdampingan Compose (activity terpisah), ukur frame time library
   scroll lawan Compose.
3. Porting per kelompok layar (Manga detail → Extensions → Settings),
   Compose dibuang hanya sesudah paritas + tes HP user.
