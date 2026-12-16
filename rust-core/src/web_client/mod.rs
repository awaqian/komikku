// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0
//
// WebView replacement for the source path (FULL100 webview sector):
// a Rust HTTP client (ureq + rustls) with its own cookie jar, challenge
// classification, and an embedded JavaScript engine (in-tree subset). Kotlin WebView
// stays only as fallback for interactive login and real-browser challenges
// (Cloudflare managed/Turnstile), which no HTTP client can pass honestly.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub host_only: bool,
    /// Unix seconds; None = session cookie.
    pub expires: Option<i64>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CookieJar {
    pub cookies: Vec<Cookie>,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Minimal URL split: (scheme, host, path). Host lowercased, port stripped.
pub fn split_url(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or("/").to_string();
    Some((
        scheme,
        host,
        if path.is_empty() { "/".into() } else { path },
    ))
}

fn domain_matches(host: &str, cookie: &Cookie) -> bool {
    if cookie.host_only {
        host == cookie.domain
    } else {
        host == cookie.domain || host.ends_with(&format!(".{}", cookie.domain))
    }
}

impl CookieJar {
    pub fn from_json(json: &str) -> Self {
        serde_json::from_str(json).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{\"cookies\":[]}".into())
    }

    /// Store one `Set-Cookie` header value received from `url`.
    pub fn store(&mut self, url: &str, set_cookie: &str) {
        let Some((_, host, req_path)) = split_url(url) else {
            return;
        };
        let mut parts = set_cookie.split(';');
        let Some(first) = parts.next() else { return };
        let Some((name, value)) = first.trim().split_once('=') else {
            return;
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let mut cookie = Cookie {
            name,
            value: value.trim().to_string(),
            domain: host.clone(),
            path: default_path(&req_path),
            secure: false,
            host_only: true,
            expires: None,
        };
        let mut delete = false;
        for attr in parts {
            let attr = attr.trim();
            let (k, v) = match attr.split_once('=') {
                Some((k, v)) => (k.trim().to_ascii_lowercase(), v.trim().to_string()),
                None => (attr.to_ascii_lowercase(), String::new()),
            };
            match k.as_str() {
                "domain" => {
                    let d = v.trim_start_matches('.').to_ascii_lowercase();
                    // Reject cookies for unrelated domains (RFC 6265 §5.3).
                    if host == d || host.ends_with(&format!(".{d}")) {
                        cookie.domain = d;
                        cookie.host_only = false;
                    }
                }
                "path" if v.starts_with('/') => cookie.path = v,
                "secure" => cookie.secure = true,
                "expires" => {
                    if let Some(ts) = parse_http_date(&v) {
                        if ts <= now_secs() {
                            delete = true;
                        } else {
                            cookie.expires = Some(ts);
                        }
                    }
                }
                "max-age" => {
                    if let Ok(secs) = v.parse::<i64>() {
                        if secs <= 0 {
                            delete = true;
                        } else {
                            cookie.expires = Some(now_secs() + secs);
                        }
                    }
                }
                _ => {}
            }
        }
        self.cookies.retain(|c| {
            !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        });
        if !delete {
            self.cookies.push(cookie);
        }
    }

    /// `Cookie` header value for a request to `url`, expired cookies pruned.
    pub fn header_for(&mut self, url: &str) -> String {
        let Some((scheme, host, path)) = split_url(url) else {
            return String::new();
        };
        let now = now_secs();
        self.cookies
            .retain(|c| c.expires.map(|e| e > now).unwrap_or(true));
        let mut matched: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| {
                domain_matches(&host, c)
                    && path.starts_with(&c.path)
                    && (!c.secure || scheme == "https")
            })
            .collect();
        // Longer paths first, per RFC 6265 §5.4 ordering.
        matched.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        matched
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Import an Android WebView / OkHttp `Cookie` header (`a=1; b=2`) for
    /// `url` into the jar: the Android -> Rust half of two-way sync. Cookies
    /// become host-only for the URL host unless already present as domain
    /// cookies, in which case their scope is preserved.
    pub fn import_cookie_header(&mut self, url: &str, header: &str) {
        let Some((scheme, host, _)) = split_url(url) else {
            return;
        };
        for pair in header.split(';') {
            let Some((name, value)) = pair.trim().split_once('=') else {
                continue;
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            if let Some(existing) = self
                .cookies
                .iter_mut()
                .find(|c| c.name == name && domain_matches(&host, c))
            {
                existing.value = value.trim().to_string();
                continue;
            }
            self.cookies.push(Cookie {
                name,
                value: value.trim().to_string(),
                domain: host.clone(),
                path: "/".into(),
                secure: scheme == "https",
                host_only: true,
                expires: None,
            });
        }
    }

    /// Export cookies for `url` as `Set-Cookie` lines Android's CookieManager
    /// accepts: the Rust -> Android half of two-way sync.
    pub fn export_set_cookies(&mut self, url: &str) -> Vec<String> {
        let Some((scheme, host, path)) = split_url(url) else {
            return Vec::new();
        };
        let now = now_secs();
        self.cookies
            .retain(|c| c.expires.map(|e| e > now).unwrap_or(true));
        self.cookies
            .iter()
            .filter(|c| {
                domain_matches(&host, c)
                    && path.starts_with(&c.path)
                    && (!c.secure || scheme == "https")
            })
            .map(|c| {
                let mut line = format!("{}={}; Path={}", c.name, c.value, c.path);
                if !c.host_only {
                    line += &format!("; Domain={}", c.domain);
                }
                if c.secure {
                    line += "; Secure";
                }
                if let Some(exp) = c.expires {
                    line += &format!("; Max-Age={}", (exp - now).max(0));
                }
                line
            })
            .collect()
    }

    /// Merge another jar JSON (e.g. persisted state) into this one; entries
    /// in `other_json` win on name+domain+path. Expired entries are pruned.
    pub fn merge_json(&mut self, other_json: &str) {
        let other = CookieJar::from_json(other_json);
        for cookie in other.cookies {
            self.cookies.retain(|c| {
                !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
            });
            self.cookies.push(cookie);
        }
        let now = now_secs();
        self.cookies
            .retain(|c| c.expires.map(|e| e > now).unwrap_or(true));
    }

    pub fn get(&self, domain_suffix: &str, name: &str) -> Option<String> {
        self.cookies
            .iter()
            .find(|c| c.name == name && c.domain.ends_with(domain_suffix))
            .map(|c| c.value.clone())
    }
}

fn default_path(req_path: &str) -> String {
    match req_path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => req_path[..i].to_string(),
    }
}

/// Parse an IMF-fixdate (`Wed, 21 Oct 2015 07:28:00 GMT`) to unix seconds.
pub fn parse_http_date(text: &str) -> Option<i64> {
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<&str> = text.split_whitespace().collect();
    // [Wed,, 21, Oct, 2015, 07:28:00, GMT]
    if parts.len() < 5 {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = months.iter().position(|m| *m == parts[2])? as i64 + 1;
    let year: i64 = parts[3].parse().ok()?;
    let mut hms = parts[4].split(':');
    let (h, mi, sec): (i64, i64, i64) = (
        hms.next()?.parse().ok()?,
        hms.next()?.parse().ok()?,
        hms.next().unwrap_or("0").parse().ok()?,
    );
    // Days since epoch (Howard Hinnant civil algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + sec)
}

/// `application/x-www-form-urlencoded` encoding of name/value pairs.
pub fn form_encode(pairs: &[(String, String)]) -> String {
    fn enc(text: &str) -> String {
        let mut out = String::new();
        for b in text.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(b as char)
                }
                b' ' => out.push('+'),
                _ => out += &format!("%{b:02X}"),
            }
        }
        out
    }
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// What stands between us and the page, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Challenge {
    None,
    /// Cloudflare managed challenge / Turnstile: needs a real browser.
    CloudflareBrowser,
    /// Interactive login wall: needs a real browser for the user to type in.
    InteractiveLogin,
    /// Generic bot wall we cannot classify further.
    BotWall,
}

impl Challenge {
    pub fn needs_webview(self) -> bool {
        self != Challenge::None
    }
    pub fn code(self) -> i32 {
        match self {
            Challenge::None => 0,
            Challenge::CloudflareBrowser => 1,
            Challenge::InteractiveLogin => 2,
            Challenge::BotWall => 3,
        }
    }
}

pub fn classify_challenge(
    status: u16,
    headers: &BTreeMap<String, String>,
    body: &[u8],
) -> Challenge {
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.to_ascii_lowercase())
    };
    if header("cf-mitigated").as_deref() == Some("challenge") {
        return Challenge::CloudflareBrowser;
    }
    let text = String::from_utf8_lossy(&body[..body.len().min(64 * 1024)]).to_ascii_lowercase();
    if text.contains("challenges.cloudflare.com")
        || text.contains("cf-turnstile")
        || text.contains("just a moment")
        || text.contains("_cf_chl_opt")
    {
        return Challenge::CloudflareBrowser;
    }
    if (status == 401 || status == 403)
        && (text.contains("type=\"password\"") || text.contains("type='password'"))
    {
        return Challenge::InteractiveLogin;
    }
    if status == 403
        && (text.contains("captcha")
            || text.contains("are you a robot")
            || text.contains("verify you are human")
            || text.contains("access denied"))
    {
        return Challenge::BotWall;
    }
    Challenge::None
}

#[derive(Debug, Clone)]
pub struct WebFetchResult {
    pub status: u16,
    pub final_url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub set_cookies: Vec<String>,
    pub cookies_json: String,
    pub challenge: Challenge,
    pub error: String,
}

/// One HTTP request for [`web_request`]. Body is raw bytes; callers set
/// `content_type` (`application/x-www-form-urlencoded`, `application/json`,
/// multipart is out of scope and falls back to OkHttp/WebView).
#[derive(Debug, Clone, Default)]
pub struct WebRequest {
    pub method: String,
    pub url: String,
    pub body: Vec<u8>,
    pub content_type: String,
}

/// Fetch `url` with the Rust HTTP client (GET). See [`web_request`].
pub fn web_fetch(
    url: &str,
    user_agent: &str,
    extra_headers: &BTreeMap<String, String>,
    cookies_json: &str,
) -> WebFetchResult {
    web_request(
        &WebRequest {
            method: "GET".into(),
            url: url.to_string(),
            body: Vec::new(),
            content_type: String::new(),
        },
        user_agent,
        extra_headers,
        cookies_json,
    )
}

/// Run one request (GET/POST/PUT/PATCH/DELETE/HEAD) with the Rust HTTP
/// client. Redirects are followed manually so every hop's Set-Cookie lands
/// in the jar, with browser semantics: 303 always becomes GET, 301/302 turn
/// POST into GET, 307/308 preserve method and body. Never panics; failures
/// land in `error` with status 0 so Kotlin can fall back to WebView.
pub fn web_request(
    request: &WebRequest,
    user_agent: &str,
    extra_headers: &BTreeMap<String, String>,
    cookies_json: &str,
) -> WebFetchResult {
    let mut jar = CookieJar::from_json(cookies_json);
    let mut builder = ureq::AgentBuilder::new().redirects(0);
    // Honour proxy env (VM/dev); on-device these are unset and it is direct.
    let is_local = split_url(&request.url)
        .map(|(_, host, _)| host == "localhost" || host == "127.0.0.1" || host == "::1")
        .unwrap_or(false);
    if !is_local {
        if let Ok(proxy) = std::env::var("HTTPS_PROXY").or_else(|_| std::env::var("https_proxy")) {
            if let Ok(proxy) = ureq::Proxy::new(&proxy) {
                builder = builder.proxy(proxy);
            }
        }
    }
    let agent = builder
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .build();
    let mut current = request.url.clone();
    let mut method = if request.method.is_empty() {
        "GET".to_string()
    } else {
        request.method.to_ascii_uppercase()
    };
    let mut body = request.body.clone();
    let mut content_type = request.content_type.clone();
    let mut set_cookies = Vec::new();
    for _hop in 0..=10 {
        let mut req = agent
            .request(&method, &current)
            .set("User-Agent", user_agent);
        for (k, v) in extra_headers {
            req = req.set(k, v);
        }
        if !content_type.is_empty() && !body.is_empty() {
            req = req.set("Content-Type", &content_type);
        }
        let cookie_header = jar.header_for(&current);
        if !cookie_header.is_empty() {
            req = req.set("Cookie", &cookie_header);
        }
        let response = match if body.is_empty() && method == "GET" {
            req.call()
        } else {
            req.send_bytes(&body)
        } {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => {
                return WebFetchResult {
                    status: 0,
                    final_url: current,
                    headers: BTreeMap::new(),
                    body: Vec::new(),
                    set_cookies,
                    cookies_json: jar.to_json(),
                    challenge: Challenge::BotWall,
                    error: e.to_string(),
                };
            }
        };
        let status = response.status();
        let mut headers = BTreeMap::new();
        for name in response.headers_names() {
            let values = response.all(&name);
            if !values.is_empty() {
                for v in &values {
                    if name.eq_ignore_ascii_case("set-cookie") {
                        jar.store(&current, v);
                        set_cookies.push(v.to_string());
                    }
                }
                headers.insert(name.to_ascii_lowercase(), values.join(", "));
            }
        }
        if (300..400).contains(&status) {
            if let Some(location) = headers.get("location") {
                current = resolve_redirect(&current, location);
                if status == 303 || ((status == 301 || status == 302) && method == "POST") {
                    method = "GET".into();
                    body = Vec::new();
                    content_type = String::new();
                }
                continue;
            }
        }
        let mut resp_body = Vec::new();
        let _ = response
            .into_reader()
            .take(MAX_BODY_BYTES as u64)
            .read_to_end(&mut resp_body);
        let challenge = classify_challenge(status, &headers, &resp_body);
        return WebFetchResult {
            status,
            final_url: current,
            headers,
            body: resp_body,
            set_cookies,
            cookies_json: jar.to_json(),
            challenge,
            error: String::new(),
        };
    }
    WebFetchResult {
        status: 0,
        final_url: current,
        headers: BTreeMap::new(),
        body: Vec::new(),
        set_cookies,
        cookies_json: jar.to_json(),
        challenge: Challenge::BotWall,
        error: "too many redirects".into(),
    }
}

fn resolve_redirect(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_string();
    }
    let Some((scheme, _host, path)) = split_url(base) else {
        return location.to_string();
    };
    // Authority as written (host:port), so non-default ports survive.
    let authority = base
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or(""))
        .unwrap_or("");
    if let Some(rest) = location.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if location.starts_with('/') {
        return format!("{scheme}://{authority}{location}");
    }
    let dir = default_path(&path);
    let sep = if dir.ends_with('/') { "" } else { "/" };
    format!("{scheme}://{authority}{dir}{sep}{location}")
}

pub mod js;
pub mod login;

/// Evaluate a JavaScript snippet in the embedded engine and return its
/// completion value as a string. This is the light-JS layer sources use for
/// token/decoder scripts; it is not a DOM and does not pretend to be one.
pub fn eval_js(script: &str) -> Result<String, String> {
    js::eval(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_jar_domain_path_secure_expiry() {
        let mut jar = CookieJar::default();
        jar.store(
            "https://www.example.com/manga/1",
            "cf_clearance=abc; Domain=.example.com; Path=/; Secure; Max-Age=3600",
        );
        jar.store("https://www.example.com/", "session=xyz; Path=/manga");
        assert_eq!(
            jar.header_for("https://www.example.com/manga/2"),
            "session=xyz; cf_clearance=abc"
        );
        // Domain cookie crosses subdomains, host-only cookie does not.
        assert_eq!(
            jar.header_for("https://api.example.com/manga/2"),
            "cf_clearance=abc"
        );
        // Secure cookie withheld over http, path-scoped cookie withheld elsewhere.
        assert_eq!(jar.header_for("http://www.example.com/other"), "");
        // Foreign domain cookie rejected.
        jar.store("https://evil.test/", "x=1; Domain=example.com");
        assert!(jar.get("example.com", "x").is_none());
        // Max-Age=0 deletes.
        jar.store(
            "https://www.example.com/",
            "cf_clearance=; Domain=.example.com; Path=/; Max-Age=0",
        );
        assert!(jar.get("example.com", "cf_clearance").is_none());
        // JSON roundtrip.
        let restored = CookieJar::from_json(&jar.to_json());
        assert_eq!(restored.cookies.len(), jar.cookies.len());
    }

    #[test]
    fn challenge_classification() {
        let mut h = BTreeMap::new();
        h.insert("cf-mitigated".into(), "challenge".into());
        assert_eq!(
            classify_challenge(403, &h, b""),
            Challenge::CloudflareBrowser
        );
        assert_eq!(
            classify_challenge(200, &BTreeMap::new(), b"<title>Just a moment...</title>"),
            Challenge::CloudflareBrowser
        );
        assert_eq!(
            classify_challenge(403, &BTreeMap::new(), b"<input type=\"password\">"),
            Challenge::InteractiveLogin
        );
        assert_eq!(
            classify_challenge(200, &BTreeMap::new(), b"<html>manga list</html>"),
            Challenge::None
        );
        assert!(Challenge::CloudflareBrowser.needs_webview());
        assert!(!Challenge::None.needs_webview());
    }

    #[test]
    fn js_engine_evaluates_decoder_scripts() {
        assert_eq!(eval_js("1 + 2 * 3").unwrap(), "7");
        assert_eq!(
            eval_js("const a=[3,1,2]; a.sort().join('-')").unwrap(),
            "1-2-3"
        );
        assert!(eval_js("throw new Error('nope')").is_err());
    }

    #[test]
    fn cookie_two_way_sync_and_expires() {
        let mut jar = CookieJar::default();
        // Android -> Rust import, then Rust -> Android export.
        jar.import_cookie_header("https://www.example.com/manga", "session=abc; theme=dark");
        assert_eq!(
            jar.header_for("https://www.example.com/manga/1"),
            "session=abc; theme=dark"
        );
        let exported = jar.export_set_cookies("https://www.example.com/manga/1");
        assert!(exported
            .iter()
            .any(|l| l.starts_with("session=abc; Path=/")));
        // Host-only import does not leak to subdomains.
        assert_eq!(jar.header_for("https://api.example.com/"), "");
        // Expires attribute honoured; past date deletes.
        jar.store(
            "https://www.example.com/",
            "old=1; Path=/; Expires=Wed, 21 Oct 2015 07:28:00 GMT",
        );
        assert!(jar.get("example.com", "old").is_none());
        assert_eq!(
            parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1_445_412_480)
        );
        // Merge persisted jars, second wins.
        let mut other = CookieJar::default();
        other.import_cookie_header("https://www.example.com/", "session=new");
        jar.merge_json(&other.to_json());
        assert_eq!(jar.get("example.com", "session").as_deref(), Some("new"));
    }

    #[test]
    fn js_engine_webview2_features() {
        // Template literals, regex, try/catch, for-of, switch, destructuring,
        // spread, optional chaining, nullish, mutation writeback, Object/Array.
        assert_eq!(
            eval_js("const n='manga'; `hi ${n} ${1+2}`").unwrap(),
            "hi manga 3"
        );
        assert_eq!(
            eval_js("'chapter-12'.match(/chapter-(\\d+)/)[1]").unwrap(),
            "12"
        );
        assert_eq!(eval_js("'a1b2'.replace(/\\d/g,'#')").unwrap(), "a#b#");
        assert_eq!(
            eval_js("/^\\w+@\\w+\\.com$/.test('a@b.com')").unwrap(),
            "true"
        );
        assert_eq!(
            eval_js("try { throw new Error('x') } catch(e) { e.message }").unwrap(),
            "x"
        );
        assert_eq!(
            eval_js("let t=0; for (const x of [1,2,3]) t+=x; t").unwrap(),
            "6"
        );
        assert_eq!(
            eval_js("let o={a:1,b:2},t=''; for (let k in o) t+=k; t").unwrap(),
            "ab"
        );
        assert_eq!(
            eval_js("switch(2){case 1:'one';break;case 2:'two';break;default:'?'}").unwrap(),
            "two"
        );
        assert_eq!(
            eval_js("const [a,b]=[3,4]; const {x}={x:5}; a+b+x").unwrap(),
            "12"
        );
        assert_eq!(
            eval_js("const a=[1,...[2,3]]; a.push(4); a.join(',')").unwrap(),
            "1,2,3,4"
        );
        assert_eq!(eval_js("const o=null; o?.x ?? 'none'").unwrap(), "none");
        assert_eq!(eval_js("Object.keys({a:1,b:2}).join('-')").unwrap(), "a-b");
        assert_eq!(eval_js("[1,2,3].reduce((a,b)=>a+b,0)").unwrap(), "6");
        assert_eq!(eval_js("encodeURIComponent('a b&c')").unwrap(), "a%20b%26c");
        assert_eq!(eval_js("atob(btoa('komikku'))").unwrap(), "komikku");
        assert_eq!(eval_js("let i=0; do { i++ } while(i<3); i").unwrap(), "3");
        assert_eq!(eval_js("'a,b;c'.split(/[,;]/).join('|')").unwrap(), "a|b|c");
    }

    #[test]
    fn redirect_resolution() {
        assert_eq!(
            resolve_redirect("https://a.test/manga/1", "/manga/2"),
            "https://a.test/manga/2"
        );
        assert_eq!(
            resolve_redirect("https://a.test/manga/1", "https://b.test/x"),
            "https://b.test/x"
        );
    }
}
