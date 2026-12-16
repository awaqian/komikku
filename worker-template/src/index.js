// Template Worker katalog source Komikku (protokol komikku-worker/1).
//
// Deploy:  npm i && npx wrangler deploy
// Pakai:   tempel link Worker (https://komikku-sources.<akun>.workers.dev)
//          di Komikku > Settings > Browse > Source Worker. Katalog
//          langsung jadi source, tanpa ekstensi APK.
//
// Endpoint:
//   GET /catalog.json
//   GET /source/{id}/popular|latest|search?page=1&q=
//   GET /source/{id}/details|chapters|pages?url=
// Bentuk JSON sama dengan hasil parse modul WASM di HP, jadi source yang
// sama bisa jalan lokal (WASM) atau lewat Worker ini (gateway).
//
// Source bawaan template: MangaDex (API resmi), Mangabat, Asura Scans
// (HTML). Tambah source sendiri: daftarkan di SOURCES dengan handler
// popular/latest/search/details/chapters/pages yang balas bentuk JSON di
// atas. Semua fetch keluar dari Worker, jadi IP HP tidak kena blokir situs.

const UA = "Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 Chrome/130 Mobile Safari/537.36";

function json(data, status = 200, maxAge = 60) {
  return new Response(JSON.stringify(data), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "access-control-allow-origin": "*",
      "cache-control": `public, max-age=${maxAge}`,
    },
  });
}

async function getText(url, headers = {}) {
  const res = await fetch(url, { headers: { "user-agent": UA, ...headers } });
  if (!res.ok) throw new Error(`HTTP ${res.status} dari ${new URL(url).host}`);
  return res.text();
}

async function getJson(url, headers = {}) {
  return JSON.parse(await getText(url, headers));
}

const stripTags = (s) => (s || "").replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();
const abs = (base, href) => new URL(href, base).toString();

// ---------- MangaDex (API api.mangadex.org) ----------
const mangadex = {
  meta: { id: "mangadex", name: "MangaDex", lang: "en", baseUrl: "https://mangadex.org", versionId: 1, supportsLatest: true },
  async list(page, order, q = "") {
    const limit = 24, offset = (page - 1) * limit;
    const params = new URLSearchParams({
      limit, offset, "includes[]": "cover_art",
      "contentRating[]": "safe", [order]: "desc",
    });
    if (q) params.set("title", q);
    const data = await getJson(`https://api.mangadex.org/manga?${params}`);
    const mangas = (data.data || []).map((m) => {
      const cover = (m.relationships || []).find((r) => r.type === "cover_art");
      const title = m.attributes.title.en || Object.values(m.attributes.title)[0] || "";
      return {
        url: m.id, title,
        thumbnail: cover ? `https://uploads.mangadex.org/covers/${m.id}/${cover.attributes.fileName}.256.jpg` : "",
      };
    });
    return { mangas, hasNext: offset + limit < (data.total || 0) };
  },
  popular: (page) => mangadex.list(page, "order[followedCount]"),
  latest: (page) => mangadex.list(page, "order[latestUploadedChapter]"),
  search: (page, q) => mangadex.list(page, "order[relevance]", q),
  async details(url) {
    const data = await getJson(`https://api.mangadex.org/manga/${url}?includes[]=cover_art&includes[]=author&includes[]=artist`);
    const m = data.data, a = m.attributes;
    const rel = (t) => (m.relationships || []).find((r) => r.type === t)?.attributes?.name || "";
    const cover = (m.relationships || []).find((r) => r.type === "cover_art");
    return {
      title: a.title.en || Object.values(a.title)[0] || "",
      author: rel("author"), artist: rel("artist"),
      description: a.description?.en || "",
      genre: (a.tags || []).map((t) => t.attributes.name.en).filter(Boolean).join(", "),
      status: { ongoing: 1, completed: 2, hiatus: 6, cancelled: 5 }[a.status] || 0,
      thumbnail: cover ? `https://uploads.mangadex.org/covers/${m.id}/${cover.attributes.fileName}.512.jpg` : "",
    };
  },
  async chapters(url) {
    const chapters = [];
    for (let offset = 0; offset < 1000; offset += 100) {
      const data = await getJson(
        `https://api.mangadex.org/manga/${url}/feed?limit=100&offset=${offset}` +
        `&translatedLanguage[]=en&order[chapter]=desc&contentRating[]=safe&contentRating[]=suggestive&contentRating[]=erotica`);
      for (const c of data.data || []) {
        chapters.push({
          url: c.id,
          name: `Chapter ${c.attributes.chapter || "?"}${c.attributes.title ? " - " + c.attributes.title : ""}`,
          number: parseFloat(c.attributes.chapter) || -1,
        });
      }
      if (offset + 100 >= (data.total || 0)) break;
    }
    return { chapters };
  },
  async pages(url) {
    const data = await getJson(`https://api.mangadex.org/at-home/server/${url}`);
    const { baseUrl, chapter } = data;
    return { pages: chapter.data.map((f) => ({ url: `${baseUrl}/data/${chapter.hash}/${f}` })) };
  },
};

// ---------- Situs HTML generik (Mangabat, Asura Scans) ----------
// Parser regex ringan; sesuaikan selector bila situs berubah tampilan.
function htmlSource({ meta, popularUrl, latestUrl, searchUrl, itemRegex, chapterRegex, pageRegex }) {
  const parseList = (html) => {
    const mangas = [];
    for (const m of html.matchAll(itemRegex)) {
      mangas.push({ url: abs(meta.baseUrl, m.groups.url), title: stripTags(m.groups.title), thumbnail: m.groups.thumb ? abs(meta.baseUrl, m.groups.thumb) : "" });
    }
    return { mangas, hasNext: mangas.length >= 12 };
  };
  return {
    meta,
    popular: async (page) => parseList(await getText(popularUrl(page), { referer: meta.baseUrl + "/" })),
    latest: async (page) => parseList(await getText(latestUrl(page), { referer: meta.baseUrl + "/" })),
    search: async (page, q) => parseList(await getText(searchUrl(page, q), { referer: meta.baseUrl + "/" })),
    async details(url) {
      const html = await getText(url, { referer: meta.baseUrl + "/" });
      const pick = (re) => stripTags(html.match(re)?.[1] || "");
      return {
        title: pick(/<h1[^>]*>(.*?)<\/h1>/s),
        author: pick(/Author[s]?:?\s*<\/[^>]+>\s*(?:<a[^>]*>)?([^<]+)/i),
        artist: "", description: pick(/class="[^"]*(?:summary|description)[^"]*"[^>]*>(.*?)<\/div>/s),
        genre: "", status: 0,
        thumbnail: abs(meta.baseUrl, html.match(/property="og:image" content="([^"]+)"/)?.[1] || ""),
      };
    },
    async chapters(url) {
      const html = await getText(url, { referer: meta.baseUrl + "/" });
      const chapters = [];
      for (const m of html.matchAll(chapterRegex)) {
        const name = stripTags(m.groups.name);
        chapters.push({ url: abs(meta.baseUrl, m.groups.url), name, number: parseFloat(name.match(/([\d.]+)/)?.[1]) || -1 });
      }
      return { chapters };
    },
    async pages(url) {
      const html = await getText(url, { referer: meta.baseUrl + "/" });
      const pages = [];
      for (const m of html.matchAll(pageRegex)) pages.push({ url: abs(meta.baseUrl, m.groups.url) });
      return { pages };
    },
  };
}

const mangabat = htmlSource({
  meta: { id: "mangabat", name: "Mangabat", lang: "en", baseUrl: "https://www.mangabats.com", versionId: 1, supportsLatest: true },
  popularUrl: (p) => `https://www.mangabats.com/manga-list/hot-manga?page=${p}`,
  latestUrl: (p) => `https://www.mangabats.com/manga-list/latest-manga?page=${p}`,
  searchUrl: (p, q) => `https://www.mangabats.com/search/story/${encodeURIComponent(q.replace(/\s+/g, "_"))}?page=${p}`,
  itemRegex: /<a[^>]+href="(?<url>[^"]*\/manga\/[^"]+)"[^>]*title="(?<title>[^"]+)"[^>]*>\s*<img[^>]+src="(?<thumb>[^"]+)"/g,
  chapterRegex: /<a[^>]+href="(?<url>[^"]*chapter[^"]*)"[^>]*>(?<name>.*?)<\/a>/gs,
  pageRegex: /<img[^>]+src="(?<url>https?:\/\/[^"]+\.(?:jpg|png|webp)[^"]*)"/g,
});

const asurascans = htmlSource({
  meta: { id: "asurascans", name: "Asura Scans", lang: "en", baseUrl: "https://asurascans.com", versionId: 1, supportsLatest: true },
  popularUrl: (p) => `https://asurascans.com/series?page=${p}&order=rating`,
  latestUrl: (p) => `https://asurascans.com/series?page=${p}&order=update`,
  searchUrl: (p, q) => `https://asurascans.com/series?page=${p}&name=${encodeURIComponent(q)}`,
  itemRegex: /<a[^>]+href="(?<url>\/series\/[^"]+)"[^>]*>.*?<img[^>]+src="(?<thumb>[^"]+)"[^>]*alt="(?<title>[^"]+)"/gs,
  chapterRegex: /<a[^>]+href="(?<url>[^"]*\/chapter\/[^"]*)"[^>]*>(?<name>.*?)<\/a>/gs,
  pageRegex: /<img[^>]+src="(?<url>https?:\/\/[^"]+\.(?:jpg|png|webp)[^"]*)"/g,
});

const SOURCES = { mangadex, mangabat, asurascans };

export default {
  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname.replace(/\/+$/, "") || "/";
    try {
      if (path === "/" || path === "/catalog.json") {
        return json({
          format: "komikku-worker/1",
          sources: Object.values(SOURCES).map((s) => s.meta),
        });
      }
      const m = path.match(/^\/source\/([\w-]+)\/(popular|latest|search|details|chapters|pages)$/);
      if (!m) return json({ error: "endpoint tidak dikenal" }, 404);
      const [, id, kind] = m;
      const source = SOURCES[id];
      if (!source) return json({ error: `source ${id} tidak ada` }, 404);
      const page = Math.max(1, parseInt(url.searchParams.get("page") || "1", 10) || 1);
      const q = url.searchParams.get("q") || "";
      const target = url.searchParams.get("url") || "";
      if (["details", "chapters", "pages"].includes(kind) && !target) {
        return json({ error: "parameter url wajib" }, 400);
      }
      const result =
        kind === "search" ? await source.search(page, q)
        : kind === "popular" || kind === "latest" ? await source[kind](page)
        : await source[kind](target);
      return json(result);
    } catch (e) {
      return json({ error: String(e.message || e) }, 502);
    }
  },
};
