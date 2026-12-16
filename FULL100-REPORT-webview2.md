# FULL100-REPORT-webview2 — Sisa WebView ke Rust

Sektor: WEBVIEW-2 menuju Komikku 100% Rust (swarm, perintah user
"Ya lakuin, kerjakan swarm" 2026-12-16 16:30).
Basis: branch `sub` commit `2c64eb0c`. Worktree
`~/workspace/komikku-full100-webview2`, branch `full100-webview2`.
Tidak push master, minify/R8 tidak diaktifkan, data Kotlin vs Rust
(laporan bench, BATCH/RUSTWAVE/FULL100-REPORT lama, worktree/branch
sektor) tidak dihapus.

Sektor webview pertama menyisakan empat lubang, dicatat jujur di
`FULL100-REPORT-webview.md`: login interaktif masih WebView, cookie jar
Rust belum sinkron dua arah/persistensi, fetch hanya GET, engine JS
subset tanpa regex/template/try-catch. Sektor ini menutup keempatnya
sebisa mungkin di jalur Rust, dengan fallback WebView/Kotlin tetap utuh
untuk yang memang menuntut browser asli.

## 1. Fetch POST + request umum (`web_client::web_request`)

- `WebRequest { method, url, body, content_type }` dan
  `web_request(request, ua, headers, cookies_json)`: GET/POST/PUT/PATCH/
  DELETE/HEAD lewat ureq+rustls yang sama, body mentah (form
  `application/x-www-form-urlencoded`, JSON, dll), header ekstra bebas.
- Semantik redirect browser: 303 selalu jadi GET, 301/302 mengubah POST
  jadi GET (body dibuang), 307/308 mempertahankan method+body. Cookie
  tiap hop tetap masuk jar.
- `web_fetch` lama sekarang pembungkus GET di atas `web_request`,
  perilaku dan tanda tangan tidak berubah.
- `form_encode(pairs)`: encoding form-urlencoded persis (spasi `+`,
  persen-encoding byte UTF-8).
- UniFFI `web_request(method, url, ua, headers_json, body, content_type,
  cookies_json)`; facade Kotlin `RustCoreBridge.webPostCookies(...)`
  mengembalikan Set-Cookie hasil ekspor jar atau null untuk fallback.

## 2. Login interaktif jalur Rust (`web_client/login.rs`)

- `parse_forms(html, base_url)`: parser form HTML tangan — action
  relatif/absolut/protocol-relative/query-only ter-resolve, method,
  semua `<input>` (nama, nilai, tipe, checked), entitas HTML dasar
  (`&amp;` dll) ter-decode. Field hidden/CSRF dipertahankan verbatim.
- `login_pairs(form, username, password)`: isi field password, field
  username dikenali dari `type=email` atau nama mengandung
  user/email/login/account/name, checkbox tercentang dipertahankan,
  tombol submit bernama pertama ikut, file/reset dibuang. Form tanpa
  field password ditolak (None).
- `web_login(url, ua, username, password, cookies_json)`: GET halaman
  login → submit form password (POST form-urlencoded atau GET query,
  header Referer halaman login) → nilai hasil. Sukses bila halaman akhir
  tanpa form password, tanpa tantangan, status 2xx, tidak ada teks
  penolakan (invalid/incorrect/wrong password, login failed, invalid
  credentials), dan cookie sesi ter-set atau URL akhir berbeda.
- Kredensial hanya hidup selama panggilan: tidak disimpan, tidak
  di-log, tidak masuk hasil/record. Yang dikembalikan hanya status,
  URL akhir, Set-Cookie, jar JSON, klasifikasi tantangan.
- Yang tetap WebView, jujur: Cloudflare managed/Turnstile (terklasifikasi
  `CloudflareBrowser`, login langsung berhenti sebelum submit), WebAuthn/
  passkey, layar consent OAuth, login yang butuh JS/DOM untuk membentuk
  request (form-nya tidak ada di HTML awal). Semua itu
  `success=false` + challenge, Kotlin membuka WebView seperti sebelumnya.
- UniFFI `web_login(...) -> WebLoginRecord`; facade
  `RustCoreBridge.webLogin(...)` memperbarui + mempersistensi jar dan
  mengembalikan Set-Cookie ekspor untuk disimpan ke AndroidCookieJar.

## 3. Cookie jar sinkron dua arah + persistensi

- Rust: `import_cookie_header(url, header)` (Android → Rust: header
  `Cookie` WebView/OkHttp masuk jar, scope domain cookie lama
  dipertahankan, cookie baru host-only), `export_set_cookies(url)`
  (Rust → Android: baris `Set-Cookie` lengkap Domain/Path/Secure/
  Max-Age sisa yang diterima CookieManager), `merge_json(other)`
  (gabung jar persisten, entri kedua menang, kedaluwarsa dibuang).
- Atribut `Expires` (IMF-fixdate) sekarang diparse
  (`parse_http_date`, algoritma civil Hinnant, tanpa crate tanggal);
  tanggal lampau menghapus cookie, sejajar `Max-Age<=0`.
- UniFFI: `web_cookie_jar_import/export/merge`.
- Kotlin: jar JSON dipersistensi di `filesDir/rust-cookie-jar.json`
  (`RustCoreBridge.initWebCookieJar`, diinjeksi `AppModule` sebelum
  `NetworkHelper` dibuat), dimuat sekali saat startup, ditulis ulang
  tiap fetch/POST/login yang mengubahnya.
- Wire dua arah di jalur Cloudflare: `CloudflareInterceptor` kini
  menyerahkan header cookie Android saat ini ke lambda Rust
  (tanda tangan lambda jadi `(url, ua, androidCookieHeader)` di
  `NetworkHelper`/`CloudflareInterceptor`), bridge mengimpornya ke jar
  sebelum fetch Rust dan mengembalikan ekspor Set-Cookie jar untuk URL
  akhir, yang disimpan interceptor ke `AndroidCookieJar` seperti
  sebelumnya. Jadi cookie hasil login WebView terlihat oleh Rust, dan
  cookie hasil fetch/login Rust terlihat oleh OkHttp/WebView.

## 4. Engine JS lebih lengkap (`web_client/js.rs`)

Tetap interpreter in-tree tanpa dependensi baru (Boa/QuickJS tidak
terunduh di VM dan pohon dependensinya berat). Ditambah:

- Template literal dengan interpolasi `${...}` bersarang.
- Regex literal + `new RegExp(pat, flags)` + mesin regex mini
  backtracking (literal, `.`, kelas `[...]`/`[^...]`, `\d\w\s\D\W\S`,
  kuantifier `* + ? {n} {n,} {n,m}` greedy+lazy, anchor `^ $`, grup
  capturing/non-capturing, alternasi `|`, flag `i`/`g`, cap 500 ribu
  langkah agar pola katastrofik gagal bersih). Method: `test`, `exec`,
  `String.match` (global dan capture), `search`, `replace`/`replaceAll`
  dengan substitusi `$1..$9`/`$&`, `split` regex. Lexer membedakan
  regex vs pembagian dari token sebelumnya.
- `try/catch/finally` (error jadi objek `{message}`), `do...while`,
  `for...of`, `for...in`, `switch/case/default` dengan fallthrough,
  deklarasi majemuk `let a=1, b=2`, destrukturisasi array/objek
  (`const [a,b]=...`, `const {x, y:z}=...`), spread di array/objek/
  argumen, shorthand + method objek, optional chaining `?.`, nullish
  `??`, operator `in`/`instanceof`, geser `<< >> >>>`, prefix `++`/`--`,
  `new Error/RegExp/Array`, `void`/`delete`.
- Global: `Object.keys/values/entries/assign`, `Array.isArray/from/of`,
  `encodeURIComponent/decodeURIComponent` (+URI), `atob/btoa`,
  `console.*` no-op.
- Method string: `startsWith/endsWith/repeat/padStart/padEnd/at/
  replaceAll/match/search`; array: `find/findIndex/some/every/forEach/
  reduce/concat/flat/at` dan mutasi `push/pop/shift/unshift/splice/
  sort/reverse` kini menulis balik ke variabel (sebelumnya mutasi
  hilang karena `this` salinan); number: `toString(radix)`, `toFixed`;
  objek: `hasOwnProperty`.
- Tetap tidak ada, jujur: DOM, class, async/await/Promise, generator,
  Proxy, getter/setter, label, `eval`. Skrip yang butuh itu gagal bersih
  dan pemanggil fallback Kotlin/WebView. Ini menutup skrip decoder/token
  source yang umum, bukan menggantikan QuickJS untuk semua ekstensi.

## Verifikasi

- Tes unit baru: sinkron cookie dua arah + Expires + merge
  (`cookie_two_way_sync_and_expires`), 17 kasus fitur JS webview-2
  (`js_engine_webview2_features`), parse+isi form login termasuk CSRF
  dan encoding (`parse_and_fill_login_form`, `resolve_action_variants`).
- Tes integrasi login lawan server lokal (`TcpListener` di tes):
  GET form berisi CSRF → POST terverifikasi membawa
  `csrf/username/password` ter-encode → 302 + `Set-Cookie: session` →
  halaman akhir `/home`, `success=true`, cookie masuk jar.
- `cargo test --offline` penuh: **369 lulus, 0 gagal** (basis sub 364,
  +5 tes sektor ini: sinkron cookie, fitur JS, parse form, resolve
  action, login server lokal). `cargo clippy --all-targets -- -D
  warnings`: hijau. Compile pertama worktree baru makan ±17 menit karena
  VM berbagi beban swarm sektor lain; angka itu bukan angka perangkat.
- Kotlin belum dikompilasi lokal (VM tanpa JDK); binding UniFFI
  diregenerasi dari lib debug sektor ini, integrator wajib memeriksa
  spotless/ktlint binding hasil generate sebelum CI.

## Batas jujur / sisa menuju 100%

- Login Turnstile/WebAuthn/OAuth consent dan form yang dibentuk JS/DOM
  tetap WebView; sektor ini membuat login form HTML biasa tidak perlu
  membuka WebView, bukan menghapus WebView untuk semua host.
- Multipart upload belum ada di `web_request` (body mentah bisa, tapi
  pembangun multipart belum); jalur itu tetap OkHttp.
- Jar persisten belum terenkripsi di filesDir (setara penyimpanan cookie
  WebView Android); enkripsi at-rest pekerjaan sektor keamanan terpisah.
- Engine JS masih subset (lihat di atas); QuickJS Kotlin belum dicabut.
- Belum tes perangkat: login Rust lawan source nyata dan sinkron cookie
  di HP adalah gerbang integrator/tes live berikutnya.

## File berubah

- Baru: `rust-core/src/web_client/login.rs`, laporan ini.
- Diubah: `rust-core/src/web_client/mod.rs` (POST/request umum, sinkron
  cookie, Expires, form_encode), `rust-core/src/web_client/js.rs`
  (template/regex/try/for-of/switch/destrukturisasi/method),
  `rust-core/src/uniffi_api.rs` (web_request, web_login,
  web_cookie_jar_import/export/merge), `RustCoreBridge.kt` (jar
  persisten, facade POST/login/sinkron), `AppModule.kt` (init jar),
  `NetworkHelper.kt` + `CloudflareInterceptor.kt` (lambda 3 argumen,
  header cookie Android ke Rust).
