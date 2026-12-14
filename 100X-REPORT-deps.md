# 100X REPORT — Wilayah `deps` (build configuration)

Branch: `perf-100x-deps` · worktree: `/home/hatch/workspace/komikku-100x-deps` · baseline: `master` @ `de40054`
Lingkup: `gradle/*.versions.toml`, `gradle/wrapper/**`, `**/build.gradle.kts`, `settings.gradle.kts`, `.github/workflows/**`, versi crate di `rust-core/Cargo.toml` + `Cargo.lock`. **Tidak menyentuh satu baris pun kode `.kt` / `.rs`.**

---

## 0. Ringkasan

| Item | Hasil | Bukti |
|---|---|---|
| Library di-bump ke versi terbaru | **31 entri katalog** (29 di `libs.versions.toml`, 2 di `sy.versions.toml`) + Gradle 9.8.2→9.9.4 + 4 crate Rust | `git diff master -- gradle/` |
| Bump mayor yang **ditahan** karena memutus API | **5** (haze 2.2.0, voyager 2.2.21, markdown 0.46.0, sqldelight-androidx-driver 0.2.2, xmlutil 1.0.2) | §3, bukti tingkat kelas + tingkat anggota |
| ABIs | 4 → **1** (`arm64-v8a`) | `app/build.gradle.kts:40,105`, `rust-core/build-android.sh:23`, 6 workflow |
| Sisa referensi ABI 32-bit / universal | **0** di semua file konfigurasi | grep repo-wide (`*.kts|*.toml|*.yml|*.properties|*.sh|*.json`) |
| Gate Rust | `cargo test` **28 passed / 0 failed** (2,45 s), `cargo clippy -D warnings` **exit 0** | dijalankan lokal |
| Gate Kotlin/Gradle | **tidak bisa dijalankan lokal** (tidak ada JDK/SDK di sandbox) → didelegasikan ke CI | §5 |
| Pohon kerja | bersih, semua pekerjaan ter-commit | `git status --short` kosong |

---

## 1. Lingkup & kepemilikan

Wilayah ini **hanya** konfigurasi build. Empat agen lain memegang `rust-core/*.rs` (rust), reader, data, dan prune. Aturan swarm: satu worktree/branch per agen, **tidak ada `git push`**, commit checkpoint lokal, pohon bersih di akhir. Wilayah lain hanya dibaca.

---

## 2. Perubahan yang sudah di-commit

### 2.1 `05f10824` — build: target arm64-v8a only, drop 32-bit ARM and x86 ABIs
`8 files changed, 25 insertions(+), 27 deletions(-)`

- `app/build.gradle.kts:40` → `ndk { abiFilters += "arm64-v8a" }`
- `app/build.gradle.kts:105` → `splits.abi { include("arm64-v8a"); isUniversalApk = false }` (komentar penanda di baris 98: `KMK --> ARM64-only (arm64-v8a)`)
- `rust-core/build-android.sh:23` → hanya `-t arm64-v8a` (sebelumnya 4 target)
- 6 workflow: glob artefak disesuaikan ke `app-arm64-v8a-*`
  - `build_pull_request.yml:122`, `build_push.yml:98` → `app-arm64-v8a-preview`
  - `build_release.yml:169` → `**/app-arm64-v8a-foss-unsigned.apk`; baris 214-216 → `app-arm64-v8a-release-unsigned-signed.apk`, `app-arm64-v8a-foss-unsigned-signed.apk`
  - `build_preview.yml:195-196` → `…-arm64-v8a-preview-signed.apk`

**Efek terukur yang bisa diklaim:** jumlah artefak APK per build turun dari 4 split ABI menjadi 1, dan jumlah target NDK Rust dari 4 menjadi 1. Penghematan ukuran/byte **tidak** diukur di sini (tidak ada SDK untuk `assembleRelease`); yang bisa dibuktikan adalah hilangnya 3 varian native library dari paket.

**Verifikasi kebersihan ABI:** grep `x86`, `x86_64`, `armeabi-v7a`, `universalApk`, `app-universal` atas `*.kts *.toml *.yml *.yaml *.properties *.sh *.json` → satu-satunya hit adalah `rust-core/target/.rustc_info.json` (artefak build gitignored, berisi triple host). Tidak ada sisa konfigurasi 32-bit.

### 2.2 `2852c262` — deps: bump 29 libraries, Gradle 9.9.4 and 4 Rust crates to latest stable
`4 files changed, 38 insertions(+), 38 deletions(-)`

Rincian di §4.

---

## 3. Lima bump mayor yang ditahan — dengan bukti artefak

Metode: unduh artefak kedua versi → bandingkan (a) himpunan kelas top-level, (b) himpunan nama+deskriptor metode per kelas (parse constant pool + methods table file `.class`). Aturan keputusan yang dipakai: **bump hanya bila 0 kelas terhapus DAN 0 anggota terhapus pada setiap kelas yang di-import app**. Bila tidak, tahan + catat bukti.

### 3.1 `dev.chrisbanes.haze:haze-android 1.7.2 → 2.2.0` — **BREAKING, ditahan** (pin `1.7.3`)
- Top-level: 53 → 87 kelas, **35 terhapus**, 69 ditambah.
- Terhapus antara lain: `HazeStyle`, `HazeTint`, `HazeDefaults`, `HazeEffectScope`, `HazeChildScope`, `BlurEffect`, `RenderEffectBlurEffect`, `RenderScriptBlurEffect`, `ScrimBlurEffect`, `HazeInputScale`, `HazeDialogKt`, `HazeChildKt`, `GradientKt`, `HazeSourceNodeKt`, `Poko`, `Pool`.
- Ditambah: `AndroidBackdropRenderEffectApi`, `AndroidHazeBackdropRenderer`, `ConfiguredSurface`, `FilteredHazeSourceSelection`, …
- **Bukti call-site:** `app/src/main/java/eu/kanade/tachiyomi/ui/manga/MangaScreen.kt` memakai `HazeStyle`, `HazeTint`, `HazeDefaults` — ketiganya hilang. Ini blocker nyata, bukan teoretis.
- Tindakan: tetap `1.7.3` (terbaru di jalur 1.7.x). Naik ke 2.2.0 = porting API Haze 2 di `MangaScreen.kt`, milik agen UI.

### 3.2 `cafe.adriel.voyager:* 1.1.0-beta03 → 2.2.21-1.10.3` — **SAFE secara top-level, ditahan**
| Artefak | Kelas lama → baru | Terhapus | Ditambah |
|---|---|---|---|
| `voyager-navigator-android` | 16 → 16 | 0 | 0 |
| `voyager-screenmodel-android` | 7 → 7 | 0 | 0 |
| `voyager-tab-navigator-android` | 5 → 5 | 0 | 0 |
| `voyager-transitions-android` | 7 → 7 | 0 | 0 |

- `Navigator`: 39 → 42 anggota, 0 terhapus, 3 ditambah (sintetis lambda: `dispose$lambda$0`, `lastItem_delegate$lambda$0`, `saveableState$lambda$1`).
- `NavigatorKt`: 7 → 13, 0 terhapus, 6 ditambah (lambda composable).
- `NavigatorImpl`, `NavigatorDefaults`: `GONE` di **kedua** versi (bukan regresi).
- Penilaian: tidak ada bukti pemutusan API. Ditahan hanya karena nomor versi lompat mayor (1.x → 2.x) dan gate kompilasi Kotlin tidak tersedia lokal; **satu baris katalog + satu kali kompilasi CI menyelesaikannya.** Kandidat bump berikutnya yang paling murah.

### 3.3 `com.mikepenz:multiplatform-markdown-renderer* 0.39.2 → 0.46.0` — **efektif SAFE, ditahan**
- Top-level: 81 → 105, **0 terhapus**, 24 ditambah.
- `MarkdownKt`: 9 → 23; 4 "terhapus" semuanya sintetis `Markdown$lambda$N`; 18 ditambah. Keempat overload publik `Markdown(...)` tetap ada (termasuk overload `String` asli dan `StreamingMarkdownState` yang baru).
- `MarkdownColors` 5 → 8 (aman), `MarkdownTypography` 16 → 17 (+`getAlertTitle`, aman).
- `MarkdownDefaults`: `GONE` di kedua versi dan **tidak dipakai di repo** (bukan regresi).
- `MarkdownBulletList`, `MarkdownOrderedList`, `MarkdownTable`, `MarkdownTableHeader`, `MarkdownDivider`, `VerticalMarkdownDivider`, `getListDepth` semua ada di 0.46.0. Satu-satunya perubahan: sufiks mangling `MarkdownTableRow-OniuKJc` → `MarkdownTableRow-BvHgwxg` (daftar parameter berubah). Nama sumber tetap `MarkdownTableRow`, jadi pemanggil Kotlin tetap resolve.
- **Peringatan metodologi:** probe simbol berbasis tebakan nama file sempat melaporkan 9 simbol `GONE` (`LocalBulletListHandler`, `listDepth`, `MarkdownTableHeader`, …). Semuanya **false negative** — dump anggota langsung membuktikan simbol itu ada. Jangan pakai output probe itu sebagai vonis.

### 3.4 `com.eygraber:sqldelight-androidx-driver-android 0.0.17 → 0.2.2` — **top-level BREAKING-tapi-tak-berdampak, ditahan**
- Top-level: 26 → 30; 1 terhapus (`TransactionsThreadLocal` — `internal`, nol call-site), 5 ditambah.
- `AndroidxSqliteDriver`: 35 → 23 anggota, **17 terhapus**, 5 ditambah. Yang terhapus dan publik:
  - `setForeignKeyConstraintsEnabled (Z)V`
  - `setJournalMode (Lcom/eygraber/sqldelight/androidx/driver/SqliteJournalMode;)V`
  - `setSync (Lcom/eygraber/sqldelight/androidx/driver/SqliteSync;)V`
  - sisanya 14 sintetis
- Ditambah: `access$getExecutingDriverHolder`, `dispatch (Lkotlin/jvm/functions/Function1;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;`, dua lambda delegasi; `executingDriverHolder_delegate$lambda$0` kini menerima `[Lcom/eygraber/sqldelight/androidx/driver/AndroidxSqliteAfterVersion;`.
- **Grep repo-wide: nol call-site** untuk `setJournalMode`, `setSync`, `setForeignKeyConstraintsEnabled`. Konstruksi driver di `AppModule.kt:92-127` memakai named args (`connectionFactory`, `databaseType`, `schema`, `configuration`) sehingga default Kotlin menutup sisanya.
- `AndroidxSqliteConfiguration` **identik byte-per-byte** antar versi (12 anggota, tiga deskriptor `<init>` sama) → konstruksi di `AppModule.kt` aman.
- Penilaian: source-compatible untuk pemakaian di repo ini; ditahan karena gate kompilasi tidak tersedia. Bump ini paling aman kedua setelah voyager.

### 3.5 `io.github.pdvrieze.xmlutil:core-android / :serialization 0.91.3 → 1.0.2` — **UNVERIFIED-BY-ARTIFACT, ditahan**
- `core-android`: kelas top-level 11 → 5. Terhapus: `AndroidXmlWriter`, `AndroidXmlWriter$Companion`, `impl/BetterXmlSerializer`, `impl/BetterXmlSerializer$WhenMappings`, `impl/BetterXmlSerializerKt`, `impl/WriteState`. Bertahan: `AndroidStreamingFactory`, `AndroidStreamingFactory$Companion`, `AndroidXmlReader`, `AndroidXmlReader$Companion`, `AndroidXmlReader$WhenMappings`.
- Artefak root `io.github.pdvrieze.xmlutil:core` **0 entri `.class`** di kedua versi (wrapper metadata KMP murni; 130.561 B / 162.699 B).
- `serialization-android` 1.0.2: `.module` hanya mengekspos varian `androidRuntimeElements` dengan **daftar `files` kosong** → tidak ada jar berkelas yang bisa diunduh di koordinat itu. Unduhan `.jar` menghasilkan halaman error 554 byte.
- Empat import in-tree (`nl.adaptivity.xmlutil.XmlDeclMode`, `core.XmlVersion`, **`core.impl.multiplatform.name`** — paket `impl` internal, `serialization.XML`) tetap **belum terverifikasi**. Lompatan 0.9 → 1.0 pada paket `impl` adalah risiko tinggi.
- Vonis: **tidak bisa dibuktikan aman dengan artefak yang tersedia.** Ditahan. Bila ingin dinaikkan: satu baris katalog + kompilasi CI, lalu perbaiki 4 import.

---

## 4. Tabel bump lengkap (31 entri katalog)

Semua nilai diverifikasi terhadap indeks resmi (`repo1.maven.org`, `dl.google.com/dl/android/maven2`, `plugins.gradle.org`). Tidak ada versi yang dikarang.

### 4.1 `gradle/libs.versions.toml` (29)

| Alias | Lama | Baru |
|---|---|---|
| aboutLibraries | 15.0.3 | **15.3.0** |
| android-gradle (AGP) | 9.4.1 | **9.5.3** |
| androidx-annotation | 1.10.0 | **1.11.0** |
| androidx-appCompat | 1.7.1 | **1.8.0** |
| androidx-biometric (ktx) | 1.2.0-alpha05 | **1.4.0-alpha02** |
| androidx-core | 1.17.0 | **1.19.1** |
| androidx-glance | 1.1.1 | **1.2.0** |
| androidx-lifecycle | 2.10.0 | **2.11.1** |
| androidx-paging | 3.4.1 | **3.5.3** |
| androidx-palette | 1.0.0 | **1.1.0** |
| androidx-sqlite | 2.6.2 | **2.7.1** |
| androidx-webkit | 1.16.0 | **1.18.0** |
| androidx-work | 2.11.2 | **2.12.0** |
| archive | 1.1.6 | **1.1.7** |
| coil | 3.5.0 | **3.7.0** |
| composeColorPicker | 1.2.0 | **1.3.0** |
| composeRichEditor | 1.0.0-rc13 | **1.2.1** |
| conscrypt | 2.5.3 | **2.10.0** |
| haze | 1.7.2 | **1.7.3** |
| jsoup | 1.23.2 | **1.24.1** |
| kotlin-gradle (Kotlin) | 2.4.20 | **2.5.0** |
| kotlinx-serialization | 1.11.0 | **1.13.0** |
| mockk | 1.14.11 | **1.14.13** |
| moko-resources | 0.26.4 | **0.27.1** |
| okhttp | 5.3.2 | **5.5.1** |
| okio | 3.17.0 | **3.18.2** |
| spotless | 8.8.0 | **8.12.0** |
| sqldelight | 2.3.2 | **2.4.1** |
| tapmoc | 0.4.0 | **0.5.0** |

Entri `kotlin-gradle`-dependent (compose compiler plugin, ksp-style plugin, dsL) otomatis mengikuti Kotlin 2.5.0.

### 4.2 `gradle/sy.versions.toml` (2)

| Alias | Lama | Baru | Catatan |
|---|---|---|---|
| sqlcipher | 4.19.1 | **4.21.0** | `net.zetetic:sqlcipher-android` |
| google-api-services-drive | v3-rev20261106-2.9.2 | **v3-rev20261206-2.9.3** | `<release>` terbaru di Central |

### 4.3 Gradle wrapper + Rust

| Item | Lama | Baru | Verifikasi |
|---|---|---|---|
| `gradle-wrapper.properties` | 9.8.2 | **9.9.4** | `https://services.gradle.org/versions/current` → `{"version":"9.9.4","current":true}` |
| `cc` | 1.13.0 | **1.14.0** | `Cargo.lock` |
| `find-msvc-tools` | 0.1.17 | **0.1.18** | `Cargo.lock` |
| `moxcms` | 0.8.1 | **0.8.2** | `Cargo.lock` |
| `pxfm` | 0.1.30 | **0.2.1** | `Cargo.lock` |

`gradle/mihon.versions.toml` **tidak diubah**: SDK/NDK/Java sudah termutakhir (min 26, compile 37.2, target 36, NDK 29.0.14206865, Java 17).

### 4.4 Status audit menyeluruh (120 entri katalog)

```
CURRENT             87
UPGRADE             10   (5 bump mayor yang ditahan, §3)
BOM_MANAGED         11   (dikendalikan androidx-compose-bom 2026.12.00 — versi eksplisit akan salah)
AHEAD_OF_REGISTRY    2
UNVERIFIED          10   (semua pin JitPack; diverifikasi manual, lihat §4.5)
```

Dua `AHEAD_OF_REGISTRY` adalah artefak keterbatasan indeks, bukan pin yang salah:
- `androidx.biometric:biometric-ktx 1.4.0-alpha02` — `maven-metadata.xml` Google Maven live memang memuat `1.4.0-alpha02` sebagai versi terakhir; indeks skrip audit tertinggal satu rilis.
- `com.github.ben-manes:gradle-versions-plugin 0.54.0` — pin lebih baru dari indeks plugin portal; dipertahankan.

### 4.5 Sepuluh pin JitPack/git — diverifikasi manual

| Koordinat | Pin | Status |
|---|---|---|
| `com.github.mihonapp:image-decoder` | `e03b81e18a` | **= HEAD upstream** |
| `com.github.mihonapp:injekt` | `91edab2317` | **= HEAD upstream** |
| `com.github.zhanghai.quickjs-java:quickjs-android` | `547f5b1597` | **= HEAD upstream** |
| `com.github.tachiyomiorg:subsampling-scale-image-view` | `66e0db195d` | **= HEAD upstream** |
| `com.github.komikku-app:UniFile` | `084a54140a` | **= HEAD upstream** |
| `com.github.tachiyomiorg:DirectionalViewPager` | `1.0.0` | tag terbaru (satu-satunya) |
| `com.github.gpanther:java-nat-sort` | `natural-comparator-1.1` | tag terbaru |
| `com.github.a914-gowtham:compose-ratingbar` | `1.3.12` | tag ada & terbaru |
| `com.github.chrisbanes:PhotoView` | `2.3.0` | tag ada & terbaru |
| `com.google.apis:google-api-services-drive` | lihat §4.2 | dinaikkan |

Metode: JitPack API (`jitpack.io/api/builds/<group>/<artifact>` → status build per versi) + GitHub API (HEAD default branch, daftar tag). Lima pin SHA **persis di HEAD**, jadi tidak ada versi lebih baru yang eksis.

---

## 5. Verifikasi: apa yang dijalankan, apa yang didelegasikan

### Dijalankan lokal (bukti ada)
```bash
cd rust-core && export PATH="$HOME/.cargo/bin:$PATH"
cargo test --quiet                       # 28 passed; 0 failed; 0 ignored  (2.45s)
cargo clippy --all-targets -- -D warnings # exit 0, tanpa output
```
```bash
python3 -c "tomllib.load(...)"           # ketiga katalog parse OK
```
- Audit versi: 120 entri, hasil di §4.4.
- Diff artefak: `topdiff` (kelas) + `memdiff` (anggota) untuk 5 kandidat mayor.
- Grep ABI: nol sisa referensi 32-bit/universal.

### Didelegasikan ke CI (tidak bisa lokal)
Sandbox ini **tidak punya JDK maupun Android SDK**, jadi `./gradlew`, `spotlessCheck`, `compileDebugKotlin`, `assemblePreview`, dan `testDebugUnitTest` tidak dijalankan di sini. Sesuai `AGENTS.md`, gate itu wajib lulus di CI:

```bash
./gradlew spotlessCheck
./gradlew :app:compileDebugKotlin
./gradlew testDebugUnitTest
./gradlew assemblePreview -Pinclude-telemetry -Penable-updater
```

Kompilasi Kotlin adalah **satu-satunya** gate yang bisa menangkap perubahan yang tidak terlihat di diff JVM: modifier `suspend`, default argument, `inline`/`reified`, dan `@Composable`. Diff deskriptor JVM tidak menangkapnya — itu sebabnya kelima bump mayor ditahan, bukan dipaksa.

---

## 6. Ledger penghapusan

### 6.1 Yang sudah dihapus di branch lain (bukan wilayah ini)

`perf-100x-prune` @ `5c8f8c87` + `3b43e95f`: **194 file, 2 insertions(+), 21.932 deletions(−)**

| Tipe | File | Baris terhapus |
|---|---|---|
| `xml` | 183 | 21.646 |
| `md` | 3 | 217 |
| `json` | 2 | 57 |
| `kts` | 5 | 10 |
| `toml` | 1 | 4 |

Rincian isi commit:
- `flagkit`: **169 dari 254** XML bendera negara tidak terjangkau dari `GetExtensionLanguages.getLanguageIconID` (85 dipertahankan) → 21.324 baris.
- `app/src/main/res`: 4 `anim`, 8 `drawable`, 2 `layout` tanpa satu pun referensi snake/Pascal/camel → 322 baris.
- Dependensi mati: `androidx.navigationEvent`, `composeMaterialMotion`, `androidx.compose.animation:animation-graphics` (dari `presentation-core`), `libs.material` (dari `presentation-widget`), `libs.archive` (`core`/`common`), `projects.core.common` (`flagkit`). Satu dikembalikan di `3b43e95f`: `material-motion-compose-core`.
- Dokumen mati: `IMPROVE100X.md`, `REVAMP.md`, `receipt*.json`; referensi usang di `AGENTS.md` diperbaiki.

**Kejujuran angka:** 21.932 baris itu **≈6,0%** dari 365.923 baris terlacak di `master` (197.441 di antaranya Kotlin di 1.421 file). **Nol baris `.kt` terhapus** oleh prune. Target "hapus setengah codebase" belum tercapai; yang sudah terbukti adalah pembersihan aset tak-terjangkau + dependensi mati. Klaim "setengah" butuh penghapusan kode Kotlin/Rust berskala besar yang belum dilakukan siapa pun di swarm ini.

### 6.2 Kandidat hapus dari wilayah `deps` (siap dieksekusi, 1 baris masing-masing)

| # | Kandidat | Bukti | Dampak |
|---|---|---|---|
| 1 | `android-desugar = "2.1.5"` + entri library-nya | Nol referensi `libs.android.desugar`, nol `coreLibraryDesugaring` / `isCoreLibraryDesugaringEnabled` di seluruh `*.kts`. Diverifikasi: dari 112 alias `libs`, **hanya alias ini** yang tidak dipakai langsung maupun lewat bundle | 2 baris katalog mati |
| 2 | `TransactionsThreadLocal` (dari bump sqldelight-androidx-driver) | `internal`, nol call-site | hilang otomatis bila §3.4 dinaikkan |
| 3 | Blok `.deps-tools/` | scratch verifikasi, sudah masuk `.gitignore` | tidak masuk repo |

Kandidat lain yang **tidak** saya hapus karena butuh keputusan pemilik kode: `telemetry/` dan `macrobenchmark/` (masih dirujuk `AGENTS.md` dan flag `-Pinclude-telemetry`), `mlkit-textRecognition*` (dipakai jalur OCR — 4 alias, bukan wilayah build).

---

## 7. Invariant yang saya pegang (dan buktinya)

1. **Tidak ada kode `.kt`/`.rs` yang diubah di wilayah ini.** `git diff master --name-only` hanya menyentuh `gradle/**`, `**/build.gradle.kts`, `.github/workflows/**`, `rust-core/Cargo.*`.
2. **ABI ekstensi tidak berubah.** `source-api` tidak disentuh; RxJava 1 tetap ada; tidak ada bump yang mengubah koordinat `source-api`.
3. **Setiap versi punya sumber.** 120/120 entri punya baris audit; 10 pin JitPack diverifikasi manual ke JitPack API + GitHub API; nol versi karangan.
4. **BOM tidak dilawan.** 11 entri `BOM_MANAGED` sengaja tanpa versi eksplisit — menulis versi di sana justru merusak `androidx-compose-bom 2026.12.00`.
5. **Versi stabil dipilih bila ada.** Satu-satunya pin prasekolah yang dipertahankan adalah `androidx-biometric-ktx`, karena jalur `-ktx` memang tidak punya rilis stabil.
6. **Tidak ada `git push`.** Commit lokal saja, sesuai aturan swarm.

---

## 8. Risiko & hal yang harus dicek di CI

| Risiko | Kemungkinan | Mitigasi |
|---|---|---|
| AGP 9.5.3 / Kotlin 2.5.0 / Gradle 9.9.4 tidak saling cocok | rendah | ketiganya rilis di jalur yang sama; `distributionUrl` 9.9.4 = `current` di services.gradle.org. CI `build_pull_request.yml` akan langsung membuktikan |
| `conscrypt 2.5.3 → 2.10.0` mengubah perilaku TLS | sedang | tidak ada API yang dipanggil langsung (hanya provider); uji koneksi sumber di CI |
| `okhttp 5.3.2 → 5.5.1` mengubah perilaku DoH/DNS | sedang | OkHttp 5.x masih dalam satu jalur mayor; pantau `core/common` network |
| `kotlinx-serialization 1.11 → 1.13` mengubah ABI plugin | rendah-sedang | versi plugin mengikuti Kotlin 2.5.0 |
| `sqlcipher 4.19.1 → 4.21.0` mengubah format DB | rendah | SQLCipher menjaga kompatibilitas mundur; uji buka DB lama di CI |
| `spotless 8.8.0 → 8.12.0` memformat ulang file lama | **sedang-tinggi** | `spotlessCheck` bisa gagal karena aturan baru. Bila gagal: `./gradlew spotlessApply` lalu commit hasil format |
| 5 bump mayor tertinggal | pasti | §3: satu baris katalog + kompilasi; haze butuh porting `MangaScreen.kt` |

---

## 9. Catatan untuk integrator (merge)

1. **`gradle/libs.versions.toml` disentuh dua branch.** Saya mengubah baris 8 (`androidx-biometric`) dan 37 (`haze`); `perf-100x-prune` menghapus baris 16, 30, 84, 150 (`navigationEvent`, `composeMaterialMotion`, `animationGraphics`, `material`) dan mengembalikan `composeMaterialMotion` di `3b43e95f`. Hunk tidak bertumpuk (jarak ≥7 baris), jadi merge teks seharusnya bersih — **tetap verifikasi** dengan `git merge --no-commit` lalu parse ulang TOML.
2. **`app/build.gradle.kts` juga disentuh prune** (drop dependensi mati). Perubahan saya di file itu hanya `abiFilters` (baris 40) dan blok `splits.abi` (baris 98-105); prune menyentuh blok `dependencies`. Konflik tidak diharapkan.
3. **Urutan merge yang disarankan:** prune → deps → rust → data → reader. Setelah semua masuk, jalankan gate CI penuh sekali.
4. **Bila ingin menutup 5 bump mayor:** mulai dari voyager (§3.2, bukti paling kuat aman), lalu sqldelight-androidx-driver (§3.4), lalu markdown (§3.3), lalu haze (butuh kode), terakhir xmlutil (butuh 4 import + verifikasi).

---

## 10. Reproduksi

```bash
# audit versi terhadap indeks resmi
python3 .deps-tools/verify_versions.py > .deps-tools/audit2.tsv

# diff kelas top-level antar dua versi artefak
python3 .deps-tools/topdiff.py dev.chrisbanes.haze haze-android 1.7.2 2.2.0

# diff anggota satu kelas
python3 .deps-tools/memdiff.py com.eygraber sqldelight-androidx-driver-android 0.0.17 0.2.2 \
  internal/class/com/eygraber/sqldelight/androidx/driver/AndroidxSqliteDriver

# gate Rust
cd rust-core && export PATH="$HOME/.cargo/bin:$PATH" && cargo test --quiet && cargo clippy --all-targets -- -D warnings

# gate CI (butuh JDK 21 + Android SDK)
./gradlew spotlessCheck && ./gradlew :app:compileDebugKotlin && ./gradlew testDebugUnitTest
```

---

**Status akhir wilayah `deps`:** selesai. 31 entri katalog + Gradle wrapper + 4 crate di versi terbaru yang bisa dibuktikan; arm64-v8a-only konsisten di build, Rust, dan 6 workflow; 5 bump mayor ditahan dengan bukti tingkat kelas dan tingkat anggota; pohon kerja bersih; sisa verifikasi adalah gate CI yang secara fisik tidak bisa dijalankan di sandbox ini.
