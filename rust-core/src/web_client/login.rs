// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0
//
// Interactive login on the Rust path (FULL100 webview-2): fetch the login
// page, parse its HTML form (hidden/CSRF fields preserved), fill the
// username/password fields, submit with the Rust HTTP client + cookie jar.
// Credentials exist only for the duration of the call: never stored, never
// logged, never put in the result. Sites whose login needs a real browser
// (Cloudflare managed/Turnstile, WebAuthn, OAuth consent screens) classify
// as a challenge and Kotlin falls back to WebView exactly as before.

use super::{
    classify_challenge, form_encode, web_fetch, web_request, Challenge, WebFetchResult, WebRequest,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub name: String,
    pub value: String,
    pub input_type: String,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlForm {
    pub action: String,
    pub method: String,
    pub fields: Vec<FormField>,
}

impl HtmlForm {
    pub fn has_password(&self) -> bool {
        self.fields.iter().any(|f| f.input_type == "password")
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut search = 0;
    while let Some(pos) = lower[search..].find(&needle) {
        let start = search + pos;
        // Attribute name must start at a word boundary.
        if start == 0 || matches!(lower.as_bytes()[start - 1], b' ' | b'\t' | b'\n' | b'<') {
            let rest = &tag[start + needle.len()..];
            let mut chars = rest.chars();
            return match chars.next() {
                Some(q @ ('"' | '\'')) => {
                    let end = rest[1..].find(q).unwrap_or(rest.len() - 1);
                    Some(decode_entities(&rest[1..1 + end]))
                }
                _ => Some(decode_entities(
                    rest.split(|c: char| c.is_whitespace() || c == '>')
                        .next()
                        .unwrap_or(""),
                )),
            };
        }
        search = start + needle.len();
    }
    None
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Resolve a possibly-relative form action against the page URL.
pub fn resolve_action(base: &str, action: &str) -> String {
    if action.is_empty() {
        return base.to_string();
    }
    if action.contains("://") {
        return action.to_string();
    }
    let Some((scheme, _, path)) = super::split_url(base) else {
        return action.to_string();
    };
    let authority = base
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or(""))
        .unwrap_or("");
    if let Some(rest) = action.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if action.starts_with('/') {
        return format!("{scheme}://{authority}{action}");
    }
    if let Some(query) = action.strip_prefix('?') {
        return format!("{scheme}://{authority}{path}?{query}");
    }
    let dir = match path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => format!("{}/", &path[..i]),
    };
    format!("{scheme}://{authority}{dir}{action}")
}

/// Parse every `<form>` in `html`, resolving actions against `base_url`.
pub fn parse_forms(html: &str, base_url: &str) -> Vec<HtmlForm> {
    let lower = html.to_ascii_lowercase();
    let mut forms = Vec::new();
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find("<form") {
        let start = pos + rel;
        let Some(tag_end) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + tag_end];
        let body_start = start + tag_end + 1;
        let body_end = lower[body_start..]
            .find("</form")
            .map(|i| body_start + i)
            .unwrap_or(html.len());
        let body = &html[body_start..body_end];
        let body_lower = &lower[body_start..body_end];
        let mut fields = Vec::new();
        let mut ipos = 0;
        while let Some(rel) = body_lower[ipos..].find("<input") {
            let istart = ipos + rel;
            let Some(iend) = body[istart..].find('>') else {
                break;
            };
            let itag = &body[istart..istart + iend];
            if let Some(name) = attr(itag, "name") {
                if !name.is_empty() {
                    fields.push(FormField {
                        name,
                        value: attr(itag, "value").unwrap_or_default(),
                        input_type: attr(itag, "type")
                            .unwrap_or_else(|| "text".into())
                            .to_ascii_lowercase(),
                        checked: body_lower[istart..istart + iend].contains("checked"),
                    });
                }
            }
            ipos = istart + iend + 1;
        }
        forms.push(HtmlForm {
            action: resolve_action(base_url, &attr(tag, "action").unwrap_or_default()),
            method: attr(tag, "method")
                .unwrap_or_else(|| "get".into())
                .to_ascii_uppercase(),
            fields,
        });
        pos = body_end;
    }
    forms
}

fn is_username_field(field: &FormField) -> bool {
    if field.input_type == "email" {
        return true;
    }
    if field.input_type != "text" && !field.input_type.is_empty() {
        return false;
    }
    let name = field.name.to_ascii_lowercase();
    ["user", "email", "login", "account", "name"]
        .iter()
        .any(|k| name.contains(k))
}

/// Build the submission pairs for a login form: hidden fields verbatim
/// (CSRF tokens), username/password filled, checked checkboxes kept, first
/// named submit button included. None when the form has no password field.
pub fn login_pairs(
    form: &HtmlForm,
    username: &str,
    password: &str,
) -> Option<Vec<(String, String)>> {
    if !form.has_password() {
        return None;
    }
    let mut pairs = Vec::new();
    let mut user_done = false;
    let mut submit_done = false;
    for field in &form.fields {
        match field.input_type.as_str() {
            "password" => pairs.push((field.name.clone(), password.to_string())),
            "hidden" => pairs.push((field.name.clone(), field.value.clone())),
            "checkbox" | "radio" => {
                if field.checked {
                    pairs.push((
                        field.name.clone(),
                        if field.value.is_empty() {
                            "on".into()
                        } else {
                            field.value.clone()
                        },
                    ));
                }
            }
            "submit" | "button" | "image" => {
                if !submit_done {
                    pairs.push((field.name.clone(), field.value.clone()));
                    submit_done = true;
                }
            }
            "file" | "reset" => {}
            _ => {
                if !user_done && is_username_field(field) {
                    pairs.push((field.name.clone(), username.to_string()));
                    user_done = true;
                } else if !field.value.is_empty() {
                    pairs.push((field.name.clone(), field.value.clone()));
                }
            }
        }
    }
    Some(pairs)
}

#[derive(Debug, Clone)]
pub struct LoginResult {
    pub success: bool,
    pub fetch: WebFetchResult,
}

/// Full Rust-path login: GET the page, submit its password form, judge the
/// outcome. Success = final page has no password form, no challenge, 2xx,
/// and either a session cookie was set or we landed on a different URL.
/// Anything else (including Cloudflare/Turnstile) reports success=false with
/// the challenge classification so Kotlin opens WebView as before.
pub fn web_login(
    url: &str,
    user_agent: &str,
    username: &str,
    password: &str,
    cookies_json: &str,
) -> LoginResult {
    let page = web_fetch(url, user_agent, &BTreeMap::new(), cookies_json);
    if page.status == 0 || page.challenge == Challenge::CloudflareBrowser {
        return LoginResult {
            success: false,
            fetch: page,
        };
    }
    let html = String::from_utf8_lossy(&page.body);
    let forms = parse_forms(&html, &page.final_url);
    let Some(form) = forms.iter().find(|f| f.has_password()) else {
        // No password form: already logged in, or not a login page at all.
        let success = page.challenge == Challenge::None && (200..300).contains(&page.status);
        return LoginResult {
            success,
            fetch: page,
        };
    };
    let Some(pairs) = login_pairs(form, username, password) else {
        return LoginResult {
            success: false,
            fetch: page,
        };
    };
    let encoded = form_encode(&pairs);
    let request = if form.method == "POST" {
        WebRequest {
            method: "POST".into(),
            url: form.action.clone(),
            body: encoded.into_bytes(),
            content_type: "application/x-www-form-urlencoded".into(),
        }
    } else {
        let sep = if form.action.contains('?') { "&" } else { "?" };
        WebRequest {
            method: "GET".into(),
            url: format!("{}{sep}{encoded}", form.action),
            body: Vec::new(),
            content_type: String::new(),
        }
    };
    let mut headers = BTreeMap::new();
    headers.insert("Referer".to_string(), page.final_url.clone());
    let result = web_request(&request, user_agent, &headers, &page.cookies_json);
    let body_text = String::from_utf8_lossy(&result.body).to_ascii_lowercase();
    let still_login = parse_forms(&String::from_utf8_lossy(&result.body), &result.final_url)
        .iter()
        .any(|f| f.has_password());
    let rejected = [
        "invalid password",
        "incorrect password",
        "wrong password",
        "login failed",
        "invalid credentials",
    ]
    .iter()
    .any(|k| body_text.contains(k));
    let success = result.challenge == Challenge::None
        && (200..300).contains(&result.status)
        && !still_login
        && !rejected
        && (!result.set_cookies.is_empty() || result.final_url != page.final_url);
    let _ = classify_challenge(result.status, &result.headers, &result.body);
    LoginResult {
        success,
        fetch: result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><body>
      <form action="/search"><input name="q" type="text"></form>
      <form method="post" action="login?next=/home">
        <input type="hidden" name="csrf" value="tok&amp;1">
        <input type="email" name="email">
        <input type="password" name="pass">
        <input type="checkbox" name="remember" value="1" checked>
        <input type="checkbox" name="newsletter">
        <input type="submit" name="go" value="Sign in">
      </form></body></html>"#;

    #[test]
    fn parse_and_fill_login_form() {
        let forms = parse_forms(PAGE, "https://example.com/account/");
        assert_eq!(forms.len(), 2);
        let form = forms.iter().find(|f| f.has_password()).unwrap();
        assert_eq!(form.method, "POST");
        assert_eq!(form.action, "https://example.com/account/login?next=/home");
        let pairs = login_pairs(form, "nimda@example.com", "s3cret pass").unwrap();
        assert!(pairs.contains(&("csrf".into(), "tok&1".into())));
        assert!(pairs.contains(&("email".into(), "nimda@example.com".into())));
        assert!(pairs.contains(&("pass".into(), "s3cret pass".into())));
        assert!(pairs.contains(&("remember".into(), "1".into())));
        assert!(!pairs.iter().any(|(k, _)| k == "newsletter"));
        assert_eq!(
            form_encode(&pairs),
            "csrf=tok%261&email=nimda%40example.com&pass=s3cret+pass&remember=1&go=Sign+in"
        );
    }

    #[test]
    fn resolve_action_variants() {
        assert_eq!(
            resolve_action("https://a.test/x/y", ""),
            "https://a.test/x/y"
        );
        assert_eq!(
            resolve_action("https://a.test/x/y", "/login"),
            "https://a.test/login"
        );
        assert_eq!(
            resolve_action("https://a.test/x/y", "//b.test/login"),
            "https://b.test/login"
        );
        assert_eq!(
            resolve_action("https://a.test:8443/x/", "login"),
            "https://a.test:8443/x/login"
        );
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn rust_path_login_against_local_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut seen_post = String::new();
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_millis(500)))
                    .unwrap();
                let mut raw = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            let text = String::from_utf8_lossy(&raw).to_string();
                            if let Some(head_end) = text.find("\r\n\r\n") {
                                let want: usize = text[..head_end]
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse().ok())
                                    })
                                    .unwrap_or(0);
                                if raw.len() >= head_end + 4 + want {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req = String::from_utf8_lossy(&raw).to_string();
                let response = if req.starts_with("GET /login") {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n\
                     <form method=\"post\" action=\"/login\">\
                     <input type=\"hidden\" name=\"csrf\" value=\"tok123\">\
                     <input type=\"text\" name=\"username\">\
                     <input type=\"password\" name=\"password\">\
                     <input type=\"submit\" name=\"go\" value=\"1\"></form>"
                        .to_string()
                } else if req.starts_with("POST /login") {
                    seen_post = req.clone();
                    "HTTP/1.1 302 Found\r\nLocation: /home\r\nSet-Cookie: session=logged-in; Path=/\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<h1>welcome</h1>"
                        .to_string()
                };
                let _ = stream.write_all(response.as_bytes());
            }
            seen_post
        });
        let result = web_login(
            &format!("http://127.0.0.1:{port}/login"),
            "KomikkuTest",
            "nimda",
            "s3cret pass",
            "",
        );
        let seen_post = server.join().unwrap();
        assert!(
            result.success,
            "status={} error={}",
            result.fetch.status, result.fetch.error
        );
        assert!(seen_post.contains("csrf=tok123"));
        assert!(seen_post.contains("username=nimda"));
        assert!(seen_post.contains("password=s3cret+pass"));
        assert!(result.fetch.cookies_json.contains("logged-in"));
        assert!(result.fetch.final_url.ends_with("/home"));
    }
}
