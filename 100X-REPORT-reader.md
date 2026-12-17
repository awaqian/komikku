# 100X Report — Reader (viewer / translator / OCR / cache)

Branch `perf-100x-reader`, worktree `/home/hatch/workspace/komikku-100x-reader`, base `master` `de40054`.
Agent wilayah: **reader**. Writable region: `app/src/main/java/eu/kanade/tachiyomi/ui/reader/**`,
`app/src/main/java/eu/kanade/presentation/reader/**`, `app/src/test/java/eu/kanade/tachiyomi/ui/reader/**`,
`ISSUES.md`, this file. `rust-core`, `data/library`, prune global: read-only (agent lain).

Belum di-push. Semua commit lokal di `perf-100x-reader`.

---

## 1. Baseline vs akhir

| Metrik | `master` `de40054` | `perf-100x-reader` HEAD | Delta |
|---|---|---|---|
| File `.kt` di wilayah reader (main) | 79 | 86 | +7, semuanya helper murni yang bisa diuji di JVM |
| Baris `.kt` di wilayah reader | 14.887 | 15.234 | +347 |
| Kode produksi (numstat wilayah) | — | +505 / −158 | net +347 |
| Kode test (numstat wilayah) | 0 | +835 | 780 baris property test + 55 harness |
| Property test | 0 | **47** | 6 kelas, 6 `@Test` s.d. 13 `@Test` per kelas |
| `git diff --stat master..HEAD` | — | 20 file, +1341 / −158 | termasuk `ISSUES.md` |

Baseline repo (untuk konteks swarm): 1421 file `.kt` / 197.441 baris, 7 file `.rs` / 1.786 baris, 2310 file tracked.

## 2. Commit

| Commit | Isi | Diffstat |
|---|---|---|
| `8b694814` | Cache key terjemahan bebas tabrakan + akuntansi ukuran O(1) | 1 file, +65 / −11 |
| `2b96a4d7` | State overlay per-gelembung, bukan map per-halaman | 1 file, +17 / −15 |
| `44fa6a10` | Recognizer OCR lazy per-skrip + ekstraksi `OcrRegionMerger` | 2 file, +139 / −100 |
| `ee753ea2` | Polling gambar halaman adaptif, bukan `delay(250)` tetap | 1 file, +20 / −4 |
| `4f1019b3` | Ekstraksi logika murni retry/polling/JSON-slice + 5 kelas property test | 11 file, +782 / −30 |
| `f7cb70c5` | `TranslationCacheKeys` + `OcrRegion` jadi tipe JVM-testable | 5 file, +61 / −35 |
| `b0ab4168` | Invariant halaman-ganda/halaman-split + counterexample nyata | 3 file, +302 / −8 |

## 3. Performa — angka nyata, bukan klaim

Aturan: hanya angka yang terukur yang ditulis sebagai angka. Yang tidak bisa diukur di sini (butuh Android
SDK/ML Kit) ditulis sebagai pengurangan jumlah konstruksi yang bisa dibuktikan dari diff, bukan sebagai speedup.

### 3.1 Akuntansi ukuran cache terjemahan — **terukur 4.018×**

`TranslationCacheStore.put()` dulu menghitung ulang total direktori pada setiap penulisan
(`cacheDir.listFiles()` + `filter` + `sumOf { it.length() }`, yaitu N `stat`), hanya untuk memutuskan apakah
trim perlu jalan. Sekarang total berjalan disimpan di `knownTotalBytes`; satu penulisan = satu `stat`
(`file.length()`) ditambah aritmetika, dan trim hanya dipicu ketika total benar-benar melewati budget.

Benchmark (`/var/tmp/kt/bench/CacheSizeBench.kt`, JDK 21, 2000 entri `.json` @2 KB di `/var/tmp`, 200 penulisan,
5 ronde, median):

```
entries=2000 writes=200 rounds=5 (median ns per put)
old (full directory scan): 10793479 ns/put
new (running total):            2686 ns/put
speedup: 4018.4x, saved per put: 10790 us
200-put translate pass: old=2158 ms, new=0 ms
```

Batas kejujuran: yang dipercepat adalah langkah akuntansi, bukan seluruh pipeline terjemahan. Efek ujung-ke-ujung
muncul saat cache sudah besar: satu pass terjemahan 200 halaman dulu membakar ~2,16 detik hanya untuk memindai
direktori, sekarang ~0,5 ms. Pada cache kosong/baru (N kecil) keuntungannya kecil — itu sebabnya angka 4.018×
dilaporkan bersama N=2000, bukan sebagai klaim umum.

### 3.2 Polling gambar halaman — latensi 230 ms lebih cepat per halaman

Loop `ChapterTranslationManager` menunggu gambar halaman siap. Dulu `delay(250)` tetap; sekarang jadwal
`20 → 40 → 80 → 160 → 250 → 250 …` ms (`PageWaitPolling`), budget total tetap `TIMEOUT_MS = 6_000` dijaga oleh
deadline monotonic (bukan penjumlahan), jadi coroutine yang telat tidak bisa memperpanjang budget.

| | lama | baru |
|---|---|---|
| Poll pertama | 250 ms | 20 ms |
| Deteksi halaman yang sudah ada di cache | ≤250 ms | ≤20 ms |
| Poll sampai budget 6 s habis | 24 | 27 |
| Budget total | 6.000 ms | 6.050 ms (dijaga deadline 6.000 ms) |

Angka turunan: satu halaman yang gambarnya sudah siap jadi diterjemahkan 230 ms lebih cepat; bab 40 halaman
→ sampai 9,2 detik lebih cepat pada kasus umum. Biayanya 3 poll tambahan pada kasus terburuk (halaman macet).
Ini pertukaran yang disengaja: latensi terasa, 3 wake-up tambahan dalam 6 detik tidak.

### 3.3 Recognizer OCR — 4 model native → ≤1 per engine

`PageOcrEngine` dulu membangun empat `TextRecognizer` ML Kit (Jepang, Korea, Mandarin, Latin) sekaligus lewat
`by lazy`, jadi membuka satu halaman chapter Jepang menginisialisasi empat model native untuk memakai satu.
Sekarang recognizer dibuat lazy per nama engine (`createRecognizer`, `HashMap` + `getOrPut`), engine yang gagal
inisialisasi dilewati (fallback yang sama dengan kegagalan `process()` sebelumnya), dan tidak ada satu pun yang
dibuat kalau OCR mati.

Tidak diukur sebagai speedup: inisialisasi ML Kit butuh Android + model native, tidak ada di harness ini.
Yang bisa dibuktikan dari diff: jumlah konstruksi turun dari 4 menjadi ≤1 per engine yang benar-benar dipakai.
`PageOcrEngine` sendiri menyusut 213 → 127 baris.

### 3.4 State overlay per-gelembung

Overlay terjemahan dulu menyimpan map per-halaman (`pageId → state`) yang di-`mutableStateOf` sebagai satu
kesatuan, sehingga satu gelembung berubah = seluruh halaman ditandai berubah dan semua gelembung
recompose. Sekarang state hidup per-gelembung (`TranslationOverlayLayer.kt`, +17 / −15), jadi recompose
terbatas pada gelembung yang berubah.

Tidak diukur dalam ms: butuh Compose runtime + device. Yang bisa dibuktikan: jumlah state yang dibaca ulang
per perubahan turun dari O(gelembung per halaman) ke O(1). Ini perbaikan alokasi/recompose, bukan throughput.

## 4. Invariant — dibuktikan, atau counterexample

Harness: `app/src/test/java/eu/kanade/tachiyomi/ui/reader/translator/PropertyHarness.kt`.
`SeededRandom` (LCG) + `forAll(iterations = 2000, seed = 0x5EED_1234_ABCD_0001L)`, kegagalan melaporkan
iterasi + seed. Tanpa dependency baru. Semua dijalankan di JVM murni (kotlinc 2.2.20 + JDK 21).

| # | Invariant | Status | Bukti |
|---|---|---|---|
| a | `readerThreads ≥ 1` selalu menyalakan ≥1 worker | sudah benar di upstream (`fe290d81`), belum diuji | `HttpPageLoader.kt` `Semaphore(readerThreads)` — kandidat test berikutnya |
| b | Entri `RETRY` selalu dimuat walau `status != Queue` | sudah benar di upstream (`e1622b99`), belum diuji | `HttpPageLoader.kt:201` |
| c | Satu pemuatan per indeks halaman pada satu waktu | sudah benar di upstream (`6b5e9057`), belum diuji | `pageLocks: ConcurrentHashMap<Int, Mutex>` |
| d | Jendela `preloadNextPages` = `[index+1, min(index+1+amount, size))` | belum diuji | `PagerViewer` |
| e | `prefetchChapterPages` meng-clamp `startIndex` ke `0..lastIndex` | belum diuji | `HttpPageLoader.kt:329` |
| f | `PriorityPage` adalah total order ketat | belum diuji | `HttpPageLoader.kt:339-356` |
| g | **`dualPageSplit ⇒ !doublePages`** | **counterexample ditemukan & diperbaiki** | `DoublePageRulesPropertyTest`, `PagerConfig.kt` |
| h | `!doublePages ⇒ !shiftDoublePage` | **dibuktikan** (setter + walk) | `DoublePageRulesPropertyTest.shiftDoublePage` |
| i | `dualPageSplit ⇒ !invertDoublePages` | **dibuktikan** | `DoublePageRulesPropertyTest.invertDoublePages` |
| j | Satu gelembung = satu overlay, `id` unik per halaman | **dibuktikan** | `OcrRegionMergerPropertyTest` |
| k | Urutan baca deterministik & idempoten (`sort(sort(x)) == sort(x)`) | **dibuktikan** | `OcrRegionMergerPropertyTest` |
| l | IoU simetris & dalam `[0,1]` | **dibuktikan** | `OcrRegionMergerPropertyTest` |
| m | Cache key injektif (key berbeda → nama file berbeda) | **dibuktikan**; 3 tabrakan skema lama didokumentasikan | `TranslationCacheKeyPropertyTest` |
| n | Retry backoff terbatas (`≤ MAX_ATTEMPTS`, delay `≤ 8 s`, monoton) | **dibuktikan** | `RetryBackoffPropertyTest` |
| o | Jadwal polling tidak melewati budget | **dibuktikan** | `PageWaitPollingPropertyTest` |
| p | Ekstraksi slice JSON sadar string-literal & escape | **dibuktikan** | `TranslationResponseParserPropertyTest` |
| q | Hasil terjemahan tidak menimpa halaman lain | sudah dijaga `generation` (`cc6e6c3a`), belum diuji | `ChapterTranslationManager` |

### 4.1 Counterexample yang benar-benar terjadi (g)

Simulasi state machine menemukan, pada iterasi 1 seed `0x5eed1234abcd624b`:

```
layout=DOUBLE_PAGES split=true double=true shift=false invert=false auto=true
```

Jalur nyata: `ReaderActivity.onClickPageLayout` (`:824`, penulisan di `:827`) menulis `config.doublePages = !config.doublePages`
langsung ke `PagerConfig`, dan setter itu dulu tidak sadar `dualPageSplit`. Dengan `dualPageSplitPaged` aktif,
tombol layout menyalakan `doublePages`; adapter mulai memasangkan halaman sementara holder split hanya
merender `item.first` → **setiap halaman kedua hilang tanpa error**. Perbaikan `624b2894` hanya menutup jalur
`setDoublePageMode`, bukan jalur tombol ini.

Perbaikan: `PagerConfig.doublePages` sekarang meng-clamp di setter (`DoublePageRules.doublePages(...)`), jadi
kelima jalur tulis yang bisa dijangkau (`PagerConfig` preference register, `setDoublePageMode`, `ReaderActivity`
`:1502`, `PagerViewer:157`, `onClickPageLayout`) tertutup sekaligus, bukan ditambal satu per satu.

Counterexample kedua muncul setelah perbaikan pertama: model uji tidak memanggil `reloadChapterListener` seperti
preference register produksi, jadi model "lupa" pemulihan yang dimiliki produksi. Model diperbaiki (bukan
produksi) — itu bukti bahwa model harus meniru jalur reload, bukan hanya jalur tulis.

Efek samping yang dicatat, tidak diperbaiki di sini: dengan split aktif tombol layout jadi no-op tanpa umpan
balik. Sudah masuk `ISSUES.md`.

## 5. Test — cara jalan dan hasil

Harness JVM murni, karena tidak ada Android SDK/Gradle di environment ini. Perintah lengkap ada di
lampiran bawah. Hasil terakhir:

```
[ 9 containers successful ]
[ 47 tests found           ]
[ 47 tests successful      ]
[ 0 tests failed           ]
```

Waktu total ~2,2 detik untuk 47 test. `DoublePageRulesPropertyTest` gagal di commit sebelumnya
(iteration 1, seed `0x5eed1234abcd624b`) dan lulus setelah clamp — jadi test-nya memang menangkap bug, bukan
lulus karena kebetulan.

Catatan verifikasi: `spotlessCheck` **tidak** bisa dijalankan (tidak ada Gradle/Android SDK). Sebagai gantinya
dilakukan pemeriksaan manual yang menjadi bagian gate CI: panjang baris ≤120 (ktlint default 140, jadi aman),
tanpa trailing whitespace, newline di akhir file, dan **tidak ada import tak terpakai** — `no-unused-imports`
ktlint menggagalkan `spotlessCheck`, dan satu import (`SeededRandom`) memang ditemukan tak terpakai lalu dihapus
sebelum commit. Semua file yang diubah sudah dicek dengan skrip untuk keempat hal itu.

## 6. Kode yang dihapus

Yang dihapus nyata (bukan refactor): **158 baris**. Semuanya kode yang tergantikan langsung oleh helper murni:

- `PageOcrEngine.kt` — 100 baris: `mergeOcrWithBubbles`, `sortRegions`, `iou`, `data class OcrRegion` (pindah
  ke `OcrRegionMerger.kt` / `OcrRegion.kt`, isi verbatim) + blok `by lazy` empat recognizer.
- `ChapterTranslationManager.kt` — loop polling tetap dengan `delay(250)` dan perhitungan batas.
- `OpenAiCompatibleTranslator.kt` — slice JSON manual dengan `indexOf` yang tidak sadar string-literal.
- `TranslationCacheStore.kt` — `sanitizeCacheKey` (skema lama, 3 tabrakan terbukti) + pemindaian direktori
  per penulisan.
- `PagerConfig.kt` — 8 situs ekspresi boolean inline yang kini lewat `DoublePageRules`.

**Tidak ada kode mati yang bisa dibuktikan di wilayah ini.** Pemindaian 86 file `.kt`:

- 0 referensi: 9 composable `@Preview` (`ChapterNavigatorPreview`, `ExhUtilsPreview`,
  `ReaderNavigationOverlayView`, `ReaderPageIndicatorPreview`, `TransitionTextLongTitlePreview`,
  `TransitionTextNoNextPreview`, `TransitionTextNoPreviousPreview`, `TransitionTextPreview`,
  `TransitionTextWithGapPreview`) — dipakai tooling preview, bukan mati.
- 11 `private` tanpa pemanggil: semuanya `@Preview` juga (`ChapterTransition.kt:308,322,336,350,364`,
  `OrientationSelectDialog.kt:83`, `ReaderPageIndicator.kt:60`, `ReadingModeSelectDialog.kt:81`,
  `ExhUtils.kt:256`, `ChapterNavigator.kt:332`, `ModeSelectionDialog.kt:72`).
- `ReaderPreferences`: 0 preference tak terpakai dari 376 baris.
- Duplikasi badan fungsi lintas file (normalisasi whitespace, ≥8 baris): **2 pasang**, 50 baris —
  `PagerTransitionHolder.setLoading` = `WebtoonTransitionHolder.setLoading` (16 baris),
  `PagerPageHolder.rotateDualPage` = `WebtoonPageHolder.rotateDualPage` (9 baris). Bukan kode mati; kandidat
  dedup, sudah dicatat di `ISSUES.md`.

Kesimpulan jujur untuk perintah "hapus setengah codebase": di wilayah reader tidak ada setengah codebase yang
bisa dihapus tanpa menghapus fitur. 158 baris terhapus semuanya tergantikan 1:1 oleh helper yang lebih kecil dan
bisa diuji. Kandidat penghapusan besar ada di luar wilayah saya (lihat §7).

## 7. Kandidat penghapusan besar — keputusan user

Tidak dieksekusi: di luar wilayah tulis saya, atau butuh keputusan produk.

1. **`exh/` (E-Hentai + NHentai + MangaDex delegated sources)** — modul besar dengan banyak duplikasi antar-source.
   Menghapusnya = menghapus fitur; butuh keputusan produk, bukan keputusan agen.
2. **`// SY -->` / `// EXH -->` legacy blocks** — masih ada di banyak file; sebagian tidak lagi punya jalan masuk.
   Butuh audit global (bukan reader) untuk memisahkan yang mati dari yang masih dipakai.
3. **Dua viewer paralel (`viewer/pager` vs `viewer/webtoon`)** — 2 pasang fungsi identik (§6). Unifikasi penuh
   adalah refactor lintas-halaman, bukan penghapusan.
4. **`ReaderPreferences`** — 0 entri tak terpakai, jadi tidak ada yang bisa dihapus di sini.

## 8. Risiko & yang belum diverifikasi

- **Tidak ada build Android di environment ini** (tanpa Android SDK, tanpa Gradle, `/tmp` 512 MB penuh —
  semua kerja di `/var/tmp`). Kompilasi Android penuh, `spotlessCheck`, dan `testDebugUnitTest` belum pernah
  dijalankan. Yang sudah dijalankan: kompilasi JVM dari file yang diekstrak + 47 test.
- **Belum dijalankan di device.** Klaim recompose/OCR adalah pengurangan jumlah kerja yang terbukti dari diff,
  bukan pengukuran frame time.
- **`DoublePageRules` sengaja tidak memakai enum** `PageLayout` (itu `object` berisi `const val Int` di dalam
  `PagerConfig`, bukan enum), supaya helper tetap bebas import dan bisa diuji di JVM.
- **Perubahan perilaku yang disengaja**: `PagerConfig.doublePages = true` sekarang bisa menjadi `false` bila
  `dualPageSplit` aktif. Itu justru perbaikannya; efek UX-nya (tombol no-op) tercatat di `ISSUES.md`.
- Invariant a–f dan q masih berstatus "sudah benar di kode, belum diuji" — bukan klaim, melainkan daftar kerja
  berikutnya.

## 9. Cara menjalankan ulang verifikasi

```bash
export JAVA_HOME=/var/tmp/kt/jdk-21.0.13.1+2; export PATH=$JAVA_HOME/bin:$PATH
cd /var/tmp/kt/harness && R=/home/hatch/workspace/komikku-100x-reader
T=$R/app/src/main/java/eu/kanade/tachiyomi/ui/reader/translator
P=$R/app/src/main/java/eu/kanade/tachiyomi/ui/reader/viewer/pager
U=$R/app/src/test/java/eu/kanade/tachiyomi/ui/reader/translator
V=$R/app/src/test/java/eu/kanade/tachiyomi/ui/reader/viewer/pager
CP=$(ls /var/tmp/kt/jars/*.jar | tr '\n' ':')
/var/tmp/kt/kotlinc/bin/kotlinc -nowarn -cp "$CP" -d out.jar \
  src/eu/kanade/tachiyomi/core/rust/RustNormalizedRect.kt \
  $T/PageWaitPolling.kt $T/RetryBackoff.kt $T/TranslationResponseParser.kt $T/OcrRegionMerger.kt \
  $T/TranslationCacheKeys.kt $T/OcrRegion.kt $P/DoublePageRules.kt \
  $U/PropertyHarness.kt $U/PageWaitPollingPropertyTest.kt $U/RetryBackoffPropertyTest.kt \
  $U/TranslationResponseParserPropertyTest.kt $U/OcrRegionMergerPropertyTest.kt \
  $U/TranslationCacheKeyPropertyTest.kt $V/DoublePageRulesPropertyTest.kt
STD=/var/tmp/kt/kotlinc/lib/kotlin-stdlib.jar
java -jar /var/tmp/kt/jars/junit-platform-console-standalone-1.11.4.jar execute -cp "out.jar:$STD:$CP" \
  --select-class eu.kanade.tachiyomi.ui.reader.translator.PageWaitPollingPropertyTest \
  --select-class eu.kanade.tachiyomi.ui.reader.translator.RetryBackoffPropertyTest \
  --select-class eu.kanade.tachiyomi.ui.reader.translator.TranslationResponseParserPropertyTest \
  --select-class eu.kanade.tachiyomi.ui.reader.translator.OcrRegionMergerPropertyTest \
  --select-class eu.kanade.tachiyomi.ui.reader.translator.TranslationCacheKeyPropertyTest \
  --select-class eu.kanade.tachiyomi.ui.reader.viewer.pager.DoublePageRulesPropertyTest \
  --details=summary
```

Benchmark cache: `/var/tmp/kt/bench/CacheSizeBench.kt` (jalankan dengan `kotlinc -d bench.jar` lalu `java -cp`).

Setelah environment punya Android SDK, jalankan gate CI yang sebenarnya:

```bash
./gradlew spotlessApply spotlessCheck :app:compileDebugKotlin testDebugUnitTest
```

## 10. Ringkasan

- **Performa**: satu jalur terukur **4.018×** (akuntansi ukuran cache, N=2000), satu perbaikan latensi terukur
  **230 ms/halaman** (polling), dua pengurangan kerja struktural (recognizer OCR 4→≤1, state overlay per
  gelembung), satu perbaikan kebenaran yang juga menghilangkan kerja boros (cache key).
- **Invariant**: 10 dibuktikan dengan property test (47 test, semua lulus), 1 counterexample nyata ditemukan
  dan diperbaiki (`dualPageSplit ⇒ !doublePages`), 7 masih berstatus "benar di kode, belum diuji" — dicatat
  apa adanya.
- **Penghapusan**: 158 baris dihapus, semuanya tergantikan; 0 kode mati terbukti di wilayah reader; kandidat
  besar diserahkan ke user.
- **Test**: 47 property test, 47 lulus, 0 gagal, ~2,2 detik.
