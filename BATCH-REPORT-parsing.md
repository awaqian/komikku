# BATCH parsing — laporan final

## Baseline

Master `5987d746`, branch `batch-parsing`. Sektor Rust50 parsing: crate
mandiri `rust-core/parsing` dengan tiga fungsi murni (`parse_manga_details`,
`normalize_comic`, `extract_og_url`), nol jalur Android beralih ke Rust,
Kotlin menangani seluruh panggilan produksi. Pemanggil produksi detail manga
satu-satunya adalah `LocalSource.kt:259` yang men-decode satu berkas legacy
`details.json` per manga dengan `json.decodeFromStream<MangaDetails>(...)`;
tidak ada pemanggil yang mem-parse daftar dokumen sekaligus. Gelombang ini
menambah API batch, membuktikan paritasnya, dan mengukur batch Rust
(termasuk overhead UniFFI/JNA) melawan jalur Kotlin lama. Hasil ukur:
**batch Rust lebih lambat di semua ukuran, jadi tidak di-wire** (alasan
lengkap di bawah).

## Batch API yang dibuat

Di crate `rust-core/parsing` (`src/lib.rs`, blok `// KMK -->`):

- `batch_parse_manga_details(Vec<Vec<u8>>) -> Vec<MangaDetailsBatchItem>` —
  satu panggilan untuk seluruh daftar dokumen; tiap item membawa `index`,
  `details` atau `error` (pesan error fungsi tunggal), urutan dipertahankan,
  satu dokumen rusak tidak menggagalkan item lain.
- `batch_normalize_comic(Vec<ComicFieldsInput>) -> Vec<ComicFields>` —
  normalisasi genre/status ComicInfo untuk seluruh daftar sekaligus.
- `batch_extract_og_url(Vec<String>) -> Vec<OgUrlBatchItem>` — ekstraksi
  `og:url` banyak fragmen HTML sekaligus, error per item.

Di crate utama, ekspor UniFFI yang sama untuk jalur detail manga
(`rust-core/src/uniffi_api.rs`, blok `// KMK --> parsing sector batch
exports`): `batch_parse_manga_details` dengan record `MangaDetailsRecord`
(cermin `core-metadata/.../MangaDetails.kt`) dan `MangaDetailsBatchItem`.
Binding Kotlin diregenerasi dengan `rust-core/generate-bindings.sh` dari
library debug (library release ter-strip sehingga metadata UniFFI hilang —
`No UniFFI metadata found`); diff binding besar karena hasil generate
belum ter-format spotless seperti versi ter-commit, integrator perlu
menjalankan spotless sesudah merge. Implementasi ekspor utama memakai
`serde_json` langsung dengan aturan identik crate parsing (batas 256 KiB,
UTF-8 valid, akar objek, `deny_unknown_fields`), karena crate parsing
punya scaffolding UniFFI sendiri dan tidak bisa di-link ke crate utama
tanpa duplikat simbol.

## Bench batch Rust vs Kotlin lama

Harness `rust-core/benches/ParsingBatchBench.kt`, host JVM: binding UniFFI
hasil generate dipanggil lewat JNA (overhead jembatan terhitung di kolom
Rust) melawan jalur Kotlin lama persis produksi —
`Json.decodeFromString<MangaDetails>` kotlinx-serialization per dokumen
(konfigurasi `ignoreUnknownKeys = true`). Dokumen sampel realistis
±200 byte (title/author/artist/description/3 genre/status). Median 9
sampel sesudah warmup, dua kali jalan penuh, paritas hasil ditegaskan
sebelum pengukuran (`ALL PARITY ASSERTIONS PASSED.`).

Jalan 1:

```
batch_parse_manga_details N=1    | Kotlin:   5760 ns | Rust(UniFFI):   51538 ns | 8.95x SLOWER
batch_parse_manga_details N=10   | Kotlin:  41556 ns | Rust(UniFFI):  104894 ns | 2.52x SLOWER
batch_parse_manga_details N=100  | Kotlin: 525995 ns | Rust(UniFFI):  929093 ns | 1.77x SLOWER
batch_parse_manga_details N=1000 | Kotlin: 935290 ns | Rust(UniFFI): 5417718 ns | 5.79x SLOWER
```

Jalan 2:

```
batch_parse_manga_details N=1    | Kotlin:   4346 ns | Rust(UniFFI):   61091 ns | 14.06x SLOWER
batch_parse_manga_details N=10   | Kotlin:  33530 ns | Rust(UniFFI):   85874 ns | 2.56x SLOWER
batch_parse_manga_details N=100  | Kotlin: 345811 ns | Rust(UniFFI):  818571 ns | 2.37x SLOWER
batch_parse_manga_details N=1000 | Kotlin: 1315791 ns | Rust(UniFFI): 8930158 ns | 6.79x SLOWER
```

Angka absolut sensitif terhadap beban VM (banyak kerja paralel), tetapi
arahnya konsisten di kedua jalan dan semua ukuran: marshalling
`Vec<Vec<u8>>` masuk plus record keluar lewat UniFFI/JNA lebih mahal
daripada keuntungan parse `serde_json` (~0,54 µs/dokumen native menurut
bench Rust50) melawan kotlinx (~3,5–5,8 µs/dokumen). Batch membagi
overhead panggilan, tetapi overhead per byte/item tetap dominan.

## Property test batch == per-item

Di `rust-core/parsing/src/tests.rs`:

- `batch_parse_preserves_per_item_results` (contoh: dokumen valid, akar
  array, UTF-8 rusak, dokumen parsial) dan proptest
  `batch_parse_matches_single_parse_for_arbitrary_inputs` (daftar byte
  acak 0–12 item, tiap item 0–512 byte): hasil batch sama persis dengan
  `parse_manga_details` per item, termasuk pesan error dan indeks.
- Proptest `batch_normalize_matches_single` (genre/tags/categories acak,
  status dari tujuh label) dan `batch_og_url_matches_single` (HTML acak):
  batch sama dengan fungsi tunggal per item.

Verifikasi: `cargo test --locked` crate parsing hijau (termasuk 5 proptest
Rust50 + 3 proptest batch baru), crate utama 224 tes lulus, clippy
`--all-targets -D warnings` hijau di kedua crate. Kotlin hanya dibuktikan
lewat bench host JVM di atas; tidak ada perubahan Kotlin produksi, jadi
tidak ada yang perlu dibuktikan CI dari sektor ini selain binding hasil
generate yang ter-compile di bench.

## Yang di-wire / tidak di-wire

**Tidak ada yang di-wire ke produksi.** Tiga alasan, urutan kekuatan:

1. **Bench kalah.** Aturan gelombang: kalau batch tetap lebih lambat dari
   Kotlin, jangan wire. Terukur 1,77–14,06× lebih lambat di N=1..1000.
2. **Tidak ada pemanggil batch.** Satu-satunya pemanggil produksi
   (`LocalSource.kt:259`) mem-parse satu berkas legacy per manga; batch
   berisi satu item adalah kasus terburuk bench (8,95–14,06× lebih
   lambat). Modul `source-local` juga tidak bisa bergantung ke
   `RustCoreBridge` di `app/` (arah dependensi terbalik).
3. **Keketatan berbeda.** Rust menolak field asing/duplikat
   (`deny_unknown_fields`), Kotlin produksi mengabaikannya
   (`ignoreUnknownKeys`). Jalur `LocalSource` menghapus berkas legacy
   sesudah migrasi, jadi mengganti parser tanpa uji diferensial korpus
   berisiko mengubah perilaku data pengguna.

API batch tetap tersedia dan teruji untuk pemanggil masa depan yang
benar-benar memegang daftar dokumen (mis. impor massal metadata lokal),
dengan syarat bench ulang di perangkat arm64 membuktikan menang sebelum
di-wire.

## Risiko

- Binding Kotlin hasil generate belum ter-format spotless; integrator
  menjalankan spotless sesudah merge atau diff akan besar.
- Duplikasi aturan parse antara crate parsing dan ekspor crate utama
  (scaffolding UniFFI crate parsing menghalangi link langsung); perubahan
  aturan harus menyentuh dua tempat sampai crate parsing dijadikan
  dependensi tanpa scaffolding.
- Angka bench host x86_64, bukan arm64; arah hasil konsisten dengan
  sektor lain (overhead UniFFI/JNA per item), tetapi keputusan wire masa
  depan wajib bench perangkat.
- Batas 256 KiB diperiksa sesudah byte dimiliki Rust; pemanggil batch
  masa depan perlu membatasi pembacaan berkas sebelum transfer agar
  daftar besar tidak menggandakan memori.
