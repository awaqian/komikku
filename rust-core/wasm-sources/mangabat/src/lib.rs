//! Mangabat-plus as a Komikku WASM source module.
//!
//! Rewrite of `awaqian/mangabat-plus` (keiyoushi MangaBox theme + multi-mirror
//! failover + DoH) in pure Rust, compiled to `wasm32-unknown-unknown`.
//! The guest is pure: it plans requests and parses responses. The host app
//! performs HTTP (mirror failover + DoH live in the host client, driven by
//! the manifest this module returns), so the same module runs on-device and
//! in a Cloudflare Worker.
//!
//! ABI (see rust-core/src/wasm_source.rs): exports `memory`, `alloc`,
//! `dealloc`, `handle(ptr, len) -> u64` packing `(out_ptr << 32) | out_len`
//! of a UTF-8 JSON response. Request is UTF-8 JSON:
//! `{"action":"manifest"}` |
//! `{"action":"request","kind":"popular|latest|search|details|chapters|pages","page":1,"query":"..","url":".."}`
//! `{"action":"parse","kind":"popular|latest|search|details|chapters|pages","body":".."}`

pub const MIRRORS: [&str; 2] = ["https://www.mangabats.com", "https://mangabats.com"];
pub const BASE_URL: &str = MIRRORS[0];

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

/// Extract a JSON string field (first occurrence), unescaping standard escapes.
fn field<'a>(json: &'a str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut i = json.find(&pat)? + pat.len();
    let b = json.as_bytes();
    while i < b.len() && (b[i] == b':' || b[i].is_ascii_whitespace()) {
        i += 1;
    }
    if i >= b.len() || b[i] != b'"' {
        return None;
    }
    i += 1;
    let mut out = String::new();
    while i < b.len() {
        match b[i] {
            b'"' => return Some(out),
            b'\\' if i + 1 < b.len() => {
                i += 1;
                match b[i] {
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' if i + 4 < b.len() => {
                        let hex = &json[i + 1..i + 5];
                        if let Ok(n) = u32::from_str_radix(hex, 16) {
                            if let Some(c) = char::from_u32(n) {
                                out.push(c);
                            }
                        }
                        i += 4;
                    }
                    c => out.push(c as char),
                }
            }
            _ => {
                let ch_len = utf8_len(b[i]);
                out.push_str(&json[i..(i + ch_len).min(json.len())]);
                i += ch_len - 1;
            }
        }
        i += 1;
    }
    Some(out)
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
fn num_field(json: &str, key: &str) -> i64 {
    let pat = format!("\"{key}\"");
    if let Some(pos) = json.find(&pat) {
        let rest = &json[pos + pat.len()..];
        let rest = rest.trim_start_matches([':', ' ', '\t']);
        let digits: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        return digits.parse().unwrap_or(0);
    }
    0
}

pub fn manifest_json() -> String {
    format!(
        "{{\"name\":\"Mangabat\",\"lang\":\"en\",\"versionId\":1,\"baseUrl\":{},\"mirrors\":[{},{}],\"dohHosts\":[\"www.mangabats.com\",\"mangabats.com\"],\"dohEndpoints\":[\"https://cloudflare-dns.com/dns-query\",\"https://dns.google/resolve\"],\"retryCodes\":[403,429,500,502,503,504],\"supportsLatest\":true}}",
        q(BASE_URL),
        q(MIRRORS[0]),
        q(MIRRORS[1])
    )
}

fn slug_of(url: &str) -> &str {
    let u = url.trim_end_matches('/');
    u.rsplit('/').next().unwrap_or(u)
}

pub fn request_json(kind: &str, page: i64, query: &str, url: &str) -> String {
    let page = page.max(1);
    let path = match kind {
        "popular" => format!("/manga-list/hot-manga?page={page}"),
        "latest" => format!("/manga-list/latest-manga?page={page}"),
        "search" => format!(
            "/search/story/{}",
            query.trim().to_lowercase().replace(' ', "_")
        ),
        "details" => {
            if url.starts_with("http") {
                return req(url);
            }
            url.to_string()
        }
        // MangaBox chapter list API (verified in mangabat-plus README).
        "chapters" => format!("/api/manga/{}/chapters", slug_of(url)),
        "pages" => {
            if url.starts_with("http") {
                return req(url);
            }
            url.to_string()
        }
        _ => return "{\"error\":\"unknown kind\"}".into(),
    };
    req(&format!("{BASE_URL}{path}"))
}
fn req(url: &str) -> String {
    format!(
        "{{\"url\":{},\"headers\":{{\"Referer\":{}}}}}",
        q(url),
        q(&format!("{BASE_URL}/"))
    )
}

// ---------- HTML scanning helpers (no regex, tolerant) ----------
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!("{name}=\"");
    let start = tag.find(&pat)? + pat.len();
    let end = tag[start..].find('"')? + start;
    Some(&tag[start..end])
}
fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(out.trim())
}
fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}
fn abs_url(u: &str) -> String {
    if u.starts_with("http") {
        u.to_string()
    } else if u.starts_with("//") {
        format!("https:{u}")
    } else {
        format!(
            "{BASE_URL}{}",
            if u.starts_with('/') {
                u.to_string()
            } else {
                format!("/{u}")
            }
        )
    }
}
fn path_of(u: &str) -> String {
    for m in MIRRORS {
        if let Some(p) = u.strip_prefix(m) {
            return p.to_string();
        }
    }
    u.to_string()
}

/// Listing pages (popular/latest/search): MangaBox `list-truyen-item-wrap`
/// blocks; tolerant scan for `/manga/<slug>` anchors with nearby img/title.
pub fn parse_listing(body: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    let mut items = String::new();
    let mut rest = body;
    while let Some(pos) = rest.find("/manga/") {
        let after = &rest[pos..];
        let slug: String = after[7..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        rest = &after[7..];
        if slug.is_empty() || seen.contains(&slug) {
            continue;
        }
        // Window around the anchor for title/thumbnail.
        let start = body.len() - rest.len();
        let win_start = start.saturating_sub(600);
        let win_end = (start + 600).min(body.len());
        let win = &body[win_start..win_end];
        if win.contains("chapter-") && !win.contains("list-truyen") && !win.contains("list-story") {
            // chapter links also contain /manga/<slug>/chapter-N; the slug
            // itself is still a valid manga entry, keep it.
        }
        let title = attr(win, "title")
            .map(decode_entities)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                attr(win, "alt")
                    .map(decode_entities)
                    .filter(|t| !t.is_empty())
            })
            .unwrap_or_else(|| slug.replace('-', " "));
        let thumb = find_img_src(win).unwrap_or_default();
        seen.push(slug.clone());
        if !items.is_empty() {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"url\":{},\"title\":{},\"thumbnail\":{}}}",
            q(&format!("/manga/{slug}")),
            q(&title),
            q(&thumb)
        ));
        if seen.len() >= 100 {
            break;
        }
    }
    let has_next =
        body.contains("page-next") || body.contains(">Next<") || body.contains("rel=\"next\"");
    format!("{{\"mangas\":[{items}],\"hasNext\":{has_next}}}")
}
fn find_img_src(win: &str) -> Option<String> {
    let mut rest = win;
    while let Some(pos) = rest.find("<img") {
        let tag = &rest[pos..];
        let end = tag.find('>').unwrap_or(tag.len().min(500));
        let tag = &tag[..end];
        if let Some(src) = attr(tag, "src").or_else(|| attr(tag, "data-src")) {
            if src.starts_with("http") && !src.contains("logo") {
                return Some(src.to_string());
            }
        }
        rest = &rest[pos + 4..];
    }
    None
}

pub fn parse_details(body: &str) -> String {
    let title = between(body, "<h1>", "</h1>")
        .or_else(|| between(body, "<h1 ", "</h1>").map(|s| strip_tags(&format!("<x{s}"))))
        .map(|s| strip_tags(&s))
        .unwrap_or_default();
    let thumb = find_img_src(body).unwrap_or_default();
    let author = labelled(body, "Author").unwrap_or_default();
    let status_raw = labelled(body, "Status").unwrap_or_default().to_lowercase();
    let status = if status_raw.contains("ongoing") {
        1
    } else if status_raw.contains("completed") {
        2
    } else {
        0
    };
    let genres = labelled(body, "Genres").unwrap_or_default();
    let description = between(body, "panel-story-info-description", "</div>")
        .map(|s| strip_tags(&s))
        .unwrap_or_default();
    format!(
        "{{\"title\":{},\"author\":{},\"artist\":{},\"description\":{},\"genre\":{},\"status\":{},\"thumbnail\":{}}}",
        q(&title),
        q(&author),
        q(&author),
        q(&description),
        q(&genres),
        status,
        q(&thumb)
    )
}
fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<String> {
    let start = s.find(a)? + a.len();
    let end = s[start..].find(b)? + start;
    Some(s[start..end].to_string())
}
fn labelled(body: &str, label: &str) -> Option<String> {
    let pos = body.find(label)?;
    let rest = &body[pos + label.len()..];
    let seg = &rest[..rest.len().min(400)];
    let text = strip_tags(seg);
    let text = text.trim_start_matches([':', ' ']).trim();
    let end = text.find('\n').unwrap_or(text.len());
    Some(text[..end].trim().to_string())
}

/// Chapters: JSON API (`/api/manga/<slug>/chapters`) or HTML fallback.
pub fn parse_chapters(body: &str) -> String {
    let mut items = String::new();
    let mut seen: Vec<String> = Vec::new();
    if body.trim_start().starts_with('{') {
        // Scan objects for slug/name-ish fields.
        let mut rest = body;
        while let Some(pos) = rest.find("chapter") {
            rest = &rest[pos..];
            let win = &rest[..rest.len().min(500)];
            let url = field(win, "url")
                .or_else(|| field(win, "chapter_url"))
                .or_else(|| {
                    field(win, "slug").map(|s| {
                        if s.contains('/') {
                            s
                        } else {
                            format!("/manga/x/{s}")
                        }
                    })
                });
            let name = field(win, "name")
                .or_else(|| field(win, "chapter_name"))
                .or_else(|| field(win, "title"));
            if let (Some(u), Some(n)) = (url, name) {
                let p = path_of(&u);
                if !seen.contains(&p) {
                    seen.push(p.clone());
                    push_chapter(&mut items, &p, &n);
                }
            }
            rest = &rest[7..];
            if seen.len() >= 5000 {
                break;
            }
        }
    }
    if items.is_empty() {
        // HTML: anchors to .../chapter-N
        let mut rest = body;
        while let Some(pos) = rest.find("href=\"") {
            rest = &rest[pos + 6..];
            let Some(end) = rest.find('"') else { break };
            let href = &rest[..end];
            if href.contains("/chapter-") || href.contains("/chapter_") {
                let p = path_of(href);
                if !seen.contains(&p) {
                    seen.push(p.clone());
                    let name = format!("Chapter {}", chapter_number(&p));
                    push_chapter(&mut items, &p, &name);
                }
            }
            rest = &rest[end..];
            if seen.len() >= 5000 {
                break;
            }
        }
    }
    format!("{{\"chapters\":[{items}]}}")
}
fn push_chapter(items: &mut String, url: &str, name: &str) {
    if !items.is_empty() {
        items.push(',');
    }
    items.push_str(&format!(
        "{{\"url\":{},\"name\":{},\"number\":{}}}",
        q(url),
        q(name),
        chapter_number(url)
    ));
}
fn chapter_number(url: &str) -> String {
    let slug = slug_of(url);
    let digits: String = slug
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    let n = digits.trim_matches(['.', '-']).replace('-', ".");
    if n.is_empty() {
        "-1".into()
    } else {
        n
    }
}

/// Reader page: image URLs in document order (MangaBox chapter reader).
pub fn parse_pages(body: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    let mut items = String::new();
    let mut rest = body;
    while let Some(pos) = rest.find("<img") {
        rest = &rest[pos..];
        let end = rest.find('>').unwrap_or(rest.len().min(600));
        let tag = &rest[..end];
        if let Some(src) = attr(tag, "src").or_else(|| attr(tag, "data-src")) {
            let u = abs_url(&decode_entities(src));
            let lower = u.to_lowercase();
            let is_page = (lower.ends_with(".jpg")
                || lower.ends_with(".jpeg")
                || lower.ends_with(".png")
                || lower.ends_with(".webp"))
                && !lower.contains("logo")
                && !lower.contains("avatar")
                && !lower.contains("banner");
            if is_page && !seen.contains(&u) {
                seen.push(u.clone());
                if !items.is_empty() {
                    items.push(',');
                }
                items.push_str(&format!("{{\"url\":{}}}", q(&u)));
            }
        }
        rest = &rest[4..];
        if seen.len() >= 1000 {
            break;
        }
    }
    format!("{{\"pages\":[{items}]}}")
}

pub fn handle_json(request: &str) -> String {
    match field(request, "action").as_deref() {
        Some("manifest") => manifest_json(),
        Some("request") => request_json(
            &field(request, "kind").unwrap_or_default(),
            num_field(request, "page"),
            &field(request, "query").unwrap_or_default(),
            &field(request, "url").unwrap_or_default(),
        ),
        Some("parse") => {
            let body = field(request, "body").unwrap_or_default();
            match field(request, "kind").as_deref() {
                Some("popular") | Some("latest") | Some("search") => parse_listing(&body),
                Some("details") => parse_details(&body),
                Some("chapters") => parse_chapters(&body),
                Some("pages") => parse_pages(&body),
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
    const LISTING: &str = r#"<div class="list-truyen-item-wrap"><a class="list-story-item" href="https://www.mangabats.com/manga/one-piece" title="One Piece"><img src="https://cdn.example/op.jpg" alt="One Piece"></a><h3><a href="/manga/one-piece">One Piece</a></h3></div><div class="list-truyen-item-wrap"><a href="/manga/naruto" title="Naruto"><img src="https://cdn.example/n.jpg"></a></div><a class="page-next" href="?page=2">Next</a>"#;
    #[test]
    fn listing_parses_and_dedups() {
        let out = parse_listing(LISTING);
        assert!(out.contains("\"title\":\"One Piece\""), "{out}");
        assert!(out.contains("/manga/naruto"));
        assert!(out.contains("\"hasNext\":true"));
        assert_eq!(out.matches("/manga/one-piece").count(), 1);
    }
    #[test]
    fn chapters_json_and_html() {
        let json = r#"{"success":true,"data":{"chapters":[{"name":"Chapter 10","url":"https://www.mangabats.com/manga/x/chapter-10"},{"name":"Chapter 9","url":"/manga/x/chapter-9"}]}}"#;
        let out = parse_chapters(json);
        assert!(
            out.contains("Chapter 10") && out.contains("\"number\":10"),
            "{out}"
        );
        let html = r#"<a href="/manga/x/chapter-3">c3</a><a href="/manga/x/chapter-2">c2</a>"#;
        assert!(parse_chapters(html).contains("\"number\":3"));
    }
    #[test]
    fn pages_in_order_filter_junk() {
        let html = r#"<img src="https://cdn.example/logo.png"><div class="container-chapter-reader"><img src="https://cdn.example/1.jpg"><img data-src="https://cdn.example/2.webp"></div>"#;
        let out = parse_pages(html);
        assert!(out.find("1.jpg").unwrap() < out.find("2.webp").unwrap());
        assert!(!out.contains("logo"));
    }
    #[test]
    fn request_plans_match_plus() {
        assert!(request_json("popular", 2, "", "").contains("hot-manga?page=2"));
        assert!(request_json("chapters", 1, "", "/manga/one-piece")
            .contains("/api/manga/one-piece/chapters"));
        assert!(manifest_json().contains("mangabats.com"));
        assert!(handle_json(
            r#"{"action":"parse","kind":"pages","body":"<img src=\"https://c/1.jpg\">"}"#
        )
        .contains("1.jpg"));
    }
}
