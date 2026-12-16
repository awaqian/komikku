// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! KMK -->
//! Library filter / search / sort / group, one crossing for the whole list.
//!
//! Mirrors `LibraryScreenModel.applyFilters`, `filterManga` (search),
//! `applySort` and `applyGrouping`/`getGroupedMangaItems`. Kotlin precomputes
//! the values that need Android (download presence, lewd check, tracker mean
//! score, localized track labels, parsed track statuses) and passes plain
//! records; every predicate, comparison and bucket assignment runs here.
//!
//! Documented divergences: alphabetical order uses Unicode lowercase +
//! byte order instead of the locale `Collator` (`compareToWithCollator`), and
//! case-insensitive search uses Unicode lowercase instead of Kotlin's
//! `contains(ignoreCase = true)` simple case folding. Both agree on ASCII and
//! most Latin titles; the Kotlin fallback stays available in the bridge.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// `TriState` ordinals.
pub const TRI_DISABLED: i32 = 0;
pub const TRI_ENABLED_IS: i32 = 1;
pub const TRI_ENABLED_NOT: i32 = 2;

/// `LibraryGroup` constants.
pub const GROUP_BY_DEFAULT: i32 = 0;
pub const GROUP_BY_SOURCE: i32 = 1;
pub const GROUP_BY_STATUS: i32 = 2;
pub const GROUP_BY_TRACK_STATUS: i32 = 3;
pub const GROUP_UNGROUPED: i32 = 4;

/// `TrackStatus.OTHER.int`.
pub const TRACK_STATUS_OTHER: i32 = 7;
/// `SManga.COMPLETED`.
pub const STATUS_COMPLETED: i64 = 2;

/// `LibrarySort.Type` flag values.
pub const SORT_ALPHABETICAL: i64 = 0;
pub const SORT_LAST_READ: i64 = 4;
pub const SORT_LAST_UPDATE: i64 = 8;
pub const SORT_UNREAD_COUNT: i64 = 12;
pub const SORT_TOTAL_CHAPTERS: i64 = 16;
pub const SORT_LATEST_CHAPTER: i64 = 20;
pub const SORT_CHAPTER_FETCH_DATE: i64 = 24;
pub const SORT_DATE_ADDED: i64 = 28;
pub const SORT_TRACKER_MEAN: i64 = 32;
pub const SORT_TAG_LIST: i64 = 36;

/// One library row. Kotlin: `LibraryFilterItem`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryFilterItem {
    pub id: i64,
    pub title: String,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genre: Vec<String>,
    pub source_id: i64,
    pub source_name: Option<String>,
    pub status: i64,
    pub categories: Vec<i64>,
    pub tracker_ids: Vec<i64>,
    pub track_statuses: Vec<i32>,
    /// Localized tracker name/status strings for text search (`filterTracks`).
    pub track_labels: Vec<String>,
    pub search_tags: Vec<LibrarySearchTag>,
    pub search_titles: Vec<String>,
    pub downloaded: bool,
    pub unread_count: i64,
    pub has_started: bool,
    pub has_bookmarks: bool,
    pub fetch_interval: i64,
    pub lewd: bool,
    pub last_read: i64,
    pub last_update: i64,
    pub total_chapters: i64,
    pub latest_upload: i64,
    pub chapter_fetched_at: i64,
    pub date_added: i64,
    /// Mean 10-point tracker score; `None` sorts as -1.0 like Kotlin.
    pub tracker_score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibrarySearchTag {
    pub namespace: Option<String>,
    pub name: String,
}

/// Filter settings of one `applyFilters` pass.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryFilterConfig {
    pub filter_downloaded: i32,
    pub filter_unread: i32,
    pub filter_started: i32,
    pub filter_bookmarked: i32,
    pub filter_completed: i32,
    pub filter_interval_custom: i32,
    pub filter_lewd: i32,
    pub skip_outside_release_period: bool,
    /// Empty means no tracker logged in: tracking filter is ignored.
    pub included_trackers: Vec<i64>,
    pub excluded_trackers: Vec<i64>,
    pub tracking_logged_in: bool,
    pub filter_categories: bool,
    pub included_categories: Vec<i64>,
    pub excluded_categories: Vec<i64>,
}

/// One parsed search component (`Text` or `Namespace` from exh search).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LibraryQueryComponent {
    pub excluded: bool,
    /// True for a namespace component, false for plain text.
    pub is_namespace: bool,
    pub text: String,
    pub namespace: String,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LibraryGroupBucket {
    pub key: i64,
    pub ids: Vec<i64>,
}

fn apply_tri(state: i32, value: bool) -> bool {
    match state {
        TRI_ENABLED_IS => value,
        TRI_ENABLED_NOT => !value,
        _ => true,
    }
}

/// Per-item predicate of `applyFilters`.
pub fn library_item_matches_filter(item: &LibraryFilterItem, cfg: &LibraryFilterConfig) -> bool {
    if !apply_tri(cfg.filter_downloaded, item.downloaded) {
        return false;
    }
    if !apply_tri(cfg.filter_unread, item.unread_count > 0) {
        return false;
    }
    if !apply_tri(cfg.filter_started, item.has_started) {
        return false;
    }
    if !apply_tri(cfg.filter_bookmarked, item.has_bookmarks) {
        return false;
    }
    if !apply_tri(cfg.filter_completed, item.status == STATUS_COMPLETED) {
        return false;
    }
    if cfg.skip_outside_release_period
        && !apply_tri(cfg.filter_interval_custom, item.fetch_interval < 0)
    {
        return false;
    }
    if cfg.tracking_logged_in
        && !(cfg.included_trackers.is_empty() && cfg.excluded_trackers.is_empty())
    {
        let is_excluded = !cfg.excluded_trackers.is_empty()
            && item
                .tracker_ids
                .iter()
                .any(|t| cfg.excluded_trackers.contains(t));
        let is_included = cfg.included_trackers.is_empty()
            || item
                .tracker_ids
                .iter()
                .any(|t| cfg.included_trackers.contains(t));
        if is_excluded || !is_included {
            return false;
        }
    }
    if !apply_tri(cfg.filter_lewd, item.lewd) {
        return false;
    }
    if cfg.filter_categories {
        let has_nonzero_cat = item.categories.iter().any(|&c| c != 0);
        if !has_nonzero_cat {
            return cfg.included_categories.is_empty();
        }
        let is_excluded = cfg
            .excluded_categories
            .iter()
            .any(|&c| c != 0 && item.categories.contains(&c));
        let is_included = cfg.included_categories.is_empty()
            || cfg
                .included_categories
                .iter()
                .all(|&c| c != 0 && item.categories.contains(&c));
        if is_excluded || !is_included {
            return false;
        }
    }
    true
}

/// Whole-list filter: ids kept, input order preserved.
pub fn library_filter_batch(
    items: Vec<LibraryFilterItem>,
    cfg: LibraryFilterConfig,
) -> Vec<i64> {
    items
        .iter()
        .filter(|i| library_item_matches_filter(i, &cfg))
        .map(|i| i.id)
        .collect()
}

/// Zero-allocation ASCII fast-path case-insensitive substring search.
/// Falls back to full Unicode `.to_lowercase()` only when non-ASCII bytes appear.
#[inline]
fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        let first = n[0];
        let limit = h.len() - n.len();
        let mut i = 0;
        while i <= limit {
            if h[i].to_ascii_lowercase() == first {
                let mut matched = true;
                for k in 1..n.len() {
                    if h[i + k].to_ascii_lowercase() != n[k] {
                        matched = false;
                        break;
                    }
                }
                if matched {
                    return true;
                }
            }
            i += 1;
        }
        return false;
    }
    haystack.to_lowercase().contains(needle_lower)
}

#[inline]
fn opt_contains_ci(value: &Option<String>, needle_lower: &str) -> bool {
    value.as_deref().is_some_and(|v| contains_ci(v, needle_lower))
}

struct CompiledQueryComponent<'a> {
    excluded: bool,
    is_namespace: bool,
    namespace: &'a str,
    namespace_empty: bool,
    tag_lower: Option<String>,
    tag_empty: bool,
    text_lower: String,
    text_empty: bool,
    source_id_exact: Option<i64>,
}

impl<'a> CompiledQueryComponent<'a> {
    fn new(c: &'a LibraryQueryComponent) -> Self {
        let text_lower = c.text.to_lowercase();
        let text_empty = text_lower.trim().is_empty();
        let source_id_exact = text_lower.parse::<i64>().ok().filter(|&id| id != 0);
        let tag_lower = c.tag.as_ref().map(|t| t.to_lowercase());
        let tag_empty = c.tag.as_deref().unwrap_or("").trim().is_empty();
        Self {
            excluded: c.excluded,
            is_namespace: c.is_namespace,
            namespace: &c.namespace,
            namespace_empty: c.namespace.trim().is_empty(),
            tag_lower,
            tag_empty,
            text_lower,
            text_empty,
            source_id_exact,
        }
    }
}

fn item_matches_compiled(
    item: &LibraryFilterItem,
    compiled: &[CompiledQueryComponent<'_>],
    check_genre: bool,
    has_track_services: bool,
) -> bool {
    compiled.iter().all(|c| {
        if c.is_namespace {
            return namespace_matches_compiled(item, c);
        }
        let query = &c.text_lower;
        let source_match = c.source_id_exact.is_some_and(|id| id == item.source_id);

        if !c.excluded {
            // Short-circuit: check cheapest scalar fields before scanning Vec fields.
            contains_ci(&item.title, query)
                || source_match
                || opt_contains_ci(&item.author, query)
                || opt_contains_ci(&item.artist, query)
                || opt_contains_ci(&item.source_name, query)
                || (check_genre && item.genre.iter().any(|g| contains_ci(g, query)))
                || (has_track_services
                    && item.track_labels.iter().any(|l| contains_ci(l, query)))
                || item.search_titles.iter().any(|t| contains_ci(t, query))
                || item.search_tags.iter().any(|t| contains_ci(&t.name, query))
                || opt_contains_ci(&item.description, query)
        } else {
            c.text_empty
                || (!contains_ci(&item.title, query)
                    && !source_match
                    && !opt_contains_ci(&item.author, query)
                    && !opt_contains_ci(&item.artist, query)
                    && !opt_contains_ci(&item.source_name, query)
                    && !opt_contains_ci(&item.description, query)
                    && !(has_track_services
                        && item.track_labels.iter().any(|l| contains_ci(l, query)))
                    && !(check_genre && item.genre.iter().any(|g| contains_ci(g, query)))
                    && !item.search_tags.iter().any(|t| contains_ci(&t.name, query))
                    && !item.search_titles.iter().any(|t| contains_ci(t, query)))
        }
    })
}

fn namespace_matches_compiled(item: &LibraryFilterItem, c: &CompiledQueryComponent<'_>) -> bool {
    let has_tags = !item.search_tags.is_empty();
    if !c.excluded {
        has_tags
            && item.search_tags.iter().any(|t| {
                let ns_eq = t
                    .namespace
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(c.namespace));
                match &c.tag_lower {
                    Some(tag) => ns_eq && contains_ci(&t.name, tag),
                    None => ns_eq,
                }
            })
    } else {
        if !has_tags {
            return true;
        }
        if c.namespace_empty && c.tag_empty {
            return true;
        }
        let searched_lower = c.tag_lower.as_deref().unwrap_or("");
        item.search_tags.iter().all(|t| {
            if c.namespace_empty && !c.tag_empty {
                !contains_ci(&t.name, searched_lower)
            } else if c.tag_empty {
                t.namespace
                    .as_deref()
                    .is_none_or(|n| !n.eq_ignore_ascii_case(c.namespace))
            } else if t.namespace.as_deref().is_none_or(|n| n.trim().is_empty()) {
                true
            } else {
                !contains_ci(&t.name, searched_lower)
                    || !t
                        .namespace
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(c.namespace))
            }
        })
    }
}

/// Per-item predicate of `filterManga`. `check_genre` false when metadata
/// tags/titles are supplied, exactly like Kotlin. `has_track_services`
/// mirrors `loggedInTrackServices.isNotEmpty()`.
pub fn library_item_matches_search(
    item: &LibraryFilterItem,
    components: &[LibraryQueryComponent],
    check_genre: bool,
    has_track_services: bool,
) -> bool {
    let compiled: Vec<CompiledQueryComponent<'_>> =
        components.iter().map(CompiledQueryComponent::new).collect();
    item_matches_compiled(item, &compiled, check_genre, has_track_services)
}

/// Whole-list search: ids kept, input order preserved.
pub fn library_search_batch(
    items: Vec<LibraryFilterItem>,
    components: Vec<LibraryQueryComponent>,
    check_genre: bool,
    has_track_services: bool,
) -> Vec<i64> {
    let compiled: Vec<CompiledQueryComponent<'_>> =
        components.iter().map(CompiledQueryComponent::new).collect();
    items
        .iter()
        .filter(|i| item_matches_compiled(i, &compiled, check_genre, has_track_services))
        .map(|i| i.id)
        .collect()
}

fn alphabetical(a: &LibraryFilterItem, b: &LibraryFilterItem) -> Ordering {
    a.title
        .to_lowercase()
        .cmp(&b.title.to_lowercase())
}

/// Comparator of `applySort` for one pair (before direction reversal and
/// the always-ascending alphabetical tiebreak).
pub fn library_compare(
    a: &LibraryFilterItem,
    b: &LibraryFilterItem,
    sort_type: i64,
    ascending: bool,
    tag_list: &[String],
) -> Ordering {
    match sort_type {
        SORT_LAST_READ => a.last_read.cmp(&b.last_read),
        SORT_LAST_UPDATE => a.last_update.cmp(&b.last_update),
        SORT_UNREAD_COUNT => match (a.unread_count == 0, b.unread_count == 0) {
            (true, true) => Ordering::Equal,
            // Unread content first, in both directions (Kotlin).
            (true, false) => {
                if ascending {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }
            (false, true) => {
                if ascending {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (false, false) => a.unread_count.cmp(&b.unread_count),
        },
        SORT_TOTAL_CHAPTERS => a.total_chapters.cmp(&b.total_chapters),
        SORT_LATEST_CHAPTER => a.latest_upload.cmp(&b.latest_upload),
        SORT_CHAPTER_FETCH_DATE => a.chapter_fetched_at.cmp(&b.chapter_fetched_at),
        SORT_DATE_ADDED => a.date_added.cmp(&b.date_added),
        SORT_TRACKER_MEAN => a
            .tracker_score
            .unwrap_or(-1.0)
            .total_cmp(&b.tracker_score.unwrap_or(-1.0)),
        SORT_TAG_LIST => {
            let idx = |item: &LibraryFilterItem| {
                tag_list
                    .iter()
                    .position(|t| item.genre.iter().any(|g| g == t))
                    .map(|p| p as i64)
                    .unwrap_or(-1)
            };
            idx(a).cmp(&idx(b))
        }
        _ => alphabetical(a, b),
    }
}

/// Whole-list sort: ids in display order. Stable, like Kotlin `sortedWith`.
/// Uses Schwartzian precomputation of lowercase title keys so O(N log N)
/// comparisons perform zero heap allocations.
pub fn library_sort_batch(
    items: Vec<LibraryFilterItem>,
    sort_type: i64,
    ascending: bool,
    tag_list: Vec<String>,
) -> Vec<i64> {
    let mut keyed: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| (idx, item.title.to_lowercase()))
        .collect();
    keyed.sort_by(|(ai, a_lower), (bi, b_lower)| {
        let primary = if sort_type == SORT_ALPHABETICAL {
            a_lower.cmp(b_lower)
        } else {
            library_compare(&items[*ai], &items[*bi], sort_type, ascending, &tag_list)
        };
        let directed = if ascending { primary } else { primary.reverse() };
        directed.then_with(|| a_lower.cmp(b_lower))
    });
    keyed.into_iter().map(|(idx, _)| items[idx].id).collect()
}

/// Whole-list grouping. Bucket order: first-seen key order for
/// default/source/track-status, status key ascending for BY_STATUS is left
/// to Kotlin's `toSortedMap(order)`; ids distinct within a bucket where
/// Kotlin distincts (default, track-status).
pub fn library_group_batch(
    items: Vec<LibraryFilterItem>,
    group_type: i32,
) -> Vec<LibraryGroupBucket> {
    if group_type == GROUP_UNGROUPED {
        return vec![LibraryGroupBucket {
            key: 0,
            ids: items.iter().map(|i| i.id).collect(),
        }];
    }
    let mut order: Vec<i64> = Vec::new();
    let mut buckets: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut seen: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut push = |key: i64, id: i64, distinct: bool, order: &mut Vec<i64>| {
        if distinct && !seen.entry(key).or_default().insert(id) {
            return;
        }
        let entry = buckets.entry(key).or_insert_with(|| {
            order.push(key);
            Vec::new()
        });
        entry.push(id);
    };
    for item in &items {
        match group_type {
            GROUP_BY_SOURCE => push(item.source_id, item.id, false, &mut order),
            GROUP_BY_STATUS => push(item.status, item.id, false, &mut order),
            GROUP_BY_TRACK_STATUS => {
                if item.track_statuses.is_empty() {
                    push(TRACK_STATUS_OTHER as i64, item.id, true, &mut order);
                } else {
                    for s in &item.track_statuses {
                        push(*s as i64, item.id, true, &mut order);
                    }
                }
            }
            _ => {
                for c in &item.categories {
                    push(*c, item.id, true, &mut order);
                }
            }
        }
    }
    order
        .into_iter()
        .map(|key| LibraryGroupBucket {
            key,
            ids: buckets.remove(&key).unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn item(id: i64) -> LibraryFilterItem {
        LibraryFilterItem {
            id,
            title: format!("Manga {id}"),
            author: None,
            artist: None,
            description: None,
            genre: vec![],
            source_id: 1,
            source_name: Some("Source".into()),
            status: 1,
            categories: vec![0],
            tracker_ids: vec![],
            track_statuses: vec![],
            track_labels: vec![],
            search_tags: vec![],
            search_titles: vec![],
            downloaded: false,
            unread_count: 0,
            has_started: false,
            has_bookmarks: false,
            fetch_interval: 7,
            lewd: false,
            last_read: 0,
            last_update: 0,
            total_chapters: 0,
            latest_upload: 0,
            chapter_fetched_at: 0,
            date_added: 0,
            tracker_score: None,
        }
    }

    fn cfg() -> LibraryFilterConfig {
        LibraryFilterConfig {
            filter_downloaded: 0,
            filter_unread: 0,
            filter_started: 0,
            filter_bookmarked: 0,
            filter_completed: 0,
            filter_interval_custom: 0,
            filter_lewd: 0,
            skip_outside_release_period: false,
            included_trackers: vec![],
            excluded_trackers: vec![],
            tracking_logged_in: false,
            filter_categories: false,
            included_categories: vec![],
            excluded_categories: vec![],
        }
    }

    #[test]
    fn filter_tri_state_and_categories() {
        let mut a = item(1);
        a.unread_count = 3;
        a.categories = vec![5];
        let mut c = cfg();
        c.filter_unread = TRI_ENABLED_IS;
        assert_eq!(library_filter_batch(vec![a.clone(), item(2)], c.clone()), vec![1]);
        c.filter_categories = true;
        c.included_categories = vec![5, 6];
        assert!(library_filter_batch(vec![a], c).is_empty());
    }

    #[test]
    fn search_text_and_excluded() {
        let mut a = item(1);
        a.title = "One Piece".into();
        let comps = vec![
            LibraryQueryComponent {
                excluded: false,
                is_namespace: false,
                text: "piece".into(),
                namespace: String::new(),
                tag: None,
            },
            LibraryQueryComponent {
                excluded: true,
                is_namespace: false,
                text: "naruto".into(),
                namespace: String::new(),
                tag: None,
            },
        ];
        assert_eq!(library_search_batch(vec![a, item(2)], comps, true, false), vec![1]);
    }

    #[test]
    fn sort_unread_first_both_directions() {
        let mut a = item(1);
        a.title = "A".into();
        let mut b = item(2);
        b.title = "B".into();
        b.unread_count = 5;
        assert_eq!(
            library_sort_batch(vec![a.clone(), b.clone()], SORT_UNREAD_COUNT, true, vec![]),
            vec![2, 1]
        );
        assert_eq!(
            library_sort_batch(vec![a, b], SORT_UNREAD_COUNT, false, vec![]),
            vec![2, 1]
        );
    }

    #[test]
    fn group_by_category_distinct() {
        let mut a = item(1);
        a.categories = vec![3, 3, 4];
        let buckets = library_group_batch(vec![a, item(2)], GROUP_BY_DEFAULT);
        assert_eq!(buckets.len(), 3);
        assert_eq!(buckets[0], LibraryGroupBucket { key: 3, ids: vec![1] });
    }

    fn arb_item() -> impl Strategy<Value = LibraryFilterItem> {
        (0i64..50, 0i64..5, any::<bool>(), any::<bool>(), 0i64..3, prop::collection::vec(0i64..4, 0..3))
            .prop_map(|(id, unread, started, downloaded, status, cats)| {
                let mut it = item(id);
                it.unread_count = unread;
                it.has_started = started;
                it.downloaded = downloaded;
                it.status = status;
                it.categories = cats;
                it.title = format!("Title {}", id % 7);
                it.last_read = id * 10;
                it
            })
    }

    proptest! {
        #[test]
        fn prop_filter_batch_eq_per_item(items in prop::collection::vec(arb_item(), 0..40)) {
            let mut c = cfg();
            c.filter_unread = TRI_ENABLED_IS;
            c.filter_started = TRI_ENABLED_NOT;
            c.filter_categories = true;
            c.included_categories = vec![1];
            let expected: Vec<i64> = items.iter()
                .filter(|i| library_item_matches_filter(i, &c)).map(|i| i.id).collect();
            prop_assert_eq!(library_filter_batch(items, c), expected);
        }

        #[test]
        fn prop_search_batch_eq_per_item(items in prop::collection::vec(arb_item(), 0..40)) {
            let comps = vec![LibraryQueryComponent {
                excluded: false, is_namespace: false,
                text: "title 3".into(), namespace: String::new(), tag: None,
            }];
            let expected: Vec<i64> = items.iter()
                .filter(|i| library_item_matches_search(i, &comps, true, false))
                .map(|i| i.id).collect();
            prop_assert_eq!(library_search_batch(items, comps, true, false), expected);
        }

        #[test]
        fn prop_sort_is_permutation_and_ordered(items in prop::collection::vec(arb_item(), 0..40)) {
            let ids = library_sort_batch(items.clone(), SORT_LAST_READ, false, vec![]);
            let mut sorted_ids = ids.clone();
            sorted_ids.sort_unstable();
            let mut input_ids: Vec<i64> = items.iter().map(|i| i.id).collect();
            input_ids.sort_unstable();
            prop_assert_eq!(sorted_ids, input_ids);
            let by_id: HashMap<i64, &LibraryFilterItem> =
                items.iter().map(|i| (i.id, i)).collect();
            for pair in ids.windows(2) {
                let (a, b) = (by_id[&pair[0]], by_id[&pair[1]]);
                let ord = library_compare(a, b, SORT_LAST_READ, false, &[])
                    .reverse().then_with(|| alphabetical(a, b));
                prop_assert!(ord != Ordering::Greater);
            }
        }

        #[test]
        fn prop_group_ungrouped_eq_input(items in prop::collection::vec(arb_item(), 0..40)) {
            let buckets = library_group_batch(items.clone(), GROUP_UNGROUPED);
            prop_assert_eq!(buckets.len(), 1);
            prop_assert_eq!(&buckets[0].ids, &items.iter().map(|i| i.id).collect::<Vec<_>>());
        }
    }
}
// KMK <--
