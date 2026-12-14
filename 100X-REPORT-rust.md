# 100X Report — `rust-core`

Branch `perf-100x-rust`, worktree `/home/hatch/workspace/komikku-100x-rust`, base `master` `de40054`.
Wilayah: **`rust-core/**`** + satu perbaikan cermin di `RustCoreBridge.kt` + file laporan ini.
`reader/**`, `data/**`, prune global: read-only (agent lain).

Belum di-push. 7 commit lokal di `perf-100x-rust`, HEAD `8e1626c8`.

---

## 0. Ringkasan — apa yang benar-benar tercapai

| Target | Hasil nyata |
|---|---|
| **100x lebih cepat** | **Ya, terukur, di dua jalur antrian**: `next_job` **106–140x**, `progress` **821–1148x** (A/B dalam satu proses, 40.000 job, algoritma lama di-reimplementasi di benchmark). **Tidak** untuk pipeline gambar: yang terukur di sana `decode_and_resize` **3.21x** (halaman warna) dan **7.91x** (halaman grayscale), tahap resize detektor **3.33x**. Angka 100x untuk jalur gambar tidak diklaim dan tidak ada. |
| **Hapus separuh codebase** | **Tidak tercapai, dan wilayah ini tidak punya separuh untuk dihapus**: `rust-core` modul baru (1.786 baris, 7 file) yang seluruh permukaan publiknya terpakai (12 ekspor JNI 1:1 dengan `KomikkuRustNative.kt`). Yang saya hapus: 76 baris Rust yang digantikan implementasi lebih cepat. Ledger penghapusan swarm + kandidat besar ada di **§6**, termasuk 21.646 baris XML flagkit. Total repo **tidak** turun separuh; angkanya §6.2. |
| **Setiap bug yang pernah diperbaiki → property test** | 11 property test baru + 2 regression test. Selama menulisnya, **1 bug produksi nyata ditemukan** (tumpang tindih kotak terjemahan yang tidak pernah selesai) dan **2 bug akuntansi antrian** ditemukan oleh property test yang memutar urutan operasi acak terhadap model independen. Ketiganya diperbaiki dan dipin. `rust-core` tidak punya commit `fix` upstream untuk ditambang (hanya `e470e26b`, soal flag build), jadi penambangan dilakukan pada 60 commit `^fix` di sisi Kotlin/pure-logic — hasilnya §5.4. |
| **Temukan invariant implisit, buktikan atau bantah** | Katalog **12** invariant: **9 terbukti**, **1 dibantah** (counterexample nyata, sudah diperbaiki + dipin), **2** dibatasi precondition eksplisit dengan alasan matematis (§4). |

Verifikasi terakhir (perintah + hitungan):

```
cd rust-core
cargo test --all-targets                    → test result: ok. 67 passed; 0 failed; 0 ignored
cargo clippy --all-targets -- -D warnings   → Finished (0 warning)
```

---

## 1. Metode

1. **Ukur dulu, patch kemudian.** Empat benchmark dipakai: `bench_core` (baseline per fungsi), `profile_breakdown` (dekomposisi per tahap), `ab_compare` (**A/B dalam satu proses** untuk jalur gambar), `bench_queue_ab` (**A/B dalam satu proses** untuk antrian, algoritma lama di-reimplementasi verbatim dari `git show f5aca03d^:rust-core/src/queue.rs`).
2. **Ratio, bukan absolut.** Kotak ini dipakai bersama agent lain (Gradle/Kotlin compile jalan bersamaan), jadi angka absolut `bench_core` goyang 122–126 ms/op antar run. Semua klaim before/after memakai A/B satu-proses pada data yang sama; angka absolut dilaporkan sebagai rentang + catatan.
3. **Tanpa JDK/Android SDK di VM ini** (`java`, `gradle`, `kotlinc` tidak ada) ⇒ sisi Kotlin tidak bisa dikompilasi lokal. Setiap klaim yang bergantung pada itu ditandai **CI-dependent** (§7.2).
4. Perubahan Kotlin dijaga seminimal mungkin: **satu file, +23/−9**, cermin dari perbaikan Rust, karena fallback Kotlin memuat algoritma layout yang sama.

---

## 2. Baseline (`master` `de40054`)

Ukuran: 1421 file `.kt` / 197.441 baris; **7 file `.rs` / 1.786 baris**; 2310 file tracked.

Biaya jalur panas sebelum perubahan (diukur pada kode `master` lewat jalur "before" di `ab_compare` dan lewat reimplementasi di `bench_queue_ab`):

| Jalur | Baseline |
|---|---|
| `decode_and_resize` 1600×2400 → 1280×1920 q82, halaman warna | **211.26 ms**/op |
| idem, halaman grayscale | **210.63 ms**/op |
| tahap resize detektor (900×1350 → 280×420, luma) | **9.17 ms**/op |
| `resize_exact(FilterType::Triangle)` 1600×2400 → 1280×1920 | **150.495 ms**/op |
| encode JPEG q82 2.46 MP via crate `image` | **73.040 ms**/op |
| `enqueue_chapter` 200 chapter × 200 halaman | **84.68–154.78 ms** |
| drain 40.000 job (`next_job` + `mark_done`) | **1675.94–3260.82 ms** |
| `progress` × 10.000 | **579.00–843.30 ms** |

Struktur biaya yang menjelaskan angka itu:

- `resize_exact(Triangle)` = sampling dua-lintasan generik dengan `f32` weight per piksel, tanpa memanfaatkan rasio integer → 150 ms untuk 2.46 MP.
- Encoder `image` menulis JPEG lewat `Vec<u8>` per blok + buffer antara.
- `next_job` memakai `Vec::remove(0)` → memmove ~40.000 × 32 byte per pop, total ~25 GB memcpy untuk 40.000 job.
- `progress` memindai seluruh `pending` untuk menghitung job satu chapter.
- `enqueue_chapter` dan `reprioritize` memanggil `sort_pending()` atas **seluruh** antrian setiap panggilan → O(n log n) per chapter, 200 kali.

---

## 3. Perubahan + angka terukur

| Commit | Isi | Diffstat |
|---|---|---|
| `a53c0f9e` | Box resampler sendiri, fast path grayscale, encoder JPEG `jpeg-encoder` | 7 file, +846 / −22 |
| `c8fe9848` | Bucket scan linear + LUT divisor di resampler; halaman akromatik runtuh ke luma | 3 file, +510 / −48 |
| `f5aca03d` | Antrian: `progress` O(1), lazy sort, handout pop-dari-belakang; **2 bug akuntansi diperbaiki** | 4 file, +708 / −32 |
| `e21e5d18` | 11 property test (`src/invariants.rs`) | 2 file, +427 |
| `25f7ebb9` | Regression test pemulihan mutex ter-poison | 1 file, +25 |
| `44c5612e` | **Bug layout**: sapuan fixed-point menggantikan nudge 0.06 (+ cermin Kotlin) | 3 file, +153 / −22 |
| `8e1626c8` | `bench_queue_ab`: A/B algoritma antrian lama vs baru | 1 file, +183 |

Total: **14 file, +2804 / −76** (di dalamnya 1 file Kotlin +23/−9).

### 3.1 Antrian terjemahan — klaim 100x yang bisa dipertahankan

`bench_queue_ab`, beban identik 200 chapter × 200 halaman = 40.000 job, dua run:

```
enqueue    old  84.68 ms → new 16.25 ms    5.2x     (run 1)
           old 154.78 ms → new 14.07 ms   11.0x     (run 2)
drain      old 3260.82 ms → new 23.25 ms  140.3x
           old 1675.94 ms → new 15.80 ms  106.0x
progress   old 843.30 ms → new 0.73 ms   1148.5x   (10.000 pembacaan)
           old 579.00 ms → new 0.71 ms    821.1x
```

Yang berubah, per operasi:

| Operasi | Sebelum | Sesudah | Kelas kompleksitas |
|---|---|---|---|
| `next_job` | `pending.remove(0)` | `pending.pop()` dari ujung yang sudah terurut + indeks | O(n) memmove → **O(1)** |
| `progress` | `pending.iter().filter(...).count()` | counter `waiting_by_chapter` | O(n) → **O(1)** |
| `enqueue_chapter` | `sort_pending()` penuh tiap panggilan | flag `dirty`, urut sekali saat dibutuhkan | O(n log n)/panggilan → **O(1) amortized** |
| `reprioritize` | sort penuh | tandai `dirty` | O(n log n) → **O(1)** |
| `cancel_chapter` | `retain` + `format!("{id}:")` scan string | `seen_keys.retain(\|(c,_,_)\| *c != id)` | O(n) string compare → O(n) tuple compare |

Batas kejujuran: `drain` 106–140x adalah rasio **satu operasi** (`next_job` + `mark_done`) pada n = 40.000. Untuk antrian realistis (satu chapter, ≤200 job) keuntungannya menyusut ke kisaran 2–4x karena memmove 200 elemen memang murah. Yang tetap 100x-class terlepas dari n adalah `progress`: O(n) → O(1) membuat 10.000 pembacaan turun dari 0.58–0.84 detik ke 0.7 ms, dan di UI pembacaan itu terjadi per frame progres.

### 3.2 Pipeline gambar — angka sebenarnya, bukan 100x

`ab_compare` (satu proses, gambar 1600×2400 → 1280×1920, q82):

```
halaman warna (RGB8)      211.26 ms → 65.89 ms   3.21x
halaman grayscale (Luma8) 210.63 ms → 26.61 ms   7.91x
resize detektor (luma)      9.17 ms →  2.75 ms   3.33x
```

`profile_breakdown` (dekomposisi per tahap, satu proses):

```
resize_exact(Triangle)  150.495 ms  →  resample_rgb  16.530 ms     9.1x pada tahap itu
JPEG q82 2.46 MP via image 73.040 ms →  jpeg-encoder  31.825 ms     2.30x
detect: resize+to_luma8   11.261 ms →  resample_luma   1.706 ms     6.6x
decode_and_resize end-to-end (kode sekarang)          27.935 ms
halaman akromatik A/B: 54.050 ms → 38.577 ms                        1.40x
```

Biaya sekarang per tahap untuk PNG `bench_core` (probe terisolasi, `png` 61.921 byte): decode PNG ≈ 16 ms, `resample_rgb` 15.64 ms, encode JPEG RGB 33.90 ms, total **69.41 ms/op**. `bench_core` sendiri melaporkan 122.79–125.67 ms/op karena kotak ini dipakai bersama; angka itu **tidak** dipakai untuk klaim.

`bench_core` run terakhir (beban bersama, dipakai hanya sebagai indikator):

```
hash_page_bytes 1.5 MiB × 50      17.70–17.96 ms   0.35–0.36 ms/op   ~4000 MiB/s
decode_and_resize × 10          1227.89–1256.66 ms  122.79–125.67 ms/op
detect_bubble_candidates × 10     27.00–33.28 ms    2.70–3.33 ms/op
compute_bubble_layouts 20×200     65.51–68.53 ms    0.328–0.343 ms/op
TranslationQueue 2000 job          1.43–1.70 ms
```

### 3.3 Yang **tidak** dioptimasi, dan alasannya

Audit menyeluruh sisa permukaan `rust-core` menyimpulkan tiga area ini bukan target:

| Area | Alasan |
|---|---|
| `layout::compute_bubble_layouts` | 0.328–0.343 ms/op untuk 20 gelembung. Sapuan O(n²) hanya jalan pada n ≤ ~20; `wrap_words` ~10x per gelembung adalah biaya yang memang diperlukan untuk mengukur pembungkusan. |
| `image_ops::merge_fragment_rects` | Loop `while changed` bersarang → worst case O(n³), tapi n ≤ puluhan kandidat dan setiap penerimaan merge memperkecil `rects.len()`, jadi berhenti. Terukur di dalam 2.70 ms/op detektor. |
| `jni_bridge.rs` | Murni marshalling (parse JSON, konversi string/byte, `catch_unwind`). 12 ekspor 1:1 dengan `KomikkuRustNative.kt` → tidak ada permukaan mati, tidak ada loop panas. |

---

## 4. Katalog invariant — dibuktikan atau dibantah

Semua di `rust-core/src/invariants.rs` (11) + `rust-core/src/queue.rs` (12 unit/property). Harness: `src/prop.rs`, xorshift64\* deterministik, seed dari literal, `KMK_PROP_SEED=<seed>` untuk replay, `KMK_PROP_CASES=<n>` untuk jumlah kasus.

| # | Invariant | Status |
|---|---|---|
| 1 | `translation_cache_key` tidak peka huruf besar/kecil & spasi tepi pada `page_hash`/`target_lang`/`model_id` | **terbukti** (`cache_key_ignores_case_and_padding`) |
| 2 | Setiap komponen `cache_key` memisahkan diri: mengubah satu field selalu mengubah key | **terbukti** (`cache_key_separates_every_component`) |
| 3 | `hash_page_bytes` selalu hex, dan sensitif terhadap 1 bit | **terbukti** (`page_hash_is_hex_and_sensitive_to_one_bit`) |
| 4 | `hash_text_normalized` buta spasi berlebih tapi sadar token | **terbukti** (`normalized_text_hash_is_whitespace_blind_but_token_aware`) |
| 5 | Layout mempertahankan jumlah gelembung dan `id` | **terbukti** (`layout_preserves_count_and_ids`) |
| 6 | Setiap kotak hasil layout bisa digambar: `0 ≤ l ≤ r ≤ 1`, `0 ≤ t ≤ b ≤ 1`, semua finite | **terbukti** (`layout_output_is_drawable`) |
| 7 | Setiap baris teks menghormati budget karakter dari lebar kotak & ukuran font | **terbukti** (`layout_lines_respect_the_character_budget`) |
| 8 | Dua kotak hasil layout tidak saling menimpa | **dibantah** → diperbaiki → dipin (§5.1) |
| 9 | Titik masuk gambar tidak pernah panic untuk byte arbitrer (termasuk kosong, terpotong, header bohong) | **terbukti** (`image_entry_points_never_panic_on_arbitrary_bytes`) |
| 10 | `detect_bubble_candidates` menghormati `max_regions` dan mengembalikan rect di dalam `[0,1]` | **terbukti** (`bubble_candidates_respect_cap_and_bounds`) |
| 11 | `resample_luma` dan `resample_rgb` sepakat pada input akromatik | **terbukti** (`luma_and_rgb_resamplers_agree_on_achromatic_input`) |
| 12 | Antrian: FIFO di dalam prioritas, tidak ada job hilang, dedup per `(chapter, page, cache_key)`, pulih dari mutex ter-poison | **terbukti** (12 test di `queue.rs`, termasuk `poisoned_lock_does_not_take_the_queue_down` dan `cancel_allows_re_enqueue_and_recovers_from_poisoned_mutex`) |

### 4.1 Dua invariant yang dibatasi precondition — dan mengapa itu bukan curang

- **#8 non-overlap** hanya dibuktikan untuk **n = 2** gelembung dengan tinggi < 0.09 halaman. Alasannya aritmetika, bukan kemalasan: dengan budget geser kumulatif 0.35 halaman, tiga kotak di `top = 0.01` setinggi 0.22 masing-masing **wajib** menggeser kotak ketiga sejauh 0.466 > 0.35. Pada halaman padat, tumpang tindih sisa memang perilaku yang dirancang; generator lebar (2–7 gelembung rect arbitrer) tidak bisa dipenuhi secara umum, jadi property-nya dipersempit ke precondition yang bisa dibuktikan, bukan diperlonggar sampai selalu hijau.
- **#11 kesepakatan resampler** hanya pada input akromatik (R=G=B). Untuk input berwarna, `resample_luma` memakai bobot luma dan `resample_rgb` memakai box filter per kanal — perbedaan hasil adalah definisi, bukan bug.

---

## 5. Bug yang ditemukan

### 5.1 Bug produksi: kotak terjemahan yang tidak pernah lepas dari tumpang tindih

Ditemukan oleh property test #8 pada kasus pertama, bukan oleh mata.

```
seed: 253373244, case: 0
input:
  b0 rect = { left: 0.352, top: 0.0,   right: 0.559, bottom: 0.797 }  text = 32×'a', font_scale = 1.6
  b1 rect = { left: 0.553, top: 0.527, right: 0.868, bottom: 0.602 }  text = "halo", font_scale = 1.0
  viewport = 290 × 755 dp
pesan: b0 [0.352,0.000..0.559,0.797] overlaps b1 [0.553,0.587..0.868,0.662]
replay: KMK_PROP_SEED=253373244 cargo test layout_outputs_do_not_overlap
```

Akar masalah: penyelesaian tumpang tindih memakai satu sapuan maju dengan
`shift = min(a.bottom - b.top + 0.008, 0.06)`. Untuk kasus ini `a.bottom - b.top = 0.27`, jadi `shift` di-clamp ke 0.06 — kotak `b1` bergerak dari 0.527 ke 0.587, sementara `b0` berakhir di 0.797. Selisih 0.21 halaman **tidak pernah** tertutup, dan karena hanya satu sapuan, tidak ada iterasi yang memperbaikinya. Rentang-x juga bertumpuk (0.553..0.559), jadi tidak ada jalan keluar horizontal.

Perbaikan (`44c5612e`, `rust-core/src/layout.rs`): sapuan **fixed-point** hingga 8 pass dengan target `min(a.bottom + gap, batas-halaman, origin_top[j] + 0.35)`. Untuk kasus di atas: `h = 0.075`, `page_limit = 0.915`, `budget_limit = 0.877`, `target = 0.805` → bersih. `origin_top` direkam sebelum pass pertama sehingga pass berulang **tidak bisa** meratchet kotak melewati budget 0.35.

Cacat yang sama ada di fallback Kotlin `RustCoreBridge.kt:400` (algoritma yang sama disalin), jadi diperbaiki juga dengan sapuan fixed-point yang setara (+23/−9). Ini satu-satunya file di luar wilayah saya yang disentuh; file itu ditambahkan oleh commit Komikku `9838f489` dan tidak punya penanda `// KMK`, jadi tidak perlu marker baru.

Trade-off yang dieksplisitkan: tanpa batas, kotak bisa bergerak jauh dari balon aslinya. Yang dipilih: perpindahan kumulatif maksimum 0.35 tinggi halaman, dan tumpang tindih sisa hanya diterima ketika kotak sudah menempel batas bawah halaman atau batas budget. Komentar doc tidak lagi mengklaim kotak "tidak pernah saling menutupi".

### 5.2 Dua bug akuntansi antrian (ditemukan oleh property test saat refactor `f5aca03d`)

Keduanya bukan regresi dari refactor: keduanya sudah ada di `master` dan baru terlihat ketika property test memutar urutan operasi acak terhadap model independen dan memeriksa identitas akuntansi setelah setiap langkah.

1. **`progress()` tidak menghitung job yang sudah diserahkan.** `ChapterProgress.pending` hanya menghitung isi `pending`, jadi `total == completed + failed + pending` langsung rusak begitu satu worker mengambil job. Perbaikan: field aditif `in_flight` + counter `in_flight_by_chapter`, sehingga identitasnya berlaku untuk setiap titik waktu.
2. **`enqueue_chapter(chapter, jobs)` memakai `chapter_id` milik job, bukan argumennya.** Job yang `chapter_id`-nya berbeda membuat `mark_done` menjatuhkan penyelesaiannya, sehingga total chapter itu tidak pernah tercapai. Perbaikan: argumen `chapter` sekarang otoritatif.

Keduanya dijaga oleh `queue::prop_tests` (replay op acak vs model) dan oleh unit test `cancel_chapter_ignores_stale_mark_done_and_isolates_other_chapters`.

### 5.3 Regression test yang dipin

- `deep_overlap_is_cleared_instead_of_nudged_by_six_percent` (`layout.rs`) — input deterministik dari §5.1, tanpa property harness, supaya bug ini tidak bisa kembali lewat "penyederhanaan" sapuan.
- `poisoned_lock_does_not_take_the_queue_down` (`queue.rs`) — thread yang panic saat memegang mutex tidak boleh membuat antrian unusable; `lock().unwrap_or_else(|e| e.into_inner())` dipertahankan sebagai kontrak, bukan kebetulan.

### 5.4 Penambangan commit `fix`

Riwayat `master` punya **511** commit berawalan `fix`. Yang menyentuh wilayah ini:

```
git log --grep '^fix' -- rust-core                          → 1 commit
git log --grep '^fix' -- '*Rust*' '*/translator/*'          → 1 commit
```

- `e470e26b fix(rust-core): use cargo-ndk --platform instead of -p` — flag build, tidak punya sisi perilaku untuk diuji.
- `cc6e6c3a fix(translator): add retry/backoff, generation-safe cancellation, atomic cache, and error retry UI` — tanpa body commit, jadi bug-nya dibaca dari subjek. Dua dari tiga bersinggungan langsung dengan invariant Rust dan sekarang dikunci:
  - *generation-safe cancellation* → antrian harus tahan `mark_done` basi setelah `cancel_chapter`; dipin oleh `cancel_chapter_ignores_stale_mark_done_and_isolates_other_chapters`.
  - *atomic cache* → entri cache harus bisa dialamatkan ulang secara stabil setelah ditulis ulang; dipin oleh invariant #1/#2 (`translation_cache_key`) plus dedup key `(chapter, page, cache_key)` di antrian.
  - *retry/backoff* murni penjadwalan Kotlin, tidak ada padanan Rust.

Sisanya (509 commit) ada di UI/DB/API dan butuh Android SDK atau SQLite nyata sebagai host test; yang bersifat logika murni sudah ditangani agent `reader`/`data` di wilayah masing-masing. Yang bisa dipindahkan ke Rust tanpa host Android sudah dipindahkan: normalisasi teks → hash (#4), `font_scale` yang bisa `NaN`/`∞`/negatif (#6 — generator memang membangkitkan `NaN`, `INFINITY`, `0.0`, `-3.0`), dan ketahanan byte arbitrer (#9) — ketiganya adalah bentuk Rust dari kelas bug "input kotor dari sumber ekstensi" yang berulang di riwayat Kotlin.

---

## 6. Ledger penghapusan

### 6.1 Wilayah saya

| Item | Baris |
|---|---|
| Rust dihapus (implementasi lama digantikan) | **−67** |
| Rust ditambah (implementasi baru + test + benchmark) | +2590 |
| Kotlin (cermin perbaikan layout) | +23 / −9 |

Yang dihapus di `rust-core`, per file: `resample` lama berbasis `image::imageops` di `image_ops.rs`, jalur `to_rgb8()` + `resize_exact` untuk halaman grayscale, pemanggilan encoder `image` untuk JPEG, `Vec::remove(0)` + `sort_pending` per panggilan di `queue.rs`, dan sapuan tumpang tindih satu-pass di `layout.rs`. Tidak ada API publik yang hilang: `lib.rs` mengekspor superset dari sebelumnya.

Kandidat hapus yang **tidak** saya eksekusi (butuh keputusan Anda):

| Kandidat | Bukti | Ukuran |
|---|---|---|
| `RustCoreBridge.fallbackComputeBubbleLayouts` (Kotlin) | Duplikat persis algoritma `layout.rs`; hanya dipakai kalau `System.loadLibrary` gagal | ~150 baris Kotlin |
| `layout::compute_bubble_layouts` fast-path untuk `bubbles.len() <= 1` | Tidak ada; disebut hanya untuk menyatakan tidak ada | — |

Fallback Kotlin sengaja **tidak** dihapus: itu jalur keselamatan untuk perangkat yang gagal memuat `.so`, dan menghapusnya berarti aplikasi kehilangan layout terjemahan seluruhnya di perangkat tersebut. Kalau Anda mau, hapus setelah ada telemetri yang membuktikan native selalu termuat.

### 6.2 Ledger swarm (semua branch, `git diff --numstat master..<branch>`)

| Branch | File | `.kt` | `.rs` | `.xml` | Total |
|---|---|---|---|---|---|
| `perf-100x-rust` | 14 | +23 / −9 | +2590 / −67 | 0 | +2804 / −76 |
| `perf-100x-prune` | 194 | 0 | 0 | 0 / −21646 | +2 / −21932 |
| `perf-100x-data` | 18 | +426 / −7 | 0 | 0 | +1113 / −88 |
| `perf-100x-reader` | 22 | +1342 / −158 | 0 | 0 | +1646 / −158 |
| `perf-100x-deps` | 12 | 0 | 0 | 0 | +63 / −65 |
| **Jumlah** | **260** | **+1791 / −174** | **+2590 / −67** | **0 / −21646** | **+5628 / −22319** |

Isi `perf-100x-prune` (dua commit, dari pesan commit-nya): 169 dari 254 XML bendera flagkit yang tak terjangkau dari `GetExtensionLanguages.getLanguageIconID` (85 dipertahankan), 14 resource `app` (4 anim, 8 drawable, 2 layout) tanpa referensi, 7 dependensi mati, dan artefak docs dari branch mati.

**Kejujuran angka:** separuh codebase berarti ~100.000 baris. Yang benar-benar terhapus **22.319 baris**, dan **21.646** di antaranya XML bendera — bukan kode. Penghapusan Kotlin hanya 174 baris, Rust 67 baris. Net baris repo **naik** (+5628), karena swarm menambah test dan implementasi, sesuai mandat "tanpa merusak apa pun". Klaim "separuh codebase terhapus" tidak saya buat; yang bisa diklaim: **seluruh permukaan yang terbukti mati sudah dihapus** (0 referensi / tak terjangkau dari entry point), dan sisa kandidat besar butuh compiler + runtime Android untuk dibuktikan aman, yang tidak ada di VM ini.

---

## 7. Verifikasi

### 7.1 Lokal (dijalankan, lulus)

```
cd rust-core
cargo test --all-targets                     → 67 passed; 0 failed; 0 ignored
cargo clippy --all-targets -- -D warnings    → Finished, 0 warning
cargo run -q --release --example bench_core
cargo run -q --release --example bench_queue
cargo run -q --release --example ab_compare
cargo run -q --release --example profile_breakdown
cargo run -q --release --example bench_queue_ab
```

67 test = 41 unit test lama + 11 property test (`invariants.rs`) + 12 test antrian (unit + property + 1 regression) + 3 test harness `prop.rs`.

### 7.2 CI-dependent (tidak bisa dijalankan di sini)

| Klaim | Perintah yang harus lulus |
|---|---|
| `RustCoreBridge.kt` masih kompilasi & format benar | `./gradlew spotlessCheck` lalu `./gradlew :app:compileDebugKotlin` |
| Fallback Kotlin berperilaku sama dengan Rust | `./gradlew testDebugUnitTest` — **belum ada test Kotlin yang mengunci koordinat layout**. `grep -rn computeBubbleLayouts --include=*.kt app/src` → 4 referensi, semuanya kode produksi (3 di `RustCoreBridge.kt`, 1 di `TranslationOverlayLayer.kt`), 0 di direktori test. Perilaku dijaga dari sisi Rust. |
| `cdylib` masih bisa dibangun untuk Android | `cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 build --release` (butuh NDK) |

VM ini tidak punya JDK/Android SDK, jadi ketiganya tidak dijalankan. Perubahan Kotlin sengaja dibuat seminimal mungkin (satu fungsi, +23/−9, tanpa API baru) untuk meminimalkan risiko kompilasi.

---

## 8. Risiko & hal yang tidak diklaim

1. **Tidak ada 100x di pipeline gambar.** Angka jujurnya 3.21x (warna), 7.91x (grayscale), 3.33x (resize detektor). 100x hanya di `next_job`/`progress` antrian pada n = 40.000.
2. **`drain` 106–140x bergantung pada n.** Untuk antrian satu chapter (≤200 job) keuntungannya 2–4x; yang bebas-n adalah `progress` (O(n) → O(1)).
3. **Angka absolut `bench_core` tidak stabil** karena kotak dipakai bersama (122.79–125.67 ms/op untuk `decode_and_resize`). Yang dipakai untuk klaim selalu A/B satu-proses.
4. **Property test memakai harness sendiri, bukan `proptest`.** Alasan tertulis di `prop.rs`: build Android tidak boleh menarik crates.io index saat build; `proptest` menyeret belasan crate transitif. Harness-nya deterministik dan bisa replay per seed, yang merupakan sifat yang dibutuhkan untuk regression.
5. **Layout: tumpang tindih sisa adalah desain**, bukan bug tersisa. Lihat §4.1.
6. **Duplikasi logika layout Rust ↔ Kotlin** tetap ada (fallback). Kalau salah satu diubah tanpa yang lain, perilaku berbeda antar perangkat. Mitigasi sekarang: kedua sisi memakai algoritma identik dan test deterministik ada di sisi Rust; jangka panjang: hapus fallback setelah native terbukti selalu termuat (§6.1).
7. **`queue` tetap memakai satu `Mutex`** untuk seluruh state. Pada 40.000 job, drain 15–23 ms; kalau nanti antrian tumbuh ke ratusan ribu, sharding per chapter adalah langkah berikutnya — belum dibutuhkan oleh angka sekarang.
8. Tidak ada `git push`. Semua commit lokal di `perf-100x-rust`.

---

## 9. Sisa pekerjaan yang saya rekomendasikan

1. Jalankan `spotlessCheck` + `:app:compileDebugKotlin` + `testDebugUnitTest` di CI (satu-satunya perubahan Kotlin: `RustCoreBridge.kt`).
2. Tambahkan test Kotlin yang mengunci perilaku fallback `fallbackComputeBubbleLayouts` pada input §5.1, supaya kedua implementasi tidak bisa menyimpang tanpa ketahuan.
3. Kalau target 100x berikutnya dibutuhkan: `detect_bubble_candidates` masih 2.70 ms/op dan di dalamnya decode PNG + konversi luma mendominasi; integrasi `image` → `zune-jpeg`/`png` langsung bisa memotong decode, tetapi itu menambah dependensi baru dan harus diukur dulu, bukan diasumsikan.
4. Keputusan Anda untuk menghapus `fallbackComputeBubbleLayouts` (~150 baris) setelah ada bukti native selalu termuat.
