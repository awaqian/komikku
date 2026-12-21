// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Deduplication + new-chapter detection, one crossing for the whole list.
//!
//! Mirrors the live Kotlin in `SyncChaptersWithSource` and
//! `GetDuplicateLibraryManga` exactly:
//!
//! | Rust | Kotlin |
//! |------|--------|
//! | [`dedup_keep_indices`] | `rawSourceChapters.distinctBy { it.url }` (first wins) |
//! | [`detect_new_chapters`] | `dbChapters.filterNot { db -> source.any { it.url == db.url } }` + `dbChapters.find { it.url == chapter.url }` |
//! | [`duplicate_manga_groups`] | `getDuplicateLibraryManga(id, title.lowercase())` for every row |
//! | [`duplicate_chapter_number_groups`] | chapter-number collisions inside one manga |
//!
//! The Kotlin originals are O(source × db); these are hash-indexed O(n + m),
//! which is where the batch win comes from on large chapter lists.

use std::collections::HashMap;

/// Indices kept by `distinctBy { url }`: first occurrence wins, order kept.
pub fn dedup_keep_indices(urls: &[String]) -> Vec<i64> {
    let mut seen: HashMap<&str, ()> = HashMap::with_capacity(urls.len());
    let mut keep = Vec::with_capacity(urls.len());
    for (i, url) in urls.iter().enumerate() {
        if seen.insert(url.as_str(), ()).is_none() {
            keep.push(i as i64);
        }
    }
    keep
}

/// Per-source-chapter classification against the DB list, in one call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DedupChapterMatch {
    /// Index into the source list.
    pub source_index: i64,
    /// Index into the DB list with the same URL, or -1 when the chapter is new.
    pub db_index: i64,
}

/// Whole-list result of [`detect_new_chapters`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DedupNewChapters {
    /// One entry per source chapter, in source order.
    pub matches: Vec<DedupChapterMatch>,
    /// Source indices with no DB counterpart (new chapters), ascending.
    pub new_indices: Vec<i64>,
    /// DB indices absent from the source list (removed chapters), ascending.
    pub removed_db_indices: Vec<i64>,
}

/// Classifies every source chapter as new/existing and lists removed DB rows.
///
/// Duplicate URLs: the first DB row wins the match (Kotlin `find`), and a DB
/// row counts as removed only when no source chapter carries its URL
/// (Kotlin `filterNot { any }`), so later DB duplicates of a present URL are
/// kept, exactly like the original.
pub fn detect_new_chapters(source_urls: &[String], db_urls: &[String]) -> DedupNewChapters {
    let mut first_db: HashMap<&str, i64> = HashMap::with_capacity(db_urls.len());
    for (i, url) in db_urls.iter().enumerate() {
        first_db.entry(url.as_str()).or_insert(i as i64);
    }
    let mut source_set: HashMap<&str, ()> = HashMap::with_capacity(source_urls.len());
    let mut matches = Vec::with_capacity(source_urls.len());
    let mut new_indices = Vec::new();
    for (i, url) in source_urls.iter().enumerate() {
        source_set.insert(url.as_str(), ());
        let db_index = first_db.get(url.as_str()).copied().unwrap_or(-1);
        if db_index < 0 {
            new_indices.push(i as i64);
        }
        matches.push(DedupChapterMatch {
            source_index: i as i64,
            db_index,
        });
    }
    let removed_db_indices = db_urls
        .iter()
        .enumerate()
        .filter(|(_, url)| !source_set.contains_key(url.as_str()))
        .map(|(i, _)| i as i64)
        .collect();
    DedupNewChapters {
        matches,
        new_indices,
        removed_db_indices,
    }
}

/// One library row for duplicate detection.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DedupMangaEntry {
    pub id: i64,
    pub title: String,
}

/// A set of library rows sharing one normalized title.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DedupMangaGroup {
    /// `title.lowercase()` shared by the group (Kotlin `lowercase()`, locale-free).
    pub normalized_title: String,
    /// Row indices in input order; always at least two distinct ids.
    pub indices: Vec<i64>,
}

/// Groups library rows that `GetDuplicateLibraryManga` would flag for each
/// other: same `title.lowercase()`, different id. Rows repeating the same id
/// never form a group on their own. Groups are ordered by first appearance.
pub fn duplicate_manga_groups(entries: &[DedupMangaEntry]) -> Vec<DedupMangaGroup> {
    // KMK -->
    // Group titles are stored once, indexed by an FNV-1a hash of the normalized title
    // (collisions resolved by comparing the stored title), and an already-lowercase title
    // is borrowed instead of allocated. The previous shape cloned the key into both an
    // order list and a SipHash map on every row.
    fn fnv1a(bytes: &[u8]) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    let mut groups: Vec<(String, Vec<i64>)> = Vec::new();
    let mut by_hash: HashMap<u64, Vec<usize>> = HashMap::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let key: std::borrow::Cow<'_, str> = if entry.title.chars().any(|c| c.is_uppercase()) {
            std::borrow::Cow::Owned(entry.title.to_lowercase())
        } else {
            std::borrow::Cow::Borrowed(entry.title.as_str())
        };
        let candidates = by_hash.entry(fnv1a(key.as_bytes())).or_default();
        let group_index = match candidates.iter().find(|&&idx| groups[idx].0 == key.as_ref()) {
            Some(&idx) => idx,
            None => {
                groups.push((key.into_owned(), Vec::new()));
                candidates.push(groups.len() - 1);
                groups.len() - 1
            }
        };
        groups[group_index].1.push(i as i64);
    }
    groups
        .into_iter()
        .filter_map(|(title, indices)| {
            let first_id = entries[indices[0] as usize].id;
            let has_other_id = indices.iter().any(|&i| entries[i as usize].id != first_id);
            if indices.len() >= 2 && has_other_id {
                Some(DedupMangaGroup {
                    normalized_title: title,
                    indices,
                })
            } else {
                None
            }
        })
        .collect()
    // KMK <--
}

/// Chapter numbers colliding inside one manga (duplicate uploads/scanlators).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DedupChapterNumberGroup {
    pub chapter_number: f64,
    pub indices: Vec<i64>,
}

/// Groups equal recognized chapter numbers. Unrecognized numbers (`< 0`, the
/// `isRecognizedNumber` rule) and NaN are skipped. Bit-exact equality, like
/// Kotlin `Double` set membership for non-NaN values; -0.0 and 0.0 group
/// together. Groups ordered by first appearance.
pub fn duplicate_chapter_number_groups(numbers: &[f64]) -> Vec<DedupChapterNumberGroup> {
    let mut order: Vec<u64> = Vec::new();
    let mut by_bits: HashMap<u64, Vec<i64>> = HashMap::new();
    for (i, &n) in numbers.iter().enumerate() {
        if n.is_nan() || n < 0.0 {
            continue;
        }
        let bits = if n == 0.0 { 0.0f64.to_bits() } else { n.to_bits() };
        let slot = by_bits.entry(bits).or_insert_with(|| {
            order.push(bits);
            Vec::new()
        });
        slot.push(i as i64);
    }
    order
        .into_iter()
        .filter_map(|bits| {
            let indices = by_bits.remove(&bits)?;
            (indices.len() >= 2).then(|| DedupChapterNumberGroup {
                chapter_number: f64::from_bits(bits),
                indices,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn urls(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // Per-item references: the literal Kotlin semantics, one element at a time.
    fn ref_keep(urls: &[String]) -> Vec<i64> {
        let mut keep = Vec::new();
        for (i, u) in urls.iter().enumerate() {
            if !urls[..i].contains(u) {
                keep.push(i as i64);
            }
        }
        keep
    }

    fn ref_detect(source: &[String], db: &[String]) -> DedupNewChapters {
        let matches: Vec<_> = source
            .iter()
            .enumerate()
            .map(|(i, u)| DedupChapterMatch {
                source_index: i as i64,
                db_index: db.iter().position(|d| d == u).map_or(-1, |p| p as i64),
            })
            .collect();
        DedupNewChapters {
            new_indices: matches
                .iter()
                .filter(|m| m.db_index < 0)
                .map(|m| m.source_index)
                .collect(),
            removed_db_indices: db
                .iter()
                .enumerate()
                .filter(|(_, d)| !source.contains(d))
                .map(|(i, _)| i as i64)
                .collect(),
            matches,
        }
    }

    #[test]
    fn keep_first_occurrence() {
        assert_eq!(dedup_keep_indices(&urls(&["a", "b", "a", "c", "b"])), vec![0, 1, 3]);
        assert!(dedup_keep_indices(&[]).is_empty());
    }

    #[test]
    fn detect_new_and_removed() {
        let out = detect_new_chapters(&urls(&["a", "b", "c"]), &urls(&["b", "d", "b"]));
        assert_eq!(out.new_indices, vec![0, 2]);
        assert_eq!(out.removed_db_indices, vec![1]);
        assert_eq!(out.matches[1].db_index, 0); // first DB duplicate wins
    }

    #[test]
    fn manga_groups_need_distinct_ids() {
        let entries = vec![
            DedupMangaEntry { id: 1, title: "One Piece".into() },
            DedupMangaEntry { id: 2, title: "one piece".into() },
            DedupMangaEntry { id: 3, title: "Naruto".into() },
            DedupMangaEntry { id: 3, title: "NARUTO".into() },
        ];
        let groups = duplicate_manga_groups(&entries);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].indices, vec![0, 1]);
    }

    #[test]
    fn chapter_number_groups_skip_unrecognized() {
        let groups = duplicate_chapter_number_groups(&[1.0, 2.0, 1.0, -1.0, -1.0, f64::NAN, 0.0, -0.0]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].indices, vec![0, 2]);
        assert_eq!(groups[1].indices, vec![6, 7]);
    }

    fn url_list() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec(prop::sample::select(vec!["a", "b", "c", "d", ""]), 0..40)
            .prop_map(|v| v.into_iter().map(str::to_string).collect())
    }

    proptest! {
        #[test]
        fn batch_keep_equals_per_item(list in url_list()) {
            prop_assert_eq!(dedup_keep_indices(&list), ref_keep(&list));
        }

        #[test]
        fn batch_detect_equals_per_item(source in url_list(), db in url_list()) {
            prop_assert_eq!(detect_new_chapters(&source, &db), ref_detect(&source, &db));
        }

        #[test]
        fn batch_manga_groups_equal_per_item(
            rows in prop::collection::vec(
                (0i64..4, prop::sample::select(vec!["A", "a", "B", "b ", "C"])),
                0..30,
            )
        ) {
            let entries: Vec<_> = rows.iter()
                .map(|(id, t)| DedupMangaEntry { id: *id, title: t.to_string() })
                .collect();
            // Per-item: duplicates of row i = rows j != i, id differs, title eq-ignore-case.
            let groups = duplicate_manga_groups(&entries);
            for (i, e) in entries.iter().enumerate() {
                let per_item: Vec<i64> = entries.iter().enumerate()
                    .filter(|(j, o)| *j != i && o.id != e.id
                        && o.title.to_lowercase() == e.title.to_lowercase())
                    .map(|(j, _)| j as i64)
                    .collect();
                let in_group = groups.iter().find(|g| g.indices.contains(&(i as i64)));
                if per_item.is_empty() {
                    // May still sit in a group via other rows sharing its title+id pair;
                    // then every other member must share its id.
                    if let Some(g) = in_group {
                        prop_assert!(g.indices.iter()
                            .all(|&j| j == i as i64 || entries[j as usize].id == e.id
                                || entries[j as usize].title.to_lowercase() != e.title.to_lowercase()));
                    }
                } else {
                    let g = in_group.expect("row with duplicates must be grouped");
                    for j in per_item {
                        prop_assert!(g.indices.contains(&j));
                    }
                }
            }
            for g in &groups {
                prop_assert!(g.indices.len() >= 2);
                prop_assert!(g.indices.iter()
                    .all(|&j| entries[j as usize].title.to_lowercase() == g.normalized_title));
            }
        }

        #[test]
        fn batch_chapter_groups_equal_per_item(
            numbers in prop::collection::vec(
                prop::sample::select(vec![-1.0f64, 0.0, 1.0, 1.5, 2.0, 10.0]),
                0..40,
            )
        ) {
            let groups = duplicate_chapter_number_groups(&numbers);
            for (i, &n) in numbers.iter().enumerate() {
                let dup = n >= 0.0 && numbers.iter().enumerate()
                    .any(|(j, &o)| j != i && o == n);
                let grouped = groups.iter().any(|g| g.indices.contains(&(i as i64)));
                prop_assert_eq!(grouped, dup);
            }
        }
    }
}
