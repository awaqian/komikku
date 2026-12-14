# RUST50 parsing — laporan final

## Baseline dan keputusan integrasi

Baseline `616163ae`, cabang `rust50-parsing`. Tiga fungsi murni sudah diport ke crate mandiri `rust-core/parsing` (`cdylib` dan `rlib`, UniFFI 0.29.5). **Nol jalur Android beralih ke Rust.** Kotlin masih menangani seluruh panggilan produksi. Belum ada binding Kotlin yang dihasilkan, pengemasan arm64-v8a, atau perubahan Gradle dan crate induk. Tes crate induk saja tidak menjalankan tes parsing.

Checkpoint `fecc52ab` menyimpan tes dan bench warisan apa adanya. Tes `raw_text_boundaries` saat itu gagal untuk suffix `a` dan count `0`, menghasilkan `bad` alih-alih `&`. Perbaikan `703dbcc7` memeriksa batas nama penutup dan melewati tag penutup saat mencari tag pembuka. `dbc5caf3` menghentikan pencarian akhir entitas saat menemui ampersand berikutnya.

## Port Rust dan perilaku Kotlin asal

- `parse_manga_details` menerima byte JSON dan menghasilkan record enam bidang opsional sesuai `core-metadata/.../MangaDetails.kt`. Judul dipertahankan persis. Batas 256 KiB, UTF-8 valid, akar objek, tipe ketat. `MetadataError` membedakan ukuran, encoding, bentuk akar dan kesalahan JSON dengan baris serta kolom. `LocalSource.kt:259–275` tetap mengelola migrasi dan penghapusan berkas.
- `normalize_comic` meniru `ComicInfo.kt:34–62,179–196` untuk genre dan status. Buang null, deduplikasi tiga bidang sebelum trim, gabungkan dengan koma dan spasi, hasil kosong menjadi null. Enam label status dipetakan ke 1–6, sisanya 0. Penyalinan judul, pemrosesan artis, parsing XML dan mutasi SManga tetap di Kotlin.
- `extract_og_url` mengambil nilai `content` pada meta `og:url` dari fragmen HTML hingga 256 KiB. Melewati komentar dan isi script/style/textarea/title. Hasil opsional, `HtmlTooLarge` jika melampaui batas. `ComikeyHandler.kt:33` tetap memakai Jsoup.

## Pengukuran

`cargo bench --locked --bench parsing` di `rust-core/parsing`, rustc 1.100.1, x86_64 Linux, profil bench teroptimasi. Rata-rata ns/operasi satu kali jalan per revisi dengan `Instant` dan `black_box`, termasuk pembuatan input milik fungsi. Angka kecil sensitif terhadap beban VM. Kontrol serde membaca byte pinjaman langsung.

| Sampel | Iterasi | Rust fecc52ab | Rust dbc5caf3 |
|---|---:|---:|---:|
| MangaDetails | 100000 | 522.1 | 813.9 |
| serde saja | 100000 | 676.8 | 662.8 |
| ComicInfo | 100000 | 130.9 | 130.7 |
| HTML meta pendek | 100000 | 386.8 | 390.5 |
| HTML 1000 pasang script dan 8192 ampersand | 100 | 4572050.2 | 174314.5 |

Sampel HTML berulang membaik sekitar 26,2× setelah menghapus penyalinan seluruh sisa HTML ke huruf kecil per tag dan pemindaian berulang pada entitas. JSON dan ComicInfo tidak berubah secara algoritmis. Tidak ada kesimpulan percepatan untuk sampel kecil. `java` dan `kotlinc` tidak tersedia di PATH VM. Waktu Kotlin lama, biaya UniFFI, serta keunggulan terhadap Android belum terukur untuk ketiga fungsi. Karena itu port belum diaktifkan.

## Verifikasi dan invariant

- `cargo test --locked -q` dan `cargo clippy --locked --all-targets -q -- -D warnings` dijalankan terpisah di `rust-core` dan `rust-core/parsing`. Induk 67 lulus, parsing 9 lulus, 0 gagal, kedua Clippy lulus. `cargo fmt --check` di crate parsing lulus.
- Lima proptest dalam `src/tests.rs` menguji byte acak tanpa panic, round-trip JSON record valid, idempotensi satu genre dengan label status tetap, teks HTML acak tanpa panic dan batas raw text dengan suffix acak serta ampersand berulang. Round-trip berlaku untuk nilai record, bukan kesamaan byte input. Idempotensi tidak digeneralisasi ke penggabungan ulang tiga bidang kosong karena Kotlin mempertahankan pemisah.
- Empat tes contoh mencakup input JSON rusak, key ganda atau asing, overflow status, null dalam daftar, ukuran berlebih, label status, deduplikasi sebelum trim, meta palsu, URL tanpa kutip, dan HTML berlebih.

## Yang tetap di Kotlin dan risiko

- `ExtensionStoreService.kt:120–134` mendekode `index.min.json` dari buffered source ke daftar `NetworkLegacyExtension`, lalu memetakan model store. Menyalin indeks penuh serta daftar objek lewat UniFFI berpotensi menambah memori. Belum ada bukti keuntungan. APK, API ekstensi, jaringan dan WebView tetap utuh.
- `AnilistApi.kt:73–80,254,335,433` memakai DTO GraphQL, pemrosesan error dan `parseAs`. Duplikasi skema tracker serta konversi balik DTO memerlukan pengujian per endpoint. Judul ComicInfo disalin langsung sehingga normalisasi tambahan dapat mengubah data pengguna.
- JSON Rust lebih ketat terhadap bidang asing dan duplikat. Jangan menghapus berkas berdasarkan hasil port tanpa uji diferensial migrasi. Batas ukuran diperiksa setelah input dimiliki Rust, sehingga pemanggil perlu membatasi pembacaan sebelum transfer. Normalisasi mengasumsikan bidang yang sudah dibatasi pemanggil.
- Ekstraktor HTML hanya mendukung sebagian entitas dan sintaks. Markup rusak dapat menghasilkan `None` atau nilai berbeda dari Jsoup, termasuk untuk atribut ganda atau `content` hilang. Nilai hasil belum divalidasi sebagai URL. Uji korpus terhadap Jsoup dan kotlinx.serialization serta ukur waktu dan memori ujung ke ujung di perangkat arm64 sebelum mengganti jalur aktif.
