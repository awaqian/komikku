# Komikku WASM source modules

Format `komikku-wasm-source/1`: a source is one `.wasm` file (Rust guest,
`wasm32-unknown-unknown`), run on-device by the pure-Rust `wasmi` interpreter
in rust-core (`src/wasm_source.rs`, feature `wasm-host`) — no JIT, arm64-safe.
The same module runs in a Cloudflare Worker catalogue/gateway unchanged.

## ABI

Exports: `memory`, `alloc(len) -> ptr`, `dealloc(ptr, len)`,
`handle(ptr, len) -> u64` packing `(out_ptr << 32) | out_len`.
Request/response are UTF-8 JSON. The guest is pure (no network/files/clock):
it plans requests and parses bodies; the host fetches with the app client
(mirror failover + DoH expectations come from the manifest).

Actions:

- `{"action":"manifest"}` → `{name, lang, versionId, baseUrl, mirrors[],
  dohHosts[], dohEndpoints[], retryCodes[], supportsLatest}`
- `{"action":"request","kind":"popular|latest|search|details|chapters|pages",
  "page":1,"query":"..","url":".."}` → `{url, headers}`
- `{"action":"parse","kind":...,"body":".."}` →
  listing `{mangas[{url,title,thumbnail}], hasNext}`,
  details `{title,author,artist,description,genre,status,thumbnail}`,
  chapters `{chapters[{url,name,number}]}`,
  pages `{pages[{url}]}`

Sandbox: fresh instance per call, fuel cap, module/response size caps.
Any failure returns `{"error":"..."}`; the app falls back to the APK
extension with the same source id when one is installed.

## Modules

- `mangabat/` — Mangabat-plus rewritten: MangaBox listing/details/chapters
  (`/api/manga/<slug>/chapters`)/pages, multi-mirror
  (`www.mangabats.com`, `mangabats.com`), DoH hints, retry codes.
  Build: `cargo build --release --target wasm32-unknown-unknown`, copy the
  `.wasm` to `app/src/main/assets/wasm-sources/mangabat.wasm` (bundled) or
  `filesDir/wasm-sources/` (user-installed catalogue).
- `mangadex/` — MangaDex via `api.mangadex.org` JSON (popular/latest/search,
  details, chapter feed, at-home pages). Bundled asset `mangadex.wasm`.
- `asurascans/` — Asura Scans (`asuracomic.net`) HTML listing/details/
  chapters/pages. Bundled asset `asurascans.wasm`.

Manifest `"preferWasm": true` makes a module replace the APK extension with
the same source id (default: extension wins, WASM is fallback). Flipping
sources one by one after live tests is the staged path to deleting the APK
extension loader (`ExtensionLoader.kt` + installer/manager UI).
