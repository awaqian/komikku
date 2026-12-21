# DSH-IMPROVE-CHECKPOINT — Komikku Brutal Turbo v2

Run: DSH qwen4-max via OpenCode Go. Basis: HEAD `57240d2a` (== `origin/master`, "master Brutal Turbo v2").
Tujuan: perbaikan berdampak terbesar yang aman + verifikasi lokal + commit lokal per kelompok. TANPA push.

## Status branch (PENTING)

- Worktree ini (`komikku-brutal-replace`) memakai branch `brutal-replace` yang ISINYA sama persis dengan
  `origin/master` @ 57240d2a (garis keturunan master).
- Ref lokal `master` sedang di-checkout worktree lain (`/home/hatch/workspace/komikku-revamp`, @ ef6bca58,
  ADA perubahan staged milik run lain) sehingga tidak bisa dipakai/di-update dari sini tanpa merusak worktree itu.
- Keputusan: semua commit run ini mendarat di `brutal-replace` (garis master, tanpa branch baru).
  Integrasi ke ref `master` = satu fast-forward setelah worktree revamp bersih:
  `git -C /home/hatch/workspace/komikku-revamp merge --ff-only brutal-replace` (atau checkout master di sini setelah worktree itu dilepas).
  Tidak ada push, sesuai perintah.

## Batasan keras (dipegang sepanjang run)

- Pure Kotlin+Rust; arm64-v8a only; moko-resources 0.26.4 & SQLDelight 2.3.2 DITAHAN.
- Tanpa minify/R8 release; auto-update OFF permanen; About/Help/Sponsor tetap tidak ada di More;
  link GitHub tetap awaqian/komikku; URL repo ekstensi tidak diubah.
- OCR/WASM/Worker/tracker/Slint yang sudah dihapus TIDAK dihidupkan lagi.
- Master satu-satunya tujuan (lihat Status branch); tanpa push / repo publik / CI sementara / kirim APK.

## Toolchain lokal (fakta verifikasi)

- `cargo 1.100.1` / `rustc 1.100.1` ada di `~/.cargo/bin` → cargo test + example bench BISA jalan lokal.
- JDK 21 ada (`~/toolchain/jdk-21.0.5+11`). kotlinc standalone 1.9.23 ada
  (`~/toolchain/kotlinc/kotlinc/bin/kotlinc`) → SYNTAX CHECK file Kotlin yang diedit BISA jalan lokal
  (tanpa classpath dependensi: error "unresolved reference" adalah noise; error sintaks = 0 yang dihitung).
- Gradle 9.9.4 ada di `~/workspace/gradle-9.9.4` TAPI: SDK hanya android-34 (repo butuh compileSdk 37.2),
  cache dependensi gradle-home kosong (2.7 MB), RAM tersedia ~1 GB (mesin 4 core/8 GB).
  → `./gradlew` (spotless/compile penuh/unit test Kotlin) TIDAK bisa jalan lokal: butuh unduh ~1 GB dependensi
  + platform SDK 37.2 + risiko OOM. Perubahan Kotlin diverifikasi lewat: syntax check kotlinc + review manual
  ketat + subagent reviewer independen + gate tes HP Nimda.
- `sqlite3` + python3 ada → migrasi SQLDelight bisa diuji terhadap DDL asli secara lokal.
- Gate terakhir tetap tes HP Nimda; CI hijau bukan klaim selesai.

## Hasil audit (ringkas, per area)

Sudah beres di master (jangan diulang): cold start App.kt (defer off-main-thread, prefetch DB via JNI/JNA,
WorkManager.initialize sebelum migrator — fix 9c0b3922), filter library Rust batch (>=250 item),
planMassDownload di Downloader, backup pack/seal/open/unpack Rust (BackupCreator/BackupDecoder/BackupFileValidator),
dedup chapter Rust di SyncChaptersWithSource, prefetch reader Rust, search collector batch 200 ms (anti CPU-storm).

Temuan yang masih terbuka (prioritas run ini):

| # | Area | Temuan | Sumber | Dampak |
|---|------|--------|--------|--------|
| A1 | Library | `applySort` lowercase judul per perbandingan + indexOfFirst tag per perbandingan → O(n log n) alokasi string | LibraryScreenModel.kt:730-800 | speed library besar |
| A2 | Search | ganti filter Pinned/All membuang hasil antre di channel → refetch sumber yang sudah selesai | ISSUES.md + SearchScreenModel.kt:180-274 | speed + kuota jaringan |
| A3 | Download | `if (e is CancellationException) throw e` di 3 catch Downloader → CancellationException milik ekstensi menghentikan download diam-diam, chapter nyangkut DOWNLOADING | ISSUES.md + Downloader.kt:271,614,663 | bug nyata |
| A4 | Reader | offer queue ganda per page + AtomicInt global untuk tie-break | ISSUES.md + HttpPageLoader.kt | perf kecil, kontensi |
| B1 | Backup/DB | tidak ada UNIQUE(source,url) di mangas; duplikat → restore menulis ke baris bayangan | ISSUES.md (moderate) | integritas data |
| C1 | WebView | popup window WebView tidak pernah di-destroy saat screen tutup | ISSUES.md (leak) | memori |
| C2 | Ekstensi | currentDelegatedSources tidak pernah dibersihkan saat ekstensi di-uninstall | ISSUES.md (minor) | perilaku sync |
| D1 | Rust | ukur bench yang ada (examples/bench_*), optimasi hanya bila terukur | rust-core/examples | speed |
| — | Cloudflare | hostLocks tak pernah dipangkas (leak kecil, restrukturisasi berisiko) | ISSUES.md | DITUNDA, catat sisa |

## Rencana eksekusi (milestone)

- [ ] M0: baseline `cargo test --release` rust-core (job bash-d5c4bae9b83b4a71) + catat angka bench awal.
- [ ] M-A: A1+A2+A3+A4 (Kotlin speed/stall) → 1 commit koheren "perf+fix reader/search/download/library".
- [ ] M-B: B1 migrasi 51.sqm dedup + unique index + mirror mangas.sq; uji SQL lokal terhadap DDL asli; commit terpisah.
- [ ] M-C: C1+C2 (leak/ext) → commit terpisah.
- [ ] M-D: bench Rust sebelum/sesudah bila ada perubahan Rust; commit terpisah hanya bila ada perubahan.
- [ ] Review independen (subagent read-only, skill subagent-reviewer) atas seluruh diff; fix blocker; re-verify.
- [ ] Laporan akhir: hash commit, angka speed, test pass/fail, sisa kerja, gate HP Nimda.

## Log milestone

### M0 — baseline (SELESAI)
- `cargo test --release` di rust-core: **321 passed; 0 failed; 0 ignored** (exit 0, job bash-d5c4bae9b83b4a71).
- Angka bench awal: dicatat saat M-D (examples/bench_*).

### M-A — Kotlin speed/stall (edit selesai, commit bertahap)
- A1 LibraryScreenModel.applySort: cache lowercase judul + indeks tag per item (semula per perbandingan).
- A2 SearchScreenModel: channel hasil disimpan di field `pendingResults`; ganti filter same-query men-drain
  channel sebelum membangun item map → sumber yang hasilnya sudah antre tidak di-refetch.
  Sisa race mikro: batch yang sedang dipegang collector (antara tryReceive dan putItems) masih bisa hilang
  saat cancel tepat di jendela itu → paling buruk 1 sumber refetch (perilaku lama, jauh lebih jarang).
- A3 CancellationException ekstensi: `currentCoroutineContext().ensureActive()` menggantikan rethrow buta di
  Downloader (3 catch), MigrationListScreenModel.migrateMangas, MangaScreen.mergeWithAnother,
  MergedSource.fetchChaptersAndSync, LibraryUpdateJob initial-track MangaDex. Entri ISSUES.md dihapus.
- A4 HttpPageLoader: `queuedEntries` per index (offer duplikat dilewati, prioritas lebih tinggi menggantikan),
  tie-break pakai index halaman (AtomicInt global dihapus), cleanup cancel/recycle ikut membersihkan map.
- Verifikasi: kotlinc syntax check 8 file yang diedit → 0 error sintaks (log /tmp/ktcheck-ma.log, /tmp/ktcheck-a3b.log).
  Type-check penuh & unit test Kotlin terblokir toolchain (lihat atas). cargo test tetap hijau (tak tersentuh).

## Sisa pekerjaan / risiko (diperbarui tiap milestone)

- Kotlin compile/unit test/spotless tidak bisa lokal (toolchain) → wajib tes HP Nimda untuk semua perubahan Kotlin.
- hostLocks Cloudflare, N+1 merged-manga di filter Downloaded (FIXME LibraryScreenModel:467),
  duplikasi setLoading/rotateDualPage holder, tombol page-layout vs dualPageSplit: dicatat, tidak disentuh run ini.
### Berhenti kuota (2026-12-21 22:30 WITA)
- DSH qwen4-max via OpenCode Go kena 429 GoUsageLimitError (5-hour, resets in 4h ≈ 02:30 WITA 2026-12-22). Run berhenti di tengah desain M-B (migrasi dedup UNIQUE(source,url)); TIDAK ada perubahan tak-tercommit.
- Commit lokal selesai: 90c191fd (checkpoint), 96bf24e7 (CancellationException ekstensi), 6df4b294 (perf library/search/reader).
- Lanjut dari checkpoint ini (M-B → M-C → M-D → review independen), jangan restart dari nol, jangan ganti model tanpa perintah Nimda.

### Lanjutan 2026-12-21 22:39 WITA (perintah Nimda: "Coba deepseek opencode, kalau habis kamu lanjutkan")
- DSH: model deepseek-v4.1-flash didaftarkan di provider opencode-go (backup config
  cordis.patch.yml.bak-deepseek-opencode-20261221-2240; default+reviewer tetap qwen4-max,
  run via overlay per-run). Probe read-only 22:40 WITA kena 429 GoUsageLimitError yang sama
  (reset ±3j50m ≈ 02:30 WITA) — kuota Go 5 jam bersama antar-model. Tidak retry/substitusi.
- Muse melanjutkan sendiri sesuai perintah. Atribusi: M-A = DSH qwen4-max; M-B dst = Muse.

### M-B — migrasi dedup mangas (SELESAI, Muse)
- 51.sqm: merge duplikat (source,url) — keep favorit lalu _id terendah, warisi favorite/initialized;
  repoint chapters (+merge chapter duplikat: read/bookmark/last_page_read max, history dilipat
  time_read sum + last_read max), mangas_categories, excluded_scanlators, merged, manga_sync,
  libraryUpdateError, search_metadata; hapus sisa; CREATE UNIQUE INDEX idx_mangas_source_url.
  Mirror index di mangas.sq. Entri ISSUES.md terkait dihapus.
- Verifikasi: uji SQL terhadap DDL asli .sq (sqlite3, FK ON): skenario duplikat favorit/non-favorit,
  chapter+history merge, kategori/scanlator/sync/error/metadata/merged dedup — semua assert lolos,
  foreign_key_check bersih, insert duplikat ditolak UNIQUE. Migrasi di DB kosong juga lolos.
- MangaRestorer.restore sudah handler.await(inTransaction = true) membungkus find+insert;
  dengan unique index, race insert jadi constraint error, bukan duplikat diam-diam.

### M-C — leak WebView + delegated sources (SELESAI, Muse)
- C1 WebViewScreenContent: DisposableEffect screen sekarang destroy() semua windowStack webView
  saat screen tutup (popup tidak lagi bocor page/renderer), webView di-null-kan.
- C2 AndroidSourceManager: currentDelegatedSources dibangun ulang per emisi installedExtensionsFlow
  (map lokal selama toInternalSource, lalu ListenMutableMap.replaceAll satu langkah →
  handleSourceLibrary jalan sekali); uninstall ekstensi delegated kini membuang ID-nya.
- Verifikasi: kotlinc syntax check 2 file (JDK21) → 0 error sintaks; 391 error unresolved-reference
  = noise tanpa classpath Android/Compose. Type-check penuh tetap gate HP/CI. Entri ISSUES C1/C2 dihapus.

### M-D — bench Rust (SELESAI, Muse)
- cargo test --release: 321 passed. bench_library_filter n=5000: filter_batch 4.018ms,
  search_batch 2.852ms, sort_batch 2.579ms, group_batch 3.502ms (host x86, bukan arm64 HP).
  bench_queue: enqueue 40k job 19.91ms, drain 18.97ms. dedup detect new/removed n=5000:
  Rust 0.86ms vs algoritma Kotlin 77-145ms (90-164x).
- duplicate_manga_groups kalah dari algoritma Kotlin (0.54x, n=10000: 4.05ms) → dioptimasi:
  judul grup disimpan sekali, indeks hash FNV-1a, judul yang sudah lowercase di-borrow.
  Sesudah: 1.79ms (2.27x lebih cepat; bench pembanding Kotlin hanya menghitung grup,
  Rust membangun grup+indices, jadi rasio 0.72x tidak apel-ke-apel). Test dedup 11 passed.

### Review independen + fix blocker (SELESAI, Muse)
Reviewer read-only menemukan 2 blocker + 2 major, semua difix:
- B1 compile error cast star-projection replaceAll → backing map bertipe konkret
  (currentDelegatedSourcesMap private, currentDelegatedSources tetap MutableMap publik).
- B2 migrasi 51 gagal UNIQUE bila duplikat >2 salinan & keep tanpa history/error/metadata →
  fold/survivor antar-duplikat sebelum repoint. Terverifikasi skenario 3 salinan di DDL asli.
- M1 search_titles/search_tags kini di-repoint + dedup (sebelumnya hilang cascade).
- M2 reader: entri antre bersama kini refcount (holders AtomicInteger, dibagi saat upgrade
  prioritas); cancel satu langganan tidak lagi membuang entri langganan lain.
- Minor: dedup merged ter-scope manga hasil merge; history last_read NULL dipertahankan.
- Sisa dugaan reviewer: CREATE TEMP TABLE di .sqm belum terbukti diterima parser SQLDelight
  2.3.2 (wajib cek di compile/CI pertama); WebView double-destroy mungkin, umumnya harmless;
  trigger migrasi membump version/favorite_modified_at keep (bukan rekursi).

### Status akhir run ini
- Semua milestone M0-M-D + review selesai. Commit lokal di brutal-replace, BELUM push.
- Belum terbukti: compile Kotlin penuh/spotless/unit test (toolchain lokal), parser SQLDelight
  atas 51.sqm, speed di HP arm64, perilaku WebView/reader/ekstensi di perangkat.
  Gate terakhir: build CI + tes HP Nimda. Keputusan Nimda: push/build/tes HP.

### Push + build (2026-12-22 01:03-02:29 WITA, perintah Nimda)
- Push 7 commit ke awaqian/komikku master terbukti: 57240d2a -> 408b81d7 (fast-forward).
- Actions awaqian/komikku tetap disabled GitHub-side (dispatch 422). Mirror blobs ke
  Randaljz/komikku-build (private) menghabiskan rate limit API 5000/jam sebelum selesai;
  build akhirnya via repo private Randaljz/komikku-build-ci yang checkout
  awaqian/komikku@408b81d7 (source sudah publik) dengan workflow debug yang sama
  minus langkah preview R8.
- Run 50865423336 HIJAU: Rust clippy+test, native lib, Spotless, verifySqlDelightMigration
  (parser CREATE TEMP TABLE 51.sqm terbukti), unit test Kotlin, assembleDebug, verify arm64.
- APK debug tanpa minify: Komikku-debug-408b81d7-arm64-v8a.apk 88.506.347 B,
  sha256 c0548b31b46aedfff13c623f3216717bef7751c51b8bf807583a8b80a34edd32,
  package app.komikku.dev 1.14.2-100x (82), arm64-v8a only, Telegram Awan msg 237.
  Package .dev = install berdampingan dengan .beta r304, data terpisah.
- Belum terbukti: perilaku/speed di HP Nimda (gate terakhir). Test Lab dilewati
  (kuota dibagi project kamera).

### Build preview R8 (2026-12-22 07:24-07:50 WITA, perintah Nimda)
- Workflow baru build_preview_r8_apk.yml di Randaljz/komikku-build-ci (adaptasi workflow debug,
  assemblePreview, upload mapping), checkout awaqian/komikku@408b81d7 apel-ke-apel dgn debug.
- Run 50924958627 HIJAU: Rust clippy+test, native arm64, Spotless, verifySqlDelightMigration,
  unit test Kotlin, assemblePreview (R8 minify+shrink), verify arm64, upload APK+mapping.
- APK Komikku-preview-r8-408b81d7-arm64-v8a.apk 51.738.250 B, sha256
  f79e4166af1aee88a6939b3b3dddee007ce6e6a3d8991a2453a2b812410e0fcd, package app.komikku.beta
  1.14.2-100x (82), minSdk 26 target 36, arm64-v8a only, 4 dex (debug 88.506.347 B, 39 dex;
  R8 r304 51,7 MB). Telegram Awan msg 238, ukuran cocok lokal.
- Cert SHA256 77f0c918... (debug CI ephemeral; beda dari debug .dev 6aa9c553... dan .beta r301
  4efd8bf5...) -> install menimpa .beta lama bisa ditolak signature; backup .tachibk dulu
  sebelum uninstall .beta lama. .beta vs .dev berdampingan.
- Belum terbukti: ekstensi load di R8, speed/perilaku HP Nimda (gate terakhir). Test Lab
  dilewati (kuota dibagi kamera). Mapping R8 tersimpan lokal ~/workspace/komikku-r8-build/mapping.txt.
