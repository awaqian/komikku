# FULL100-REPORT-wasm2 — swarm WASM-2 menuju Komikku 100% Rust

Basis terverifikasi remote: branch `sub` commit `2c64eb0c`
(`git ls-remote origin sub`), worktree `~/workspace/komikku-full100-wasm2`,
branch `full100-wasm2` di-reset ke `2c64eb0c`. Perintah user 2026-12-16
16:30 "Ya lakuin, kerjakan swarm" melanjutkan 100% Rust sesudah integrasi
full100 (WASM Mangabat + HTTP/JS + ONNX OCR + prototipe UI Slint) hijau di
`sub`. Master tetap kosong sampai 100% terbukti. Minify/R8 tidak diaktifkan,
data Kotlin vs Rust (laporan bench, BATCH/RUSTWAVE/FULL100-REPORT, worktree/
branch sektor) tidak dihapus, tidak push master.

## Yang dibangun

### 1. Modul WASM MangaDex (`rust-core/wasm-sources/mangadex/`)

Crate Rust tanpa dependensi, pola Mangabat persis (`cdylib+rlib`,
opt-level s, LTO, strip, panic abort), ABI `komikku-wasm-source/1`
(`memory/alloc/dealloc/handle`, JSON request/response, guest murni tanpa
jaringan/file/jam — host yang fetch, modul sama jalan di HP dan Worker).

- Manifest: MangaDex, `en`, versionId 1, baseUrl `https://mangadex.org`,
  dohHosts mangadex/api/uploads, retryCodes 429/500/502/503/504,
  supportsLatest true.
- Request plan `api.mangadex.org`: popular `order[followedCount]=desc`,
  latest `order[latestUploadedChapter]=desc`, search `title=` percent-encoded
  + relevance; ketiganya limit 32, offset per page, `includes[]=cover_art`,
  `availableTranslatedLanguage[]=en`, contentRating safe+suggestive.
  Details `/manga/<id>?includes[]=cover_art/author/artist`; chapters
  `/manga/<id>/feed` limit 500, `translatedLanguage[]=en`,
  `includeEmptyPages=0`, order volume+chapter desc; pages
  `/at-home/server/<chapterId>`. ID diekstrak sebagai UUID dari url
  `/title/<id>`, `/chapter/<id>`, url penuh, atau id telanjang.
- Parser JSON tangan rekursif toleran (escape `\u` + surrogate pair, depth
  cap 100), dipakai juga untuk envelope `handle`.
- Listing: url `/title/<id>`, judul en → fallback ja-ro/ko-ro/zh-ro/ja/ko/zh
  → nilai pertama → altTitles, cover
  `uploads.mangadex.org/covers/<id>/<file>.256.jpg`, hasNext dari
  `offset+limit < total`.
- Details: title/author/artist dari relasi (dedup, gabung koma), description
  en/fallback, genre dari tags `name.en` dedup, status ongoing=1/completed=2/
  cancelled=5/hiatus=6 sesuai SManga, thumbnail cover.
- Chapters: `externalUrl` non-kosong di-skip, nama `Chapter N - judul` /
  `Chapter N` / `Oneshot` bila chapter null, number numerik (10.5 tetap
  10.5, null → -1), url `/chapter/<id>`.
- Pages: `<baseUrl>/data/<hash>/<file>` urut dokumen; fallback `data-saver`
  hanya bila `data` kosong.
- Aset ter-commit `app/src/main/assets/wasm-sources/mangadex.wasm`
  **103.346 byte**, sha256
  `67fefb2c14411e40543251db0b7a7e5450116a874aa66e32bda032ac0cfd652d`,
  magic `\0asm` + ekspor `memory/alloc/dealloc/handle` terkonfirmasi.

### 2. Modul WASM Asura Scans (`rust-core/wasm-sources/asurascans/`)

Source populer kedua, pola yang sama, tanpa dependensi.

- Manifest: Asura Scans, `en`, supportsLatest true, base
  `https://asuracomic.net`, mirror `www`, DoH hosts/endpoints, retryCodes
  403/429/500/502/503/504.
- Request plan: popular `/series?page=N&order=rating`, latest
  `order=update`, search `/series?page=N&name=<url-encoded>`, details/
  chapters = URL seri, pages = URL chapter, header Referer.
- Parse scanner HTML tangan toleran: listing dedup slug (link chapter
  disaring), judul dari `alt`/`h3`/`title`, thumbnail termasuk unwrap
  `/_next/image?url=…`, hasNext; details `h1`/`og:*`, Author/Artist/Status
  (SManga 1/2/5/6)/Genres/Synopsis; chapters dedup, nomor dari ekor URL
  termasuk desimal `250.5`, urutan dokumen, fallback URL escaped `\/` di
  `__NEXT_DATA__`; pages urutan `<img>`/`data-src`/`srcset`, saring
  logo/banner/avatar/icon/cover/thumbnail, fallback URL gambar mentah di
  `__NEXT_DATA__` bila tak ada `<img>`.
- Aset ter-commit `app/src/main/assets/wasm-sources/asurascans.wasm`
  **106.428 byte**, sha256
  `a82180c133594e958eea1a8af29fc78db8d17d54dcfc19edc8cd3845b224aec6`.

Katalog sekarang tiga modul bawaan: mangabat 72.479 + mangadex 103.346 +
asurascans 106.428 byte. `WasmSourceCatalog` yang sudah ada memuat semua
`assets/wasm-sources/*.wasm` otomatis, jadi tidak perlu wire Kotlin baru
untuk kedua modul ini.

### 3. Siapkan cabut pemuat ekstensi APK (staged, belum dicabut)

- Manifest baru `"preferWasm": true` (opt-in per modul): `WasmSource`
  membaca flag-nya, `AndroidSourceManager` mendaftarkan modul preferWasm
  **menggantikan** ekstensi APK dengan id source yang sama. Default tetap
  perilaku lama: ekstensi APK menang, WASM fallback. Perubahan dibungkus
  marker `// KMK full100-wasm2`.
- Jalur cabut bertahap: source yang modul WASM-nya lulus tes live lawan
  ekstensi aslinya di-flip `preferWasm`, satu per satu; pemuat ekstensi APK
  baru dihapus bila semua source terpasang user punya modul WASM. Yang akan
  terhapus saat itu: `extension/util/ExtensionLoader.kt` (464 baris),
  `ExtensionManager.kt` (508 baris), installer (PackageInstaller/Shizuku),
  UI Extensions, dan domain extension — total ±3.834 baris Kotlin di pohon
  `*extension*`. Belum ada yang dihapus di sektor ini: menghapus sekarang
  akan membunuh 1.731 ekstensi Keiyoushi yang belum punya modul WASM.
- `rust-core/wasm-sources/README.md` diperbarui: daftar modul + arti
  preferWasm + jalur penghapusan loader.

## Tes / bukti

Diverifikasi ulang oleh koordinator sesudah kedua worker selesai:

- `cargo test` mangadex **6/6 lulus** (fixture realistis listing/details/
  feed/at-home, external-skip, hasNext dua arah, request plan semua kind,
  envelope handle).
- `cargo test` asurascans **5/5 lulus** (grid seri, details, chapters+
  dedup+desimal, pages+filter+fallback, manifest/request).
- `cargo test` mangabat **4/4 lulus** (regresi modul pertama).
- Build release `wasm32-unknown-unknown` kedua modul sukses, aset di atas
  terverifikasi ukuran + sha256 dari disk.

## Jujur belum terbukti / batas

- **Belum tes live lawan situs asli** untuk kedua modul baru. MangaDex
  parser lawan fixture API terdokumentasi; feed chapters satu request maks
  500 chapter (manga >500 chapter en butuh host memanggil page berikutnya —
  ABI belum punya mekanisme itu). Asura: parameter `order=rating/update`
  dan `name=`, bentuk grid/label details, kelengkapan daftar chapter di
  HTML awal vs lazy-load, host CDN reader, dan lolos Cloudflare dari host
  app semuanya belum terbukti; ada klaim belum terverifikasi Asura pindah
  kembali ke `asurascans.com` pada 2026 — cek domain aktif sebelum rilis.
- Kedua modul belum `preferWasm`: ekstensi APK MangaDex/Asura yang terpasang
  tetap menang sampai tes live perangkat membuktikan modul setara.
- Kotlin belum dikompilasi lokal (VM tanpa JDK) — perubahan preferWasm
  risiko ktlint/spotless untuk integrator/CI, pola sektor sebelumnya.
- Ini belum 100% Rust: 137 layar Compose, pemuat ekstensi APK, WebView
  login, dan ML Kit fallback masih hidup. Master tetap kosong.
