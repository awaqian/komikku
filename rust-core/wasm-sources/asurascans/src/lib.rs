//! Asura Scans as a Komikku WASM source module (`komikku-wasm-source/1`).
//!
//! Pure guest, no dependencies: it plans requests and parses HTML bodies;
//! the host performs HTTP. Site shape (asuracomic.net, Next.js):
//! listing `/series?page=N&order=rating|update`, search
//! `/series?page=N&name=<query>`, series `/series/<slug>`, chapter
//! `/series/<slug>/chapter/<number>`, reader images on a CDN
//! (webp/jpg/png), often also embedded escaped in `__NEXT_DATA__` JSON.
//! Parsing is a tolerant hand scanner: dedup by slug/URL, title/thumbnail
//! from the anchor window, chapter numbers from the URL tail, page images
//! in document order with logo/banner/avatar/icon junk filtered out.

pub const MIRRORS: [&str; 2] = ["https://asuracomic.net", "https://www.asuracomic.net"];
pub const BASE_URL: &str = MIRRORS[0];

// ---------- JSON out ----------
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

// ---------- JSON in ----------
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
/// Extract a JSON string field (first occurrence), unescaping escapes
/// including `\uXXXX` surrogate pairs.
fn field(json: &str, key: &str) -> Option<String> {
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
                        let n = u32::from_str_radix(&json[i + 1..i + 5], 16).unwrap_or(0);
                        i += 4;
                        if (0xD800..0xDC00).contains(&n)
                            && json[i + 1..].starts_with("\\u")
                            && i + 6 < b.len()
                        {
                            let lo = u32::from_str_radix(&json[i + 3..i + 7], 16).unwrap_or(0);
                            if (0xDC00..0xE000).contains(&lo) {
                                let c = 0x10000 + ((n - 0xD800) << 10) + (lo - 0xDC00);
                                if let Some(ch) = char::from_u32(c) {
                                    out.push(ch);
                                }
                                i += 6;
                            }
                        } else if let Some(ch) = char::from_u32(n) {
                            out.push(ch);
                        }
                    }
                    c => out.push(c as char),
                }
            }
            _ => {
                let n = utf8_len(b[i]).min(json.len() - i);
                out.push_str(&json[i..i + n]);
                i += n - 1;
            }
        }
        i += 1;
    }
    Some(out)
}
fn num_field(json: &str, key: &str) -> i64 {
    let pat = format!("\"{key}\"");
    if let Some(pos) = json.find(&pat) {
        let rest = json[pos + pat.len()..].trim_start_matches([':', ' ', '\t']);
        let digits: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        return digits.parse().unwrap_or(0);
    }
    0
}

// ---------- manifest / request plan ----------
pub fn manifest_json() -> String {
    format!(
        "{{\"name\":\"Asura Scans\",\"lang\":\"en\",\"versionId\":1,\"baseUrl\":{},\"mirrors\":[{},{}],\"dohHosts\":[\"asuracomic.net\",\"www.asuracomic.net\"],\"dohEndpoints\":[\"https://cloudflare-dns.com/dns-query\",\"https://dns.google/resolve\"],\"retryCodes\":[403,429,500,502,503,504],\"supportsLatest\":true}}",
        q(BASE_URL),
        q(MIRRORS[0]),
        q(MIRRORS[1])
    )
}
fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}
fn abs_url(u: &str) -> String {
    let u = u.trim();
    if u.starts_with("http://") || u.starts_with("https://") {
        u.to_string()
    } else if let Some(rest) = u.strip_prefix("//") {
        format!("https://{rest}")
    } else if u.starts_with('/') {
        format!("{BASE_URL}{u}")
    } else {
        format!("{BASE_URL}/{u}")
    }
}
fn req(url: &str) -> String {
    format!(
        "{{\"url\":{},\"headers\":{{\"Referer\":{}}}}}",
        q(url),
        q(&format!("{BASE_URL}/"))
    )
}
pub fn request_json(kind: &str, page: i64, query: &str, url: &str) -> String {
    let page = page.max(1);
    let path = match kind {
        "popular" => format!("/series?page={page}&order=rating"),
        "latest" => format!("/series?page={page}&order=update"),
        "search" => format!("/series?page={page}&name={}", url_encode(query.trim())),
        // Series page carries details and the full chapter list.
        "details" | "chapters" | "pages" => return req(&abs_url(url)),
        _ => return "{\"error\":\"unknown kind\"}".into(),
    };
    req(&format!("{BASE_URL}{path}"))
}

// ---------- HTML scanning helpers ----------
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let pat = format!("{name}={quote}");
        if let Some(start) = tag.find(&pat) {
            let start = start + pat.len();
            if let Some(end) = tag[start..].find(quote) {
                return Some(&tag[start..start + end]);
            }
        }
    }
    None
}
fn decode_entities(s: &str) -> String {
    let mut out = s
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    // Numeric entities &#123; / &#x1F600;
    while let Some(start) = out.find("&#") {
        let rest = &out[start + 2..];
        let Some(end) = rest.find(';') else { break };
        let num = &rest[..end];
        let parsed = num
            .strip_prefix(['x', 'X'])
            .map(|h| u32::from_str_radix(h, 16))
            .unwrap_or_else(|| num.parse());
        match parsed.ok().and_then(char::from_u32) {
            Some(c) => out.replace_range(start..start + 2 + end + 1, &c.to_string()),
            None => break,
        }
    }
    out
}
fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn path_of(u: &str) -> String {
    for m in MIRRORS {
        if let Some(p) = u.strip_prefix(m) {
            return p.to_string();
        }
    }
    u.to_string()
}
/// Next.js image optimizer URLs wrap the real image in `?url=<encoded>`.
fn unwrap_next_image(u: &str) -> String {
    if let Some(pos) = u.find("/_next/image?") {
        if let Some(start) = u[pos..].find("url=") {
            let enc = &u[pos + start + 4..];
            let enc = enc.split('&').next().unwrap_or(enc);
            return percent_decode(enc);
        }
    }
    u.to_string()
}
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn is_junk_image(lower: &str) -> bool {
    [
        "logo",
        "banner",
        "avatar",
        "icon",
        "favicon",
        "placeholder",
        "sprite",
    ]
    .iter()
    .any(|k| lower.contains(k))
}
fn img_url_in(win: &str) -> Option<String> {
    let mut rest = win;
    while let Some(pos) = rest.find("<img") {
        let tag = &rest[pos..];
        let end = tag.find('>').unwrap_or(tag.len().min(800));
        let tag = &tag[..end];
        let src = attr(tag, "src")
            .filter(|s| !s.starts_with("data:"))
            .or_else(|| attr(tag, "data-src"))
            .or_else(|| {
                attr(tag, "srcset")
                    .and_then(|ss| ss.rsplit(',').next()?.trim().split_whitespace().next())
            });
        if let Some(src) = src {
            let u = abs_url(&unwrap_next_image(&decode_entities(src)));
            if !is_junk_image(&u.to_lowercase()) {
                return Some(u);
            }
        }
        rest = &rest[pos + 4..];
    }
    None
}
fn meta_content(body: &str, prop: &str) -> Option<String> {
    let mut rest = body;
    while let Some(pos) = rest.find("<meta") {
        let tag = &rest[pos..];
        let end = tag.find('>').unwrap_or(tag.len().min(800));
        let tag = &tag[..end];
        if attr(tag, "property") == Some(prop) || attr(tag, "name") == Some(prop) {
            if let Some(c) = attr(tag, "content") {
                return Some(decode_entities(c));
            }
        }
        rest = &rest[pos + 5..];
    }
    None
}
fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let start = s.find(a)? + a.len();
    let end = s[start..].find(b)? + start;
    Some(&s[start..end])
}
/// Text after a label like `Author` / `Status`, up to a line-ish boundary.
fn labelled(body: &str, labels: &[&str]) -> Option<String> {
    for label in labels {
        if let Some(pos) = body.find(label) {
            let rest = &body[pos + label.len()..];
            let seg = &rest[..rest.len().min(500)];
            let text = strip_tags(seg);
            let text = text.trim_start_matches([':', ' ', '-']).trim();
            // Cut at the next known label so fields do not bleed together.
            let mut end = text.len();
            for other in [
                "Author", "Artist", "Status", "Genres", "Genre", "Type", "Rating",
            ] {
                if other != *label {
                    if let Some(p) = text.find(other) {
                        end = end.min(p);
                    }
                }
            }
            let v = text[..end].trim().trim_end_matches(',').trim();
            if !v.is_empty() && v.len() <= 200 {
                return Some(v.to_string());
            }
        }
    }
    None
}

// ---------- listing (popular / latest / search) ----------
pub fn parse_listing(body: &str) -> String {
    let body = &body.replace("\\/", "/");
    let mut seen: Vec<String> = Vec::new();
    let mut items = String::new();
    let mut rest = body.as_str();
    while let Some(pos) = rest.find("/series/") {
        let after = &rest[pos + 8..];
        let slug: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        rest = after;
        // Skip chapter links, bare /series, and nav-ish slugs.
        if slug.is_empty() || after[slug.len()..].starts_with("/chapter") || seen.contains(&slug) {
            continue;
        }
        let start = body.len() - rest.len() - 8;
        let win = &body[start.saturating_sub(700)..(start + 900).min(body.len())];
        let title = attr(win, "alt")
            .map(|t| strip_tags(t))
            .filter(|t| !t.is_empty() && !t.to_lowercase().contains("cover"))
            .or_else(|| {
                between(win, "<h3", "</h3>")
                    .or_else(|| between(win, "<h2", "</h2>"))
                    .map(strip_tags)
                    .filter(|t| !t.is_empty())
            })
            .or_else(|| {
                attr(win, "title")
                    .map(|t| strip_tags(t))
                    .filter(|t| !t.is_empty())
            })
            .unwrap_or_else(|| slug.replace('-', " "));
        let thumb = img_url_in(win).unwrap_or_default();
        seen.push(slug.clone());
        if !items.is_empty() {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"url\":{},\"title\":{},\"thumbnail\":{}}}",
            q(&format!("/series/{slug}")),
            q(&title),
            q(&thumb)
        ));
        if seen.len() >= 100 {
            break;
        }
    }
    let has_next = body.contains("rel=\"next\"")
        || body.contains("aria-label=\"Next")
        || body.contains(">Next<")
        || body.contains(">Next </");
    format!("{{\"mangas\":[{items}],\"hasNext\":{has_next}}}")
}

// ---------- details ----------
pub fn parse_details(body: &str) -> String {
    let body = &body.replace("\\/", "/");
    let title = between(body, "<h1", "</h1>")
        .map(|s| strip_tags(&format!("<x{s}")))
        .filter(|t| !t.is_empty())
        .or_else(|| meta_content(body, "og:title"))
        .unwrap_or_default();
    let thumbnail = meta_content(body, "og:image")
        .map(|u| abs_url(&unwrap_next_image(&u)))
        .filter(|u| !is_junk_image(&u.to_lowercase()))
        .or_else(|| img_url_in(body))
        .unwrap_or_default();
    let author = labelled(body, &["Author"]).unwrap_or_default();
    let artist = labelled(body, &["Artist"]).unwrap_or_else(|| author.clone());
    let status_raw = labelled(body, &["Status"])
        .unwrap_or_default()
        .to_lowercase();
    // SManga status codes.
    let status = if status_raw.contains("ongoing") {
        1
    } else if status_raw.contains("completed") || status_raw.contains("complete") {
        2
    } else if status_raw.contains("hiatus") {
        6
    } else if status_raw.contains("dropped") || status_raw.contains("cancelled") {
        5
    } else {
        0
    };
    // Genres: labelled text, else genre filter links.
    let mut genre = labelled(body, &["Genres", "Genre"]).unwrap_or_default();
    if genre.is_empty() {
        let mut genres: Vec<String> = Vec::new();
        let mut rest = body.as_str();
        while let Some(pos) = rest.find("genres=") {
            rest = &rest[pos + 7..];
            let g: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '%')
                .collect();
            let g = percent_decode(&g).replace('-', " ");
            if !g.is_empty() && !genres.contains(&g) {
                genres.push(g);
            }
            if genres.len() >= 20 {
                break;
            }
        }
        genre = genres.join(", ");
    }
    let description = between(body, "Synopsis", "</p>")
        .map(strip_tags)
        .filter(|d| d.len() > 20)
        .or_else(|| meta_content(body, "og:description"))
        .or_else(|| meta_content(body, "description"))
        .unwrap_or_default();
    format!(
        "{{\"title\":{},\"author\":{},\"artist\":{},\"description\":{},\"genre\":{},\"status\":{},\"thumbnail\":{}}}",
        q(&title),
        q(&author),
        q(&artist),
        q(&description),
        q(&genre),
        status,
        q(&thumbnail)
    )
}

// ---------- chapters ----------
fn chapter_number(url: &str) -> String {
    let tail = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let digits: String = tail
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let n = digits.trim_matches('.');
    if n.is_empty() || n.parse::<f64>().is_err() {
        "-1".into()
    } else {
        n.to_string()
    }
}
pub fn parse_chapters(body: &str) -> String {
    let body = &body.replace("\\/", "/");
    let mut seen: Vec<String> = Vec::new();
    let mut items = String::new();
    let mut rest = body.as_str();
    while let Some(pos) = rest.find("/chapter/") {
        // Walk back to the start of this href value.
        let upto = &rest[..pos];
        let href_start = upto.rfind('"').map(|p| p + 1).unwrap_or(0);
        let href = &rest[href_start..];
        let end = href
            .find(['"', '\'', '<', ' ', '\\'])
            .unwrap_or(href.len().min(300));
        let href = href[..end].trim_end_matches('/');
        rest = &rest[pos + 9..];
        if !href.contains("/series/") {
            continue;
        }
        let path = path_of(href);
        if seen.contains(&path) {
            continue;
        }
        // Anchor text right after the href, if this was an <a> tag.
        let after = &rest[..rest.len().min(600)];
        let name = between(after, ">", "</a>")
            .map(strip_tags)
            .filter(|t| t.to_lowercase().contains("chapter") && t.len() <= 120)
            .unwrap_or_else(|| format!("Chapter {}", chapter_number(&path)));
        seen.push(path.clone());
        if !items.is_empty() {
            items.push(',');
        }
        items.push_str(&format!(
            "{{\"url\":{},\"name\":{},\"number\":{}}}",
            q(&path),
            q(&name),
            chapter_number(&path)
        ));
        if seen.len() >= 5000 {
            break;
        }
    }
    format!("{{\"chapters\":[{items}]}}")
}

// ---------- pages ----------
fn is_page_image(u: &str) -> bool {
    let lower = u.to_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    (path.ends_with(".jpg")
        || path.ends_with(".jpeg")
        || path.ends_with(".png")
        || path.ends_with(".webp"))
        && !is_junk_image(&lower)
        && !lower.contains("/cover")
        && !lower.contains("thumbnail")
}
pub fn parse_pages(body: &str) -> String {
    let body = &body.replace("\\/", "/");
    let mut seen: Vec<String> = Vec::new();
    let mut items = String::new();
    let push = |u: String, seen: &mut Vec<String>, items: &mut String| {
        if is_page_image(&u) && !seen.contains(&u) {
            seen.push(u.clone());
            if !items.is_empty() {
                items.push(',');
            }
            items.push_str(&format!("{{\"url\":{}}}", q(&u)));
        }
    };
    // 1) <img> tags in document order.
    let mut rest = body.as_str();
    while let Some(pos) = rest.find("<img") {
        let tag = &rest[pos..];
        let end = tag.find('>').unwrap_or(tag.len().min(900));
        let tag = &tag[..end];
        if let Some(src) = attr(tag, "src")
            .filter(|s| !s.starts_with("data:"))
            .or_else(|| attr(tag, "data-src"))
            .or_else(|| {
                attr(tag, "srcset")
                    .and_then(|ss| ss.rsplit(',').next()?.trim().split_whitespace().next())
            })
        {
            push(
                abs_url(&unwrap_next_image(&decode_entities(src))),
                &mut seen,
                &mut items,
            );
        }
        rest = &rest[pos + 4..];
        if seen.len() >= 1000 {
            break;
        }
    }
    // 2) Fallback: raw image URLs embedded in __NEXT_DATA__ JSON.
    if seen.is_empty() {
        let mut rest = body.as_str();
        while let Some(pos) = rest.find("https://") {
            let tail = &rest[pos..];
            let end = tail
                .find(['"', '\'', '<', ' ', '\\', ')'])
                .unwrap_or(tail.len().min(500));
            push(
                unwrap_next_image(&decode_entities(&tail[..end])),
                &mut seen,
                &mut items,
            );
            rest = &tail[8..];
            if seen.len() >= 1000 {
                break;
            }
        }
    }
    format!("{{\"pages\":[{items}]}}")
}

// ---------- dispatch / ABI ----------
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

    // Fixture shaped like the Next.js series grid: card anchor wraps a
    // cover <img alt=title>, a heading repeats the link, chapter links
    // and a Next pager are present.
    const LISTING: &str = r#"<div class="grid">
      <a href="/series/nano-machine-abc123"><div><img alt="Nano Machine" src="/_next/image?url=https%3A%2F%2Fgg.asuracomic.net%2Fstorage%2Fmedia%2F1%2Fcover.webp&w=256&q=75"></div><h3>Nano Machine</h3></a>
      <a href="/series/nano-machine-abc123/chapter/251">Chapter 251</a>
      <a href="/series/omniscient-reader-def456"><img alt="Omniscient Reader" src="https://gg.asuracomic.net/storage/media/2/cover.webp"><h3>Omniscient Reader</h3></a>
      <a href="/series/nano-machine-abc123"><h3>Nano Machine</h3></a>
      </div><a aria-label="Next page" href="/series?page=2&order=rating">Next</a>"#;

    #[test]
    fn listing_dedups_titles_thumbs_has_next() {
        let out = parse_listing(LISTING);
        assert_eq!(
            out.matches("/series/nano-machine-abc123\"").count(),
            1,
            "{out}"
        );
        assert!(out.contains("\"title\":\"Nano Machine\""), "{out}");
        assert!(
            out.contains("https://gg.asuracomic.net/storage/media/1/cover.webp"),
            "next/image unwrapped: {out}"
        );
        assert!(out.contains("/series/omniscient-reader-def456"), "{out}");
        assert!(!out.contains("/chapter/"), "{out}");
        assert!(out.contains("\"hasNext\":true"), "{out}");
    }

    const DETAILS: &str = r#"<html><head>
      <meta property="og:title" content="Nano Machine">
      <meta property="og:image" content="https://gg.asuracomic.net/storage/media/1/cover.webp">
      <meta property="og:description" content="Cheon Yeo-Woon, an orphan &amp; member of the Demonic Cult.">
      </head><body><img src="https://asuracomic.net/logo.png">
      <h1 class="text-xl">Nano Machine</h1>
      <div><span>Author</span><span>Han-Jung-Wol-Ya</span></div>
      <div><span>Artist</span><span>Geum-Gang-Bul-Goe</span></div>
      <div><span>Status</span><span>Ongoing</span></div>
      <div><span>Genres</span><a href="/series?genres=action">Action</a><a href="/series?genres=martial-arts">Martial Arts</a></div>
      <h2>Synopsis</h2><p>Cheon Yeo-Woon, an orphan from the Demonic Cult, gets a nano machine injected into his body.</p>
      </body></html>"#;

    #[test]
    fn details_fields_and_status() {
        let out = parse_details(DETAILS);
        assert!(out.contains("\"title\":\"Nano Machine\""), "{out}");
        assert!(out.contains("Han-Jung-Wol-Ya"), "{out}");
        assert!(out.contains("Geum-Gang-Bul-Goe"), "{out}");
        assert!(out.contains("\"status\":1"), "{out}");
        assert!(out.contains("Action"), "{out}");
        assert!(out.contains("nano machine injected"), "{out}");
        assert!(
            out.contains("cover.webp") && !out.contains("logo.png"),
            "{out}"
        );
    }

    #[test]
    fn chapters_numbers_dedup_order() {
        let html = r#"<div>
          <a href="/series/nano-machine-abc123/chapter/251"><span>Chapter 251</span><span>2 hours ago</span></a>
          <a href="https://asuracomic.net/series/nano-machine-abc123/chapter/250.5">Chapter 250.5</a>
          <a href="/series/nano-machine-abc123/chapter/251">Chapter 251</a>
          <a href="/series/nano-machine-abc123/chapter/1">Chapter 1</a></div>
          <script id="__NEXT_DATA__">{"x":"\/series\/nano-machine-abc123\/chapter\/249"}</script>"#;
        let out = parse_chapters(html);
        assert_eq!(out.matches("chapter/251\"").count(), 1, "{out}");
        assert!(out.contains("\"number\":251"), "{out}");
        assert!(out.contains("\"number\":250.5"), "{out}");
        assert!(out.contains("\"number\":249"), "escaped NEXT_DATA: {out}");
        assert!(
            out.find("chapter/251").unwrap() < out.find("chapter/1\"").unwrap(),
            "document order kept: {out}"
        );
    }

    #[test]
    fn pages_order_filter_junk_and_next_data_fallback() {
        let html = r#"<header><img src="https://asuracomic.net/logo.png"><img src="https://cdn.example/banner.jpg"></header>
          <div><img src="https://gg.asuracomic.net/storage/media/9/01.webp">
          <img data-src="https://gg.asuracomic.net/storage/media/9/02.webp">
          <img srcset="https://gg.asuracomic.net/storage/media/9/03.webp 800w">
          <img src="https://gg.asuracomic.net/storage/media/9/01.webp"></div>"#;
        let out = parse_pages(html);
        assert_eq!(out.matches("01.webp").count(), 1, "{out}");
        assert!(out.find("01.webp").unwrap() < out.find("02.webp").unwrap());
        assert!(out.find("02.webp").unwrap() < out.find("03.webp").unwrap());
        assert!(!out.contains("logo") && !out.contains("banner"), "{out}");

        let json_only = r#"<script id="__NEXT_DATA__">{"pages":[{"url":"https:\/\/gg.asuracomic.net\/storage\/media\/9\/01.webp"},{"url":"https:\/\/gg.asuracomic.net\/storage\/media\/9\/02.webp"}]}</script>"#;
        let out = parse_pages(json_only);
        assert!(out.contains("01.webp") && out.contains("02.webp"), "{out}");
    }

    #[test]
    fn manifest_and_request_plans() {
        let m = manifest_json();
        assert!(m.contains("\"name\":\"Asura Scans\""), "{m}");
        assert!(
            m.contains("\"lang\":\"en\"") && m.contains("\"supportsLatest\":true"),
            "{m}"
        );
        assert!(m.contains("https://asuracomic.net"), "{m}");
        assert!(request_json("popular", 2, "", "").contains("/series?page=2&order=rating"));
        assert!(request_json("latest", 1, "", "").contains("/series?page=1&order=update"));
        assert!(request_json("search", 1, "nano machine", "")
            .contains("/series?page=1&name=nano%20machine"));
        assert!(
            request_json("details", 1, "", "/series/nano-machine-abc123")
                .contains("https://asuracomic.net/series/nano-machine-abc123")
        );
        assert!(
            request_json("chapters", 1, "", "/series/nano-machine-abc123")
                .contains("/series/nano-machine-abc123")
        );
        assert!(request_json("pages", 1, "", "/series/x/chapter/3").contains("/series/x/chapter/3"));
        assert!(request_json("bogus", 1, "", "").contains("error"));
        assert!(handle_json(r#"{"action":"manifest"}"#).contains("Asura Scans"));
        assert!(handle_json(
            r#"{"action":"parse","kind":"pages","body":"<img src=\"https://c.example/1.webp\">"}"#
        )
        .contains("1.webp"));
    }
}
