# Template Worker Source Komikku

Bikin katalog source Komikku sendiri di Cloudflare Worker, gratis tier cukup.
Yang membuka link Worker-mu di Komikku langsung dapat source-nya, tanpa
ekstensi APK dan tanpa modul WASM.

## Deploy

```sh
npm i
npx wrangler login
npx wrangler deploy
```

Hasilnya link seperti `https://komikku-sources.<akunmu>.workers.dev`.
Tempel link itu di Komikku: Settings > Browse > Source Worker > Tambah
katalog Worker. Buka ulang aplikasi, source-nya muncul di Browse.

## Protokol komikku-worker/1

| Endpoint | Balasan |
|---|---|
| `GET /catalog.json` | `{"format":"komikku-worker/1","sources":[{"id","name","lang","baseUrl","versionId","supportsLatest"}]}` |
| `GET /source/{id}/popular?page=1` | `{"mangas":[{"url","title","thumbnail"}],"hasNext":true}` |
| `GET /source/{id}/latest?page=1` | sama seperti popular |
| `GET /source/{id}/search?page=1&q=judul` | sama seperti popular |
| `GET /source/{id}/details?url=...` | `{"title","author","artist","description","genre","status","thumbnail"}` |
| `GET /source/{id}/chapters?url=...` | `{"chapters":[{"url","name","number"}]}` |
| `GET /source/{id}/pages?url=...` | `{"pages":[{"url":"https://.../001.jpg"}]}` |

`url` manga/chapter bebas bentuknya (URL penuh atau ID), asal konsisten
antara daftar, details, chapters, dan pages. `status`: 0 tidak diketahui,
1 ongoing, 2 tamat. Error: `{"error":"..."}` dengan status HTTP bukan 200.

## Source bawaan

- **MangaDex** lewat API resmi `api.mangadex.org`.
- **Mangabat** dan **Asura Scans** lewat HTML situsnya (parser regex di
  `src/index.js`, sesuaikan bila situs berubah tampilan).

Ketiganya juga ada sebagai modul WASM di dalam aplikasi; versi Worker ini
gateway-nya, fetch keluar dari Cloudflare jadi IP HP tidak kena blokir situs.

## Tambah source sendiri

Di `src/index.js`, buat objek dengan `meta` plus handler
`popular/latest/search/details/chapters/pages` yang mengembalikan bentuk
JSON di atas, lalu daftarkan di `SOURCES`. Untuk situs HTML, pakai pembantu
`htmlSource(...)` yang sudah ada: cukup isi URL daftar/cari dan regex item,
chapter, halaman.
