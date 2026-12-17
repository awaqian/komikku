# BATCH-REPORT-sync

Sektor sync gelombang BATCH. Baseline master `5987d746`, branch `batch-sync`.
Semua commit lokal, tidak ada push.

## Baseline

Rust50 meninggalkan tiga fungsi per-manga/per-track di `rust-core/src/`
(`download_plan.rs`, `sync_diff.rs`, `tracker_payload.rs`) tanpa pemanggil
Kotlin: overhead UniFFI per panggilan kecil lebih lambat dari Kotlin
(`RUST50-REPORT-sync.md`). Produksi tetap Kotlin penuh: `Downloader.queueChapters`
(filter/sort/filter antrean + metrik peringatan), `SyncService.mergeChapters`
(merge per manga di dalam `mergeMangaLists`), payload tracker AniList/MAL
per track.

## Batch API

Modul baru `rust-core/src/sync_batch.rs` (marker `// KMK -->`):

| API | Semantik |
|---|---|
| `plan_enqueue_batch(&[EnqueueInput]) -> Vec<EnqueuePlan>` | Rencana unduhan seluruh library, satu input per manga |
| `plan_enqueue_library(&LibraryEnqueueInput) -> Vec<EnqueuePlan>` | Sama, tapi snapshot antrean + ambang peringatan dibagi: menyeberang jembatan sekali, bukan per manga |
| `chapter_diff_batch(&[ChapterPair]) -> Vec<ChapterDiffOutcome>` | Per manga: `differ` + patch minimal + referensi merge, satu panggilan untuk seluruh library |
| `chapter_merge_batch(&[ChapterPair]) -> Vec<Vec<MergedChapterRef>>` | Merge-only: melewati pass diff/patch dan marshalling outputnya |
| `anilist_update_vars_batch(&[AnilistUpdateVars]) -> Vec<Option<String>>` | Variabel update AniList semua track sekaligus; `None` = fallback Kotlin per track |
| `mal_update_form_batch(&[MalUpdateFields]) -> Vec<Vec<(String,String)>>` | Pasangan form MAL semua track sekaligus |

Ekspor UniFFI typed di `rust-core/src/uniffi_api.rs` (blok
`// KMK --> sync sector batch exports`): `sync_plan_enqueue_batch`,
`sync_plan_enqueue_library`, `sync_chapter_diff_batch`,
`sync_chapter_merge_batch`, `sync_anilist_update_vars_batch`,
`sync_mal_update_form_batch`, dengan record `SyncQueueCandidate`,
`SyncQueuedEntry`, `SyncEnqueueInput`, `SyncEnqueuePlan`, `SyncLibraryManga`,
`SyncLibraryEnqueueInput`, `SyncChapterKey`, `SyncChapterPair`,
`SyncMergedRef`, `SyncChapterOutcome`, `SyncAnilistUpdate`, `SyncMalUpdate`,
`SyncFormPair`. Binding Kotlin digenerate ulang
(`rust-core/generate-bindings.sh` dari cdylib debug; cdylib release ter-strip
sehingga metadata UniFFI tidak terbaca) ke
`app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt`.

## Yang di-wire: tidak ada (bench lebih lambat)

Tidak ada pemanggil Kotlin produksi yang diganti. Sesuai aturan gelombang:
kalau bench batch tetap lebih lambat dari Kotlin, jangan wire — laporkan
angkanya. `Downloader`, `SyncService`, dan tracker tetap jalur Kotlin lama,
perilaku identik, tidak ada fitur yang dihapus.

Alasan strukturalnya: pekerjaan sync per item itu kecil (filter/sort 100
chapter, merge map 100 URL, format payload), sedangkan data yang harus
menyeberang jembatan besar (record kandidat, string URL dua sisi, string
hasil). Batch menghilangkan overhead per panggilan, tapi marshalling
record/string UniFFI+JNA per item tetap mendominasi. Optimasi yang sudah
dicoba sebelum menyerah: snapshot antrean dibagi sekali untuk seluruh
library (`plan_enqueue_library`) dan varian merge-only tanpa output
diff/patch (`chapter_merge_batch`) — keduanya tetap kalah di ukuran
produksi.

## Angka bench

Harness `rust-core/benches/SyncBatchBench.kt`: JVM host memanggil binding
UniFFI hasil generate (overhead JNA masuk kolom Rust) melawan logika Kotlin
lama yang disalin apa adanya (tanpa probe disk `findChapterDir`, tanpa
logging). Median 9 sampel, warmup minimal 300 ms. Kompilasi dan jalan:

```bash
export PATH="$HOME/workspace/.jdk21/bin:$PATH"
JNA=$HOME/workspace/gradle-9.9.4/lib/plugins/jna-5.17.0.jar:$HOME/workspace/gradle-9.9.4/lib/plugins/jna-platform-5.17.0.jar
~/tools/kotlinc/bin/kotlinc -cp "$JNA" -d /tmp/sync-bench/bench.jar \
  rust-core/benches/SyncBatchBench.kt \
  app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt
java -Djna.library.path=$PWD/rust-core/target/release \
  -cp "/tmp/sync-bench/bench.jar:$HOME/tools/kotlinc/lib/kotlin-stdlib.jar:$JNA" \
  SyncBatchBenchKt
```

Run final (VM sedang berat oleh agen sektor lain, angka absolut bising
antar-run; arah perbandingan konsisten di 3 run):

```text
=== Sync Batch: Rust (UniFFI + JNA) vs Kotlin/JVM ===
download plan batch (1 manga x100)             | Kotlin:      34794 ns | Rust(UniFFI):     457011 ns | 13.13x SLOWER (per-item UniFFI: 113280 ns)
download plan batch (10 manga x100)            | Kotlin:    2324429 ns | Rust(UniFFI):     958587 ns | 2.42x FASTER (per-item UniFFI: 1010410 ns)
download plan batch (100 manga x100)           | Kotlin:    5038393 ns | Rust(UniFFI):    5464333 ns | 1.08x SLOWER (per-item UniFFI: 8076625 ns)
chapter merge batch (1 manga x100)             | Kotlin:      22518 ns | Rust(UniFFI):     402778 ns | 17.89x SLOWER (per-item UniFFI: 375249 ns)
chapter merge batch (10 manga x100)            | Kotlin:     334739 ns | Rust(UniFFI):    1069719 ns | 3.20x SLOWER (per-item UniFFI: 2160010 ns)
chapter merge batch (100 manga x100)           | Kotlin:    4276662 ns | Rust(UniFFI):   24570881 ns | 5.75x SLOWER (per-item UniFFI: 55905614 ns)
anilist vars batch (1000 tracks)               | Kotlin:    1624580 ns | Rust(UniFFI):    2824410 ns | 1.74x SLOWER
mal form batch (1000 tracks)                   | Kotlin:     544653 ns | Rust(UniFFI):    8459946 ns | 15.53x SLOWER
ALL PARITY ASSERTIONS PASSED.
```

Catatan kejujuran bench:

- Satu-satunya kemenangan Rust (download plan 10 manga, 2,42x) tidak
  stabil: di run lain 100 manga kalah 1,08–1,57x dan 1 manga — satu-satunya
  ukuran yang benar-benar dipanggil produksi (`queueChapters` per manga) —
  kalah 2,85–14,54x. Kemenangan 10-manga sebagian berasal dari bench Kotlin
  yang meniru `queueState.value.none {}` linear per chapter; itu memang
  perilaku produksi, tapi tidak ada pemanggil library-sekaligus di produksi
  untuk memanfaatkannya.
- Batch selalu mengalahkan per-item UniFFI (mis. merge 100 manga:
  24,6 ms batch vs 55,9 ms per-item), jadi desain batch-nya benar; yang
  kalah adalah menyeberang jembatan sama sekali untuk data sebesar ini.
- Angka host x86_64/JVM, bukan arm64/ART. Tidak membuktikan apa-apa soal
  HP, tapi selisihnya terlalu besar untuk dibalik oleh perbedaan platform.

## Property test

`sync_batch::tests::batch_equals_per_item`: 400 iterasi acak terseed
(generator `crate::prop::Rng`) membuktikan untuk keempat API
`batch(xs) == xs.map(per_item)`, termasuk
`plan_enqueue_library == plan_enqueue_batch` pada input yang diekspansi dan
`chapter_merge_batch == chapter_diff_batch.merged`. Ditambah tes library
kosong. Paritas ujung-ke-ujung Kotlin vs Rust juga diasertasi di harness
bench (download plan, merge, AniList, MAL) — semua lulus di tiap run.

Verifikasi Rust: `cargo test --offline -q` → 226 passed, 0 failed;
`cargo clippy --offline --all-targets -- -D warnings` → exit 0, di
`rust-core`. Kotlin tidak diubah selain binding hasil
generate, jadi tidak ada verifikasi Gradle/spotless dari sektor ini; CI
yang membuktikan binding terkompilasi.

## Risiko / tindak lanjut

- Binding hasil generate berubah besar (format `--no-format`); integrator
  perlu memastikan spotless CI menerima file generate ini, sama seperti
  sektor archive.
- Kalau suatu hari ada pemanggil library-sekaligus nyata (mis. "unduh semua
  belum dibaca" 100+ manga dalam satu aksi), `sync_plan_enqueue_library`
  adalah kandidat wire pertama — ukur ulang di perangkat sebelum wire.
- Jalur yang bisa membalik hasil bukan batch yang lebih besar, tapi data
  yang lebih kecil menyeberang: mis. kirim hash URL / ID numerik saja untuk
  diff, atau pindahkan kepemilikan antrean ke Rust seperti queue terjemahan.
  Di luar cakupan gelombang ini.
