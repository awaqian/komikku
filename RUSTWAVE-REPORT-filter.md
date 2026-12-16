# RUSTWAVE-REPORT-filter

Sektor: filter/sort/group library + pencarian library.
Worktree `~/workspace/komikku-rustwave-filter`, branch `rustwave-filter`, basis `e2e2abc7`.
Tidak push.

## Yang diport

Modul baru `rust-core/src/library_filter.rs`, satu record `LibraryFilterItem`
membawa seluruh field yang dibutuhkan empat operasi, supaya daftar library
menyeberang jembatan UniFFI tepat sekali per operasi:

- `library_filter_batch(items, config) -> Vec<i64>` — cermin
  `LibraryScreenModel.applyFilters`: tujuh filter TriState (downloaded,
  unread, started, bookmarked, completed, interval-custom, lewd), filter
  tracking (included/excluded tracker, diabaikan bila tidak ada tracker
  login), dan filter kategori (kategori 0 dibuang, included harus semua
  ada, excluded tidak boleh ada, manga tanpa kategori hanya lolos bila
  included kosong).
- `library_search_batch(items, components, check_genre, has_track_services)`
  — cermin `filterManga`: komponen Text (judul/author/artist/deskripsi/
  nama source/id source/genre/tag metadata/judul alternatif/label tracker,
  termasuk bentuk excluded) dan komponen Namespace (namespace+tag,
  namespace saja, bentuk excluded termasuk namespace kosong).
- `library_sort_batch(items, sort_type, ascending, tag_list)` — cermin
  `applySort` untuk Alphabetical, LastRead, LastUpdate, UnreadCount
  (unread selalu duluan di kedua arah, persis Kotlin), TotalChapters,
  LatestChapter, ChapterFetchDate, DateAdded, TrackerMean (skor kosong
  = -1.0), TagList (indeks tag pertama, -1 bila tidak ada). Tiebreak
  alfabetis selalu ascending sesudah arah utama, stabil seperti
  `sortedWith`. Random tetap Kotlin (shuffle ber-seed).
- `library_group_batch(items, group_type)` — cermin `applyGrouping` +
  `getGroupedMangaItems`: BY_DEFAULT (per kategori, id distinct),
  BY_SOURCE, BY_STATUS, BY_TRACK_STATUS (status kosong masuk OTHER=7,
  distinct), UNGROUPED. Urutan bucket first-seen; pemetaan ke `Category`
  (nama lokal, order, hidden) tetap Kotlin.

Nilai yang butuh Android dihitung Kotlin sebelum menyeberang: keberadaan
unduhan (termasuk merged source), `isLewd()`, skor tracker rata-rata,
label tracker terlokalisasi, status tracker terparse.

Ekspor UniFFI di `uniffi_api.rs` (blok `// KMK --> filter sector`),
binding Kotlin diregenerasi dengan `rust-core/generate-bindings.sh`
(`--no-format`, integrator perlu spotless sesudah merge seperti sektor
lain). Facade `RustCoreBridge.libraryFilterBatch/SearchBatch/SortBatch/
GroupBatch` mengembalikan null bila native absen/error.

## Wire produksi

`LibraryScreenModel.applyFilters` sekarang membangun record untuk seluruh
daftar dan memanggil `RustCoreBridge.libraryFilterBatch` sekali; hasil id
dipakai menyaring daftar asli. Bila bridge mengembalikan null (native
tidak termuat atau error), jalur Kotlin lama di bawahnya berjalan persis
seperti sebelumnya — fallback penuh, perilaku tidak berubah. Precompute
`downloaded` hanya dilakukan bila filter downloaded aktif, supaya tidak
menambah panggilan `downloadManager` (N+1 merged) saat filter mati.

Search/sort/group: API + bridge siap, belum di-wire ke ScreenModel.
Alasannya jujur di bawah (bench) plus sort/group/search menyentuh
`Category`/metadata async yang lebih invasif; kandidat wire berikutnya
`library_sort_batch` per kategori.

## Divergensi terdokumentasi

- Urutan alfabetis: lowercase Unicode + urutan byte, bukan locale
  `Collator` (`compareToWithCollator`). Sepakat di ASCII/Latin umum.
- Pencarian case-insensitive: lowercase Unicode, bukan simple case
  folding `contains(ignoreCase = true)`.
- Namespace search: item tanpa tag metadata membawa list kosong dan
  tidak pernah cocok komponen namespace positif (Kotlin: `searchTags`
  null), sama hasilnya.

## Property test

Di `library_filter::tests`, 4 proptest + 4 tes contoh:

- `prop_filter_batch_eq_per_item` — batch == predikat per-item.
- `prop_search_batch_eq_per_item` — batch == predikat per-item.
- `prop_sort_is_permutation_and_ordered` — hasil permutasi input dan
  terurut menurut comparator+tiebreak.
- `prop_group_ungrouped_eq_input` — UNGROUPED == urutan input.

## Bench

Host x86_64, profil dev (unoptimized; release LTO tidak selesai dalam
31 menit karena VM dipakai swarm paralel, load ~9), median 9,
`rust-core/examples/bench_library_filter.rs`. Angka absolut tidak
mewakili arm64/release; yang terbaca rasio dan orde besaran. VM sangat
berisik (run kedua search n=5000 melonjak 10,8 -> 74,7 ms).

| n | filter batch | filter per-item (Rust) | search batch | sort batch | group batch |
|---|---|---|---|---|---|
| 100 | 0,104 ms | 0,009 ms | 0,189 ms | 0,150 ms | 0,284 ms |
| 1000 | 1,066 ms | 0,087 ms | 1,915 ms | 1,397 ms | 25,4 ms -> 4,6 ms sesudah fix HashSet |
| 5000 | 6,687 ms | 0,560 ms | 10,849 ms | 12,158 ms | 693,6 ms -> 57,4 ms sesudah fix HashSet |

Catatan jujur: `filter_batch` di bench mengkloning seluruh record
(termasuk semua String) sebelum memfilter, jadi selisih batch vs
per-item adalah biaya penyalinan record — analog marshalling UniFFI
yang sebenarnya. Predikatnya sendiri murah; yang mahal memindahkan
record kaya string menyeberang jembatan. Ini pola yang sama dengan
sektor domain/parsing/sync gelombang batch: untuk library kecil
(ratusan) biayanya di bawah 0,2 ms dan tidak terasa; untuk library
ribuan, Kotlin in-place kemungkinan tetap menang sampai record
dirampingkan (mis. pisah record filter ramping dari record search).
Bench JVM vs Kotlin tidak dijalankan: tidak ada JDK/kotlinc di VM.
Wire tetap dipasang atas perintah wire-semua, dengan fallback Kotlin.

Perbaikan selama bench: distinct bucket group awalnya `Vec::contains`
O(n^2) (693 ms di n=5000), diganti `HashSet` per bucket.

## Verifikasi

- `cargo test` penuh: **289 lulus, 0 gagal** (281 lama + 8 baru).
- `cargo clippy --all-targets -- -D warnings`: hijau, termasuk sesudah
  fix HashSet.
- Binding Kotlin diregenerasi; `libraryFilterBatch` dan record
  `LibraryFilterItem`/`LibraryFilterConfig` ada di
  `komikku_rust_core.kt` dengan nama field camelCase yang dipakai
  ScreenModel (`sourceId`, `filterDownloaded`, dst).
- Kotlin tidak dikompilasi lokal (tidak ada JDK di VM); CI integrator
  yang membuktikan. Risiko utama: urutan import ktlint di
  `LibraryScreenModel.kt`/`RustCoreBridge.kt` dan spotless binding.
