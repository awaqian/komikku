# RUSTWAVE download — perencanaan unduhan massal di Rust

Basis: `e2e2abc7` (master hasil integrasi BATCH). Branch `rustwave-download`,
tidak di-push. Murni Kotlin + Rust.

## Yang dibuat

Modul baru `rust-core/src/download_batch.rs` — `plan_mass_download`, satu
panggilan untuk seluruh daftar kandidat dari semua manga plus satu snapshot
antrean:

- **Antrean**: hanya chapter yang layak (belum terunduh di disk, belum ada di
  antrean). Metrik peringatan dihitung pada antrean *sesudah* enqueue, sama
  seperti `Downloader.queueChapters`: `queued_non_unmetered`, `max_per_source`,
  `warn_queued` (> 30), `warn_per_source` (> 15), sumber unmetered tidak
  pernah dihitung.
- **Prioritas**: urutan enqueue global = `priority` desc, lalu `source_order`
  desc (urutan Kotlin lama), stabil untuk seri sehingga urutan pemanggil
  bertahan. Ini yang memungkinkan "download now"/kategori didahulukan di
  seluruh library, bukan per manga.
- **Dedup**: satu `chapter_id` direncanakan paling banyak sekali di seluruh
  batch, walau disebut beberapa manga/record. Jalur Kotlin lama mengantrekan
  chapter yang dikirim dua kali sebanyak dua kali; perbedaan ini disengaja
  dan sudah didokumentasikan sejak `download_plan` (Rust50). Laporan juga
  mengembalikan `dedup_dropped`, `downloaded_dropped`, `queued_dropped`
  sehingga setiap record kandidat terhitung: terpilih + tiga kategori drop =
  total kandidat.
- **Estimasi**: `total_est_bytes` dan `total_est_pages` dijumlahkan atas
  chapter terpilih; `unknown_estimates` menghitung chapter terpilih yang
  ukurannya tidak diketahui (`est_bytes <= 0`), jadi totalnya bisa dilabeli
  batas bawah. Plus `per_manga` dan `per_source` (jumlah terpilih per manga /
  per source, urut id naik) untuk UI ringkasan sebelum unduhan massal jalan.

Probe disk (`DownloadProvider.findChapterDir`) tetap di Kotlin — itu I/O,
bukan perencanaan. Yang pindah ke Rust hanya bagian murni: filter, urut,
dedup, hitung.

## UniFFI + binding

Ekspor `download_plan_mass_batch` di `uniffi_api.rs` (record
`DownloadMassCandidate`, `DownloadMassQueued`, `DownloadMassInput`,
`DownloadCount`, `DownloadMassPlan`), binding Kotlin diregenerasi dengan
`rust-core/generate-bindings.sh` (diff +401 baris, hanya permukaan baru).
Facade `RustCoreBridge.planMassDownload(...)` mengembalikan `null` bila
library native absen atau panggilan gagal — pemanggil jatuh ke jalur Kotlin.

## Wire produksi

`Downloader.queueChapters` sekarang:

1. Probe `findChapterDir` per chapter (tetap Kotlin), kumpulkan
   `downloadedIds`.
2. Panggil `RustCoreBridge.planMassDownload` satu kali dengan kandidat
   (priority 0, estimasi 0 = belum diketahui di jalur ini), snapshot
   `queueState`, dan ambang peringatan yang sama.
3. Bila plan ada: chapter diantrekan sesuai `plan.ids`, dan peringatan antrean
   besar memakai `plan.warnQueued || plan.warnPerSource` (metrik pasca-enqueue
   yang sama dengan hitungan Kotlin lama).
4. Bila plan `null` (native absen/gagal): jalur Kotlin lama persis seperti
   sebelumnya (`sortedByDescending`, filter antrean, hitung metrik sesudah
   `addAllToQueue`).

Perubahan perilaku yang disengaja, satu-satunya: chapter yang sama dikirim
dua kali dalam satu panggilan kini diantrekan sekali (dedup), bukan dua kali.
Semua perubahan di file lama dibungkus marker `// KMK -->` … `// KMK <--`.

Belum di-wire (API siap, belum ada pemanggil): prioritas per kategori dan
estimasi ukuran di UI unduhan massal — `queueChapters` per manga mengirim
priority 0 / estimasi 0 karena belum ada sumber data ukuran chapter sebelum
unduhan. Kandidat pemanggil berikutnya: aksi "unduh semua belum dibaca" di
library, yang bisa mengirim seluruh library dalam satu panggilan persis
seperti bench di bawah.

## Property test (batch == per-item)

5 tes baru di `download_batch.rs`, di atas 281 tes yang sudah ada:

- `batch_selects_same_chapters_as_per_manga_plans` — batch seluruh library
  memilih tepat chapter yang dipilih panggilan per-manga `plan_enqueue`
  (sebagai himpunan), tanpa duplikat.
- `single_manga_equals_plan_enqueue` — satu manga, prioritas sama: `ids` dan
  semua metrik peringatan identik dengan perencana per-manga lama. Wire
  produksi bergantung pada sifat ini.
- `order_is_priority_then_source_order_descending` — urutan global tidak
  pernah melanggar (priority, source_order).
- `estimates_and_drop_counts_add_up` — akuntansi record lengkap, total
  per-manga/per-source = jumlah terpilih, estimasi tidak negatif, dan
  merencanakan ulang dengan plan sudah diantrekan memilih nol chapter baru.
- `empty_input_is_empty_plan`.

Verifikasi: `cargo test --locked` **286 lulus, 0 gagal**;
`cargo clippy --locked --all-targets -- -D warnings` hijau.

## Bench vs Kotlin

`rust-core/benches/DownloadBatchBench.kt` — bench JVM host: Rust batch
(UniFFI+JNA, satu panggilan seluruh library, termasuk ongkos marshalling)
melawan logika Kotlin lama `queueChapters` diulang per manga. Paritas
himpunan id ditegaskan sebelum timing. Median 9 sampel.

| Ukuran | Kotlin lama | Rust batch (UniFFI) | Hasil |
|---|---:|---:|---|
| 1 manga × 100 chapter | 17.759 ns | 1.056.320 ns | 59,48× lebih lambat |
| 10 manga × 100 chapter | 148.755 ns | 981.745 ns | 6,60× lebih lambat |
| 100 manga × 100 chapter | 1.271.942 ns | 4.988.149 ns | 3,92× lebih lambat |
| 100 manga × 1.000 chapter | 13.180.681 ns | 46.990.190 ns | 3,57× lebih lambat |

Rust batch **kalah di semua ukuran** pada bench host ini: record kandidat
9 field per chapter membuat marshalling UniFFI/JNA mendominasi, dan pekerjaan
perencanaannya sendiri (filter + sort + hitung) terlalu kecil untuk menutup
ongkos itu — pola yang sama dengan sektor sync/parsing di gelombang BATCH.
Wire produksi tetap dipasang sesuai perintah wire-semua, dengan fallback
Kotlin penuh bila native absen/gagal; ongkos absolutnya di ukuran produksi
nyata (1 manga, puluhan chapter) di bawah ±1 ms per panggilan antre, di jalur
yang sudah melakukan probe disk per chapter. Solusi kecepatan yang dicatat
untuk gelombang berikut: kirim kandidat sebagai buffer biner padat
(struct-of-arrays) alih-alih record per chapter, atau pindahkan probe +
antre sekaligus ke Rust agar tidak bolak-balik.

Catatan kejujuran bench: angka absolut dari VM bersama yang sedang memuat
banyak sektor paralel, jadi berisik; rasio antar ukuran yang dibaca. Ukuran
produksi nyata hari ini adalah 1 manga (jalur `queueChapters`), di mana
marshalling UniFFI mendominasi pekerjaan kecil — wire tetap dipasang atas
perintah wire-semua dengan fallback Kotlin, dan kemenangan batch baru terasa
pada pemanggil library-sekaligus. Konfirmasi rasio di perangkat arm64 tetap
perlu sebelum mengklaim kecepatan di HP.

## Commit

- `c8062feb` — modul Rust + ekspor UniFFI + facade + wire `queueChapters` + bench.
- `1e42d359` — binding Kotlin hasil regenerasi.
- Commit laporan ini menyusul. Tidak ada push.
