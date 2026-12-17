# RUST50 — pencarian library, rekomendasi, statistik baca

## Baseline dan keputusan

Baseline `616163ae`, branch `rust50-search`. Pekerjaan terdahulu dipertahankan sampai `0adf1922`, checkpoint lanjutan `0f1728a2`. Lima fungsi komputasi Rust tersedia lewat ekspor UniFFI. **Nol pemanggil produksi dialihkan.** Bukti saat ini belum menunjukkan keuntungan end-to-end yang konsisten atau kesetaraan pencarian penuh. Belum ada indeks persisten atau klaim rasio runtime 50/50.

- `LibraryScreenModel.kt` menangani `applyFilters` (429), `applySort` (619), `filterLibrary` (1265) dan pencocokan (1345). ID, sumber, kategori, tag, tracker, pengecualian dan metadata tetap diproses di Kotlin. Skor kemiripan judul saja akan mengubah hasil. `BaseSmartSearchEngine.kt` memakai NormalizedLevenshtein untuk migrasi dengan alur berbeda.
- `RecommendationSearchHelper.kt` (162–170) menghitung URL per sumber, mengurutkan secara stabil dan mencari objek pertama. Pemilihan sumber, resolusi objek dan jalur lama tetap di Kotlin karena hasil benchmark.
- `StatsScreenModel.kt` (84–85) menjumlahkan bab sesudah deduplikasi lalu mempersempit hasil ke Int. Deduplikasi, konversi tipe, presentasi, akses riwayat dan SQLDelight tetap di Kotlin. Tidak ditemukan padanan langsung untuk kontrak streak harian ini.

## Komputasi di Rust dan invariant

`rust-core/src/search.rs` menerima data per batch dan mengembalikan record atau teks. `rust-core/src/lib.rs` mendaftarkan modul dan scaffolding. `rust-core/Cargo.toml` dan `Cargo.lock` memuat UniFFI serta proptest untuk pengujian.

| Ekspor | Perilaku dan pemeriksaan |
|---|---|
| `normalize_search_text` | Menyeragamkan tanda kutip, dash dan elipsis lalu memangkas spasi dan pemisah tepi `-_,:`. Proptest Unicode memeriksa N(N(s)) = N(s). |
| `rank_search_candidates` | Lowercase dan skor Levenshtein ternormalisasi dengan ambang inklusif. Proptest memeriksa determinisme, skor menurun dan urutan indeks asli saat seri pada ambang nol. |
| `rank_recommendation_urls` | Frekuensi URL persis. Jumlah frekuensi sama dengan ukuran input. Frekuensi menurun dan urutan kemunculan pertama memecah seri. |
| `aggregate_library_chapters` | Jumlah total dan dibaca sama dengan penjumlahan masing-masing kolom. Dibaca + belum dibaca = total pada input uji tanpa overflow. |
| `aggregate_reading_stats` | Gabungkan tanggal duplikat. Hari aktif bila jumlah bab atau detik positif. Proptest memeriksa jumlah bab dan durasi, rerata per hari aktif (nol jika kosong), streak sekarang ≤ terpanjang ≤ hari aktif, serta membandingkan streak sekarang dengan hitungan mundur independen. |

Regresi `da38218e` memperbaiki tanggal masa depan yang sebelumnya mereset streak. Untuk hari aktif `[9, 10, 11]` dengan hari ini `10`, tes awal memperoleh 0. Kini streak sekarang 2, terpanjang 3, jumlah bab 3. Streak sekarang berakhir hari ini atau kemarin. Agregat lain memakai seluruh input.

## Benchmark

Median ns/operasi di VM Linux x86_64, rustc 1.100.1 release, Kotlin 2.1.20 pada Zulu JRE 17.0.13 terisolasi. Setiap pengukuran memakai 200 pemanasan lalu 31 sampel × 10 operasi. Rust A pada `7da99d4f`, Rust B sesudah perbaikan `da38218e`. Kotlin diukur sekali dengan ekstrak logika lama, memakai Row pengganti model Android.

| Operasi | Kotlin | Rust A | Rust B |
|---|---:|---:|---:|
| Frekuensi dan urutan 4.096 URL, 1.000 unik | 172936 | 633891 | 584452 |
| Jumlah bab dari 4.096 baris | 14483 | 10125 | 18420 |
| Statistik 4.096 baris, 365 hari | — | 79343 | 151822 |
| Normalisasi satu teks | — | 224 | 223 |
| Skor dan urutan 4.096 judul | — | 9335601 | 6010298 |

Tanda — berarti tidak ada jalur Kotlin setara yang diukur. Rust mencakup kloning input, alokasi dan pelepasan hasil. Kotlin memakai ulang daftar sumber. Pengukuran URL berhenti sebelum pencarian objek. Agregat Rust juga menghitung bab belum dibaca. Kedua pengukuran melewatkan DB dan serialisasi UniFFI. URL Rust memakan waktu 3,38–3,67 kali Kotlin. Hasil bab berubah dari lebih cepat menjadi lebih lambat. Variasi antar-run besar bahkan pada fungsi yang tidak berubah.

Jalankan `cargo run --release --locked --example search_bench` dari `rust-core`. Simpan blok berikut sebagai `SearchBench.kt` lalu jalankan `kotlinc SearchBench.kt -d bench.jar` dan `kotlin -classpath bench.jar SearchBenchKt` untuk mengulang fixture JVM.

```kotlin
private data class Row(val url: String, val total: Long, val read: Long)

@Volatile private var sink: Any? = null

fun main() {
    val rows = List(4096) { Row("/m/${it % 1000}", 100L, (it % 100).toLong()) }
    fun measure(name: String, block: () -> Any) {
        repeat(200) { sink = block() }
        val ns = List(31) {
            kotlin.system.measureNanoTime { repeat(10) { sink = block() } } / 10
        }
        println("$name ${ns.sorted()[15]} ns")
    }
    measure("urls") {
        rows.groupingBy(Row::url).eachCount().entries.sortedByDescending { it.value }
    }
    measure("chapters") { rows.sumOf { it.total }.toInt() to rows.sumOf { it.read }.toInt() }
}
```

## Risiko dan integrasi

- Scoring memindai tiap judul dengan biaya sebanding hasil kali panjang judul dan kueri. Lowercase dan karakter Unicode Rust dapat berbeda dari perbandingan UTF-16 JVM. Uji paritas diperlukan sebelum mengganti perilaku lama.
- Pemanggil menetapkan hari UTC. Batas hari lokal dapat berbeda. Input negatif diterima, dibaca melebihi total menghasilkan sisa negatif. Aritmetika i64 saturasi berbeda dari penyempitan Int Kotlin pada nilai ekstrem.
- Muse perlu memastikan hanya satu `uniffi::setup_scaffolding!()` saat menggabungkan branch. Binding Kotlin, APK arm64, ukuran dan waktu transfer batch belum diverifikasi. JRE terisolasi hanya menjalankan fixture. Tidak ada perubahan sumber Kotlin aplikasi atau build Android lokal.

## Verifikasi akhir

Dari `rust-core`, semua perintah berikut keluar dengan status 0.

- `cargo test --locked -q search::` — 11 lulus, 0 gagal, termasuk 5 proptest dan 6 tes contoh/regresi.
- `cargo test --locked -q` — 78 lulus, 0 gagal, 0 doctest.
- `cargo clippy --locked --all-targets -- -D warnings` dan `rustfmt --edition 2021 --check src/search.rs examples/search_bench.rs` — lulus.
- `cargo run --release --locked --example search_bench` — lima hasil per run seperti tabel.

Review independen menyetujui perbaikan `da38218e` setelah menguji ulang 11 tes sektor. Checkpoint `58d89841` memperkuat invariant bab dan pengecekan tanggal, `7da99d4f` menambah benchmark. Semua commit lokal.
