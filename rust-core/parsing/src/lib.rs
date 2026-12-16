uniffi::setup_scaffolding!();
const LIMIT: usize = 256 * 1024;
#[derive(Debug, PartialEq, thiserror::Error, uniffi::Error)]
pub enum MetadataError {
    #[error("metadata exceeds 256 KiB")]
    TooLarge,
    #[error("invalid UTF-8")]
    InvalidEncoding,
    #[error("expected a JSON object")]
    ExpectedObject,
    #[error("HTML exceeds 256 KiB")]
    HtmlTooLarge,
    #[error("invalid manga JSON at {line}:{column}")]
    InvalidJson { line: u64, column: u64 },
}
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize, uniffi::Record)]
#[serde(deny_unknown_fields)]
pub struct MangaDetails {
    pub title: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genre: Option<Vec<String>>,
    pub status: Option<i32>,
}
#[uniffi::export]
pub fn parse_manga_details(input: Vec<u8>) -> Result<MangaDetails, MetadataError> {
    if input.len() > LIMIT {
        return Err(MetadataError::TooLarge);
    }
    // Serde also accepts positional arrays for structs. Legacy files must be objects.
    let text = std::str::from_utf8(&input).map_err(|_| MetadataError::InvalidEncoding)?;
    if !text
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return Err(MetadataError::ExpectedObject);
    }
    serde_json::from_str(text).map_err(|e| MetadataError::InvalidJson {
        line: e.line() as u64,
        column: e.column() as u64,
    })
}
#[cfg(test)]
mod tests;

// KMK --> batch parsing: satu panggilan untuk seluruh daftar dokumen.
// Hasil per item identik dengan fungsi tunggal; error satu item tidak
// menggagalkan item lain, urutan dan indeks dipertahankan.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct MangaDetailsBatchItem {
    pub index: u32,
    pub details: Option<MangaDetails>,
    pub error: Option<String>,
}

#[uniffi::export]
pub fn batch_parse_manga_details(inputs: Vec<Vec<u8>>) -> Vec<MangaDetailsBatchItem> {
    inputs
        .into_iter()
        .enumerate()
        .map(|(index, input)| match parse_manga_details(input) {
            Ok(details) => MangaDetailsBatchItem {
                index: index as u32,
                details: Some(details),
                error: None,
            },
            Err(error) => MangaDetailsBatchItem {
                index: index as u32,
                details: None,
                error: Some(error.to_string()),
            },
        })
        .collect()
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct ComicFieldsInput {
    pub genre: Option<String>,
    pub tags: Option<String>,
    pub categories: Option<String>,
    pub status: Option<String>,
}

#[uniffi::export]
pub fn batch_normalize_comic(inputs: Vec<ComicFieldsInput>) -> Vec<ComicFields> {
    inputs
        .into_iter()
        .map(|input| normalize_comic(input.genre, input.tags, input.categories, input.status))
        .collect()
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct OgUrlBatchItem {
    pub index: u32,
    pub url: Option<String>,
    pub error: Option<String>,
}

#[uniffi::export]
pub fn batch_extract_og_url(inputs: Vec<String>) -> Vec<OgUrlBatchItem> {
    inputs
        .into_iter()
        .enumerate()
        .map(|(index, html)| match extract_og_url(html) {
            Ok(url) => OgUrlBatchItem {
                index: index as u32,
                url,
                error: None,
            },
            Err(error) => OgUrlBatchItem {
                index: index as u32,
                url: None,
                error: Some(error.to_string()),
            },
        })
        .collect()
}
// KMK <--
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct ComicFields {
    pub genre: Option<String>,
    pub status: i32,
}
/// ComicInfo.kt: distinct before trim. Keep empty fields in the join.
#[uniffi::export]
pub fn normalize_comic(
    genre: Option<String>,
    tags: Option<String>,
    categories: Option<String>,
    status: Option<String>,
) -> ComicFields {
    let mut fields = Vec::new();
    for field in [genre, tags, categories].into_iter().flatten() {
        if !fields.contains(&field) {
            fields.push(field);
        }
    }
    let joined = fields
        .iter()
        .map(|s| {
            s.trim_matches(|c: char| {
                (c.is_whitespace() && c != '\u{85}') || ('\u{1c}'..='\u{1f}').contains(&c)
            })
        })
        .collect::<Vec<_>>()
        .join(", ");
    let status = match status.as_deref() {
        Some("Ongoing") => 1,
        Some("Completed") => 2,
        Some("Licensed") => 3,
        Some("Publishing finished") => 4,
        Some("Cancelled") => 5,
        Some("On hiatus") => 6,
        _ => 0,
    };
    ComicFields {
        genre: (!joined.is_empty()).then_some(joined),
        status,
    }
}

/// Extract Jsoup's `meta[property=og:url]` content from a bounded HTML fragment.
#[uniffi::export]
pub fn extract_og_url(html: String) -> Result<Option<String>, MetadataError> {
    if html.len() > LIMIT {
        return Err(MetadataError::HtmlTooLarge);
    }
    let bytes = html.as_bytes();
    let mut cursor = 0;
    while let Some(relative) = bytes[cursor..].iter().position(|b| *b == b'<') {
        let start = cursor + relative;
        if bytes[start..].starts_with(b"<!--") {
            if let Some(end) = find_bytes(bytes, start + 4, b"-->") {
                cursor = end + 3;
                continue;
            }
            break;
        }
        let end = match tag_end(bytes, start + 1) {
            Some(end) => end,
            None => break,
        };
        let name_start = start + 1;
        let mut name_end = name_start;
        while name_end < end && !bytes[name_end].is_ascii_whitespace() && bytes[name_end] != b'/' {
            name_end += 1;
        }
        let name = &html[name_start..name_end];
        if name.eq_ignore_ascii_case("meta") {
            let attrs = parse_attrs(&html, name_end, end);
            if attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("property"))
                .and_then(|(_, v)| v.as_deref())
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("og:url"))
            {
                let value = attrs
                    .into_iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content"))
                    .and_then(|(_, v)| v)
                    .unwrap_or_default();
                return Ok(Some(value));
            }
        }
        cursor = end + 1;
        if ["script", "style", "textarea", "title"]
            .iter()
            .any(|raw| name.eq_ignore_ascii_case(raw))
        {
            if let Some(close) = find_ascii_case(&html, cursor, &format!("</{name}")) {
                cursor = tag_end(bytes, close + 2 + name.len()).map_or(bytes.len(), |e| e + 1);
            } else {
                break;
            }
        }
    }
    Ok(None)
}

fn tag_end(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut quote = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'\'' || b == b'"' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}
fn find_bytes(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|n| from + n)
}
fn find_ascii_case(s: &str, from: usize, needle: &str) -> Option<usize> {
    s.as_bytes()
        .get(from..)?
        .windows(needle.len() + 1)
        .position(|window| {
            let (prefix, delimiter) = window.split_at(needle.len());
            prefix.eq_ignore_ascii_case(needle.as_bytes())
                && (delimiter[0].is_ascii_whitespace() || matches!(delimiter[0], b'/' | b'>'))
        })
        .map(|n| from + n)
}
fn parse_attrs(html: &str, mut i: usize, end: usize) -> Vec<(String, Option<String>)> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    while i < end {
        while i < end && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let start = i;
        while i < end && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let key = html[start..i].to_owned();
        while i < end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < end && bytes[i] == b'=' {
            i += 1;
            while i < end && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < end && (bytes[i] == b'\'' || bytes[i] == b'"') {
                let q = bytes[i];
                i += 1;
                let start = i;
                while i < end && bytes[i] != q {
                    i += 1;
                }
                let v = decode_entities(&html[start..i]);
                i += (i < end) as usize;
                Some(v)
            } else {
                let start = i;
                while i < end && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                Some(decode_entities(&html[start..i]))
            }
        } else {
            None
        };
        out.push((key, value));
    }
    out
}
fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        // An intervening ampersand starts a new candidate. Never rescan its suffix.
        let end = rest[1..].find(['&', ';']).map(|offset| offset + 1);
        if let Some(end) = end.filter(|&i| rest.as_bytes()[i] == b';') {
            let ent = &rest[1..end];
            let decoded = match ent {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ => {
                    if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                        u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                    } else if let Some(dec) = ent.strip_prefix('#') {
                        dec.parse::<u32>().ok().and_then(char::from_u32)
                    } else {
                        None
                    }
                }
            };
            if let Some(c) = decoded {
                out.push(c);
                rest = &rest[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}
