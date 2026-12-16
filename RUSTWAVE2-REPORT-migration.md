# RUSTWAVE2-REPORT-migration

Sektor: migration (logika migrasi data antar versi). Basis `a6db3df0`
(wire-all), branch `rustwave2-migration`, worktree
`~/workspace/komikku-rustwave2-migration`. Tujuan: full Rust kecuali yang
tidak bisa diganti — badan migrasi (preferensi, database, job Android)
tetap Kotlin karena efek samping Android; yang diport adalah
*perencanaannya*, yang murni logika.

## Yang diport

Modul baru `rust-core/src/migration.rs`, ekspor UniFFI di
`uniffi_api.rs` (marker `// KMK --> migration sector batch exports`),
binding Kotlin diregenerasi (`generate-bindings.sh`, diff aditif
+214 baris), facade `RustCoreBridge` dengan fallback null.

| Rust batch API | Cermin Kotlin |
|---|---|
| `plan_migration_batch(old, new, versions)` | `MigrationStrategyFactory.create` + filter `Initial/VersionRange/NoopMigrationStrategy` + stable `sortedBy { version }` di `MigrationJobFactory` |
| `remap_source_ids_batch(ids, pairs)` | `MigrateUtils.updateSourceId` berurutan atas baris-baris source id |
| `remap_pinned_sources_batch(pinned, pairs)` | `pinned.minus(old).plus(new)` di `MigrateUtils.updateSourceId` |

Semantik yang dijaga persis:

- `old == 0` → strategi initial, hanya migrasi `ALWAYS` (-1f) yang jalan.
- `old >= new` → noop, hasil `false`, tidak ada yang jalan.
- Selain itu rentang `(old, new]`: `ALWAYS` selalu jalan, versi pecahan
  ditrunkasi ke Int seperti `Float.toInt()` Kotlin (71.5 → 71).
- Indeks hasil dalam urutan eksekusi: stable sort by version, sama
  seperti `MigrationJobFactory` (yang menyortir ulang secara stabil,
  jadi urutan akhir identik).
- Remap source-id: pasangan diterapkan berurutan, pasangan berikutnya
  bisa me-rename hasil pasangan sebelumnya — sama seperti panggilan
  `updateSourceId` berulang.
- Pinned set: entri yang di-rename pindah ke akhir (semantik
  insertion-ordered set Kotlin `minus().plus()`), rename ke entri yang
  sudah ada hanya menghapus yang lama, id lama yang absen tidak
  mengubah apa-apa.

## Wire produksi

- `Migrator.initialize`: plan Rust dipakai bila native hidup dan bentuk
  hasil valid (strategi 0..2, indeks dalam rentang, tanpa duplikat —
  divalidasi di `RustCoreBridge.planMigrationBatch`). Strategi 0 →
  `NoopMigrationStrategy(false)`, selain itu
  `DefaultMigrationStrategy` atas migrasi terfilter. Native absen/error/
  bentuk tak cocok → jalur lama `MigrationStrategyFactory` persis.
- `MigrateUtils.updateSourceId`: remap pinned sources lewat Rust,
  fallback `minus().plus()` Kotlin persis.
- `remap_source_ids_batch`: facade siap, belum ada pemanggil produksi
  massal (update baris database masih query SQL per rename di
  `ehQueries.migrateSource` dkk; menggantinya butuh perubahan lapisan
  data, di luar sektor ini).

## Property test

7 tes baru (4 unit + 3 proptest), semua hijau:

- `plan_batch_equals_per_item`: plan batch == filter per-item
  `migration_runs` + stable sort, untuk old/new acak -2..90 dan daftar
  versi acak termasuk `ALWAYS` dan pecahan.
- `remap_batch_equals_per_item`: batch == per-item untuk id dan
  pasangan rename acak.
- `pinned_batch_equals_sequential`: batch == penerapan satu pasangan
  sekali jalan (input di-dedup dulu karena produksi adalah Kotlin Set;
  proptest awal menemukan beda urutan pada input berduplikat yang tidak
  mungkin terjadi dari Set, tes diperbaiki, bukan disembunyikan).

Verifikasi: `cargo test --locked` **288 lulus** (281 lama + 7 baru),
`cargo clippy --locked --all-targets -- -D warnings` exit 0. Kotlin
belum dikompilasi lokal (VM tanpa JDK) — risiko ktlint import order +
spotless binding untuk integrator/CI, pola sama seperti sektor lain.

## Bench (jujur)

Host x86, release, `cargo run --release --example migration_bench`,
VM berbagi dengan sektor paralel (load tinggi, angka absolut berisik):

- plan batch n=50: 237 ns/iter; plan per-item n=50: 101 ns/iter.
- remap batch n=10000: 67.430 ns/iter; remap per-item n=10000:
  15.594 ns/iter.

Batch *lebih lambat* di Rust murni karena bench menyertakan clone Vec
input dan alokasi Vec hasil; komputasinya sendiri trivial (50 migrasi
sekali per start aplikasi). Kemenangan batch di sini bukan komputasi,
melainkan satu penyeberangan UniFFI untuk seluruh daftar dibanding
filter Kotlin yang menyentuh tiap migrasi — dan itu pun kecil karena
terjadi sekali per cold start. Wire dipertahankan atas perintah
full-Rust user dengan fallback Kotlin, bukan karena bench menang.
Rasio arm64 di HP belum terukur; bench JVM vs Kotlin tidak jalan
(tidak ada JDK di VM).

## Sisa Kotlin di sektor ini

- 51 badan migrasi di `migrations/` (preferensi, database, job,
  logout tracker): efek samping Android, tidak bisa diganti Rust.
- `MigrationJobFactory` rantai coroutine + dry-run + log.
- `MigrateUtils.replacePreferences`: tidak ada pemanggil produksi;
  logika rename kunci preferensi belum diport karena semantik
  predikatnya generik (lambda Kotlin), kandidat bila ada pemanggil.
- Migrasi skema SQLDelight (`data/.../migrations/*.sqm`): SQL, tetap.
