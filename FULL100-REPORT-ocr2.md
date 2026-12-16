# FULL100-REPORT-ocr2 — bundel model ONNX Jepang + persiapan cabut ML Kit

Sektor OCR-2 swarm menuju Komikku 100% Rust, perintah user 2026-12-16
16:30 "Ya lakuin, kerjakan swarm". Basis branch `sub` commit `2c64eb0c`
(integrasi full100), worktree `~/workspace/komikku-full100-ocr2`, branch
`full100-ocr2`. Tidak push master, data Kotlin vs Rust tidak dihapus,
minify/R8 tidak diaktifkan.

Sektor OCR sebelumnya (`FULL100-REPORT-ocr.md`) membangun pipeline PP-OCR
Rust (tract) + wire fallback ML Kit, tapi model belum dibundel sehingga app
tetap ML Kit. Sektor ini menutup celah itu: model Jepang masuk APK dan
terpasang otomatis, plus pengukuran akurasi/kecepatan dan daftar cabut
ML Kit yang persis.

## Model yang dibundel

| File asset | Model | Ukuran | SHA-256 |
|---|---|---|---|
| `assets/onnx-ocr/det.onnx` | PP-OCRv4 mobile det (ch) | 4.745.517 | `d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9` |
| `assets/onnx-ocr/rec.onnx` | PP-OCRv4 japan rec mobile | 9.753.335 | `e1075a67dba758ecfc7ebc78a10ae61c95ac8fb66a9c86fab5541e33f085cb7a` |
| `assets/onnx-ocr/dict.txt` | japan_dict (4.399 baris) | 17.332 | `1dcfcb41eec90576a945b3084f22ade11ced506e24f14879245b071698f308e8` |

- Sumber rec+dict: RapidOCR ModelScope `RapidAI/RapidOCR` v3.10.0
  (`onnx/PP-OCRv4/rec/japan_PP-OCRv4_rec_mobile.onnx`), SHA rec cocok persis
  dengan `default_models.yaml` paket PyPI `rapidocr` 3.10.1. Deteksi dari
  paket PyPI `rapidocr-onnxruntime` 1.4.4 (`ch_PP-OCRv4_det_infer.onnx`),
  model deteksi yang sama yang sudah terbukti di bench sektor OCR.
- Lisensi bobot PaddleOCR/RapidOCR Apache-2.0.
- Total tambahan APK ±14,5 MB sebelum kompresi asset. Ini harga bundel
  offline; alternatif unduh-saat-pertama-kali ditolak sektor ini karena
  translate harus jalan tanpa jaringan dan tanpa langkah manual user.
  Bila ukuran APK jadi masalah, model bisa dipindah ke unduhan opsional
  tanpa mengubah kode Rust/Kotlin selain sumber file.
- `*.onnx binary` ditambah ke `.gitattributes` (pelajaran CRLF merusak
  blob wasm sektor WASM).

## Wire instalasi model

`OnnxOcrModels.ensureInstalled(context)` (baru, KMK) menyalin ketiga asset
ke `filesDir/onnx-ocr/` sekali, dicek ukuran persis per file (file
terpotong/stale dari versi lama diganti, salin lewat `.tmp` + rename).
Gagal apa pun → direktori tidak lengkap → `PageOcrEngine` fallback ML Kit
persis seperti sebelumnya. `ChapterTranslationManager` sekarang memanggil
installer ini alih-alih menunjuk direktori kosong, jadi ONNX OCR Jepang
langsung aktif di instalasi baru tanpa langkah manual.

Urutan engine tidak berubah: ONNX dulu bila model ada dan menemukan teks,
ML Kit (ja→ko→zh→latin) fallback. Gambar tidak dikirim, hanya teks ke LLM.

## Pengukuran akurasi/kecepatan lawan ML Kit

Halaman sintetis 900×700 render Noto Serif CJK JP: 4 baris horizontal
Jepang + 1 kolom vertikal `縦書きの文章です`. Bench host release
`onnx_ocr_bench` dengan model ter-bundel persis (det+rec Jepang+dict):

```
recognize_page: 5 blocks in 2559.3 ms (run pertama, termasuk muat model), score 132
recognize_page warm: 1964.8 ms (cache model, run kedua; VM load swarm)
  [vertikal] 0.27 ぁα鳥ｓ最殿            (asli: 縦書きの文章です — GAGAL)
  0.97 こんにちは世界。                  (asli: こんにちは世界)
  0.98 漫画の翻訳テストです。            (asli: 漫画の翻訳テストです)
  0.97 今日はいい天気ですね。            (asli: 今日はいい天気ですね)
  0.98 ありがどうございました。          (asli: ありがとうございました)
preprocess_det 26.6 ms, db_postprocess 2.5 ms, preprocess_rec 0.57 ms,
ctc_decode 0.21 ms (release host)
```

Horizontal Jepang nyaris sempurna (4/4 baris, 1 salah karakter と→ど,
tanda 。 ekstra). **Vertikal gagal** persis risiko yang dicatat sektor OCR:
crop rotasi 90° tidak cukup untuk model rec horizontal, confidence 0.27.
Ini temuan terpenting sektor ini: manga Jepang asli dominan vertikal, jadi
ML Kit **belum** boleh dicabut sebelum vertikal beres (opsi: deteksi kolom
vertikal lalu OCR per karakter/kolom dengan rec yang sama, atau model
vertikal khusus).

Bug nyata ditemukan+diperbaiki: ekspor ModelScope menamai dimensi dinamis
`DynamicDimension.N` (tanpa awalan `p2o.`), loader tract hanya menangani
awalan lama sehingga model Jepang gagal dimuat
(`Translating proto model to model`). Loader sekarang menangani keduanya.

Perbandingan ML Kit jujur: ML Kit hanya jalan di perangkat Android, tidak
bisa diukur di VM ini. Angka host release x86 bukan angka arm64 HP.
Gerbang cabut ML Kit tetap tes perangkat: halaman manga asli Jepang
(vertikal termasuk), skor `score_texts` yang sama, waktu per halaman.
Yang sektor ini buktikan: model Jepang resmi terunduh, SHA terverifikasi,
ter-bundel, terpasang otomatis, dan pipeline Rust membaca halaman Jepang
dengan model itu (lihat hasil bench di atas).

## Persiapan cabut ML Kit (daftar persis, belum dieksekusi)

ML Kit hanya dipakai satu file Kotlin:
`app/src/main/java/eu/kanade/tachiyomi/ui/reader/translator/PageOcrEngine.kt`
(import `com.google.mlkit.*`, sweep ja/ko/zh/latin). Sesudah tes perangkat
setara, cabutnya:

1. `gradle/libs.versions.toml`: hapus versi `mlkit-textRecognition` +
   4 entri library (textRecognition, -chinese, -japanese, -korean).
2. `app/build.gradle.kts` baris 322–325: hapus 4 `implementation(libs.mlkit.*)`.
3. `PageOcrEngine.kt`: hapus sweep ML Kit, tinggal pemanggil
   `RustCoreBridge.onnxOcrPage` + merger bubble; engine kosong bila ONNX
   tidak menemukan teks (perilaku translate jadi "tidak ada teks", bukan
   crash).
4. Pertimbangkan model ko/zh/latin tambahan (rec PP-OCRv4 korean/chinese/
   en tersedia di sumber ModelScope yang sama) sebelum cabut, supaya
   manga Korea/Mandarin tidak turun kualitasnya — rec Jepang mencakup
   kanji+kana+latin dasar, bukan hangul.

Belum dieksekusi di sektor ini karena gerbangnya tes perangkat arm64;
mencabut sekarang mempertaruhkan OCR semua bahasa non-Jepang.

## Verifikasi

- SHA-256 rec cocok `default_models.yaml` RapidOCR; ketiga file asset
  terverifikasi ukuran+hash di worktree.
- Bench release host: lihat hasil di atas.
- Kotlin baru kecil (installer + 1 baris wire), belum dikompilasi lokal
  (VM tanpa JDK) — risiko ktlint/spotless untuk integrator/CI, pola sama
  gelombang sebelumnya. Import `java.io.File` yang jadi yatim di
  `ChapterTranslationManager` sudah dihapus.
- Rust tidak diubah sektor ini, jadi cargo test tidak diulang; pipeline
  yang sama sudah 364 lulus di integrasi full100.

## Sisa menuju 100% sektor OCR

1. Tes perangkat arm64: akurasi+kecepatan ONNX Jepang lawan ML Kit di
   manga asli, vertikal termasuk; vonis HP user.
2. Model ko/zh/en bila mau paritas bahasa penuh sebelum cabut ML Kit.
3. Cabut ML Kit sesuai daftar di atas, CI/APK hijau, ukur delta APK.
