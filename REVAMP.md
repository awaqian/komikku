# Komikku Revamp (`revamp/kotlin-rust-v2`)

Dokumen ringkasan revamp lokal Komikku di atas base commit `64cfa68` (*fix(release-notes): Stop What's new, What's coming and the update screen from stuttering on long release notes (#2069)*).

## 1. Ringkasan Commit & Audit Singkat

Seluruh perubahan berada di branch `revamp/kotlin-rust-v2` (5 commit fitur/cleanup sebelum dokumen ini):

1. `d55c8ff` — `chore(audit): remove telemetry, macrobenchmark, and verified repo bloat` (33 file, +5 / -4116 baris)
2. `9838f48` — `feat(rust-core): add Rust native engine, JNI bridge, and pure-Kotlin fallback` (13 file, +2378 baris)
3. `983d961` — `perf(core): enable SQLite WAL/indexes, parallel page prefetch, and Coil/Compose tuning` (12 file, +87 / -19 baris)
4. `b8f3d30` — `feat(translator): add non-destructive reader auto-translate overlay and OpenAI-compatible pipeline` (17 file, +1574 baris)
5. `1b48b62` — `feat(ui): apply ui.im0o.top design tokens and unslop redesign across core screens` (13 file, +318 / -39 baris)

Audit awal menemukan beberapa sumber bloat dan hambatan performa: modul `telemetry/` (Firebase Crashlytics & noop stub), modul `macrobenchmark/` plus workflow CI-nya, file log/aset dokumentasi berukuran besar (`cherrypick_log.md`, `CHANGELOG.md`, `.github/readme-images/*`), database SQLite yang belum dimaksimalkan dengan WAL & index tambahan, pemuatan halaman reader yang bisa diparalelkan, serta absennya pipeline auto-translate non-destruktif di reader.

## 2. Daftar Sampah / Bloat yang Dihapus (`d55c8ff`)

- **Modul Telemetry (`telemetry/`)**: dihapus seluruhnya (`build.gradle.kts`, `AndroidManifest.xml`, `CrashlyticsPrinter.kt`, `PackageInfo.kt`, `TelemetryConfig.kt` untuk varian `firebase` & `noop`), termasuk referensi di `settings.gradle.kts`, `build.gradle.kts`, `app/build.gradle.kts`, `app/proguard-rules.pro`, `App.kt`, `PermissionStep.kt`, `SettingsSecurityScreen.kt`, `BuildConfig.kt`, dan `gradle/libs.versions.toml`.
- **Modul Macrobenchmark (`macrobenchmark/`)**: dihapus seluruhnya (`build.gradle.kts`, `README.md`, `AndroidManifest.xml`, `BaselineProfileGenerator.kt`, `StartupBenchmark.kt`) beserta workflow `.github/workflows/build_benchmark.yml` dan referensi di workflow build lain.
- **File Riwayat & Aset Besar Repo**:
  - `cherrypick_log.md` (-2818 baris)
  - `CHANGELOG.md` (-617 baris)
  - `.github/readme-images/screens.png` (~1 MB) & `.github/readme-images/app-icon.png` (~12 KB) serta referensi di `README.md`.

## 3. Keputusan Arsitektur Translator

- **Inspirasi & Lisensi**:
  - Mengadopsi pendekatan arsitektur dari **Koharu** (native Rust image/region pipeline, Apache/MIT-friendly design) dan pola **Manga Translator Android** (overlay terjemahan langsung di atas reader).
  - **`manga-image-translator` (GPLv3)** dipakai **hanya sebagai referensi konseptual** (urutan baca manga, alur deteksi → OCR → terjemahan → tata letak teks). **Tidak ada kode atau model GPL** yang disalin ke repo ini agar kompatibel dengan lisensi Apache-2.0 Komikku.
- **Desain Non-Destruktif & Privacy-First**:
  - Gambar asli halaman tidak dimodifikasi; hasil terjemahan dirender sebagai Compose overlay (`TranslationOverlayLayer.kt`) yang bisa di-toggle on/off dari Reader AppBar.
  - Default OCR adalah **On-Device (`Rust + ML Kit`)**: deteksi kandidat bubble & OCR berjalan lokal; hanya teks OCR yang dikirim ke endpoint OpenAI-compatible milik pengguna.
  - Mode **Cloud Vision OCR** bersifat *explicit opt-in* (`allowSendRawImagesToCloud = false` secara default) dan hanya mengirim gambar yang sudah diperkecil bila pengguna mengaktifkannya.
  - Tidak ada API key, base URL, atau model hardcoded (`TranslationPreferences` default kosong).
  - Target bahasa bawaan: `Bahasa Indonesia (id)` dan `English (en)`.

## 4. Arsitektur Kotlin + Rust (`9838f48`, `983d961`, `b8f3d30`)

### Native Rust Core (`rust-core/`, crate `komikku_rust_core` v0.2.0, Apache-2.0)
- `rust-core/src/hash.rs`: hashing halaman cepat berbasis **BLAKE3** (`hash_page_bytes`) dan pembentukan `translation_cache_key` ter-normalisasi (hash halaman + bahasa target + model ID + versi prompt).
- `rust-core/src/image_ops.rs`: probe dimensi gambar, decode & resize JPEG/PNG/WebP/GIF (`decode_and_resize`), serta deteksi kandidat region speech-bubble (`detect_bubble_candidates`) dengan dukungan urutan baca RTL/LTR.
- `rust-core/src/layout.rs`: perhitungan word-wrap & anti-overlap tata letak teks terjemahan di dalam bounding box (`compute_bubble_layouts`).
- `rust-core/src/queue.rs`: antrean kerja terjemahan dengan deduplikasi, prioritas ulang halaman aktif, dan pelacakan progres per chapter (`TranslationQueue`).
- `rust-core/src/jni_bridge.rs`: ekspos fungsi ke Android melalui `jni = "0.21"`, menghasilkan `libkomikku_rust_core.so` (`cdylib` + `rlib`).

### Jembatan Kotlin & Fallback Aman
- `KomikkuRustNative.kt`: deklarasi `external fun` JNI yang memuat `System.loadLibrary("komikku_rust_core")` secara aman (`isLoaded`).
- `RustCoreBridge.kt`: lapisan abstraksi yang selalu dipakai oleh kode Kotlin. Jika `.so` belum dibuild atau tidak tersedia pada ABI perangkat, seluruh operasi otomatis jatuh ke implementasi **pure-Kotlin fallback** tanpa crash.

### Optimasi Performa Core (`983d961`)
- **Database SQLite**: aktivasi WAL mode (`AppModule.kt`) dan penambahan index pada `chapters.sq`, `history.sq`, `mangas.sq` serta migrasi `migrations/49.sqm`.
- **Reader & Prefetch**: peningkatan prefetch halaman paralel di `HttpPageLoader.kt` & `ReaderPreferences.kt`.
- **UI & Image Pipeline**: tuning Coil di `App.kt` dan optimasi Compose (`LibraryItem.kt`, `LibraryComfortableGrid.kt`, `LibraryCompactGrid.kt`, `LibraryList.kt`).

### Pipeline Auto-Translate (`b8f3d30`)
- `PageOcrEngine.kt` + `OpenAiCompatibleTranslator.kt` + `ChapterTranslationManager.kt` + `TranslationCacheStore.kt` + `TranslationOverlayLayer.kt` + `BubbleModels.kt`.
- Terintegrasi ke `ReaderActivity.kt`, `ReaderViewModel.kt`, `ReaderAppBars.kt`, `PreferenceModule.kt`, `SettingsMainScreen.kt`, `SettingsSearchScreen.kt`, dan `SettingsTranslateScreen.kt`.

## 5. Token UI `ui.im0o.top` (`1b48b62`)

Didefinisikan di `presentation-core/.../theme/Im0oTokens.kt` dan `app/.../theme/colorscheme/Im0oColorScheme.kt`, lalu diterapkan ke `TachiyomiTheme.kt`, `UiPreferences.kt`, `Badges.kt`, `CommonMangaItem.kt`, `MangaCover.kt`, `MangaInfoHeader.kt`, `MangaChapterListItem.kt`, `SourcesScreen.kt`, `SettingsMainScreen.kt`, `BasePreferenceWidget.kt`, dan `ReaderAppBars.kt`.

- **Palet Dark (tinted graphite + warm archival brass)**:
  - Background / Surface: `Bg #0D1117`, `Bg2 #121820`, `Surface #161D27`, `SurfaceElevated #1B2430`, `SurfaceHighest #222C3A`
  - Teks: `TextPrimary #DFE6EE`, `TextSecondary #A9B3C0`, `TextMuted #8D97A3`
  - Aksen & Semantik: `Accent #D7AC5D` (`OnAccent #161C24`, `AccentSoft #24D7AC5D`), `Success #74C388`, `Warn #E4A28D`, `Info #60A5FA`
  - Border: `BorderFaint #161C24`, `Border #1E2734`, `BorderStrong #2D3847`
- **Palet Light (warm archival paper)**:
  - Background / Surface: `Bg #F2F0ED`, `Bg2 #E8E6E2`, `Surface #FAF8F5`, `SurfaceElevated #FFFFFF`, `SurfaceHighest #EFECE7`
  - Teks: `TextPrimary #161C24`, `TextSecondary #4E5766`, `TextMuted #6C7584`
  - Aksen & Semantik: `Accent #6B4A00` (`OnAccent #FAF8F5`), `Success #1D582C`, `Warn #80351E`, `Info #2563EB`
  - Border: `BorderFaint #E3DED6`, `Border #D8D3CB`, `BorderStrong #C5BFB6`
- **Spasi, Radius, Tipografi & Motion**:
  - Skala 4dp: `Space1..Space8` (`4, 8, 12, 16, 20, 24, 32 dp`), `HairlineWidth = 1.dp`
  - Nested radius: `RadiusSm = 6.dp`, `RadiusMd = 8.dp`, `RadiusLg = 12.dp`, `RadiusPill = 999.dp`
  - Tipografi: SansSerif terukur + `TabularMetaStyle` (Monospace `tnum`, 11sp/14sp) untuk counter & badge.
  - Motion: `MicroMs = 80`, `QuickMs = 150`, `FastMs = 240`, `MediumMs = 320`, easing `CubicBezierEasing(0.32f, 0.72f, 0f, 1f)`.

## 6. Cara Build

### Prasyarat
- **JDK 17+** (`JAVA_HOME` terpasang & `java` ada di `PATH`)
- **Android SDK** (`ANDROID_HOME` / `local.properties` dengan `sdk.dir=...`)
- **Opsional untuk native Rust `.so`**: Rust toolchain + `cargo-ndk` + **Android NDK** (`ANDROID_NDK_HOME`, API level 26+)

### Langkah Build
1. **Jalankan unit test Rust core**:
   ```bash
   cd rust-core && cargo test
   ```
2. **(Opsional) Compile `libkomikku_rust_core.so` untuk Android ABI (`arm64-v8a`, `armeabi-v7a`, `x86_64`)**:
   ```bash
   export ANDROID_NDK_HOME=/path/to/android-ndk
   ./rust-core/build-android.sh
   ```
   Output `.so` akan ditulis ke `app/src/main/jniLibs/<abi>/libkomikku_rust_core.so`. Jika langkah ini dilewati, aplikasi tetap bisa dibuild dan berjalan menggunakan pure-Kotlin fallback di `RustCoreBridge`.
3. **Build APK Debug**:
   ```bash
   ./gradlew assembleDebug
   ```

## 7. Cara Setting Auto-Translate

1. Buka **More → Settings → Translate** (`SettingsTranslateScreen`).
2. Isi konfigurasi endpoint OpenAI-compatible milik Anda:
   - **API Base URL** (`komikku_translate_api_base_url`), misalnya `https://api.openai.com/v1` atau proxy/server lokal OpenAI-compatible (Ollama/vLLM/LiteLLM).
   - **Model** (`komikku_translate_api_model`), misalnya model teks/vision yang tersedia pada endpoint Anda.
   - **API Key** (`komikku_translate_api_key`), disimpan lokal di `PreferenceStore` perangkat (tidak pernah di-commit ke repo).
3. Pilih **Target Language** (`Bahasa Indonesia` / `English`).
4. Pilih **OCR Mode**:
   - `On-Device (Rust + ML Kit)` *(rekomendasi default)* — hanya mengirim teks hasil OCR.
   - `Cloud Vision OCR (Opt-in)` — aktifkan juga toggle `Allow sending resized page images to cloud` jika ingin memakai Vision LLM.
5. Sesuaikan preferensi opsional: `RTL reading order` (default aktif untuk manga), `Auto-prefetch chapter` (default aktif), `Overlay opacity` (default 94%), dan `Overlay font scale` (default 100%).
6. Saat membaca chapter, aktifkan atau toggle overlay terjemahan langsung dari tombol Translate pada **Reader AppBar**.

## 8. Hasil Build & Test (Diverifikasi 2026-12-11)

| Pemeriksaan | Perintah | Status | Catatan |
| --- | --- | --- | --- |
| Rust unit test (`komikku_rust_core`) | `RUSTUP_HOME=/home/hatch/.rustup CARGO_HOME=/home/hatch/.cargo PATH="/home/hatch/.cargo/bin:$PATH" cargo test --manifest-path rust-core/Cargo.toml --no-fail-fast` | **PASS (6 passed, 0 failed)** | `rustc 1.100.1`, selesai dalam 1.55s (`hash` x2, `layout` x1, `queue` x1, `image_ops` x2). |
| Android APK build | `./gradlew assembleDebug` | **GAGAL / BLOCKED (env host)** | Error persis: `ERROR: JAVA_HOME is not set and no 'java' command could be found in your PATH.` Selain itu, Android SDK (`ANDROID_HOME`/`local.properties`) dan Android NDK belum terpasang di mesin ini. |
| Native `.so` build | `./rust-core/build-android.sh` | **BELUM DIJALANKAN** | Membutuhkan `cargo-ndk` + `ANDROID_NDK_HOME`. |

## 9. Yang Belum Selesai (Next Steps)

1. **Kompilasi & Uji APK Android**: jalankan `./gradlew assembleDebug` (dan unit test Kotlin/Gradle) di mesin atau CI yang memiliki JDK 17+ dan Android SDK untuk memverifikasi tidak ada compile/resource/SQLDelight migration error.
2. **Cross-compile Native `.so`**: pasang `cargo-ndk` + Android NDK lalu jalankan `./rust-core/build-android.sh` untuk memverifikasi binding JNI (`KomikkuRustNative` ↔ `libkomikku_rust_core.so`) di perangkat/emulator nyata.
3. **Pengujian On-Device**:
   - Uji migrasi SQLDelight `49.sqm` & performa WAL pada library besar.
   - Uji integrasi ML Kit OCR + `OpenAiCompatibleTranslator` + `TranslationOverlayLayer` pada halaman manga RTL & manhwa vertikal.
   - Uji visual tema `Im0oColorScheme` (dark & light mode) pada semua layar inti.
4. **Push / Rilis**: branch `revamp/kotlin-rust-v2` saat ini **hanya lokal** (belum di-push ke remote GitHub).
