# Rust50 domain — hasil evaluasi

## Baseline dan keputusan

Baseline `616163ae` pada `rust50-domain`. Checkpoint `d510f8bd`, `e4fdd823` dan pekerjaan sampai `4ce626da` dipertahankan. Core sudah memiliki JNI untuk antrean dan hashing. Crate `rust-core/domain-rules` memiliki lockfile sendiri dan enam fungsi UniFFI yang dipanggil dari benchmark Kotlin. **0 dari 6 diaktifkan di APK**. Semua jalur UniFFI lebih lambat pada host ini. Kode produksi, bridge JNI, dan cache lama tetap utuh.

## Hasil pengukuran

Satu proses setelah koreksi baseline, Linux x86_64, Zulu JRE 17.0.13, Kotlin 2.1.20, JNA 5.16.0, kotlinx.serialization 1.8.0, Rust release. `bench/DomainBench.kt` mengambil sampel ke-6 dari 10 rata-rata terurut, masing-masing 2.000 operasi. Biaya Rust mencakup konversi data dan panggilan UniFFI pulang pergi.

| Operasi dan input | Kotlin ns/op | Rust via UniFFI ns/op |
|---|---:|---:|
| Jadwal, hari 0–1999, interval 7 | 180 (produksi), 167 (koreksi) | 109753 |
| Retry 0/1 tanpa header, jitter nol | 340 | 62664 |
| Nama cache, 100 karakter ASCII | 3198 | 82781 |
| Ekstraksi setelah `[1]`, 16 objek berisi `]` | 26140 | 56313 |
| Indeks dibaca, 256 flag bergantian | 9513 | 49100 |
| Filter 64 ID kategori | 4737 | 57593 |

Tiga proses sebelumnya juga lebih cepat di Kotlin, tetapi baseline jadwal lama hanya mengukur rumus koreksi. Waktu sangat bervariasi antarproses (ekstraksi Rust 51212–808100 ns/op). Ini pengukuran mikro tanpa pemanasan terpisah. Angka tidak memprediksi latensi Android. Jadwal dan filter memakai replika aritmetika atau koleksi, tanpa akses DB. Retry, cache dan parser memakai helper Kotlin aplikasi.

Untuk mengulang dari root dengan `kotlinc` 2.1.20, `uniffi-bindgen` sesuai Cargo.lock dan `CP` berisi JNA serta JAR serialization core/json JVM versi di atas, gunakan direktori sementara untuk binding.

```bash
D=rust-core/domain-rules
T=$(mktemp -d)
P=app/src/main/java/eu/kanade/tachiyomi/ui/reader/translator
cargo build --locked --release --manifest-path "$D/Cargo.toml"
uniffi-bindgen generate --library "$D/target/release/libkomikku_domain_rules.so" --language kotlin --out-dir "$T"
kotlinc -cp "$CP" "$T"/uniffi/komikku_domain_rules/*.kt "$P"/{RetryBackoff,TranslationCacheKeys,TranslationResponseParser}.kt "$D/bench/DomainBench.kt" -d "$T/classes"
kotlin -J-Djna.library.path="$PWD/$D/target/release" -cp "$T/classes:$CP" eu.kanade.tachiyomi.ui.reader.translator.DomainBenchKt
```

## Logika yang dipindahkan dan perbedaan kontrak

- `next_update_day` menghitung offset hari, menggandakan interval positif hingga 28 dan mempertahankan interval negatif sebagai periode tetap. Nol dan nilai di luar ±28 menghasilkan `None`. `FetchInterval.calculateNextUpdate` membagi dengan periode yang sudah bertambah lalu mengalikan dengan periode awal. Setelah 10 hari dengan interval 1, produksi menghasilkan hari 6 dan Rust hari 12. Benchmark mengunci kedua hasil. Keputusan mengubah tanggal produksi perlu diuji bersama jendela pembaruan dan zona waktu.
- `retry_delay_ms` memberi jeda setelah kegagalan 0 dan 1. Kegagalan 2 mengakhiri tiga panggilan sesuai loop `OpenAiCompatibleTranslator`. Helper `RetryBackoff.delayMs` sendiri menerima lebih banyak nilai. Rust membatasi jitter ke 0–249 ms dan memakai perkalian jenuh untuk `Retry-After` sebelum membatasi ke 500–10000 ms. Perkalian Kotlin dapat meluap untuk header ekstrem.
- `translation_cache_name` memakai hingga 20 karakter awalan dan 128 bit BLAKE3. `TranslationCacheKeys.sanitize` memakai hingga 48 karakter dan CRC32. Format berbeda dapat menyebabkan cache miss dan terjemahan berulang. Aktivasi perlu pembacaan nama lama atau migrasi. Hash tetap berpeluang bertabrakan.
- `translation_array` mencari irisan array objek dengan anggaran parsing terbatas. Input rusak atau anggaran habis dapat menghasilkan `None` meski ada array valid di bagian akhir. Pertahankan parser Kotlin sebagai fallback dan uji kesetaraan pada respons nyata.
- `chapter_indices` mengembalikan indeks sesuai status baca dalam urutan asal. `reorderable_categories` menyaring hanya ID sistem 0 tanpa menghapus duplikat lain. Konversi daftar tetap mahal untuk ukuran yang diuji.

## Batas migrasi dan risiko integrasi

Status manga memakai override sederhana `customMangaInfo?.status ?: ogStatus`. Pengurutan bab bergantung pada arah khusus urutan sumber, perbandingan angka, tanggal dan collator lokal. Filter bookmark, unduhan, deduplikasi sumber, transaksi kategori dan repositori tetap di Kotlin. Memindahkan satu pembanding per panggilan menambah biaya dan berisiko mengubah urutan.

Penggabungan OCR memerlukan kesetaraan IoU, ID dan urutan RTL/LTR yang belum diuji lintas bahasa. ML Kit, HTTP, pembatalan coroutine, generasi bab, progres UI dan I/O tetap dikelola Kotlin. `ChapterTranslationManager` sudah memakai antrean `RustCoreBridge` dengan fallback Kotlin. Antrean kedua berisiko memecah status pekerjaan.

Sebelum aktivasi, uji operasi gabungan pada arm64 dengan data representatif, termasuk biaya alokasi, verifikasi pemuatan JNA dan fallback saat pustaka absen. Skrip Android saat ini membangun core JNI saja. Binding host dan `.so` x86_64 tidak masuk APK.

## Verifikasi

- Di `rust-core/domain-rules`, `cargo test --locked` lulus 9/9. Enam proptest mencakup jadwal monoton di masa depan, batas retry, determinisme dan pemisahan nama cache, tanda kurung dalam teks JSON, urutan filter baca dan pengecualian ID 0. Tiga regresi mencakup penggandaan interval, sitasi angka dan 10.000 kurung pembuka.
- Di `rust-core`, `cargo test --locked -q` lulus 67/67. `cargo clippy --locked --all-targets -- -D warnings` lulus di kedua crate. `cargo fmt -- --check` lulus di domain-rules. Core lama memiliki selisih format di `examples/` dan `src/` yang tidak disentuh.
- Kompilasi mandiri dengan `K2JVMCompiler` dan eksekusi benchmark melalui `java` dari JRE sementara lulus, termasuk pemeriksaan awal. `./gradlew spotlessApply`, `./gradlew spotlessCheck` dan `./gradlew assembleDebug` masing-masing keluar 1 sebelum Gradle berjalan karena `JAVA_HOME` kosong dan `java` di luar PATH. JDK 21 dan Android SDK/NDK belum dikonfigurasi. Suite JUnit Android/Kotlin dan perangkat belum diuji.
