# Komikku `improve-100x` Summary

Branch: `improve-100x` (di atas checkpoint `revamp/kotlin-rust-v2` `0b7b380`, base upstream `64cfa68`).
**Belum di-push ke remote** (menunggu perintah user).

---

## 1. Daftar Commit di Branch `improve-100x`

1. `60dbd1a` *(checkpoint)* — `ci: add debug APK build workflow with NDK and Rust core`
   - Menambahkan `.github/workflows/build_debug_apk.yml` (JDK, Android SDK/NDK, Rust targets + `cargo-ndk`, `cargo clippy` + `cargo test`, `./rust-core/build-android.sh`, `spotlessCheck`, `verifySqlDelightMigration`, `testDebugUnitTest`, `assembleDebug`, upload APK artifact).
2. `6928b8b` *(checkpoint)* — `feat(rust-core): harden JNI/pipeline edge cases, expand unit tests (28), and add benchmark`
   - Memperketat edge cases pada `rust-core/src/{hash,image_ops,jni_bridge,layout,queue}.rs`, menambah unit test menjadi 28, dan menambah `rust-core/examples/bench_core.rs`.
3. `19bf7ff` — `perf(kotlin): eliminate library N+1/runBlocking queries, cache lookups, and wire reader prefetch`
4. `cc6e6c3` — `fix(translator): add retry/backoff, generation-safe cancellation, atomic cache, and error retry UI`
5. `fbe4300` — `style(ui): polish core screens with Im0oTokens, >=48dp touch targets, and a11y labels`
6. `b59a0d6` — `chore(cleanup): remove unused android-test/espresso/leakCanary deps and unused imports`
7. Commit penutup ini — menambahkan `IMPROVE100X.md` dan `receipt-improve100x.json`.

---

## 2. Ringkasan Audit & Perbaikan (Dengan Bukti `file:line`)

### A. Performa Kotlin (`19bf7ff`)
- **Hapus `runBlocking` query redundant saat grouping library**:
  - Sebelumnya: `app/src/main/java/eu/kanade/tachiyomi/ui/library/LibraryScreenModel.kt:1555` memanggil `runBlocking { getTracks.await() }.groupBy { it.mangaId }` di dalam `getGroupedMangaItems`, padahal `LibraryData.tracksMap` dari `getTracksPerManga.subscribe()` sudah tersedia di `LibraryScreenModel.kt:269-280`.
  - Perbaikan: meneruskan `data.tracksMap` ke `applyGrouping` → `getGroupedMangaItems`.
- **Eliminasi N+1 query kategori & lookup source ganda di Library**:
  - Sebelumnya: `LibraryScreenModel.kt:865-893` (`getCommonCategories`, `getMixCategories`) dan `LibraryScreenModel.kt:1187-1199` (`setMangaCategories`) memanggil `getCategories.await(manga.id)` di dalam loop per manga.
  - Perbaikan: menambah helper `getCategoriesSetForMangas` yang membaca kategori dari `state.value.libraryData.favoritesById` + `categories` di memori terlebih dahulu (mengabaikan `UNCATEGORIZED_ID` / `0L`) dan hanya fallback ke `getCategories.await(manga.id)` jika entri belum ada di cache memori.
  - Di `getFavoritesFlow()` (`LibraryScreenModel.kt:787-838`), lookup `sourceManager.getOrStub(sourceId)` sebelumnya dipanggil dua kali (`790` dan `819`) dan mengalokasikan `DomainSource` baru per item; kini di-cache per `sourceId` memakai `HashMap`.
- **Hapus lookup DI dan field non-immutable di `LibraryItem`**:
  - `app/src/main/java/eu/kanade/tachiyomi/ui/library/LibraryItem.kt:23` sebelumnya menyimpan `private val sourceManager: SourceManager = Injekt.get()` (memicu lookup Injekt tiap konstruksi item dan mengganggu stabilitas `@Immutable`). Dihapus karena 0 pemanggil aktif.
- **Aktifkan prefetch halaman reader**:
  - `HttpPageLoader.prefetchChapterPages` (`HttpPageLoader.kt:321`) sebelumnya belum memiliki pemanggil. Kini dipanggil dari `ReaderViewModel.onPageSelected` (`app/src/main/java/eu/kanade/tachiyomi/ui/reader/ReaderViewModel.kt:714`).
- **Hindari lookup `Injekt.get` berulang saat recomposition & key state cover**:
  - `app/src/main/java/eu/kanade/presentation/manga/components/MangaInfoHeader.kt:143-144, 249, 363` dan `app/src/main/java/eu/kanade/presentation/manga/MangaScreen.kt:439-440, 898-899`: membungkus `Injekt.get<...>()` dengan `remember { ... }`.
  - `app/src/main/java/eu/kanade/presentation/manga/components/MangaCover.kt:78`: mengunci `remember(data)` untuk state `succeed` agar cover yang di-recycle tidak mewarisi state lama.
  - `app/src/main/java/eu/kanade/presentation/manga/components/MangaChapterListItem.kt:75-97`: membaca `downloadStateProvider()` satu kali per komposisi dan menyertakan `swipeBackground` dalam key `remember`.

### B. Ketahanan Auto-Translate (`cc6e6c3`)
- **Retry / backoff & pembatalan HTTP seketika (`OpenAiCompatibleTranslator.kt:188-276`)**:
  - `executeChatCompletion` diubah menjadi `suspend` dengan `suspendCancellableCoroutine` + `call.cancel()` saat coroutine dibatalkan.
  - Retry maksimal 3 kali dengan exponential backoff (`600ms * 2^attempt + jitter`, atau `Retry-After` yang dibatasi `500ms..10_000ms`) hanya untuk `IOException` dan HTTP `408, 429, 500, 502, 503, 504`. Tidak me-retry `400/401/403/404` atau `ParseError`. Pesan error tetap menyensor `apiKey` (`[REDACTED]`).
- **Pembatalan job aman lintas chapter & cache key akurat (`ChapterTranslationManager.kt:50-415`)**:
  - Menambahkan `chapterGeneration: AtomicLong` agar worker lama yang baru selesai dari chapter sebelumnya / bahasa sebelumnya tidak menimpa `_pageResults` atau `_status`.
  - Menambahkan `modeTag` efektif (`cloud-vision` vs `on-device-rtl` / `on-device-ltr`) ke job key & `RustCoreBridge.translationCacheKey(..., promptVersion = 2)` agar toggle RTL/LTR atau izin Cloud Vision tidak membaca cache yang salah.
  - Mendorong `HttpPageLoader.boostPage` + `prefetchChapterPages` saat `page.stream == null` alih-alih menunggu pasif 5 detik.
  - Menambahkan `retryFailedPages()` dan `dismissError()`.
- **Cache disk thread-safe & atomik (`TranslationCacheStore.kt:19-86`)**:
  - Sinkronisasi `ioLock`, penulisan atomik via file `.tmp` + rename, dan pembersihan otomatis file JSON rusak saat deserialisasi gagal.
- **Error state UI & tombol Retry (`ReaderAppBars.kt:450-487`, `ReaderActivity.kt:354-393`, `ReaderViewModel.kt:1517-1523`)**:
  - Menambahkan tombol Retry & Dismiss pada `ReaderTranslationBar` saat `lastError` muncul atau `failedPages > 0`, serta banner error ringkas di `ReaderActivity` saat menu reader tertutup.
- **Privasi default tetap terjaga (`TranslationPreferences.kt:45-48`, `OpenAiCompatibleTranslator.kt:115-119`)**:
  - `allowSendRawImagesToCloud` tetap `false` secara default; gambar mentah tidak pernah dikirim ke cloud tanpa opt-in eksplisit pengguna.

### C. Polish UI/UX dengan Token `Im0oTokens` (`fbe4300`)
- Mengganti jarak/radius/border/gaya angka hardcoded ke token `Im0oTokens` (`Space1..Space4`, `RadiusMd/RadiusLg`, `HairlineWidth`, `TabularMetaStyle`, `Im0oTokens.Dark.Bg`) pada:
  - `ReaderAppBars.kt:347-490`, `TranslationOverlayLayer.kt:94-146`, `CommonMangaItem.kt:54-69, 159-201, 315-408, 506-532`, `SettingsMainScreen.kt:148-158`, `SourcesScreen.kt:124`, `MangaChapterListItem.kt:113-135, 209`.
- Memastikan touch target `>= 48.dp` (`sizeIn(minWidth = 48.dp, minHeight = 48.dp)` / `IconButton`) pada kontrol `ReaderTranslationBar`, bubble `TranslationOverlayLayer`, `ContinueReadingButton` di `CommonMangaItem`, dan `ChapterDownloadIndicator` (`ChapterDownloadIndicator.kt:91-249`).
- Menambahkan `contentDescription` / `semantics` pada chip bahasa, toggle overlay, tombol retry/dismiss, `ChapterDownloadIndicator` (`MR.strings.ext_downloading`, `MR.strings.label_downloaded`), dan bubble overlay terjemahan.

### D. Dead Code & Dependency Tak Terpakai (`b59a0d6`)
Berdasarkan bukti `rg` di seluruh repo (sisa modul `macrobenchmark` yang dihapus di `d55c8ff`):
- Menghapus `androidx-test-espresso-core`, `androidx-test-junit`, `androidx-test-uiautomator` (+ versinya), `leakCanary-core`, dan plugin `android-test` dari `gradle/libs.versions.toml`, `gradle/mihon.versions.toml`, `build.gradle.kts:13`, `gradle/build-logic/build.gradle.kts:58-61`, serta menghapus `gradle/build-logic/src/main/kotlin/PluginAndroidTest.kt`.
- Menghapus komentar mati `// debugImplementation(libs.leakCanary.android)` di `app/build.gradle.kts:305`.
- Menghapus 6 import tak terpakai (`surfaceColorAtElevation` di `ReaderAppBars.kt`, `ChapterTranslationStatus` & `PageTranslationResult` di `ReaderViewModel.kt`, `blur` di `MangaInfoHeader.kt`, `dp` di `SettingsMainScreen.kt`, `TachiyomiColorScheme` di `TachiyomiTheme.kt`, `isPreviewBuildType` di `App.kt`) serta merapikan urutan import di `ReaderActivity.kt`.

---

## 3. Hasil Verifikasi & Yang Belum Teruji

| Pemeriksaan | Perintah | Status | Catatan |
| --- | --- | --- | --- |
| Rust unit test (`komikku_rust_core`) | `RUSTUP_HOME=/home/hatch/.rustup CARGO_HOME=/home/hatch/.cargo PATH="/home/hatch/.cargo/bin:$PATH" cargo test --manifest-path rust-core/Cargo.toml --no-fail-fast` | **PASS (28 passed, 0 failed)** | Dijalankan ulang setelah semua edit kode (3.11s). |
| Rust clippy | `RUSTUP_HOME=/home/hatch/.rustup CARGO_HOME=/home/hatch/.cargo PATH="/home/hatch/.cargo/bin:$PATH" cargo clippy --manifest-path rust-core/Cargo.toml --all-targets -- -D warnings` | **PASS (0 warnings)** | Dijalankan ulang setelah semua edit kode. |
| Secret scan | `gitleaks` tidak terpasang; fallback regex scan pada `git diff 0b7b380..HEAD` | **PASS (0 matches)** | Pola `sk-...`, `AIza...`, `ghp_...`, `gho_...`, `xox...`, `PRIVATE KEY`, `AKIA...`, `Bearer ...` tidak ditemukan. |
| Format diff & EOF newline | `git diff --check 64cfa68..HEAD` + cek EOF newline | **PASS** | Tidak ada trailing whitespace atau EOF newline hilang; folder non-`base` di `i18n*/` tidak disentuh. |
| **CI APK workflow** | `.github/workflows/build_debug_apk.yml` | **BELUM TERUJI** | Baru berjalan setelah branch `improve-100x` di-push ke GitHub oleh user. |
| **Gradle / APK build lokal** | `./gradlew spotlessCheck`, `./gradlew verifySqlDelightMigration`, `./gradlew testDebugUnitTest`, `./gradlew assembleDebug` | **BELUM DIJALANKAN (env VM)** | VM tidak memiliki JDK, Android SDK, maupun Android NDK — verifikasi Kotlin/Gradle/APK menunggu CI. |
