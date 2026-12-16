# FULL100-REPORT-ocr — ONNX OCR Rust menggantikan ML Kit

Sektor OCR menuju Komikku 100% Rust. Basis branch `sub` commit `1a1ac648`,
worktree `~/workspace/komikku-full100-ocr`, branch `full100-ocr`. Tidak push
master, data Kotlin vs Rust tidak dihapus, minify/R8 tidak diaktifkan.

## Yang dibangun

Pipeline translate tetap sama persis dari sisi pengguna: OCR on-device → hanya
teks yang dikirim ke LLM (`/v1/chat/completions`) → overlay. Gambar halaman
tidak pernah meninggalkan HP, sama seperti jalur ML Kit sebelumnya.

### Rust: `rust-core/src/onnx_ocr.rs` (baru)

OCR PP-OCR (DBNet detection + CRNN/CTC recognition) murni Rust dengan runtime
ONNX `tract-onnx` (feature cargo `onnx-ocr`, ikut default). Tract dipilih
karena murni Rust: tidak ada `.so` native tambahan di APK, kode yang sama
jalan di arm64 Android dan di host untuk tes/bench. Alternatif `ort`
(onnxruntime) ditolak karena menarik binary native per-ABI dan unduhan saat
build.

Kontrak model (ekspor PP-OCRv3/v4, mis. RapidOCR `*_det_infer.onnx` +
`*_rec_infer.onnx` + `*_dict.txt`):

- Deteksi: input `1x3xHxW` f32 normalisasi ImageNet, sisi terpanjang dibatasi
  960 dan dibulatkan kelipatan 32; output peta probabilitas teks `1x1xHxW`.
- Pengenalan: input `1x3x48x320` f32 di `[-1, 1]`; output CTC `1xTxC`,
  kelas 0 = blank, lalu urutan charset, kelas terakhir spasi (konvensi
  PaddleOCR).

Semua tahap selain dua panggilan tract adalah Rust biasa yang teruji unit:

- `preprocess_det` / `det_input_size` — resize + normalisasi tensor deteksi.
- `db_postprocess` — threshold 0.3, komponen terhubung 4-arah, saring mean
  probabilitas < 0.6, ekspansi unclip 1.5×, urutan baca, cap 64 box.
- `crop_box` — crop per box; crop tinggi-sempit (teks vertikal manga)
  dirotasi 90° sebelum dikenali, rect yang dilaporkan tetap tidak terotasi.
- `preprocess_rec` — tinggi 48, lebar proporsional cap 320, padding putih.
- `parse_charset` / `ctc_decode` — greedy CTC, collapse repeat, skip blank,
  terima logits mentah maupun probabilitas, confidence = rata-rata prob
  pemenang. Blok < 2 karakter dibuang (lantai SFX yang sama dengan merger).
- `score_texts` — skor pemilihan engine yang identik dengan sweep ML Kit di
  Kotlin (`karakter + 2 × karakter CJK`), supaya hasil ONNX dan ML Kit bisa
  dibandingkan dengan penggaris yang sama, di bench maupun saat runtime.
- Model di-cache per path (`OnceLock<Mutex<HashMap>>`), jadi model hanya
  dimuat sekali per proses. Kegagalan apa pun (model hilang, feature mati,
  decode gagal) mengembalikan `Err`, bukan panic menyeberangi bridge.

### UniFFI + bridge Kotlin

- Record baru `OnnxOcrRequest` / `OnnxOcrBlock` / `OnnxOcrPageResult` dan
  ekspor `onnx_ocr_batch` di `uniffi_api.rs`. Path model berupa file biasa
  (`filesDir/onnx-ocr/det.onnx|rec.onnx|dict.txt`) supaya byte model tidak
  menyeberangi UniFFI. Halaman yang gagal kembali dengan `engine` kosong —
  itu isyarat fallback per halaman.
- `RustCoreBridge.onnxOcrPage(...)` mengembalikan `List<RustOnnxOcrBlock>?`;
  `null` = native/model/inferensi gagal, caller fallback ML Kit. List kosong
  adalah hasil sah "tidak ada teks".
- Binding Kotlin diregenerasi dari cdylib gabungan (lihat verifikasi).

### Wire produksi + fallback ML Kit

`PageOcrEngine` sekarang menerima `onnxModelDir` (diisi
`ChapterTranslationManager` dari `context.filesDir/onnx-ocr`). Urutannya:

1. Deteksi bubble Rust (sudah ada sebelumnya).
2. **ONNX OCR dulu** bila ketiga file model ada dan hasilnya tidak kosong →
   engine dilaporkan `onnx-ppocr`, blok digabung ke bubble lewat
   `OcrRegionMerger` yang sama.
3. **Fallback ML Kit** (ja → ko → zh → latin, sweep skor yang sama) bila
   model tidak ada, native gagal, atau ONNX tidak menemukan teks.

Tanpa file model, perilaku persis seperti sebelum sektor ini. Dependensi ML
Kit **belum** dicabut dari `app/build.gradle.kts` — itu langkah terakhir
setelah model terbukti di perangkat (lihat kejujuran di bawah); mencabutnya
sekarang akan mematikan OCR untuk semua pengguna yang belum punya model.

## Bench akurasi/kecepatan lawan ML Kit — jujur

Inferensi nyata **sudah dijalankan** di host dengan model PP-OCRv4 Mandarin
dari paket PyPI `rapidocr-onnxruntime` 1.4.4 (det 4,7 MB + rec 10,9 MB,
charset diekstrak dari metadata model), halaman sintetis 800×600 berisi
4 baris teks render (3 Mandarin + 1 Latin), build debug host x86, VM load
tinggi:

```
recognize_page: 4 blocks in 30422 ms (termasuk muat+optimasi 2 model), score 106
  ，你好世界这是一个测试        (asli: 你好世界这是一个测试)
  漫曲翻译测试员面。            (asli: 漫画翻译测试页面)
  Helo KomkuOCR 123            (asli: Hello Komikku OCR 123)
  今大大气很好我们去学校        (asli: 今天天气很好我们去学校)
```

Jadi pipeline ujung-ke-ujung terbukti: deteksi menemukan 4/4 baris, teks
terbaca dengan beberapa salah karakter (model Mandarin mobile, bukan model
Jepang; halaman render font serif, bukan manga asli). Temuan penting:
ekspor Paddle2ONNX menamai dimensi dinamis `p2o.DynamicDimension.N` yang
ditolak parser simbol tract — loader menulis ulang nama itu in-place
(panjang byte sama) sebelum parse.

Yang **belum** terbukti:

- **Model belum dibundel ke app.** File model di atas hanya untuk bench host;
  tidak ada `det.onnx`/`rec.onnx`/`dict.txt` yang masuk repo/APK, dan jalur
  unduh/bundel model Jepang belum ditentukan. Tanpa model di
  `filesDir/onnx-ocr/`, app tetap memakai ML Kit persis seperti sebelumnya.
- **Kecepatan belum terukur adil.** 30,4 detik di atas adalah build debug
  host termasuk muat model pertama; tahap murni Rust (debug, load tinggi):
  preprocess_det ±0,8–1,1 dtk/iterasi, db_postprocess ±37 ms,
  preprocess_rec ±15 ms, ctc_decode 80×2002 ±4 ms. Angka release arm64 di
  perangkat yang menentukan, dan itu belum dijalankan. ML Kit di perangkat
  biasanya jauh di bawah 1 detik/halaman untuk sweep yang menang cepat;
  ONNX harus membuktikan bisa mendekati itu dalam release sebelum ML Kit
  dicabut.
- Perbandingan akurasi yang adil lawan ML Kit butuh model PP-OCR Jepang +
  halaman manga asli yang sama di perangkat arm64 dengan skor `score_texts`
  yang sama. Teks vertikal Jepang adalah risiko akurasi terbesar (rotasi
  crop membantu, tapi model rec horizontal tetap bukan model vertikal).
  Karena itu fallback ML Kit dipertahankan sampai terbukti.

## Verifikasi

- `cargo test --offline --lib onnx_ocr`: **11 lulus** (unit + 2 proptest:
  CTC tidak pernah mengeluarkan blank/melebihi langkah waktu; box DB selalu
  di dalam peta probabilitas).
- `cargo test --offline --lib` penuh: **358 lulus, 0 gagal**.
- `cargo clippy --offline --all-targets -- -D warnings`: **hijau**
  (tract-onnx 0.21.20 ikut terkompilasi).
- Binding Kotlin diregenerasi dari cdylib debug (`generate-bindings.sh`,
  `--no-format`): `onnxOcrBatch` + 3 record baru masuk, diff aditif
  266 baris.
- Bench/inferensi nyata: lihat bagian bench di atas
  (`rust-core/examples/onnx_ocr_bench.rs`).
- Kotlin belum dikompilasi lokal (VM tanpa JDK) — risiko ktlint/spotless
  untuk integrator/CI, pola yang sama dengan gelombang sebelumnya.
  `Cargo.lock` bertambah ±1.020 baris dependensi tract.

## Sisa pekerjaan menuju cabut ML Kit

1. Bundel/unduh model PP-OCR (det + rec Jepang, lalu ko/zh/latin) ke
   `filesDir/onnx-ocr/` — tentukan sumber unduhan dan lisensi file model.
2. Tes perangkat arm64: akurasi + waktu per halaman lawan ML Kit, halaman
   vertikal termasuk.
3. Bila setara: cabut 4 dependensi ML Kit dari `libs.versions.toml` +
   `app/build.gradle.kts`, hapus sweep Kotlin, `PageOcrEngine` tinggal
   pemanggil Rust.
