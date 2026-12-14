# RUST50 — JNI → UniFFI, laporan final

## Baseline

Baseline aplikasi adalah `616163ae` (arm64-v8a). Sebelum migrasi, `rust-core/src/jni_bridge.rs` mengekspos 12 fungsi JNI mentah melalui `KomikkuRustNative.kt`; Kotlin mengirim bubble dan antrean sebagai JSON string, dan setiap operasi memiliki fallback Kotlin. Pekerjaan checkpoint agen sebelumnya dipertahankan; jalur fallback tetap ada.

## Yang dipindah ke Rust + UniFFI

| JNI lama | Ekspor UniFFI | Pemanggil Kotlin |
|---|---|---|
| `nativeVersion` | `coreVersion` | `RustCoreBridge.engineSummary` |
| `nativeHashBytes` | `pageBytesHash` | `hashPageBytes` |
| `nativeTranslationCacheKey` | `translationCacheKey` | `translationCacheKey` |
| `nativeDecodeResize` | `decodeAndResize` | `decodeAndResize` |
| `nativeDetectBubbleCandidates` | `detectBubbleCandidates` | `detectBubbleCandidates` |
| `nativeComputeBubbleLayouts` | `layoutBubbles` | `computeBubbleLayouts` |
| `nativeQueueEnqueueChapter` | `queueEnqueueChapter` | `enqueueChapter` |
| `nativeQueueReprioritize` | `queueReprioritize` | `reprioritizeChapter` |
| `nativeQueueNextJob` | `queueNextJob` | `nextJob` |
| `nativeQueueMarkDone` | `queueMarkDone` | `markDone` |
| `nativeQueueCancelChapter` | `queueCancelChapter` | `cancelChapter` |
| `nativeQueueProgress` | `queueProgress` | `progress` |

`rust-core/src/jni_bridge.rs` dan `KomikkuRustNative.kt` sudah dihapus setelah seluruh pemanggil dipindahkan. `RustCoreBridge.kt` menjadi facade tunggal: hasil UniFFI dikonversi ke model Kotlin dan setiap kegagalan native kembali ke implementasi Kotlin lama.

`rust-core/src/uniffi_api.rs` memakai `#[uniffi::export]`, `uniffi::Record`, `uniffi::setup_scaffolding!()`, dan `uniffi-bindgen` menghasilkan `app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt`. `app` memakai JNA `5.19.1`; AAR diverifikasi memiliki `jni/arm64-v8a/libjnidispatch.so`. R8 menyimpan seluruh generated UniFFI package.

## Build dan binding

`rust-core/build-android.sh` menjalankan `cargo ndk -t arm64-v8a --platform 26 ... build --release --locked --lib`, lalu membangun host metadata dan memanggil `generate-bindings.sh`. Workflow `.github/workflows/build_debug_apk.yml` menjalankan clippy, cargo test, lalu script Android. `uniffi.toml` menetapkan package `eu.kanade.tachiyomi.core.rust.uniffi` dan cdylib `komikku_rust_core`. Android build penuh tetap bergantung pada NDK/SDK CI karena VM ini tidak memasang SDK.

## Benchmark terukur

Harness `rust-core/benches/Bridge.kt` menjalankan 7 sampel median (200 panggilan per sampel), host JRE 17, input identik. Output stderr (`old` = facade JNI/JSON baseline, `new` = UniFFI facade) menunjukkan:

| Operasi | JNI/JSON lama | UniFFI baru | Perubahan |
|---|---:|---:|---:|
| version | 3,028 ns/op | 65,569 ns/op | 21.7x lebih lambat |
| hash 64 KiB | 20,958 | 432,429 | 20.6x lebih lambat |
| cache key | 3,341 | 73,617 | 22.0x lebih lambat |
| resize | 46,817 | 71,980 | 1.5x lebih lambat |
| detect | 48,106 | 129,021 | 2.7x lebih lambat |
| layout | 157,919 | 53,341 | 2.96x lebih cepat |
| queue | 32,698 | 202,001 | 6.2x lebih lambat |

Kedua output benchmark identik byte-per-byte (`sha256`: `8ccd9197a241d326a1edcf0957c6f1f2074e47c9df2ce9767693a9953f0816b7`). Karena 6/7 jalur lebih lambat, migrasi dipertahankan untuk pengurangan JNI/JSON dan type safety, bukan diklaim sebagai percepatan umum. Layout adalah satu-satunya kemenangan terukur. Benchmark arm64 end-to-end belum dapat dijalankan di VM.

## Property test dan invariant

- `proptest` menguji 256 input acak untuk `clamp_decode_params`: width/height selalu `1..=16_384`, quality selalu `40..=98`.
- `proptest` menguji 256 input acak untuk viewport: width `240..=4096`, height `320..=4096`.
- Test kesetaraan record menjaga kontrak negatif page index: konversi ke core clamp ke 0, tetapi `queue_enqueue_chapter` menolak seluruh batch yang memiliki page index negatif seperti decoder JSON JNI lama.
- Tes equivalence layout membandingkan output typed UniFFI dengan jalur JSON lama; tes queue membandingkan enqueue, urutan next job, dan progress.
- `bridge_matches_core` membandingkan versi, hash, kunci, resize, deteksi dan layout terhadap inti Rust untuk byte acak, teks Unicode dan batas integer. Byte acak terutama menguji kegagalan decode. `queue_cycle_preserves_job_and_counts` memeriksa deduplikasi, prioritas, identitas job, in-flight, sukses/gagal dan reset saat cancel. Empat properti memakai proptest dengan default 256 kasus masing-masing.
- Di `rust-core`, `cargo test --locked -q` lulus 77 tes, 0 gagal. `cargo clippy --locked --all-targets --all-features -q -- -D warnings` dan `cargo build --locked --release --lib -q` keluar 0.

## Verifikasi akhir dan tindak lanjut review

Review independen meminta perbaikan packaging dan bukti runtime arm64. Commit `adf287f4` menambahkan `.github/actions/build-rust` untuk PR, push, preview, release dan FOSS. Workflow debug memeriksa kedua library di APK dengan `unzip -t`. Jalankan `./rust-core/build-android.sh` lalu `./gradlew :app:connectedDebugAndroidTest` pada perangkat arm64 untuk menjalankan `RustBridgeSmokeTest`. Langkah perangkat belum dijalankan. `./gradlew spotlessApply`, `./gradlew spotlessCheck` dan `./gradlew assembleDebug` masing-masing keluar 1 sebelum Gradle berjalan karena JAVA_HOME kosong dan java absen dari PATH. `./rust-core/build-android.sh` berhenti pada `cargo-ndk not found on PATH`. SDK/NDK dan hasil CI Android belum tersedia.

Host Linux x86_64 memakai JRE 17 terpisah, kompiler Kotlin 2.1.20, plugin serialization, stub Android dan anotasi Immutable untuk mengompilasi masing-masing facade bersama `Bridge.kt`. Bangun `cargo build --release --locked --lib` pada tiap revisi, jalankan `BridgeKt` dalam JVM terpisah dengan `java.library.path` dan `jna.library.path` menunjuk direktori release yang sesuai. Pemanasan 100 panggilan per kasus. Resize memakai PNG 64×64 ke 32×32, deteksi pada PNG hitam, layout delapan bubble, queue satu siklus enam API dengan dua kali next. Versi hanya dibandingkan setelah awalan diagnostik berubah dari JNI ke UniFFI. Resize dibandingkan lewat contentHashCode. Pengukuran queue bersifat agregat. Setelah perbaikan negatif, rerun UniFFI menghasilkan 109310, 544417, 44929, 71032, 81775, 45726 dan 39085 ns/op sesuai urutan tabel. Variasi antarrun besar. `cmp` keluaran tetap identik dan `BridgeKt fallback` tanpa library lulus. JUnitCore menjalankan smoke test di JVM host (1 lulus, 0 gagal).

`./generate-bindings.sh` berhasil di Linux. Output mentah berbeda format dari file terlacak, dan `ktlint -F` 1.8.0 menghasilkan kembali isi terlacak meski melaporkan nama simbol ABI. Spotless mengecualikan satu file generated tersebut. ktlint mandiri lulus pada facade, smoke test dan `app/build.gradle.kts`. Untuk direktori target kustom, berikan path library host sebagai argumen generator.

## Sengaja tidak dipindah

UI Compose, Android Bitmap/ML Kit OCR, coroutine/WorkManager, file I/O, database, HTTP/LLM, OAuth, serialisasi DTO aplikasi, dan seluruh fallback Kotlin tetap di Kotlin. Operasi native yang gagal atau `.so` yang tidak tersedia otomatis memakai fallback. Tidak ada fitur hidup yang dihapus.

## Risiko dan mitigasi

1. JNA/UniFFI menambah overhead pada operasi kecil; benchmark menunjukkan regresi pada 6 operasi. Pemanggil sebaiknya membatch operasi mahal dan tetap memakai fallback.
2. AAR JNA dan `.so` harus cocok dengan arm64-v8a; ABI lain sengaja tidak dibangun. CI menjadi bukti build Android.
3. Generated binding memakai simbol checksum UniFFI; binding wajib dibuat dari metadata library yang sama dengan `.so`. Script build memisahkan release `.so` dan host metadata.
4. Native queue global memiliki state proses; fallback queue adalah state terpisah ketika native gagal. Pengujian aplikasi perlu memastikan satu mode dipakai selama lifecycle.
5. Rust API hanya menerima data murni dan koefisien clamp yang didokumentasikan; perubahan record wajib menghasilkan binding ulang.

## Pola penambahan fungsi untuk agen lain

1. Tambahkan tipe data `uniffi::Record` dan fungsi murni `#[uniffi::export]` di `rust-core/src/uniffi_api.rs`.
2. Tambahkan unit/property test yang membandingkan hasil dengan jalur Kotlin lama serta invariant boundary.
3. Jalankan `cargo test --locked`, `cargo clippy --all-targets --all-features -- -D warnings`, lalu `cargo build --locked --lib`.
4. Jalankan `rust-core/generate-bindings.sh` memakai metadata `target/debug/libkomikku_rust_core.so`; jangan mengedit generated Kotlin secara manual.
5. Tambahkan import dan konversi kecil di `RustCoreBridge.kt` dalam marker `// KMK -->`; pertahankan fallback sampai tes parity dan benchmark selesai.
6. Untuk fungsi baru, tambahkan nama ekspor ke tabel laporan dan jalankan Spotless/compile Android di CI.
