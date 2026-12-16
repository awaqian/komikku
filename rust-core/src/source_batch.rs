//! Source-API logic batch: chapter-number recognition (mirror of Kotlin
//! `ChapterRecognition`), natural-sort keys for local-source entries, URL
//! validation, version comparison, size formatting and notification text.
//! Pure functions only; HTTP/WebView/extension loading stay Kotlin/Android.

/// One chapter-name row for [`parse_chapter_numbers_batch`].
#[derive(Clone, Debug, PartialEq)]
pub struct ChapterNameRow {
    pub manga_title: String,
    pub chapter_name: String,
    /// Known number; `f64::NAN` encodes Kotlin `null`.
    pub known_number: f64,
}

#[inline]
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[inline]
fn addition_slices(decimal: Option<&str>, alpha: Option<&str>) -> f64 {
    if let Some(d) = decimal {
        if !d.is_empty() {
            return d.parse().unwrap_or(0.0);
        }
    }
    if let Some(a) = alpha {
        if !a.is_empty() {
            if a.contains("extra") {
                return 0.99;
            }
            if a.contains("omake") {
                return 0.98;
            }
            if a.contains("special") {
                return 0.97;
            }
            let t = a.trim_start_matches('.');
            if t.len() == 1 {
                let b = t.as_bytes()[0];
                if b.is_ascii_lowercase() {
                    let n = (b - b'a') as i64 + 1;
                    if n < 10 {
                        return n as f64 / 10.0;
                    }
                }
            }
        }
    }
    0.0
}

/// Zero-allocation scanner for `NUMBER_PATTERN = ([0-9]+)(\.[0-9]+)?(\.?[a-z]+)?`.
/// Returns `(first_value, has_more_than_one_match)`.
#[inline]
fn scan_number_matches(s: &str) -> (Option<f64>, bool) {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut first: Option<f64> = None;

    while i < len {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let initial_slice = &s[start..i];
        let mut decimal: Option<&str> = None;
        if i + 1 < len && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
            let ds = i;
            i += 1;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            decimal = Some(&s[ds..i]);
        }
        let mut alpha: Option<&str> = None;
        let mut j = i;
        if j < len && bytes[j] == b'.' {
            j += 1;
        }
        if j < len && bytes[j].is_ascii_lowercase() {
            let astart = i;
            while j < len && bytes[j].is_ascii_lowercase() {
                j += 1;
            }
            alpha = Some(&s[astart..j]);
            i = j;
        }

        if first.is_some() {
            return (first, true);
        }
        let initial: f64 = initial_slice.parse().unwrap_or(0.0);
        first = Some(initial + addition_slices(decimal, alpha));
    }

    (first, false)
}

/// Remove `\b(?:v|ver|vol|version|volume|season|s)[^a-z]?[0-9]+` spans without
/// `Vec<char>` allocations.
fn remove_unwanted(s: &str) -> String {
    const TAGS: [&str; 7] = ["version", "volume", "season", "ver", "vol", "v", "s"];
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    let mut prev_is_word = false;

    'outer: while i < len {
        if !prev_is_word {
            let rem = &s[i..];
            for tag in TAGS {
                if rem.starts_with(tag) {
                    let mut j = i + tag.len();
                    if j < len {
                        if bytes[j].is_ascii() {
                            if !bytes[j].is_ascii_lowercase() {
                                j += 1;
                            }
                        } else if let Some(ch) = s[j..].chars().next() {
                            j += ch.len_utf8();
                        }
                    }
                    if j < len && bytes[j].is_ascii_digit() {
                        while j < len && bytes[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                        prev_is_word = true;
                        continue 'outer;
                    }
                }
            }
        }
        if bytes[i].is_ascii() {
            let ch = bytes[i] as char;
            out.push(ch);
            prev_is_word = ch.is_ascii_alphanumeric() || ch == '_';
            i += 1;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            prev_is_word = is_word(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[inline]
fn to_lowercase_fast(s: &str) -> String {
    if s.is_ascii() {
        let mut v = s.as_bytes().to_vec();
        v.make_ascii_lowercase();
        // SAFETY: ASCII lowercase preserves valid UTF-8.
        unsafe { String::from_utf8_unchecked(v) }
    } else {
        s.to_lowercase()
    }
}

fn parse_chapter_number_with_lower_title(
    title_lower: &str,
    chapter_name: &str,
    known: Option<f64>,
) -> f64 {
    if let Some(k) = known {
        if k == -2.0 || k > -1.0 {
            return k;
        }
    }
    let mut clean = to_lowercase_fast(chapter_name);
    if !title_lower.is_empty() && clean.contains(title_lower) {
        clean = clean.replace(title_lower, "");
    }
    let trimmed = clean.trim();
    let mut clean = {
        let mut bytes = trimmed.as_bytes().to_vec();
        for b in &mut bytes {
            if *b == b',' || *b == b'-' {
                *b = b'.';
            }
        }
        // SAFETY: replacing single-byte ASCII `,`/`-` with `.` preserves UTF-8.
        unsafe { String::from_utf8_unchecked(bytes) }
    };

    const SPECIALS: [(&str, &str, &str); 3] = [
        (" extra", "	extra", "extra"),
        (" special", "	special", "special"),
        (" omake", "	omake", "omake"),
    ];
    for (sp, tab, word) in SPECIALS {
        if clean.contains(word) {
            if clean.contains(sp) {
                clean = clean.replace(sp, word);
            }
            if clean.contains(tab) {
                clean = clean.replace(tab, word);
            }
        }
    }

    let (first_match, has_multiple) = scan_number_matches(&clean);
    let Some(first_val) = first_match else {
        return known.unwrap_or(-1.0);
    };
    if has_multiple {
        let name = remove_unwanted(&clean);
        // basic: (?<=ch\.) *NUMBER
        if let Some(pos) = name.find("ch.") {
            let rest = name[pos + 3..].trim_start_matches(' ');
            if rest.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                if let (Some(v), _) = scan_number_matches(rest) {
                    return v;
                }
            }
        }
        if let (Some(v), _) = scan_number_matches(&name) {
            return v;
        }
    }
    first_val
}

/// Mirror of Kotlin `ChapterRecognition.parseChapterNumber`.
pub fn parse_chapter_number(manga_title: &str, chapter_name: &str, known: Option<f64>) -> f64 {
    if let Some(k) = known {
        if k == -2.0 || k > -1.0 {
            return k;
        }
    }
    let title_lower = if manga_title.is_empty() {
        String::new()
    } else {
        to_lowercase_fast(manga_title)
    };
    parse_chapter_number_with_lower_title(&title_lower, chapter_name, known)
}

pub fn parse_chapter_numbers_batch(rows: &[ChapterNameRow]) -> Vec<f64> {
    let mut last_title: &str = "";
    let mut last_title_lower = String::new();
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let known = if r.known_number.is_nan() {
            None
        } else {
            Some(r.known_number)
        };
        if let Some(k) = known {
            if k == -2.0 || k > -1.0 {
                out.push(k);
                continue;
            }
        }
        if r.manga_title.as_str() != last_title {
            last_title = r.manga_title.as_str();
            last_title_lower = if last_title.is_empty() {
                String::new()
            } else {
                to_lowercase_fast(last_title)
            };
        }
        out.push(parse_chapter_number_with_lower_title(
            &last_title_lower,
            &r.chapter_name,
            known,
        ));
    }
    out
}

/// Case-insensitive natural-order sort keys: digit runs zero-padded so plain
/// string comparison equals natural order (local-source folder/chapter sort).
pub fn natural_sort_keys_batch(names: &[String]) -> Vec<String> {
    const ZEROS: &str = "000000000000";
    names
        .iter()
        .map(|n| {
            let mut key = String::with_capacity(n.len() + 16);
            if n.is_ascii() {
                let bytes = n.as_bytes();
                let len = bytes.len();
                let mut i = 0usize;
                while i < len {
                    let b = bytes[i];
                    if b.is_ascii_digit() {
                        let start = i;
                        while i < len && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        let mut nz = start;
                        while nz < i && bytes[nz] == b'0' {
                            nz += 1;
                        }
                        let rem = i - nz;
                        if rem < 12 {
                            key.push_str(&ZEROS[..12 - rem]);
                        }
                        key.push_str(&n[nz..i]);
                    } else {
                        key.push(b.to_ascii_lowercase() as char);
                        i += 1;
                    }
                }
            } else {
                let lowered = n.to_lowercase();
                let bytes = lowered.as_bytes();
                let len = bytes.len();
                let mut i = 0usize;
                while i < len {
                    if bytes[i].is_ascii_digit() {
                        let start = i;
                        while i < len && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        let mut nz = start;
                        while nz < i && bytes[nz] == b'0' {
                            nz += 1;
                        }
                        let rem = i - nz;
                        if rem < 12 {
                            key.push_str(&ZEROS[..12 - rem]);
                        }
                        key.push_str(&lowered[nz..i]);
                    } else {
                        let ch = lowered[i..].chars().next().unwrap();
                        key.push(ch);
                        i += ch.len_utf8();
                    }
                }
            }
            key
        })
        .collect()
}

/// Validate + normalize an http(s) source/base URL; empty string = invalid.
pub fn validate_urls_batch(urls: &[String]) -> Vec<String> {
    urls.iter()
        .map(|u| {
            let t = u.trim();
            let Some(rest) = t
                .strip_prefix("https://")
                .or_else(|| t.strip_prefix("http://"))
            else {
                return String::new();
            };
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            if host.is_empty() || host.contains(char::is_whitespace) || !host.contains('.') {
                return String::new();
            }
            t.trim_end_matches('/').to_string()
        })
        .collect()
}

#[inline]
fn next_version_part(s: &str, pos: &mut usize) -> Option<i64> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    while *pos < len && !bytes[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos >= len {
        return None;
    }
    let start = *pos;
    while *pos < len && bytes[*pos].is_ascii_digit() {
        *pos += 1;
    }
    Some(s[start..*pos].parse::<i64>().unwrap_or(0))
}

/// Compare dotted versions: -1/0/1 per pair (update check) with zero allocations.
pub fn compare_versions_batch(pairs: &[(String, String)]) -> Vec<i64> {
    pairs
        .iter()
        .map(|(a, b)| {
            let (mut pa, mut pb) = (0usize, 0usize);
            loop {
                match (next_version_part(a, &mut pa), next_version_part(b, &mut pb)) {
                    (None, None) => return 0,
                    (x, y) => {
                        let x = x.unwrap_or(0);
                        let y = y.unwrap_or(0);
                        if x != y {
                            return x.cmp(&y) as i64;
                        }
                    }
                }
            }
        })
        .collect()
}

/// Human size text per byte count (download/notification summaries).
pub fn format_sizes_batch(bytes: &[i64]) -> Vec<String> {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    bytes
        .iter()
        .map(|&n| {
            if n < 1024 {
                return format!("{n} B");
            }
            let mut v = n as f64;
            let mut u = 0;
            while v >= 1024.0 && u < 4 {
                v /= 1024.0;
                u += 1;
            }
            format!("{v:.1} {}", UNITS[u])
        })
        .collect()
}

/// Notification summary lines: "Title — N new chapters" rows.
pub fn notification_lines_batch(rows: &[(String, i64)]) -> Vec<String> {
    rows.iter()
        .map(|(title, n)| {
            if *n == 1 {
                format!("{title} — 1 new chapter")
            } else {
                format!("{title} — {n} new chapters")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn chapter_recognition_cases() {
        let cases = [
            ("Mokushiroku Alice", "Mokushiroku Alice Vol.1 Ch. 4: Misrepresentation", 4.0),
            ("Bleach", "Bleach 567: Down With Snowwhite", 567.0),
            ("Prison School", "Prison School 12 v.1 vol004 version1243 volume64", 12.0),
            ("One Piece", "One Piece 12 special", 12.97),
            ("X", "X 10.5", 10.5),
            ("X", "X 10a", 10.1),
            ("X", "no number", -1.0),
        ];
        for (t, n, want) in cases {
            assert!((parse_chapter_number(t, n, None) - want).abs() < 1e-9, "{n}");
        }
        assert_eq!(parse_chapter_number("X", "X 5", Some(-2.0)), -2.0);
    }

    proptest! {
        #[test]
        fn batch_equals_per_item(names in proptest::collection::vec("[A-Za-z ]{0,12}[0-9]{0,4}(\\.[0-9])?[a-z]{0,7}", 0..40)) {
            let rows: Vec<_> = names.iter().map(|n| ChapterNameRow {
                manga_title: "Manga".into(), chapter_name: n.clone(), known_number: f64::NAN,
            }).collect();
            let batch = parse_chapter_numbers_batch(&rows);
            for (r, b) in rows.iter().zip(&batch) {
                prop_assert_eq!(*b, parse_chapter_number(&r.manga_title, &r.chapter_name, None));
            }
            let keys = natural_sort_keys_batch(&names);
            prop_assert_eq!(keys.len(), names.len());
            let urls = validate_urls_batch(&names);
            prop_assert_eq!(urls.len(), names.len());
        }
    }
}
