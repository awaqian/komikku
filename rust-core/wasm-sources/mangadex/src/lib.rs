//! MangaDex (en) as a Komikku WASM source module.
//!
//! Pure Rust, no dependencies, compiled to `wasm32-unknown-unknown`.
//! The guest is pure: it plans requests against `api.mangadex.org` and parses
//! the JSON bodies the host fetched (see `rust-core/wasm-sources/README.md`,
//! ABI `komikku-wasm-source/1`): exports `memory`, `alloc`, `dealloc`,
//! `handle(ptr, len) -> u64` packing `(out_ptr << 32) | out_len` of a UTF-8
//! JSON response. Request is UTF-8 JSON:
//! `{"action":"manifest"}` |
//! `{"action":"request","kind":"popular|latest|search|details|chapters|pages","page":1,"query":"..","url":".."}`
//! `{"action":"parse","kind":"popular|latest|search|details|chapters|pages","body":".."}`

pub const BASE_URL: &str = "https://mangadex.org";
pub const API_URL: &str = "https://api.mangadex.org";
pub const UPLOADS_URL: &str = "https://uploads.mangadex.org";
/// Listing page size; the offset for page N is `(N - 1) * PAGE_LIMIT`.
pub const PAGE_LIMIT: i64 = 32;
/// Chapter feed page size (MangaDex caps the feed limit at 500).
pub const FEED_LIMIT: i64 = 500;

// ---------- JSON output helpers ----------
fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}
fn q(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    esc(s, &mut o);
    o.push('"');
    o
}

// ---------- tolerant hand-written JSON parser (no dependencies) ----------
#[derive(Debug, Clone, PartialEq)]
enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_arr(&self) -> &[J] {
        match self {
            J::Arr(a) => a,
            _ => &[],
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            J::Num(n) => Some(*n as i64),
            J::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    /// String field, empty when missing / null / not a string.
    fn str_field(&self, key: &str) -> &str {
        self.get(key).and_then(J::as_str).unwrap_or("")
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

fn parse_json(text: &str) -> Option<J> {
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
    };
    let v = p.value(0)?;
    p.ws();
    Some(v)
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.b.get(self.i).copied()
    }
    fn value(&mut self, depth: usize) -> Option<J> {
        if depth > 100 {
            return None;
        }
        match self.peek()? {
            b'{' => {
                self.i += 1;
                let mut pairs = Vec::new();
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Some(J::Obj(pairs));
                }
                loop {
                    let key = match self.value(depth + 1)? {
                        J::Str(s) => s,
                        _ => return None,
                    };
                    if self.peek() != Some(b':') {
                        return None;
                    }
                    self.i += 1;
                    let val = self.value(depth + 1)?;
                    pairs.push((key, val));
                    match self.peek()? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return Some(J::Obj(pairs));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Some(J::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    match self.peek()? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return Some(J::Arr(items));
                        }
                        _ => return None,
                    }
                }
            }
            b'"' => self.string().map(J::Str),
            b't' => self.lit("true", J::Bool(true)),
            b'f' => self.lit("false", J::Bool(false)),
            b'n' => self.lit("null", J::Null),
            _ => self.number(),
        }
    }
    fn lit(&mut self, word: &str, val: J) -> Option<J> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Some(val)
        } else {
            None
        }
    }
    fn number(&mut self) -> Option<J> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(
                self.b[self.i],
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
            )
        {
            self.i += 1;
        }
        if start == self.i {
            return None;
        }
        std::str::from_utf8(&self.b[start..self.i])
            .ok()?
            .parse::<f64>()
            .ok()
            .map(J::Num)
    }
    fn hex4(&mut self) -> Option<u32> {
        if self.i + 4 > self.b.len() {
            return None;
        }
        let hex = std::str::from_utf8(&self.b[self.i..self.i + 4]).ok()?;
        self.i += 4;
        u32::from_str_radix(hex, 16).ok()
    }
    fn string(&mut self) -> Option<String> {
        // Caller peeked the opening quote.
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            match self.b[self.i] {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.i += 1;
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xd800..0xdc00).contains(&hi)
                                && self.b[self.i..].starts_with(b"\\u")
                            {
                                self.i += 2;
                                if let Some(lo) = self.hex4() {
                                    if (0xdc00..0xe000).contains(&lo) {
                                        let c = 0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00);
                                        if let Some(ch) = char::from_u32(c) {
                                            out.push(ch);
                                            continue;
                                        }
                                    }
                                }
                                out.push('\u{fffd}');
                            } else if let Some(ch) = char::from_u32(hi) {
                                out.push(ch);
                            }
                        }
                        c => out.push(c as char),
                    }
                }
                b => {
                    let len = utf8_len(b);
                    let end = (self.i + len).min(self.b.len());
                    match std::str::from_utf8(&self.b[self.i..end]) {
                        Ok(s) => out.push_str(s),
                        Err(_) => out.push('\u{fffd}'),
                    }
                    self.i = end;
                }
            }
        }
        None
    }
}
fn utf8_len(b: u8) -> usize {
    if b < 0x80 {
        1
    } else if b >> 5 == 0b110 {
        2
    } else if b >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

// ---------- manifest / request plans ----------
pub fn manifest_json() -> String {
    format!(
        "{{\"name\":\"MangaDex\",\"lang\":\"en\",\"versionId\":1,\"baseUrl\":{},\"mirrors\":[{}],\"dohHosts\":[\"mangadex.org\",\"api.mangadex.org\",\"uploads.mangadex.org\"],\"dohEndpoints\":[\"https://cloudflare-dns.com/dns-query\",\"https://dns.google/resolve\"],\"retryCodes\":[429,500,502,503,504],\"supportsLatest\":true}}",
        q(BASE_URL),
        q(BASE_URL)
    )
}

fn req(url: &str) -> String {
    format!(
        "{{\"url\":{},\"headers\":{{\"Accept\":\"application/json\",\"Referer\":{}}}}}",
        q(url),
        q(&format!("{BASE_URL}/"))
    )
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Extract a MangaDex UUID from a stored url (`/title/<id>`, `/chapter/<id>`,
/// a full mangadex.org url, or a bare id). Falls back to the last path
/// segment so non-UUID ids still plan a request instead of erroring.
fn id_of(url: &str) -> String {
    let b = url.as_bytes();
    // UUID shape: 8-4-4-4-12 hex digits.
    if b.len() >= 36 {
        for start in 0..=b.len() - 36 {
            let w = &url[start..start + 36];
            let ok = w.bytes().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == b'-',
                _ => c.is_ascii_hexdigit(),
            });
            if ok {
                return w.to_string();
            }
        }
    }
    let u = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .trim_end_matches('/');
    u.rsplit('/').next().unwrap_or(u).to_string()
}

pub fn request_json(kind: &str, page: i64, query: &str, url: &str) -> String {
    let page = page.max(1);
    let offset = (page - 1) * PAGE_LIMIT;
    // en source: only titles with English chapters, safe/suggestive ratings.
    let listing = format!(
        "limit={PAGE_LIMIT}&offset={offset}&includes%5B%5D=cover_art\
         &availableTranslatedLanguage%5B%5D=en\
         &contentRating%5B%5D=safe&contentRating%5B%5D=suggestive"
    );
    let full = match kind {
        "popular" => format!("{API_URL}/manga?{listing}&order%5BfollowedCount%5D=desc"),
        "latest" => {
            format!("{API_URL}/manga?{listing}&order%5BlatestUploadedChapter%5D=desc")
        }
        "search" => format!(
            "{API_URL}/manga?{listing}&title={}&order%5Brelevance%5D=desc",
            url_encode(query.trim())
        ),
        "details" => format!(
            "{API_URL}/manga/{}?includes%5B%5D=cover_art&includes%5B%5D=author&includes%5B%5D=artist",
            id_of(url)
        ),
        "chapters" => format!(
            "{API_URL}/manga/{}/feed?limit={FEED_LIMIT}&offset={}\
             &translatedLanguage%5B%5D=en&includeEmptyPages=0\
             &contentRating%5B%5D=safe&contentRating%5B%5D=suggestive&contentRating%5B%5D=erotica\
             &order%5Bvolume%5D=desc&order%5Bchapter%5D=desc",
            id_of(url),
            (page - 1) * FEED_LIMIT
        ),
        "pages" => format!("{API_URL}/at-home/server/{}", id_of(url)),
        _ => return "{\"error\":\"unknown kind\"}".into(),
    };
    req(&full)
}

// ---------- MangaDex JSON parsing ----------
/// Localized string map (`{"en":"..","ja-ro":".."}`): English first, then any
/// non-empty value (preferring romanized/original over a random locale).
fn localized(map: Option<&J>) -> String {
    let Some(map) = map else { return String::new() };
    for key in ["en", "ja-ro", "ko-ro", "zh-ro", "ja", "ko", "zh"] {
        let v = map.str_field(key).trim();
        if !v.is_empty() {
            return v.to_string();
        }
    }
    if let J::Obj(pairs) = map {
        for (_, v) in pairs {
            if let Some(s) = v.as_str() {
                if !s.trim().is_empty() {
                    return s.trim().to_string();
                }
            }
        }
    }
    String::new()
}

fn title_of(attrs: &J) -> String {
    let title = localized(attrs.get("title"));
    if !title.is_empty() {
        return title;
    }
    // Fall back to altTitles (array of localized maps).
    if let Some(alts) = attrs.get("altTitles") {
        for alt in alts.as_arr() {
            let t = localized(Some(alt));
            if !t.is_empty() {
                return t;
            }
        }
    }
    String::new()
}

/// Cover thumbnail from the `cover_art` relationship:
/// `https://uploads.mangadex.org/covers/<mangaId>/<fileName>.256.jpg`.
fn cover_of(manga: &J) -> String {
    let id = manga.str_field("id");
    if id.is_empty() {
        return String::new();
    }
    if let Some(rels) = manga.get("relationships") {
        for rel in rels.as_arr() {
            if rel.str_field("type") == "cover_art" {
                let file = rel
                    .get("attributes")
                    .map(|a| a.str_field("fileName"))
                    .unwrap_or("");
                if !file.is_empty() {
                    return format!("{UPLOADS_URL}/covers/{id}/{file}.256.jpg");
                }
            }
        }
    }
    String::new()
}

/// Listing (popular/latest/search): `{data:[manga...], limit, offset, total}`.
pub fn parse_listing(body: &str) -> String {
    let Some(root) = parse_json(body) else {
        return "{\"mangas\":[],\"hasNext\":false}".into();
    };
    let data = root.get("data").map(J::as_arr).unwrap_or(&[]);
    let mut items = String::new();
    let mut seen: Vec<&str> = Vec::new();
    for manga in data {
        let id = manga.str_field("id");
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let title = manga.get("attributes").map(title_of).unwrap_or_default();
        if !items.is_empty() {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"url\":{},\"title\":{},\"thumbnail\":{}}}",
            q(&format!("/title/{id}")),
            q(&title),
            q(&cover_of(manga))
        ));
    }
    let total = root.get("total").and_then(J::as_i64);
    let offset = root.get("offset").and_then(J::as_i64).unwrap_or(0);
    let limit = root
        .get("limit")
        .and_then(J::as_i64)
        .unwrap_or(data.len() as i64);
    let has_next = match total {
        Some(t) => offset + limit < t,
        None => limit > 0 && data.len() as i64 >= limit,
    };
    format!("{{\"mangas\":[{items}],\"hasNext\":{has_next}}}")
}

fn names_of(manga: &J, rel_type: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    if let Some(rels) = manga.get("relationships") {
        for rel in rels.as_arr() {
            if rel.str_field("type") == rel_type {
                let name = rel
                    .get("attributes")
                    .map(|a| a.str_field("name"))
                    .unwrap_or("");
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.join(", ")
}

/// Details: `{data: manga}` with author/artist/cover_art relationships.
pub fn parse_details(body: &str) -> String {
    let empty = J::Null;
    let root = parse_json(body).unwrap_or(J::Null);
    let manga = root.get("data").unwrap_or(&empty);
    let attrs = manga.get("attributes").unwrap_or(&empty);
    let title = title_of(attrs);
    let description = localized(attrs.get("description"));
    // SManga status: UNKNOWN 0, ONGOING 1, COMPLETED 2, CANCELLED 5, ON_HIATUS 6.
    let status = match attrs.str_field("status") {
        "ongoing" => 1,
        "completed" => 2,
        "cancelled" => 5,
        "hiatus" => 6,
        _ => 0,
    };
    let mut genres: Vec<String> = Vec::new();
    if let Some(tags) = attrs.get("tags") {
        for tag in tags.as_arr() {
            let name = tag
                .get("attributes")
                .map(|a| localized(a.get("name")))
                .unwrap_or_default();
            if !name.is_empty() && !genres.contains(&name) {
                genres.push(name);
            }
        }
    }
    format!(
        "{{\"title\":{},\"author\":{},\"artist\":{},\"description\":{},\"genre\":{},\"status\":{},\"thumbnail\":{}}}",
        q(&title),
        q(&names_of(manga, "author")),
        q(&names_of(manga, "artist")),
        q(&description),
        q(&genres.join(", ")),
        status,
        q(&cover_of(manga))
    )
}

/// Chapter feed: `{data:[chapter...]}`. External chapters (hosted off
/// MangaDex, `externalUrl` set) are skipped — at-home has no pages for them.
pub fn parse_chapters(body: &str) -> String {
    let Some(root) = parse_json(body) else {
        return "{\"chapters\":[]}".into();
    };
    let data = root.get("data").map(J::as_arr).unwrap_or(&[]);
    let mut items = String::new();
    let mut seen: Vec<&str> = Vec::new();
    for chapter in data {
        let id = chapter.str_field("id");
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        let attrs = chapter.get("attributes").cloned().unwrap_or(J::Null);
        let external = attrs.str_field("externalUrl").trim();
        if !external.is_empty() {
            continue;
        }
        seen.push(id);
        let number_raw = attrs.str_field("chapter").trim().to_string();
        let title = attrs.str_field("title").trim().to_string();
        let (name, number) = if number_raw.is_empty() {
            // Oneshot / unnumbered chapter.
            let name = if title.is_empty() {
                "Oneshot".to_string()
            } else {
                title.clone()
            };
            (name, "-1".to_string())
        } else {
            let name = if title.is_empty() {
                format!("Chapter {number_raw}")
            } else {
                format!("Chapter {number_raw} - {title}")
            };
            // Emit a JSON number; fall back to -1 for non-numeric values.
            let number = match number_raw.parse::<f64>() {
                Ok(n) if n.is_finite() => {
                    if n.fract() == 0.0 {
                        format!("{}", n as i64)
                    } else {
                        format!("{n}")
                    }
                }
                _ => "-1".to_string(),
            };
            (name, number)
        };
        if !items.is_empty() {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"url\":{},\"name\":{},\"number\":{}}}",
            q(&format!("/chapter/{id}")),
            q(&name),
            number
        ));
    }
    format!("{{\"chapters\":[{items}]}}")
}

/// Pages (at-home): `{baseUrl, chapter:{hash, data:[file...], dataSaver:[...]}}`
/// → `<baseUrl>/data/<hash>/<file>` per page, in order.
pub fn parse_pages(body: &str) -> String {
    let Some(root) = parse_json(body) else {
        return "{\"pages\":[]}".into();
    };
    let base = root.str_field("baseUrl").trim_end_matches('/');
    let base = if base.is_empty() { UPLOADS_URL } else { base };
    let empty = J::Null;
    let chapter = root.get("chapter").unwrap_or(&empty);
    let hash = chapter.str_field("hash");
    let data = chapter.get("data").map(J::as_arr).unwrap_or(&[]);
    let (files, segment) = if !data.is_empty() {
        (data, "data")
    } else {
        (
            chapter.get("dataSaver").map(J::as_arr).unwrap_or(&[]),
            "data-saver",
        )
    };
    let mut items = String::new();
    for file in files {
        let Some(file) = file.as_str() else { continue };
        if file.is_empty() {
            continue;
        }
        if !items.is_empty() {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"url\":{}}}",
            q(&format!("{base}/{segment}/{hash}/{file}"))
        ));
    }
    format!("{{\"pages\":[{items}]}}")
}

pub fn handle_json(request: &str) -> String {
    let Some(root) = parse_json(request) else {
        return "{\"error\":\"bad request\"}".into();
    };
    match root.str_field("action") {
        "manifest" => manifest_json(),
        "request" => request_json(
            root.str_field("kind"),
            root.get("page").and_then(J::as_i64).unwrap_or(1),
            root.str_field("query"),
            root.str_field("url"),
        ),
        "parse" => {
            let body = root.str_field("body");
            match root.str_field("kind") {
                "popular" | "latest" | "search" => parse_listing(body),
                "details" => parse_details(body),
                "chapters" => parse_chapters(body),
                "pages" => parse_pages(body),
                _ => "{\"error\":\"unknown kind\"}".into(),
            }
        }
        _ => "{\"error\":\"unknown action\"}".into(),
    }
}

// ---------- WASM ABI ----------
#[no_mangle]
pub extern "C" fn alloc(len: u32) -> u32 {
    let mut buf = Vec::<u8>::with_capacity(len as usize);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr as u32
}
#[no_mangle]
pub extern "C" fn dealloc(ptr: u32, len: u32) {
    if ptr != 0 && len != 0 {
        unsafe {
            let _ = Vec::from_raw_parts(ptr as *mut u8, 0, len as usize);
        }
    }
}
#[no_mangle]
pub extern "C" fn handle(ptr: u32, len: u32) -> u64 {
    let input = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let request = String::from_utf8_lossy(input);
    let out = handle_json(&request).into_bytes();
    let out_len = out.len() as u32;
    let out_ptr = alloc(out_len);
    unsafe {
        std::ptr::copy_nonoverlapping(out.as_ptr(), out_ptr as *mut u8, out.len());
    }
    ((out_ptr as u64) << 32) | out_len as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANGA_ID: &str = "a1c7c817-4e59-43b7-9365-09675a149a6f";
    const MANGA2_ID: &str = "32d76d19-8a05-4db0-9fc2-e0b0648fe9d0";
    const CH_ID: &str = "6f2b0e6e-5c9a-4f2d-9c1b-2a3d4e5f6071";
    const CH2_ID: &str = "7a3c1f7f-6dab-403e-ad2c-3b4e5f607182";
    const CH3_ID: &str = "8b4d2080-7ebc-414f-be3d-4c5f60718293";

    const LISTING: &str = r#"{"result":"ok","response":"collection","data":[
      {"id":"a1c7c817-4e59-43b7-9365-09675a149a6f","type":"manga","attributes":{
        "title":{"en":"One Piece"},"altTitles":[{"ja-ro":"One Piece"}],
        "description":{"en":"Gol D. Roger was known as the Pirate King."},
        "status":"ongoing","year":1997,"contentRating":"safe"},
       "relationships":[
        {"id":"x","type":"author","attributes":{"name":"Oda Eiichiro"}},
        {"id":"y","type":"cover_art","attributes":{"fileName":"abc123.jpg","volume":"1"}}]},
      {"id":"32d76d19-8a05-4db0-9fc2-e0b0648fe9d0","type":"manga","attributes":{
        "title":{"ja-ro":"Mokushiroku no Yonkishi"},"status":"ongoing"},
       "relationships":[]}
    ],"limit":32,"offset":0,"total":100}"#;

    #[test]
    fn listing_titles_cover_and_has_next() {
        let out = parse_listing(LISTING);
        assert!(out.contains("\"title\":\"One Piece\""), "{out}");
        // No "en" title -> romanized fallback; no cover -> empty thumbnail.
        assert!(out.contains("Mokushiroku no Yonkishi"), "{out}");
        assert!(
            out.contains(&format!(
                "https://uploads.mangadex.org/covers/{MANGA_ID}/abc123.jpg.256.jpg"
            )),
            "{out}"
        );
        assert!(
            out.contains(&format!("\"url\":\"/title/{MANGA_ID}\"")),
            "{out}"
        );
        // offset 0 + limit 32 < total 100
        assert!(out.contains("\"hasNext\":true"), "{out}");
        let last = LISTING.replace("\"offset\":0", "\"offset\":96");
        assert!(parse_listing(&last).contains("\"hasNext\":false"));
        assert_eq!(
            parse_listing("not json"),
            "{\"mangas\":[],\"hasNext\":false}"
        );
    }

    const DETAILS: &str = r#"{"result":"ok","response":"entity","data":{
      "id":"a1c7c817-4e59-43b7-9365-09675a149a6f","type":"manga","attributes":{
        "title":{"en":"One Piece"},
        "description":{"en":"Gol D. Roger was known as the Pirate King.\n\n[Written by MAL Rewrite]"},
        "status":"hiatus","contentRating":"safe",
        "tags":[
          {"id":"t1","type":"tag","attributes":{"name":{"en":"Action"},"group":"genre"}},
          {"id":"t2","type":"tag","attributes":{"name":{"en":"Adventure"},"group":"genre"}},
          {"id":"t3","type":"tag","attributes":{"name":{"en":"Action"},"group":"genre"}}]},
      "relationships":[
        {"id":"x","type":"author","attributes":{"name":"Oda Eiichiro"}},
        {"id":"z","type":"artist","attributes":{"name":"Oda Eiichiro"}},
        {"id":"y","type":"cover_art","attributes":{"fileName":"abc123.jpg"}}]}}"#;

    #[test]
    fn details_fields() {
        let out = parse_details(DETAILS);
        assert!(out.contains("\"title\":\"One Piece\""), "{out}");
        assert!(out.contains("\"author\":\"Oda Eiichiro\""), "{out}");
        assert!(out.contains("\"artist\":\"Oda Eiichiro\""), "{out}");
        assert!(out.contains("Pirate King"), "{out}");
        assert!(out.contains("\"genre\":\"Action, Adventure\""), "{out}");
        assert!(out.contains("\"status\":6"), "{out}"); // hiatus -> ON_HIATUS
        assert!(out.contains("abc123.jpg.256.jpg"), "{out}");
    }

    const FEED: &str = r#"{"result":"ok","response":"collection","data":[
      {"id":"6f2b0e6e-5c9a-4f2d-9c1b-2a3d4e5f6071","type":"chapter","attributes":{
        "volume":"12","chapter":"10.5","title":"Interlude","translatedLanguage":"en",
        "externalUrl":null,"pages":18}},
      {"id":"7a3c1f7f-6dab-403e-ad2c-3b4e5f607182","type":"chapter","attributes":{
        "volume":"12","chapter":"10","title":"The \"Big\" One","translatedLanguage":"en",
        "externalUrl":"https://example.com/read/10","pages":0}},
      {"id":"8b4d2080-7ebc-414f-be3d-4c5f60718293","type":"chapter","attributes":{
        "volume":null,"chapter":null,"title":null,"translatedLanguage":"en",
        "externalUrl":null,"pages":40}}
    ],"limit":500,"offset":0,"total":3}"#;

    #[test]
    fn chapters_skip_external_and_name() {
        let out = parse_chapters(FEED);
        assert!(out.contains("Chapter 10.5 - Interlude"), "{out}");
        assert!(out.contains("\"number\":10.5"), "{out}");
        assert!(
            out.contains(&format!("\"url\":\"/chapter/{CH_ID}\"")),
            "{out}"
        );
        // External chapter dropped entirely.
        assert!(!out.contains(CH2_ID), "{out}");
        assert!(!out.contains("example.com"), "{out}");
        // Unnumbered -> Oneshot, number -1.
        assert!(out.contains("\"name\":\"Oneshot\",\"number\":-1"), "{out}");
        assert!(out.contains(CH3_ID), "{out}");
    }

    const AT_HOME: &str = r#"{"result":"ok","baseUrl":"https://cmdxd98sb0x3yprd.mangadex.network:12345",
      "chapter":{"hash":"d1a2b3c4e5f60718293a4b5c6d7e8f90",
        "data":["1-aaa.jpg","2-bbb.png"],"dataSaver":["1-ccc.jpg"]}}"#;

    #[test]
    fn pages_at_home_data() {
        let out = parse_pages(AT_HOME);
        let p1 = "https://cmdxd98sb0x3yprd.mangadex.network:12345/data/d1a2b3c4e5f60718293a4b5c6d7e8f90/1-aaa.jpg";
        let p2 = "https://cmdxd98sb0x3yprd.mangadex.network:12345/data/d1a2b3c4e5f60718293a4b5c6d7e8f90/2-bbb.png";
        assert!(out.contains(p1) && out.contains(p2), "{out}");
        assert!(out.find(p1).unwrap() < out.find(p2).unwrap());
        assert!(!out.contains("data-saver"), "{out}");
        assert_eq!(parse_pages("{}"), "{\"pages\":[]}");
    }

    #[test]
    fn request_plans() {
        let popular = request_json("popular", 2, "", "");
        assert!(
            popular.contains("https://api.mangadex.org/manga?"),
            "{popular}"
        );
        assert!(popular.contains("limit=32&offset=32"), "{popular}");
        assert!(
            popular.contains("order%5BfollowedCount%5D=desc"),
            "{popular}"
        );
        assert!(request_json("latest", 1, "", "").contains("order%5BlatestUploadedChapter%5D=desc"));
        let search = request_json("search", 1, "one piece & more", "");
        assert!(
            search.contains("title=one%20piece%20%26%20more"),
            "{search}"
        );
        let details = request_json("details", 1, "", &format!("/title/{MANGA_ID}"));
        assert!(
            details.contains(&format!("https://api.mangadex.org/manga/{MANGA_ID}?")),
            "{details}"
        );
        assert!(details.contains("includes%5B%5D=cover_art"), "{details}");
        let chapters = request_json(
            "chapters",
            1,
            "",
            &format!("https://mangadex.org/title/{MANGA2_ID}/some-slug"),
        );
        assert!(
            chapters.contains(&format!("https://api.mangadex.org/manga/{MANGA2_ID}/feed?")),
            "{chapters}"
        );
        assert!(
            chapters.contains("translatedLanguage%5B%5D=en"),
            "{chapters}"
        );
        let pages = request_json("pages", 1, "", &format!("/chapter/{CH_ID}"));
        assert!(
            pages.contains(&format!("https://api.mangadex.org/at-home/server/{CH_ID}")),
            "{pages}"
        );
        assert!(request_json("nope", 1, "", "").contains("unknown kind"));
    }

    #[test]
    fn manifest_and_handle_envelope() {
        let m = manifest_json();
        assert!(m.contains("\"name\":\"MangaDex\""), "{m}");
        assert!(m.contains("\"lang\":\"en\""), "{m}");
        assert!(m.contains("\"baseUrl\":\"https://mangadex.org\""), "{m}");
        assert!(m.contains("\"supportsLatest\":true"), "{m}");
        // Envelope body is an escaped JSON string; \u surrogate pair included.
        let req = r#"{"action":"parse","kind":"pages","body":"{\"baseUrl\":\"https://h.example\",\"chapter\":{\"hash\":\"hh\",\"data\":[\"1.jpg\"]}}"}"#;
        assert!(handle_json(req).contains("https://h.example/data/hh/1.jpg"));
        assert!(handle_json(r#"{"action":"manifest"}"#).contains("MangaDex"));
        assert!(handle_json("garbage").contains("error"));
    }
}
