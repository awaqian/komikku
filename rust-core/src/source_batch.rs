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

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Scan NUMBER_PATTERN `([0-9]+)(\.[0-9]+)?(\.?[a-z]+)?` matches as
/// (start, initial, decimal, alpha).
fn number_matches(s: &str) -> Vec<(usize, f64, Option<String>, Option<String>)> {
    let b: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let initial: f64 = b[start..i].iter().collect::<String>().parse().unwrap_or(0.0);
        let mut decimal = None;
        if i + 1 < b.len() && b[i] == '.' && b[i + 1].is_ascii_digit() {
            let ds = i;
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            decimal = Some(b[ds..i].iter().collect());
        }
        let mut alpha = None;
        let mut j = i;
        if j < b.len() && b[j] == '.' {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_lowercase() {
            let astart = i;
            while j < b.len() && b[j].is_ascii_lowercase() {
                j += 1;
            }
            alpha = Some(b[astart..j].iter().collect());
            i = j;
        }
        out.push((start, initial, decimal, alpha));
    }
    out
}

fn addition(decimal: &Option<String>, alpha: &Option<String>) -> f64 {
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
            if t.chars().count() == 1 {
                let n = t.chars().next().unwrap() as i64 - ('a' as i64 - 1);
                if n < 10 {
                    return n as f64 / 10.0;
                }
            }
        }
    }
    0.0
}

/// Remove `\b(?:v|ver|vol|version|volume|season|s)[^a-z]?[0-9]+` spans.
fn remove_unwanted(s: &str) -> String {
    const TAGS: [&str; 7] = ["version", "volume", "season", "ver", "vol", "v", "s"];
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    'outer: while i < b.len() {
        if i == 0 || !is_word(b[i - 1]) {
            for tag in TAGS {
                let t: Vec<char> = tag.chars().collect();
                if b[i..].starts_with(&t) {
                    let mut j = i + t.len();
                    if j < b.len() && !b[j].is_ascii_lowercase() {
                        j += 1;
                    }
                    if j < b.len() && b[j].is_ascii_digit() {
                        while j < b.len() && b[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                        continue 'outer;
                    }
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Mirror of Kotlin `ChapterRecognition.parseChapterNumber`.
pub fn parse_chapter_number(manga_title: &str, chapter_name: &str, known: Option<f64>) -> f64 {
    if let Some(k) = known {
        if k == -2.0 || k > -1.0 {
            return k;
        }
    }
    let mut clean = chapter_name
        .to_lowercase()
        .replace(&manga_title.to_lowercase(), "")
        .trim()
        .replace([',', '-'], ".");
    for w in ["extra", "special", "omake"] {
        clean = clean.replace(&format!(" {w}"), w);
        clean = clean.replace(&format!("\t{w}"), w);
    }
    let matches = number_matches(&clean);
    if matches.is_empty() {
        return known.unwrap_or(-1.0);
    }
    if matches.len() > 1 {
        let name = remove_unwanted(&clean);
        // basic: (?<=ch\.) *NUMBER
        if let Some(pos) = name.find("ch.") {
            let rest = name[pos + 3..].trim_start_matches(' ');
            if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                if let Some(m) = number_matches(rest).first() {
                    return m.1 + addition(&m.2, &m.3);
                }
            }
        }
        if let Some(m) = number_matches(&name).first() {
            return m.1 + addition(&m.2, &m.3);
        }
    }
    let m = &matches[0];
    m.1 + addition(&m.2, &m.3)
}

pub fn parse_chapter_numbers_batch(rows: &[ChapterNameRow]) -> Vec<f64> {
    rows.iter()
        .map(|r| {
            parse_chapter_number(
                &r.manga_title,
                &r.chapter_name,
                if r.known_number.is_nan() {
                    None
                } else {
                    Some(r.known_number)
                },
            )
        })
        .collect()
}

/// Case-insensitive natural-order sort keys: digit runs zero-padded so plain
/// string comparison equals natural order (local-source folder/chapter sort).
pub fn natural_sort_keys_batch(names: &[String]) -> Vec<String> {
    names
        .iter()
        .map(|n| {
            let mut key = String::new();
            let lowered = n.to_lowercase();
            let mut chars = lowered.chars().peekable();
            while let Some(c) = chars.next() {
                if c.is_ascii_digit() {
                    let mut run = String::new();
                    run.push(c);
                    while chars.peek().is_some_and(|d| d.is_ascii_digit()) {
                        run.push(chars.next().unwrap());
                    }
                    key.push_str(&format!("{:0>12}", run.trim_start_matches('0')));
                } else {
                    key.push(c);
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

/// Compare dotted versions: -1/0/1 per pair (update check).
pub fn compare_versions_batch(pairs: &[(String, String)]) -> Vec<i64> {
    pairs
        .iter()
        .map(|(a, b)| {
            let pa: Vec<i64> = a
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .map(|s| s.parse().unwrap_or(0))
                .collect();
            let pb: Vec<i64> = b
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .map(|s| s.parse().unwrap_or(0))
                .collect();
            for i in 0..pa.len().max(pb.len()) {
                let (x, y) = (
                    pa.get(i).copied().unwrap_or(0),
                    pb.get(i).copied().unwrap_or(0),
                );
                if x != y {
                    return x.cmp(&y) as i64;
                }
            }
            0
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
