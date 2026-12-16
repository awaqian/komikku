# RUSTWAVE2-REPORT-tracker

Sektor tracker gelombang Rust 2, basis `a6db3df0`, branch `rustwave2-tracker`.
Tujuan: full Rust kecuali yang tidak bisa diganti. HTTP, OAuth, DTO decoding
kotlinx-serialization, dan UI tetap Kotlin; mapping status/payload murni ke Rust.

## Yang sudah ada sebelum sektor ini

`tracker_payload.rs` + sektor sync: payload update AniList
(`sync_anilist_update_vars_batch`) dan form MAL (`sync_mal_update_form_batch`)
sudah ter-wire produksi dengan fallback Kotlin. Sektor ini menambah sisi
parsing/mapping respons yang belum Rust.

## Batch API baru (`rust-core/src/tracker_batch.rs`)

Satu panggilan untuk seluruh daftar, error/null per item, urutan dipertahankan:

1. `parse_tracker_status_batch` — cermin persis `TrackStatus.parseTrackerStatus`
   untuk 8 tracker: MdList (60, unknown → UNFOLLOWED → null), MyAnimeList (1,
   status 1/2/3/4/6/7), AniList (2) dan Shikimori (4) layout 1..6, Kitsu (3,
   tanpa rereading), Bangumi (5, layout terbalik PLAN=1..DROPPED=5 dan unknown
   fallback READING seperti Kotlin), Komga (6, UNREAD → null), MangaUpdates (7,
   READING_LIST=0..ON_HOLD_LIST=4). Tracker lain (Kavita 8, Suwayomi 9) → -1
   (Kotlin null), sama seperti tabel lama. Hasil int unified TrackStatus
   (READING 1, REPEATING 2, PLAN_TO_READ 3, PAUSED 4, COMPLETED 5, DROPPED 6),
   -1 = null.
2. `anilist_status_from_api_batch` — cermin `ALUserManga.toTrackStatus`:
   CURRENT/COMPLETED/PAUSED/DROPPED/PLANNING/REPEATING → 1..6, unknown → -1
   (Kotlin melempar NotImplementedError; -1 memberi pemanggil kesempatan
   fallback/permukaan error yang sama).
3. `mal_status_from_api_batch` — cermin status `MyAnimeListApi.parseMangaItem`:
   `is_rereading` menang (7), selain itu mapping `getStatus`
   reading/completed/on_hold/dropped/plan_to_read → 1/2/3/4/6, unknown/null
   fallback READING (1), persis Kotlin.

Ekspor UniFFI di `uniffi_api.rs`: `tracker_parse_status_batch`,
`tracker_anilist_status_from_api_batch`, `tracker_mal_status_from_api_batch`
(record `TrackerStatusItem`, `MalStatusItem`), binding Kotlin diregenerasi
dengan `generate-bindings.sh` (3 fungsi terverifikasi ada di binding).

## Wire produksi + fallback Kotlin

- `RustCoreBridge.trackerParseStatusBatch(items)` — facade batch, null bila
  native tidak termuat/error/ukuran hasil tidak cocok.
- `TrackStatus.parseTrackerStatus` memanggil Rust lebih dulu; hasil -1 → null,
  int valid → enum; native absen → tabel Kotlin lama persis di bawahnya.
  Pemanggil saat ini (`LibraryScreenModel`, `LibraryUpdateJob`) memanggil
  per track, jadi batch ukuran 1 di jalur itu; API batch siap untuk pemanggil
  library-sekaligus. Ini dicatat jujur: keuntungan multi-item belum terasa
  sampai pemanggil mengumpulkan daftar track.
- AniList/MAL status-from-API: API + binding siap, belum di-wire ke
  `ALUserManga.toTrack()`/`parseMangaItem` karena keduanya memproses satu item
  di dalam mapping DTO; wire-nya kandidat berikut bersama pengumpulan daftar.

## Property test

3 proptest batch == per-item (parse status tracker id 0..70 × status -5..15,
AniList string acak + 6 valid, MAL string opsional × rereading) + 1 unit test
mapping dikenal termasuk kasus tepi Bangumi unknown, Komga UNREAD, MdList
unknown, MAL rereading menang. `cargo test --locked` hijau penuh
(285 tes, 4 baru), `cargo clippy --all-targets -- -D warnings` hijau.

## Bench

Host debug profile, VM bersama berisik (load belasan, sektor paralel),
`examples/tracker_bench.rs`, 1000 iterasi per ukuran:
n=10: 437 ns/call, n=100: 2,838 µs/call, n=1000: 95,018 µs/call,
n=10000: 598,704 µs/call. Angka absolut tidak bisa dipercaya (debug + VM
berbagi); yang penting mapping-nya O(1) per item tanpa alokasi string, jadi
biaya nyata di produksi adalah marshalling UniFFI per panggilan — alasan API
dibuat batch. Bench JVM vs Kotlin dan release LTO tidak selesai di VM ini
(tidak ada JDK; release build terlalu lama di bawah load), dicatat apa adanya.
Rasio arm64 perlu konfirmasi perangkat.

## Risiko integrator

- Binding hasil generate `--no-format`; spotless/ktlint perlu dicek saat
  integrasi (pola sama sektor lain).
- Kompilasi Kotlin belum terbukti lokal (VM tanpa JDK); perubahan Kotlin kecil
  (import + facade + 8 baris wire bermarker KMK).
- Perilaku tidak berubah: fallback Kotlin adalah tabel lama yang sama, dan
  kasus tepi (Bangumi unknown → READING, tracker tak dikenal → null) dicerminkan
  persis dan dites.
