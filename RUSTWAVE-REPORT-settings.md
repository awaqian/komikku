# RUSTWAVE-REPORT-settings

Sektor SETTINGS gelombang Rust Komikku. Basis `e2e2abc7`, branch
`rustwave-settings`, worktree `~/workspace/komikku-rustwave-settings`.
Tidak push. Murni Kotlin + Rust.

## Yang diport

Modul baru `rust-core/src/settings_rules.rs`: validasi + normalisasi
pengaturan murni-logika, satu panggilan batch untuk seluruh layar.

Record UniFFI `SettingInput { kind, int_value, text_value }` ->
`SettingOutput { int_value, text_value, secondary_text, error }`.
`error` kosong bila valid, selain itu kode stabil (`blank_url`,
`bad_scheme`, `blank_model`, `blank_key`, `unknown_kind`). Urutan
dipertahankan, error per item terisolasi.

| kind | Aturan | Sumber Kotlin |
|------|--------|---------------|
| 0 | clamp opasitas slider 60..=100 | `SettingsTranslateScreen` SliderPreference |
| 1 | clamp alpha overlay 55..=100 | `TranslationOverlayLayer` |
| 2 | clamp skala font slider 75..=145 | `SettingsTranslateScreen` |
| 3 | clamp skala font overlay 70..=150 | `TranslationOverlayLayer` |
| 4 | clamp padding samping webtoon 0..=25 | `ReaderPreferences.WEBTOON_PADDING_MIN/MAX` |
| 5 | Base URL -> URL models + URL chat/completions | `OpenAiCompatibleTranslator.normalizeModelsUrl/normalizeChatCompletionsUrl` |
| 6 | Model ID trim + cek kosong | `resolveEndpointOrThrow` |
| 7 | ringkasan API key tersamar `Tersimpan (••••1234)` | `SettingsTranslateScreen.maskedKeySummary` |

Plus `endpoint_chat_url(base, model, key)`: URL chat ternormalisasi bila
ketiganya non-blank sesudah trim, selain itu string kosong — cermin cek
`resolveEndpointOrThrow`. API key tidak pernah diecho utuh; hanya 4
karakter terakhir seperti Kotlin `takeLast(4)` (divergensi: Rust per
char Unicode, Kotlin per unit UTF-16; key ASCII tidak berbeda).

Ekspor UniFFI di `uniffi_api.rs`: `ffi_settings_normalize_batch`,
`ffi_endpoint_chat_url`. Binding Kotlin digenerate ulang dari lib
gabungan sektor ini (`generate-bindings.sh`, format `--no-format` sama
seperti sektor lain — integrator perlu spotless sesudah merge).

## Wire produksi (fallback Kotlin)

Facade `RustCoreBridge.settingsNormalizeBatch` / `endpointChatUrl`:
null bila native tidak termuat / error / ukuran hasil tidak cocok,
pemanggil memakai aturan Kotlin lama persis.

- `OpenAiCompatibleTranslator.normalizeModelsUrl` dan
  `normalizeChatCompletionsUrl`: coba batch kind 5 dulu; hasil Rust
  hanya dipakai bila `error` kosong. URL kosong / skema bukan
  http(s) jatuh ke normalisasi Kotlin lama, jadi perilaku lama
  (termasuk URL aneh yang tetap dinormalisasi) tidak berubah.
- `TranslationOverlayLayer`: alpha + skala font dinormalisasi satu
  batch (kind 1 + 3) di dalam `remember(opacity, fontScale)`;
  native absen -> `coerceIn` Kotlin lama.

Belum di-wire (API siap): slider layar translate (kind 0/2), padding
webtoon (kind 4), ringkasan key tersamar (kind 7), dan
`endpointChatUrl` — pemanggilnya UI Compose / preferensi yang
perubahannya lebih invasif; kandidat wire berikutnya.

## Property test

- `batch_equals_per_item`: proptest input acak (kind -2..10, int
  penuh i32, teks acak) membuktikan batch == per-item persis,
  termasuk kode error.
- `clamps_always_in_range`: semua clamp selalu di dalam rentang
  Kotlin untuk i32 apa pun.
- Tes contoh: rentang clamp, normalisasi URL (v1, /models,
  /chat/completions, slash ekor, spasi), isolasi error per item,
  key tersamar tidak membocorkan isi.

Verifikasi: `cargo test` **287 lulus** (281 lama + 6 settings),
`cargo clippy --all-targets -- -D warnings` hijau.

## Bench

`rust-core/examples/bench_settings.rs`, host debug build, 20.000
iterasi, campuran 8 kind (load VM tinggi dari swarm paralel, angka
absolut berisik):

| n | batch | per-item (Rust murni) |
|---|-------|-----------------------|
| 8 | 68,92 µs | 51,18 µs |
| 64 | 349,26 µs | 255,78 µs |
| 512 | 2.329,51 µs | 1.719,13 µs |

Jujur: di sisi Rust murni batch **lebih lambat** (~0,74x) karena
mengalokasikan `Vec<SettingOutput>`; per-item di bench tidak
mengalokasi. Kemenangan batch bukan di komputasi — pekerjaannya
kecil — tapi di jembatan: satu penyeberangan UniFFI untuk seluruh
layar vs satu per baris (sektor domain mengukur ~110 µs per
penyeberangan host). Bench JVM vs Kotlin tidak dijalankan: VM tidak
punya JDK. Wire tetap dipasang atas perintah wire-semua user dengan
fallback Kotlin; ukur ulang di perangkat sebelum mengklaim lebih
cepat dari Kotlin.

## Catatan integrator

- Konflik yang mungkin: `lib.rs` (mod settings_rules), akhir
  `uniffi_api.rs`, binding `komikku_rust_core.kt` (regenerasi),
  import + facade `RustCoreBridge.kt`.
- Semua edit Kotlin dibungkus marker `// KMK -->` / `// KMK <--`.
- Minify/R8 tidak disentuh.
