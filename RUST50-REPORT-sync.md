# RUST50 — sync, laporan final

## Baseline dan keputusan

Baseline `616163ae`, branch `rust50-sync`. Pekerjaan sebelumnya dipertahankan, termasuk koreksi duplikat `902fd3db` dan tes tracker yang disimpan di `d1a3456d`. Perubahan format lintas sektor identik dengan hasil `cargo fmt` pada baseline dan dikeluarkan dari diff akhir. Di `rust-core/src/lib.rs` hanya ada deklarasi tiga modul baru beserta marker.

**Kotlin masih menjalankan seluruh jalur aplikasi.** Tiga kandidat Rust tersedia lewat UniFFI di crate terpisah `rust-core/sync-ffi`. Belum ada binding Kotlin yang terpasang, pemanggil Android atau bukti percepatan terhadap Kotlin. Kontribusi ini belum mengubah rasio eksekusi aplikasi menjadi 50/50.

## Komputasi yang diimplementasikan di Rust

| Baseline Kotlin | Modul di rust-core/src | Ekspor UniFFI |
|---|---|---|
| Downloader, penyaringan dan urutan batch | `download_plan.rs` menyaring unduhan selesai dan ID dalam antrean, mengurutkan stabil berdasarkan sourceOrder menurun, menghitung peringatan dan memindahkan ID ke depan | `download_ids` menerima JSON EnqueueInput dan mengembalikan daftar ID |
| SyncService, rekonsiliasi chapter | `sync_diff.rs` menggabungkan chapter dan menghitung serta menerapkan patch berdasarkan URL, versi dan sourceOrder | `chapter_patch` menerima dua array JSON ChapterKey dan mengembalikan JSON ChapterPatch |
| AniList dan MyAnimeList | `tracker_payload.rs` membentuk envelope GraphQL, variabel, skor dan status AniList, pasangan form MAL serta pemetaan status respons MAL | `anilist_body` menerima query dan JSON variabel, mengembalikan JSON GraphQL |

Hanya tiga fungsi di kolom kanan diekspor. Kesalahan deserialisasi menghasilkan `None` agar pemanggil kelak dapat kembali ke Kotlin. Nilai tersebut harus dibedakan dari hasil kosong yang valid.

## Benchmark terukur

Dari `rust-core/sync-ffi`, jalankan `cargo run --offline --release --example bench_sync -q`. Host x86_64, rustc 1.100.1, satu pemanasan per operasi, median tujuh rerata batch, `black_box`. Satuan ns/operasi. Kolom ekspor mencakup penyalinan string input dan pemrosesan JSON di sisi Rust, tanpa melintasi ABI, membuat JSON di Kotlin atau menjalankan ART.

| Kasus | Iterasi per batch | Inti Rust | Ekspor dipanggil dari Rust |
|---|---:|---:|---:|
| 1.000 kandidat, 200 sudah antre, 640 lolos | 100 | 52.426 | 196.996 |
| Pindah ke depan dari 640 ID | 1.000 | 769 | — |
| Diff 1.000 URL, 100 versi berubah | 50 | 136.197 | 583.803 |
| Terapkan patch yang sama | 50 | 185.144 | — |
| Merge masukan yang sama | 50 | 235.068 | — |
| Query AniList dengan satu ID | 10.000 | 312 | 402 |

Pengukuran tambahan pada eksekusi yang sama (`e60bce3a`), dalam ns/operasi. Nama mengikuti keluaran contoh. Angka sangat kecil mencakup biaya loop dan dibulatkan ke bawah ke nanodetik penuh.

| Operasi Rust | Iterasi per batch | Hasil sesuai urutan |
|---|---:|---:|
| `plan_json` (seluruh rencana), `front_json` | 100 / 1.000 | 190.898 / 14.512 |
| `resolve`, `differ`, `differ_json`, `merge_json` | 50 | 128.086 / 52.566 / 349.989 / 641.441 |
| Variabel AniList `add`, `update` | 10.000 | 103 / 371 |
| Form MAL `mal`, `mal_json` | 10.000 | 328 / 828 |
| Status membaca `status`, `mal_status`, `mal_parse` | 100.000 | 10 / 1 / 2 |
| POINT_10 `score`, `display`, `index`, `index_json`, `list`, `list_json` | 10.000 | 44 / 47 / 3 / 122 / 345 / 462 |

Waktu ekspor sekitar 3,76 kali inti untuk antrean, 4,29 kali untuk diff dan 1,29 kali untuk envelope. Perbandingan sebelum/sesudah Kotlin belum tersedia karena `java` dan `kotlinc` tidak ditemukan dan VM tidak memiliki SDK Android. Angka host tidak membuktikan peningkatan kecepatan atau keamanan pada arm64-v8a. Jalur produksi dipertahankan sesuai syarat pembuktian.

## Verifikasi dan invariant

- Jalankan `cargo test --offline -q` di `rust-core` dan `rust-core/sync-ffi` secara terpisah. Hasil 106 tes seluruh core dan 5 tes bridge (4 proptest dan 1 tes input rusak) lulus, 0 gagal. Core menggunakan generator internal `crate::prop`. Proptest di bridge juga menguji bahwa satu promosi mempertahankan urutan ID lain, jumlah chapter hasil merge sama dengan ukuran gabungan URL unik, perbandingan versi sesuai model peta, serta round-trip variabel tambah/perbarui AniList, indeks POINT_10 dan pasangan form MAL. `cargo clippy --offline --all-targets -- -D warnings` lulus di kedua crate. `cargo build --offline --release -q` lulus di crate bridge pada host.
- `tests/download.rs` membandingkan hasil terhadap urutan referensi dengan pemecah seri berupa posisi input. Setiap ID unik yang memenuhi syarat mendapat giliran dalam batch berhingga. Ini tidak menjamin bebas starvation untuk aliran tak terbatas atau prioritas manual berulang.
- `tests/patch.rs` memeriksa `diff(x,x)` kosong, satu operasi per URL berbeda dan `apply(x,diff(x,y)) = y` setelah normalisasi urutan. Minimalitas berlaku untuk peta per URL, bukan edit posisi dalam daftar. Merge terpisah dari diff. Untuk URL duplikat, aturan panjang daftar asli mengikuti `SyncService.kt:260` (seed 1511784451, kasus 8). Merge kedua dapat mengubah sourceOrder sebelum stabil.
- `tests/tracker.rs` menguji round-trip struktural query Unicode, ID i64 serta catatan melalui JSON. Tes input rusak mencakup ketiga ekspor. Sebelum `01d18387`, tes gagal E0425 karena ekspor tracker belum ada. Setelah implementasi, tes lulus. Reviewer independen menyetujui ekspor dan tes Rust.

## Yang tetap di Kotlin dan risiko integrasi

WorkManager, I/O berkas, coroutine, HTTP, OAuth, akun, konversi zona waktu, DB dan mutasi model tetap di Kotlin. Diff mencakup chapter, bukan seluruh metadata library. Parsing respons lengkap tracker tetap pada DTO Kotlin agar semantik null, tanggal dan error API terjaga. Tidak ada fitur hidup yang dihapus.

Sebelum mengganti jalur produksi, integrator perlu membangun crate terpisah untuk arm64-v8a, menghasilkan binding Kotlin yang cocok, menguji kontrak JSON dan fallback, serta membandingkan hasil dan waktu ujung-ke-ujung pada fixture identik dengan Kotlin lama. Uji khusus diperlukan untuk URL duplikat, angka pecahan tracker dan batch besar yang menambah alokasi. Tidak ada perubahan Kotlin/XML atau verifikasi Gradle dalam pekerjaan ini.
