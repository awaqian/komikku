# FULL100-REPORT-webview — WebView → Rust

Sektor: WEBVIEW→RUST menuju Komikku 100% Rust.
Basis: branch `sub` commit `1a1ac648`. Worktree `~/workspace/komikku-full100-webview`,
branch `full100-webview`. Tidak push master, minify/R8 tidak diaktifkan,
data Kotlin vs Rust tidak dihapus.

## Yang dibangun

### 1. HTTP client Rust + cookie jar (`rust-core/src/web_client/mod.rs`)
- `web_fetch(url, user_agent, extra_headers, cookies_json)`: klien HTTP
  `ureq` 2.12 + rustls (tanpa OpenSSL, murni Rust, cocok cross-compile
  arm64), timeout connect 15 dtk / read 30 dtk, body dibatasi 8 MiB.
- Redirect diikuti manual (maks 10 hop) supaya `Set-Cookie` tiap hop masuk
  jar; resolusi redirect mempertahankan authority termasuk port non-default
  (bug port-hilang ditemukan dan diperbaiki saat uji live lokal).
- `CookieJar` sendiri, serialisasi JSON: parse `Set-Cookie` (Domain, Path,
  Secure, Max-Age), penolakan cookie domain asing (RFC 6265 §5.3), host-only
  vs domain cookie, urutan path terpanjang dulu (§5.4), cookie Secure hanya
  lewat https, kedaluwarsa dibuang, `Max-Age=0` menghapus.
- Proxy env dihormati untuk dev/VM, dilewati untuk localhost; di perangkat
  env kosong sehingga koneksi langsung.
- Kegagalan tidak panic: status 0 + `error` terisi, Kotlin fallback WebView.

### 2. Klasifikasi tantangan (`classify_challenge`)
Empat kelas: `None`, `CloudflareBrowser` (header `cf-mitigated: challenge`,
`challenges.cloudflare.com`, Turnstile, "Just a moment"), `InteractiveLogin`
(401/403 + field password), `BotWall` (captcha/robot/access denied).
`needs_webview()` benar untuk semua selain `None`: WebView Kotlin hanya
dipakai login interaktif dan tantangan browser asli, persis batas jujurnya —
tidak ada klaim bypass Cloudflare managed/Turnstile dari HTTP client.

### 3. Engine JS tertanam (`rust-core/src/web_client/js.rs`)
Interpreter JavaScript subset dalam Rust murni, tanpa dependensi baru:
lexer, parser (Pratt), interpreter dengan batas 2 juta langkah.
Didukung: var/let/const, function + arrow function, if/else, while, for,
return, throw, break/continue, array/object, member/index, aritmetika,
perbandingan, logika short-circuit, ternary, assignment majemuk, method
string/array yang dipakai skrip decoder (split/join/map/filter/sort/push
sekeluarga/slice/indexOf/includes/replace/trim/toLowerCase/toUpperCase/
charCodeAt/charAt), `JSON.parse/stringify`, `Math.*`, `parseInt/parseFloat`,
`String/Number/Boolean`, `String.fromCharCode`, `typeof`.
Tidak didukung: DOM, class, async/await, regex literal — skrip yang butuh itu
gagal bersih dan pemanggil fallback ke jalur Kotlin/WebView.

Kenapa bukan Boa: crate `boa_engine` tidak bisa diunduh di lingkungan ini
(transfer crates.io macet, "transfer too slow" berulang) dan pohon
dependensinya berat untuk APK. Engine in-tree membuat APK tidak menanggung
pohon dependensi JS sama sekali. Ini subset, bukan pengganti QuickJS penuh;
dicatat jujur sebagai batas sektor ini.

### 4. UniFFI + binding
Tiga ekspor baru di `uniffi_api.rs`: `web_fetch` (record `WebFetchRecord`:
status, final_url, body, set_cookies, cookies_json, challenge, error),
`web_eval_js`, `web_classify_challenge`. Binding Kotlin diregenerasi dari
lib gabungan.

### 5. Wire produksi + fallback WebView
- `RustCoreBridge.webFetchCookies(url, userAgent)`: fetch Rust; hanya
  mengembalikan Set-Cookie bila challenge = 0 dan status 2xx–3xx, selain itu
  null. `webEvalJs(script)` untuk skrip decoder ringan.
- `CloudflareInterceptor` menerima lambda opsional `rustWebFetch` (diinjeksi
  dari `AppModule` lewat `NetworkHelper`, karena bridge ada di modul app
  sedangkan interceptor di core/common). Saat tantangan Cloudflare terdeteksi,
  percobaan Rust jalan dulu: bila berhasil, cookie disimpan ke
  `AndroidCookieJar` dan request diulang tanpa membuka WebView. Bila Rust
  gagal/kena tantangan, alur WebView lama berjalan persis seperti sebelumnya.
- Login interaktif (EhLogin, Discord) dan WebViewScreen tidak disentuh:
  itu memang wilayah browser asli.

## Verifikasi
- `cargo test --offline` penuh: hijau (351 tes, termasuk 4 tes baru
  web_client: cookie jar domain/path/secure/expiry, klasifikasi tantangan,
  engine JS decoder, resolusi redirect).
- `cargo clippy --offline --all-targets -- -D warnings`: hijau.
- Uji live klien lawan server lokal (`examples/web_fetch_probe.rs`):
  `GET /start` → 302 + `Set-Cookie: cf_clearance=...` → `/manga` menerima
  header Cookie dari jar, status 200, challenge 0, JS
  `JSON.stringify({a:[1,2,3].map(x=>x*x)})` → `{"a":[1,4,9]}`.
- Uji live source eksternal (MangaDex API, example.com) dari VM ini gagal
  di proxy egress VM: ureq CONNECT ditolak/timeout, koneksi langsung kena
  TLS corrupt dari intercept proxy. Itu blocker lingkungan VM, bukan klien;
  di perangkat koneksi langsung. Bukti eksternal harus diulang dari
  perangkat/CI saat integrasi.
- Kotlin belum dikompilasi lokal (VM tanpa JDK); risiko ktlint/spotless
  untuk integrator/CI, pola wire mengikuti sektor sebelumnya.

## Batas jujur / belum dikerjakan
- Cloudflare managed challenge dan Turnstile tetap butuh WebView; sektor ini
  mengurangi pembukaan WebView, bukan menghapusnya untuk host itu.
- Engine JS subset: skrip source yang memakai DOM/class/async/regex literal
  belum jalan; QuickJS Kotlin belum digantikan penuh.
- Cookie jar Rust belum disinkronkan dua arah dengan `AndroidCookieJar`
  selain Set-Cookie hasil fetch yang disimpan balik; jar JSON per panggilan
  belum dipersistensi app.
- Fetch Rust hanya GET; POST source (login form, pencarian POST) belum ada.
- Belum ada bench on-device arm64; angka host tidak diklaim sebagai angka HP.

## File berubah
- Baru: `rust-core/src/web_client/mod.rs`, `rust-core/src/web_client/js.rs`,
  `rust-core/examples/web_fetch_probe.rs`, laporan ini.
- Diubah: `rust-core/Cargo.toml` (+ureq), `rust-core/Cargo.lock`,
  `rust-core/src/lib.rs`, `rust-core/src/uniffi_api.rs`, binding UniFFI
  Kotlin, `RustCoreBridge.kt`, `AppModule.kt`, `NetworkHelper.kt`,
  `CloudflareInterceptor.kt`.
