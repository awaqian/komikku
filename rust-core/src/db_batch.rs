// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Database-layer pure logic moved to Rust (final Rust wave, database sector).
//!
//! SQLite itself stays Android/SQLDelight. What moves here is the logic
//! around it that is pure data transformation:
//! - chapter-name sanitizing (mirror of `ChapterSanitizer` in data module),
//! - search-query sanitizing (mirror of `QuerySanitizer` in core/common),
//! - LIKE pattern planning (escape `%`, `_`, `\` for `ESCAPE '\'`),
//! - `IN (...)` chunk planning under SQLite's bound-variable limit,
//! - schema identifier validation (table/column names, duplicates).
//!
//! Every entry point is batch-shaped: one FFI crossing per list, never
//! per row, because UniFFI/JNA marshalling dominates small calls.

/// Trim characters shared by ChapterSanitizer and QuerySanitizer
/// (whitespace set + separators `- _ , :`), copied from the Kotlin arrays.
const TRIM_CHARS: &[char] = &[
    ' ', '\u{0009}', '\u{000A}', '\u{000B}', '\u{000C}', '\u{000D}', '\u{0020}', '\u{0085}',
    '\u{00A0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
    '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{2028}', '\u{2029}', '\u{202F}',
    '\u{205F}', '\u{3000}', '-', '_', ',', ':',
];

fn trim_trim_chars(s: &str) -> &str {
    s.trim_matches(|c| TRIM_CHARS.contains(&c))
}

/// Mirror of Kotlin `String.trim()` (Char.isWhitespace on both ends).
fn kotlin_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

/// Mirror of `ChapterSanitizer.sanitize`: trim, drop the manga title
/// prefix, trim separator/whitespace characters from both ends.
pub fn sanitize_chapter_name(name: &str, manga_title: &str) -> String {
    let trimmed = kotlin_trim(name);
    let without_title = trimmed.strip_prefix(manga_title).unwrap_or(trimmed);
    trim_trim_chars(without_title).to_string()
}

pub fn sanitize_chapter_names_batch(names: &[String], manga_title: &str) -> Vec<String> {
    names
        .iter()
        .map(|n| sanitize_chapter_name(n, manga_title))
        .collect()
}

/// Mirror of `QuerySanitizer.sanitize` including special-char replacement.
pub fn sanitize_query(query: &str, remove_prefix: &str) -> String {
    let trimmed = kotlin_trim(query);
    let without_prefix = trimmed.strip_prefix(remove_prefix).unwrap_or(trimmed);
    let core = trim_trim_chars(without_prefix);
    let mut out = String::with_capacity(core.len());
    for c in core.chars() {
        match c {
            '\u{2019}' | '\u{2018}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            '\u{2013}' | '\u{2014}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            other => out.push(other),
        }
    }
    out
}

pub fn sanitize_queries_batch(queries: &[String], remove_prefix: &str) -> Vec<String> {
    queries
        .iter()
        .map(|q| sanitize_query(q, remove_prefix))
        .collect()
}

/// Plan a contains-match LIKE pattern: escape `\`, `%`, `_` and wrap in
/// `%...%`. Pair with `ESCAPE '\'` in SQL so user input cannot act as a
/// wildcard (the current .sq queries interpolate raw input).
pub fn like_contains_pattern(query: &str) -> String {
    let mut out = String::with_capacity(query.len() + 2);
    out.push('%');
    for c in query.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

pub fn like_contains_patterns_batch(queries: &[String]) -> Vec<String> {
    queries.iter().map(|q| like_contains_pattern(q)).collect()
}

/// SQLite's default bound-variable ceiling is 999 on older Android;
/// 900 leaves room for the query's other parameters.
pub const SQLITE_IN_CHUNK: usize = 900;

/// Split row ids into `IN (...)` chunks of at most `chunk_size`
/// (clamped to 1..=900). Order preserved, no id dropped or duplicated.
pub fn plan_in_chunks(ids: &[i64], chunk_size: u32) -> Vec<Vec<i64>> {
    let size = (chunk_size as usize).clamp(1, SQLITE_IN_CHUNK);
    ids.chunks(size).map(|c| c.to_vec()).collect()
}

/// A schema identifier is valid when non-empty, starts with a letter or
/// `_`, and contains only letters, digits and `_` (SQLite unquoted form).
pub fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Validate a batch of identifiers: returns per-item validity plus the
/// indices that duplicate an earlier (case-insensitive, like SQLite)
/// identifier. Invalid items are reported in `valid` only.
pub fn validate_identifiers_batch(names: &[String]) -> (Vec<bool>, Vec<i64>) {
    let mut seen = std::collections::HashSet::new();
    let mut valid = Vec::with_capacity(names.len());
    let mut duplicates = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let ok = is_valid_identifier(name);
        valid.push(ok);
        if ok && !seen.insert(name.to_ascii_lowercase()) {
            duplicates.push(i as i64);
        }
    }
    (valid, duplicates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn chapter_sanitize_mirrors_kotlin() {
        assert_eq!(
            sanitize_chapter_name("  One Piece - Chapter 5 ", "One Piece"),
            "Chapter 5"
        );
        assert_eq!(sanitize_chapter_name("Chapter 5", "One Piece"), "Chapter 5");
        assert_eq!(sanitize_chapter_name(": - _ ,", "X"), "");
        assert_eq!(
            sanitize_chapter_name("\u{3000}Title: Ch 1\u{00A0}", "Title"),
            "Ch 1"
        );
    }

    #[test]
    fn query_sanitize_mirrors_kotlin() {
        assert_eq!(sanitize_query("  - “hello” … ", ""), "\"hello\" ...");
        assert_eq!(sanitize_query("prefix - it’s", "prefix"), "it's");
    }

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(like_contains_pattern("50%_x\\"), "%50\\%\\_x\\\\%");
        assert_eq!(like_contains_pattern(""), "%%");
    }

    #[test]
    fn in_chunks_respect_limit() {
        let ids: Vec<i64> = (0..2000).collect();
        let chunks = plan_in_chunks(&ids, 5000);
        assert_eq!(chunks.len(), 3);
        assert!(chunks.iter().all(|c| c.len() <= SQLITE_IN_CHUNK));
        assert_eq!(chunks.concat(), ids);
        assert!(plan_in_chunks(&[], 10).is_empty());
    }

    #[test]
    fn identifier_validation() {
        let names: Vec<String> = ["mangas", "Title", "title", "9bad", "a b", "_ok", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (valid, dups) = validate_identifiers_batch(&names);
        assert_eq!(valid, vec![true, true, true, false, false, true, false]);
        assert_eq!(dups, vec![2]);
    }

    proptest! {
        #[test]
        fn batch_equals_per_item(
            names in prop::collection::vec(".{0,40}", 0..30),
            title in ".{0,12}",
        ) {
            let batch = sanitize_chapter_names_batch(&names, &title);
            let per_item: Vec<String> =
                names.iter().map(|n| sanitize_chapter_name(n, &title)).collect();
            prop_assert_eq!(batch, per_item);

            let qbatch = sanitize_queries_batch(&names, &title);
            let qper: Vec<String> =
                names.iter().map(|n| sanitize_query(n, &title)).collect();
            prop_assert_eq!(qbatch, qper);

            let lbatch = like_contains_patterns_batch(&names);
            let lper: Vec<String> =
                names.iter().map(|n| like_contains_pattern(n)).collect();
            prop_assert_eq!(lbatch, lper);
        }

        #[test]
        fn chunks_partition_ids(
            ids in prop::collection::vec(any::<i64>(), 0..300),
            size in 0u32..2000,
        ) {
            let chunks = plan_in_chunks(&ids, size);
            prop_assert_eq!(chunks.concat(), ids);
            prop_assert!(chunks.iter().all(|c| !c.is_empty() && c.len() <= SQLITE_IN_CHUNK));
        }

        #[test]
        fn sanitize_is_idempotent(name in ".{0,40}", title in ".{0,12}") {
            let once = sanitize_chapter_name(&name, &title);
            let twice = sanitize_chapter_name(&once, &title);
            prop_assert_eq!(once, twice);
        }
    }
}
