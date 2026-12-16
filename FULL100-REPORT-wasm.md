# FULL100-REPORT-wasm — sektor WASM SOURCE menuju Komikku 100% Rust

Basis: branch `sub` commit `1a1ac648` (wave4), worktree
`~/workspace/komikku-full100-wasm`, branch `full100-wasm`.
Perintah user: lanjutkan 100% Rust sesudah wave4 bagus; master hanya diisi
versi 100%, keadaan ±70% tetap di `sub`. Sektor ini mengganti pemuat
ekstensi APK dengan modul source WASM Rust. Minify/R8 tidak diaktifkan,
data Kotlin vs Rust tidak dihapus, tidak push master.

## Yang dibangun

### 1. Host WASM Rust di app (`rust-core/src/wasm_source.rs`, feature `wasm-host`)

- Runtime `wasmi` 0.47: interpreter WASM murni Rust. Dipilih atas
  wasmtime/wasmer karena JIT butuh halaman writable+executable yang
  dilarang Android modern untuk kode app; interpreter jalan di arm64-v8a
  sama seperti sisa rust-core, deterministik, tanpa FFI C.
- Format modul `komikku-wasm-source/1` (dokumen:
  `rust-core/wasm-sources/README.md`): ekspor `memory`, `alloc`, `dealloc`,
  `handle(ptr,len) -> u64` (packing ptr/len), request/response JSON UTF-8.
- Aksi: `manifest`, `request` (guest merencanakan URL+header), `parse`
  (guest mem-parse body yang di-fetch host). Guest murni: tanpa jaringan,
  file, jam. Host fetch memakai client app (Cloudflare, cookie), jadi modul
  yang sama persis bisa jalan di HP dan di Worker katalog/gateway.
- Sandbox: instance segar per panggilan, fuel cap 200 juta, cap ukuran
  modul 8 MB dan respons 16 MB. Semua kegagalan kembali sebagai
  `{"error":...}` supaya pemanggil fallback, bukan crash.
- UniFFI: `ffi_wasm_source_call` + `ffi_wasm_source_manifest` di
  `uniffi_api.rs`, facade `RustCoreBridge.wasmSourceCall/Manifest`
  (null bila native absen, pola sektor sebelumnya).
  **Binding Kotlin belum diregenerasi lokal** (crates.io di VM sangat lambat,
  lock cargo dipakai sektor lain): integrator wajib regenerasi binding +
  `cargo update` untuk wasmi di `rust-core/Cargo.lock` sebelum CI, sama
  seperti pola integrasi gelombang sebelumnya.

### 2. Modul Mangabat-plus pertama (`rust-core/wasm-sources/mangabat/`)

Tulis ulang `awaqian/mangabat-plus` (keiyoushi MangaBox + multi-mirror +
DoH) jadi crate Rust tanpa dependensi, target `wasm32-unknown-unknown`,
hasil **72.479 byte** ter-commit sebagai aset katalog bawaan
`app/src/main/assets/wasm-sources/mangabat.wasm`.

- Manifest setara plus: nama Mangabat, lang en, mirror
  `www.mangabats.com` + `mangabats.com`, host DoH dua mirror itu, endpoint
  DoH Cloudflare lalu Google, retry codes 403/429/500/502/503/504,
  supportsLatest.
- Request plan: popular `/manga-list/hot-manga?page=N`, latest
  `/manga-list/latest-manga?page=N`, search `/search/story/<query_underscore>`,
  details URL manga, chapters API MangaBox `/api/manga/<slug>/chapters`
  (terverifikasi di README mangabat-plus), pages URL chapter, header Referer.
- Parse: listing MangaBox (dedup slug, judul dari title/alt, thumbnail,
  hasNext), details (judul/author/status/genres/deskripsi/thumbnail),
  chapters JSON API maupun HTML fallback (nomor chapter dari slug),
  pages (URL gambar urutan dokumen, logo/avatar/banner disaring, dedup).
- Scanner HTML/JSON tangan tanpa regex/crate, toleran markup berubah.

### 3. Wire katalog berdampingan ekstensi APK

- `app/.../source/wasm/WasmSource.kt`: `WasmSource : HttpSource` cangkang
  tipis — request/parse semua lewat modul WASM via bridge, HTTP lewat client
  app, interceptor failover mirror setara Mangabat-plus (GET gagal
  DNS/timeout/403/429/5xx dicoba mirror lain, path+query sama).
- `WasmSourceCatalog`: muat modul dari aset bawaan
  `assets/wasm-sources/*.wasm` + modul terpasang user
  `filesDir/wasm-sources/*.wasm`, validasi manifest, modul rusak dilewati.
- `AndroidSourceManager`: katalog WASM didaftarkan sesudah ekstensi APK;
  **ekstensi APK dengan id sama menang**, modul WASM jadi fallback bila
  ekstensi tidak ada. Jadi source WASM hidup berdampingan, tidak merebut
  library user yang sudah jalan.

## Tes lawan source asli / bukti

- Guest: `cargo test` modul Mangabat **4/4 lulus** (listing+dedup,
  chapters JSON+HTML, pages urutan+filter, request plan+manifest) memakai
  fixture struktur MangaBox/API yang sama dengan ekstensi plus.
- Host+guest roundtrip nyata: `wasm_source.rs` yang sama dikompilasi lawan
  wasmi 0.47.2 dan menjalankan `mangabat.wasm` aset: **2/2 lulus**
  (tolak sampah; manifest + plan chapters + parse listing + parse pages).
  Dijalankan di crate scratch karena lock cargo VM dipakai sektor paralel
  dan crates.io lambat; tes yang sama ter-commit di `wasm_source.rs`
  untuk CI/integrator (`cargo test wasm_source`).
- Modul terverifikasi byte: magic `\0asm`, ekspor memory/alloc/dealloc/handle.

## Jujur yang belum terbukti

- **Belum tes live lawan mangabats.com dari VM ini** (curl langsung gagal
  koneksi dari VM; situs juga bisa Cloudflare-challenge dari IP datacenter).
  Parser dibuktikan lawan fixture struktur MangaBox + API chapters yang
  terdokumentasi di mangabat-plus, bukan halaman live. Vonis: tes perangkat
  sesudah integrasi, bandingkan popular/latest/search/chapter/pages lawan
  ekstensi APK Mangabat-plus di HP user.
- DoH per-source belum di-wire sebagai resolver khusus: manifest membawa
  dohHosts/dohEndpoints, host memakai resolver DoH global client app.
  Failover mirror sudah di-wire penuh. Pin resolver per host = pekerjaan
  integrator bila mau paritas persis MangabatDns.
- Merge-split-images dan alt-CDN interceptor tema MangaBox belum ditulis
  ulang (gambar `.webp` rate-limit juga belum); dicatat sebagai sisa paritas.
- Binding UniFFI + Cargo.lock wasmi belum diregenerasi lokal (alasan di
  atas); Kotlin belum dikompilasi lokal (VM tanpa JDK) — risiko ktlint/
  spotless untuk integrator/CI, pola yang sama dengan gelombang sebelumnya.
- APK size: wasmi menambah ukuran `.so` rust-core (belum diukur, build
  arm64 di CI); modul Mangabat sendiri 72 KB.

## Langkah integrator

1. `cargo update` (wasmi masuk lock), regenerasi binding UniFFI, spotless.
2. CI + Build Debug APK hijau, ukur delta ukuran APK arm64.
3. Tes perangkat: Mangabat WASM muncul di Browse tanpa ekstensi APK,
   popular/search/baca/unduh; pasang ekstensi APK Mangabat dan pastikan
   ekstensi menang (fallback berdampingan), lepas lagi dan WASM kembali.
4. Worker katalog: modul yang sama di-deploy sebagai endpoint source
   (cron worker mingguan yang sudah terpasang) untuk source berikutnya.
