# RUSTWAVE dedup — deduplikasi manga/chapter + deteksi chapter baru

Basis `e2e2abc7`, branch `rustwave-dedup`. Murni Kotlin+Rust, tidak push.

## Yang dibuat

Modul baru `rust-core/src/dedup.rs`, empat batch API satu panggilan untuk
seluruh daftar, ekspor UniFFI di `uniffi_api.rs` (marker `// KMK -->`),
binding Kotlin diregenerasi dengan `rust-core/generate-bindings.sh`
(`--no-format`, sama seperti sektor batch sebelumnya — integrator perlu
memastikan spotless CI menerima formatnya), facade `RustCoreBridge` dengan
fallback null:

| Rust (UniFFI) | Kotlin asal | Semantik |
|---|---|---|
| `dedupKeepIndicesBatch(urls)` | `rawSourceChapters.distinctBy { it.url }` | indeks yang dipertahankan, kemunculan pertama menang, urutan tetap |
| `dedupDetectNewChaptersBatch(sourceUrls, dbUrls)` | `dbChapters.filterNot { db -> source.any { it.url == db.url } }` + `dbChapters.find { it.url == chapter.url }` | per chapter sumber: `dbIndex` (-1 = baru), plus `newIndices` dan `removedDbIndices` |
| `dedupDuplicateMangaGroupsBatch(entries)` | `GetDuplicateLibraryManga(id, title.lowercase())` untuk semua baris | grup judul lowercase sama dengan id berbeda |
| `dedupDuplicateChapterNumbersBatch(numbers)` | tabrakan nomor chapter dalam satu manga | grup nomor recognized (`>= 0`, bukan NaN) yang sama persis |

Detail paritas yang dijaga:

- URL DB duplikat: baris DB pertama yang menang match (Kotlin `find`), dan
  baris DB hanya dianggap removed bila tidak ada chapter sumber dengan URL
  itu (Kotlin `filterNot { any }`) — duplikat DB dari URL yang masih ada
  tetap dipertahankan, persis aslinya.
- Grup manga duplikat butuh minimal dua id berbeda; baris dengan id sama
  tidak membentuk grup sendiri (query asal mengecualikan id sendiri).
- Nomor chapter: `-0.0` dan `0.0` satu grup, NaN dan nomor tak dikenal
  (`< 0`, aturan `isRecognizedNumber`) dilewati.
- Normalisasi judul `to_lowercase()` Rust vs `lowercase()` Kotlin: keduanya
  Unicode locale-free; perbedaan pemetaan case eksotik (mis. `İ`) mungkin
  ada di luar domain judul produksi dan dicatat sebagai divergensi yang
  diketahui, sama kelasnya dengan divergensi JSON di sektor domain.

## Wire produksi

`SyncChaptersWithSource.await` (jalur refresh library + buka manga):

1. `distinctBy { url }` chapter sumber → `RustCoreBridge.dedupKeepIndices`,
   fallback `distinctBy` Kotlin bila native absen/error/hasil tidak valid
   (bridge memvalidasi indeks dalam rentang, menaik, unik).
2. Deteksi removed + match DB per chapter → satu panggilan
   `dedupDetectNewChapters` untuk seluruh manga, menggantikan
   `filterNot { any }` O(source×db) dan `find` per chapter. Fallback:
   logika Kotlin lama persis. Bila `prepareNewChapter` mengubah URL
   chapter, match native tidak dipakai untuk chapter itu dan `find` Kotlin
   yang jalan — perilaku tidak berubah.
3. `dedupDuplicateMangaGroups` dan `dedupDuplicateChapterNumbers`:
   facade bridge siap, belum ada pemanggil produksi. Alasan: duplikat manga
   saat ini query SQL per manga (`getDuplicateLibraryManga`) dan belum ada
   layar "semua duplikat library" yang butuh versi seluruh daftar; grup
   nomor chapter belum punya keputusan produk (UI peringatan duplikat).
   Keduanya kandidat wire pertama bila fitur itu dibuat.

Semua perubahan Kotlin dibungkus marker `// KMK -->` … `// KMK <--`.

## Property test (batch == per-item)

Di `dedup.rs`, referensi per-item adalah semantik Kotlin literal
(scan linear satu per satu):

- `batch_keep_equals_per_item` — proptest daftar URL acak dari alfabet kecil
  (banyak tabrakan), hasil batch == `distinctBy` per-item.
- `batch_detect_equals_per_item` — proptest pasangan daftar source/db acak,
  matches + new + removed == referensi `find`/`filterNot` per-item.
- `batch_manga_groups_equal_per_item` — proptest baris (id, judul) acak:
  setiap baris yang punya duplikat per-item berada satu grup dengan semua
  duplikatnya; grup hanya berisi judul ternormalisasi yang sama.
- `batch_chapter_groups_equal_per_item` — proptest nomor acak termasuk -1:
  tergabung iff ada nomor sama lain yang recognized.
- Plus 4 unit test contoh (first-wins, new/removed, id sama tidak
  bergrup, skip unrecognized/NaN/-0.0).

## Bench vs Kotlin

VM ini tidak punya JDK/kotlinc/JNA, jadi bench JVM UniFFI tidak bisa
dijalankan di sini. Dua pengganti yang jujur:

1. `rust-core/examples/dedup_bench.rs` — algoritma Kotlin lama diport 1:1
   (scan linear O(source×db) untuk deteksi; hash set untuk `distinctBy`;
   `groupBy` lowercase untuk grup manga) melawan batch Rust, host release,
   median 9 sampel. Load VM tinggi dari swarm paralel, angka absolut
   berisik (n=100 terlihat), rasio besar tetap terbaca:

   | Kasus | Kotlin-algo | Rust batch | Rasio |
   |---|---:|---:|---:|
   | detect new/removed n=100 | 78.551 ns | 77.661 ns | 1,01× |
   | detect new/removed n=1000 | 11.016.449 ns | 358.398 ns | **30,74×** |
   | detect new/removed n=5000 | 166.781.341 ns | 2.127.104 ns | **78,41×** |
   | distinctBy url n=110 | 18.861 ns | 16.658 ns | 1,13× |
   | distinctBy url n=1100 | 170.113 ns | 118.419 ns | 1,44× |
   | distinctBy url n=5500 | 409.091 ns | 246.306 ns | 1,66× |
   | duplicate manga groups n=1000 | 113.655 ns | 204.939 ns | 0,55× |
   | duplicate manga groups n=10000 | 1.555.853 ns | 3.296.118 ns | 0,47× |

   Kemenangan deteksi datang dari algoritma: Kotlin lama O(source×db),
   batch hash-indexed O(n+m). Di manga 1000+ chapter (nyata di library
   besar) itu beda 11 ms vs 0,36 ms sebelum ongkos marshalling; marshalling
   UniFFI daftar string ± puluhan µs tidak mengubah kesimpulan di ukuran
   itu. Di n=100 keduanya setara — wire tetap aman karena fallback dan
   tidak ada regresi terukur. Grup manga kalah ~2× (alokasi `to_lowercase`
   per baris di kedua sisi, Rust membayar clone kunci) — konsisten dengan
   keputusan belum wire grup manga; perbaiki dengan kunci hash tanpa clone
   bila nanti di-wire.

2. `rust-core/benches/DedupBatchBench.kt` — bench JVM UniFFI+JNA siap jalan
   di mesin dengan kotlinc + `jna.jar` (pola `run-search-batch-bench.sh`),
   termasuk asersi paritas new/removed/keep/grup sebelum timing. Belum
   dijalankan; angka arm64 perangkat tetap perlu konfirmasi integrator/HP.

## Verifikasi

- `cargo test` penuh: **289 lulus, 0 gagal** (281 sebelum sektor ini + 8
  dedup: 4 unit + 4 proptest).
- `cargo clippy --all-targets -- -D warnings`: hijau.
- Binding Kotlin diregenerasi dari lib gabungan; nama fungsi/record cocok
  dengan yang dipakai `RustCoreBridge` (`dedupKeepIndicesBatch`,
  `dedupDetectNewChaptersBatch`, `dedupDuplicateMangaGroupsBatch`,
  `dedupDuplicateChapterNumbersBatch`, `DedupMangaEntry`, dst).
- Kompilasi Kotlin/Android tidak dijalankan (tidak ada JDK di VM) — CI
  integrator yang membuktikan; risiko utama format binding `--no-format`
  dan urutan import ktlint di `RustCoreBridge`/`SyncChaptersWithSource`.
- Tidak push. Worktree/branch sektor tidak dihapus.
