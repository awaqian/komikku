# Rust50 — backup dan duplikat visual

## Baseline dan keputusan integrasi

Pada `616163ae`, `app/src/main/java/eu/kanade/tachiyomi/data/backup/create/BackupCreator.kt` menulis protobuf ke `.tachibk` lewat gzip Okio. `BackupDecoder.kt` memilih gzip atau protobuf mentah dari awalan berkas, menangani tiga tanda JSON lama dan menyerahkan deserialisasi ke Kotlinx. Jalur ini tidak memakai enkripsi atau digest eksternal. `domain/src/main/java/tachiyomi/domain/manga/interactor/GetDuplicateLibraryManga.kt` menggunakan ID dan judul lowercase. Pencocokan visual menjawab pertanyaan berbeda.

**Status aplikasi** — jalur produksi tetap Kotlin. Branch ini menyediakan implementasi Rust dan ekspor UniFFI opsional. Belum ada pemanggil Android baru, perubahan format berkas aplikasi, atau bukti percepatan terhadap Okio. Checkpoint `ac9ecad1` menyimpan perubahan UniFFI yang sudah staged saat serah terima. `6a83fc9a` menambahkan benchmark.

## Komputasi di Rust

- `rust-core/src/backup.rs` mengenali format, menulis gzip deterministik dan membaca satu member gzip dengan pemeriksaan trailer, data ekstra serta batas hasil 512 MiB. Protobuf mentah diteruskan sebagai byte. BLAKE3 dihitung pada isi sebelum kompresi dan diverifikasi terhadap hex yang diberikan pemanggil.
- `backup-codec` menyediakan envelope `KMBK` versi 2, Argon2id, salt dan nonce acak serta AES-256-GCM dengan header terautentikasi. Seal menerima byte langsung tanpa gzip otomatis. `ffi_open_backup` hanya menerima envelope terautentikasi. Untuk berkas lama gunakan `ffi_decompress_backup`. Jangan memakai auto-detection `open_backup` untuk operasi yang mensyaratkan autentikasi. Aplikasi lama tidak mengenal v2.
- `rust-core/src/phash.rs` menghitung luma, dHash 64-bit dari RGB/luma, aHash dari luma, jarak Hamming, pencarian dan kelompok kandidat berdasarkan komponen terhubung. `rust-core/src/uniffi_api.rs` mengekspor operasi backup, luma, dHash, jarak dan pengelompokan. aHash dan pencarian terdekat tetap API Rust. `jni_backup.rs` warisan tidak didaftarkan sebagai modul.

## Benchmark release

Jalankan `cargo run --locked --release --example bench_backup -q` dari `rust-core`. Host x86_64, rustc 1.100.1, satu pemanasan per operasi lalu median dari sembilan batch. Waktu per panggilan mencakup alokasi hasil, tanpa I/O, JNA atau transfer Android. Data sintetis 32.768 field URL bernomor, 1.048.576 byte menjadi 86.726 byte gzip. Gambar memakai byte sintetis 384 × 512. Daftar berisi 1.024 hash dari blok 1 KiB, ambang 10 bit.

| Operasi | Median Rust |
|---|---:|
| Klasifikasi gzip | 1,1 ns |
| Gzip / gunzip | 6,306 / 0,706 ms |
| Digest hex / verifikasi | 239,46 / 236,16 µs |
| Seal / open, Argon2id 19.456 KiB, t=2, p=1 | 30,27 / 47,41 ms |
| RGB ke luma | 473,20 µs |
| dHash RGB / luma | 608,77 / 146,12 µs |
| aHash luma | 145,45 µs |
| Hamming | 2,3 ns |
| Cari / kelompokkan | 2,78 µs / 1,433 ms |

Angka nanodetik sensitif terhadap overhead loop. Jalur Kotlin lama untuk gzip belum terukur karena VM tanpa JDK/SDK. Enkripsi, digest terpisah dan hash visual tidak memiliki padanan pada jalur lama. Helper internal tercakup dalam operasi induk, wrapper UniFFI tidak diukur terpisah. Perbandingan sebelum/sesudah memerlukan perangkat arm64 yang sama, input sama, pengukuran salinan lintas bahasa serta puncak memori.

## Pengujian dan bukti

Dari `rust-core`, seluruh perintah berikut selesai dengan status 0.

- `cargo test --locked -q` menghasilkan 103 lulus, 0 gagal. `cargo test --locked --all-features -q` menghasilkan 109 lulus, 0 gagal, termasuk pengujian batas UniFFI. Kedua konfigurasi berbagi tes yang sama.
- `cargo clippy --locked -q -- -D warnings` dan `cargo clippy --locked --all-targets --all-features -q -- -D warnings` lulus.
- `cargo build --locked --features uniffi -q` lalu `target/debug/uniffi-bindgen generate --library target/debug/libkomikku_rust_core.so --language kotlin --out-dir target/backup-bindings --no-format` berhasil menghasilkan binding host. Kotlin belum dikompilasi. Reviewer independen gagal dimulai karena adapter `sub2api-pirouter` tidak terdaftar.

Proptest backup memakai 256 kasus per properti. Round-trip mempertahankan byte, gzip deterministik, header alternatif terbaca, input mentah diteruskan, mutasi atau pemotongan aliran terdeteksi atau hasil tetap sama, digest stabil terhadap kompresi serta mendeteksi perubahan payload. Unit test mencakup header bergaya Okio, trailing bytes, batas dekompresi, versi asing, password keliru dan modifikasi ciphertext.

Proptest gambar memakai 128 kasus per properti. Pada halaman sintetis, resize dimensi 16–319 dan JPEG kualitas 85–97 menjaga jarak dHash dalam ambang 10. Tes juga mencakup noise, kecerahan, RGB versus luma, dimensi ekstrem, sifat metrik Hamming serta cakupan dan pemisahan kelompok. Proptest UniFFI memakai 64 kasus per properti untuk round-trip, variasi ciphertext, perubahan satu bit, verifikasi dan konsistensi hash. Parameter KDF murah hanya untuk tes. Regresi terpisah memastikan perubahan magic saat restore berpassword menghasilkan kesalahan tanpa payload.

## Yang dipertahankan dan risiko

- Kotlin tetap menangani penyimpanan, protobuf, DB, pemulihan dan kebijakan duplikat. Konflik URL/source pada restore di `ISSUES.md` berkaitan dengan DB. Verifikasi silang dengan arsip nyata dari versi lama dan pembaca Okio di Android masih diperlukan sebelum mengganti jalur tersebut.
- Magic gzip rusak dapat terlihat seperti protobuf mentah. Validasi skema tetap diperlukan. Digest membutuhkan nilai pembanding tepercaya dan tidak memberi autentikasi sendiri. Biaya KDF dari pemanggil perlu kebijakan minimum sebelum ekspor v2 dipakai aplikasi.
- Batas hasil 512 MiB tidak membatasi semua salinan memori. Buffer penuh dan KDF dapat menekan heap perangkat. Backup lama yang lebih besar tetap melalui Kotlin. Jangan beralih otomatis ke format mentah setelah kegagalan autentikasi.
- Pengelompokan berbiaya kuadratik. Kemiripan transitif, gambar datar dan sampul serupa bisa memberi positif palsu. Gunakan sebagai kandidat untuk ditinjau, tanpa penghapusan otomatis. Tes sintetis belum mengukur presisi pada koleksi manga nyata.
