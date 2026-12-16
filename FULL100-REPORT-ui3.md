# FULL100-REPORT-ui3 — Settings/Backup/Migrate/Stats/Onboarding/Login ke UI Rust Slint

Basis: branch `sub` `2c64eb0c`, worktree `~/workspace/komikku-full100-ui3`, branch `full100-ui3`.
Lanjutan sektor UI Rust pertama (`full100-ui`, prototipe Library/Browse/Reader): gelombang ini
memporting enam kelompok layar berikutnya ke view-model Rust murni + shell Slint, berdampingan
Compose. Kode Kotlin tidak diubah sama sekali, data Kotlin vs Rust tidak dihapus, minify/R8
tidak disentuh, master tidak di-push.

## Yang dibangun

### View-model (`rust-ui/src/screens3.rs`, tanpa dependensi)
- **SettingsModel** — baris pengaturan per section (Appearance/Reader/Downloads/Privacy/
  Translate/Tracking pada data demo), pencarian substring judul/section, daftar section
  terlihat, toggle per key. Seam: aturan settings rust-core gelombang 1 (clamp, normalisasi
  URL, ringkasan API key) dan preferensi asli app saat wiring.
- **BackupModel** — fase Idle/Creating/Restoring/Done/Failed, pilihan isi backup
  (library/categories/history/settings), `can_start` menolak mulai saat sibuk atau semua isi
  dimatikan, progress ter-clamp 0–100 dan 100 otomatis Done, `fail` membawa pesan. Seam:
  codec protobuf cross Kotlin↔Rust gelombang 2 dan BackupCreator/decoder.
- **MigrateModel** — kandidat migrasi per judul (source tujuan, jumlah chapter, terpilih),
  toggle per baris, select-all, hitung terpilih, `can_migrate` hanya bila ada yang terpilih.
  Seam: layar MigrateSource/MigrateManga Kotlin dan plan migrasi rust-core.
- **StatsModel** — library/chapters read/downloaded/menit baca/sources, rata-rata menit per
  chapter aman pembagian nol, rasio unduhan ter-clamp 100%, baris siap render.
- **OnboardingModel** — langkah Welcome→Storage→Theme→Extensions→Done, langkah Storage
  ter-gate sampai folder dipilih (cermin onboarding asli yang berhenti di pilihan storage),
  back, progress persen per langkah.
- **LoginModel** — state form saja: service, username, panjang password, busy, error.
  Kredensial tidak disimpan di model; validasi murni (username/password wajib, tidak bisa
  submit saat busy). Login interaktif WebView tetap jalur lama sampai pengganti terbukti.

### Shell Slint (`rust-ui/slint/ui/app.slint`, tambahan)
Enam komponen baru diekspor: `SettingsScreen` (daftar + toggle On/Off), `BackupScreen`
(progress bar + tombol create/restore), `MigrateScreen` (daftar kandidat + centang + tombol
migrate aktif hanya bila ada pilihan), `StatsScreen` (baris label/nilai), `OnboardingScreen`
(progress + Back/Continue ter-gate), `LoginScreen` (field username/password, error, tombol
submit ter-gate). Struct UI baru: `SettingRowUi`, `StatRowUi`, `MigrateRowUi`. Gaya visual
mengikuti prototipe pertama (gelap, kartu #26262f, aksen hijau) agar konsisten.

## Verifikasi
- `cargo test --offline` di `rust-ui`: **11 lulus** (5 lama Library/Browse/Reader + 6 baru:
  settings search/sections/toggle, backup lifecycle, migrate selection, stats math clamps,
  onboarding gate storage, login validation).
- `cargo clippy --offline --all-targets -- -D warnings`: hijau (satu perbaikan: `next`
  diganti `advance` karena clippy should_implement_trait).
- Shell Slint belum terkompilasi di VM ini: crates.io tidak bisa diunduh (blocker sama dengan
  sektor UI pertama), jadi build shell untuk CI. View-model terpisah crate agar tetap teruji
  offline. Belum ada wiring ke data asli app, belum tes perangkat.

## Jujur batasnya
- Ini porting state + tampilan, bukan pengganti produksi: Compose masih yang jalan, enam
  kelompok layar ini belum mengambil data asli (preferensi, backup file, kandidat migrasi,
  statistik database, folder storage, sesi login).
- Settings asli jauh lebih besar (20+ layar setting Kotlin); yang terporting kerangka daftar/
  cari/toggle, bukan tiap kontrol khusus (slider, color picker, daftar model translate).
- Backup UI password KMBK yang belum ada di gelombang sebelumnya juga belum ada di sini.
- Menuju 100%: sesudah gelombang UI ini, sisa besar tetap porting layar lain (Home, Manga
  detail, Extensions, Search, History, Updates, Feed), reader asli, wiring data, lalu cabut
  Compose/ML Kit/WebView login/pemuat ekstensi APK sesudah pengganti terbukti di perangkat.
