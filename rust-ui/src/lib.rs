//! Prototype Rust UI (Slint) for Komikku core screens, beside Compose.
//!
//! The view-models below are pure Rust and unit-tested without a display:
//! they are the state the Slint screens render, and the seam where the
//! existing rust-core batch APIs (library filter, source parse, reader
//! prefetch) will feed real data instead of the demo rows.

pub mod screens;
pub use screens::{
    demo_detail, demo_home, demo_reader, ChapterDownload, ChapterEntry, ChapterFilter, ChapterSort,
    ContinueReading, DisplayMode, HomeModel, LibraryEntry, LibraryScreenModel, LibrarySort,
    MangaDetailModel, ReaderScreenModel, ReadingMode, TranslateBubble, UpdateEntry as HomeUpdateEntry,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MangaEntry {
    pub title: String,
    pub unread: i32,
    pub downloaded: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEntry {
    pub name: String,
    pub lang: String,
    pub pinned: bool,
}

/// Library screen state: search filter over the full list, one pass,
/// mirroring what `library_filter` in rust-core already computes.
#[derive(Debug, Default)]
pub struct LibraryModel {
    pub entries: Vec<MangaEntry>,
    pub query: String,
}

impl LibraryModel {
    pub fn visible(&self) -> Vec<&MangaEntry> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return self.entries.iter().collect();
        }
        self.entries
            .iter()
            .filter(|e| contains_ignore_case(&e.title, &q))
            .collect()
    }

    pub fn total_unread(&self) -> i32 {
        self.entries.iter().map(|e| e.unread.max(0)).sum()
    }
}

/// Case-insensitive substring without allocating per title (ASCII fast
/// path, Unicode lowercase fallback for non-ASCII titles).
fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let (h, n) = (haystack.as_bytes(), needle_lower.as_bytes());
        if n.is_empty() {
            return true;
        }
        return h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle_lower)
}

/// Browse screen state: pinned sources first, then alphabetical.
#[derive(Debug, Default)]
pub struct BrowseModel {
    pub sources: Vec<SourceEntry>,
}

impl BrowseModel {
    pub fn ordered(&self) -> Vec<&SourceEntry> {
        let mut rows: Vec<&SourceEntry> = self.sources.iter().collect();
        rows.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        rows
    }
}

/// Reader screen state: clamped page navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReaderModel {
    pub page: i32,
    pub page_count: i32,
}

impl ReaderModel {
    pub fn new(page_count: i32) -> Self {
        Self {
            page: 0,
            page_count: page_count.max(1),
        }
    }

    pub fn next_page(&mut self) -> bool {
        if self.page + 1 < self.page_count {
            self.page += 1;
            true
        } else {
            false
        }
    }

    pub fn prev_page(&mut self) -> bool {
        if self.page > 0 {
            self.page -= 1;
            true
        } else {
            false
        }
    }

    /// Pages to prefetch around the current one, clamped to the chapter.
    pub fn prefetch_window(&self, radius: i32) -> Vec<i32> {
        let lo = (self.page - radius).max(0);
        let hi = (self.page + radius).min(self.page_count - 1);
        (lo..=hi).filter(|p| *p != self.page).collect()
    }
}

pub mod screens3;

pub fn demo_library() -> LibraryModel {
    LibraryModel {
        query: String::new(),
        entries: vec![
            MangaEntry {
                title: "Demo Manga A".into(),
                unread: 3,
                downloaded: 12,
            },
            MangaEntry {
                title: "Demo Manga B".into(),
                unread: 0,
                downloaded: 40,
            },
            MangaEntry {
                title: "Sample Series C".into(),
                unread: 17,
                downloaded: 2,
            },
        ],
    }
}

pub fn demo_browse() -> BrowseModel {
    BrowseModel {
        sources: vec![
            SourceEntry {
                name: "MangaDex".into(),
                lang: "en".into(),
                pinned: true,
            },
            SourceEntry {
                name: "Local source".into(),
                lang: "all".into(),
                pinned: false,
            },
            SourceEntry {
                name: "Mangabat".into(),
                lang: "en".into(),
                pinned: false,
            },
        ],
    }
}

/// Print the view-model state the Slint screens render, so the prototype
/// is runnable/testable offline. The Slint shell lives in `slint/`.
pub fn run() -> Result<(), std::io::Error> {
    let library = demo_library();
    println!(
        "Library ({} visible, {} unread)",
        library.visible().len(),
        library.total_unread()
    );
    for e in library.visible() {
        println!(
            "  {} - {} unread, {} downloaded",
            e.title, e.unread, e.downloaded
        );
    }
    println!("Browse");
    for s in demo_browse().ordered() {
        println!(
            "  {} [{}]{}",
            s.name,
            s.lang,
            if s.pinned { " pinned" } else { "" }
        );
    }
    let mut reader = ReaderModel::new(35);
    reader.next_page();
    println!(
        "Reader page {}/{} prefetch {:?}",
        reader.page + 1,
        reader.page_count,
        reader.prefetch_window(2)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_filter_is_case_insensitive_substring() {
        let mut m = demo_library();
        assert_eq!(m.visible().len(), 3);
        m.query = "demo".into();
        assert_eq!(m.visible().len(), 2);
        m.query = "  SAMPLE ".into();
        assert_eq!(m.visible().len(), 1);
        m.query = "nope".into();
        assert!(m.visible().is_empty());
    }

    #[test]
    fn library_total_unread_ignores_negatives() {
        let m = LibraryModel {
            query: String::new(),
            entries: vec![
                MangaEntry {
                    title: "a".into(),
                    unread: -5,
                    downloaded: 0,
                },
                MangaEntry {
                    title: "b".into(),
                    unread: 7,
                    downloaded: 0,
                },
            ],
        };
        assert_eq!(m.total_unread(), 7);
    }

    #[test]
    fn browse_pinned_first_then_alpha() {
        let m = BrowseModel {
            sources: vec![
                SourceEntry {
                    name: "zeta".into(),
                    lang: "en".into(),
                    pinned: false,
                },
                SourceEntry {
                    name: "Beta".into(),
                    lang: "en".into(),
                    pinned: true,
                },
                SourceEntry {
                    name: "alpha".into(),
                    lang: "en".into(),
                    pinned: false,
                },
            ],
        };
        let names: Vec<&str> = m.ordered().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Beta", "alpha", "zeta"]);
    }

    #[test]
    fn reader_navigation_clamps() {
        let mut r = ReaderModel::new(3);
        assert!(!r.prev_page());
        assert!(r.next_page());
        assert!(r.next_page());
        assert!(!r.next_page());
        assert_eq!(r.page, 2);
        assert!(r.prev_page());
        assert_eq!(r.page, 1);
    }

    #[test]
    fn reader_prefetch_window_clamps_and_excludes_current() {
        let r = ReaderModel {
            page: 0,
            page_count: 10,
        };
        assert_eq!(r.prefetch_window(2), [1, 2]);
        let r = ReaderModel {
            page: 9,
            page_count: 10,
        };
        assert_eq!(r.prefetch_window(2), [7, 8]);
        let r = ReaderModel::new(0);
        assert_eq!(r.page_count, 1);
        assert!(r.prefetch_window(3).is_empty());
    }
}

// ---- UI-2: Browse / Extensions / Search / History / Updates / Feed ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionEntry { pub name: String, pub lang: String, pub version: String, pub installed: bool, pub update_available: bool, pub nsfw: bool }

#[derive(Debug, Default)]
pub struct ExtensionsModel { pub entries: Vec<ExtensionEntry>, pub query: String, pub show_nsfw: bool }

impl ExtensionsModel {
    /// Installed first (updates first among them), then alphabetical;
    /// query filters name/lang, NSFW hidden unless enabled. Mirrors the
    /// Compose Extensions tab ordering.
    pub fn visible(&self) -> Vec<&ExtensionEntry> {
        let q = self.query.trim().to_lowercase();
        let mut rows: Vec<&ExtensionEntry> = self.entries.iter()
            .filter(|e| self.show_nsfw || !e.nsfw)
            .filter(|e| q.is_empty() || contains_ignore_case(&e.name, &q) || contains_ignore_case(&e.lang, &q))
            .collect();
        rows.sort_by(|a, b| b.installed.cmp(&a.installed)
            .then_with(|| b.update_available.cmp(&a.update_available))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        rows
    }
    pub fn pending_updates(&self) -> usize { self.entries.iter().filter(|e| e.installed && e.update_available).count() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit { pub title: String, pub source: String, pub in_library: bool }

#[derive(Debug, Default)]
pub struct SearchModel { pub query: String, pub hits: Vec<SearchHit>, pub searching: bool }

impl SearchModel {
    /// Group hits by source preserving first-seen source order; library
    /// hits first inside each group. Empty query yields no groups.
    pub fn grouped(&self) -> Vec<(&str, Vec<&SearchHit>)> {
        if self.query.trim().is_empty() { return Vec::new(); }
        let mut groups: Vec<(&str, Vec<&SearchHit>)> = Vec::new();
        for hit in &self.hits {
            match groups.iter_mut().find(|(s, _)| *s == hit.source.as_str()) {
                Some((_, rows)) => rows.push(hit),
                None => groups.push((hit.source.as_str(), vec![hit])),
            }
        }
        for (_, rows) in &mut groups { rows.sort_by_key(|e| std::cmp::Reverse(e.in_library)); }
        groups
    }
    pub fn total(&self) -> usize { self.hits.len() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry { pub manga: String, pub chapter: String, pub read_at: i64, pub progress_pct: i32 }

#[derive(Debug, Default)]
pub struct HistoryModel { pub entries: Vec<HistoryEntry> }

impl HistoryModel {
    /// Most recent first; entries with no timestamp sink to the end.
    pub fn ordered(&self) -> Vec<&HistoryEntry> {
        let mut rows: Vec<&HistoryEntry> = self.entries.iter().collect();
        rows.sort_by_key(|e| std::cmp::Reverse(e.read_at));
        rows
    }
    pub fn remove(&mut self, manga: &str) { self.entries.retain(|e| e.manga != manga); }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateEntry { pub manga: String, pub chapter: String, pub fetched_at: i64, pub downloaded: bool }

#[derive(Debug, Default)]
pub struct UpdatesModel { pub entries: Vec<UpdateEntry> }

impl UpdatesModel {
    pub fn ordered(&self) -> Vec<&UpdateEntry> {
        let mut rows: Vec<&UpdateEntry> = self.entries.iter().collect();
        rows.sort_by(|a, b| b.fetched_at.cmp(&a.fetched_at).then_with(|| a.manga.cmp(&b.manga)));
        rows
    }
    pub fn not_downloaded(&self) -> usize { self.entries.iter().filter(|e| !e.downloaded).count() }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEntry { pub manga: String, pub source: String, pub chapter: String, pub published_at: i64 }

#[derive(Debug, Default)]
pub struct FeedModel { pub entries: Vec<FeedEntry>, pub source_filter: Option<String> }

impl FeedModel {
    pub fn visible(&self) -> Vec<&FeedEntry> {
        let mut rows: Vec<&FeedEntry> = self.entries.iter()
            .filter(|e| self.source_filter.as_deref().is_none_or(|s| s == e.source))
            .collect();
        rows.sort_by_key(|e| std::cmp::Reverse(e.published_at));
        rows
    }
}

/// Browse tabs: sources vs extensions, as in the Compose Browse screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowseTab { #[default] Sources, Extensions }

pub fn demo_extensions() -> ExtensionsModel {
    ExtensionsModel { query: String::new(), show_nsfw: false, entries: vec![
        ExtensionEntry { name: "MangaDex".into(), lang: "en".into(), version: "1.6.7".into(), installed: true, update_available: false, nsfw: false },
        ExtensionEntry { name: "Mangabat".into(), lang: "en".into(), version: "1.6.30".into(), installed: true, update_available: true, nsfw: false },
        ExtensionEntry { name: "Example Source".into(), lang: "id".into(), version: "1.4.0".into(), installed: false, update_available: false, nsfw: false },
    ] }
}

pub fn demo_search() -> SearchModel {
    SearchModel { query: "demo".into(), searching: false, hits: vec![
        SearchHit { title: "Demo Manga A".into(), source: "MangaDex".into(), in_library: true },
        SearchHit { title: "Demo Manga A".into(), source: "Mangabat".into(), in_library: false },
    ] }
}

pub fn demo_history() -> HistoryModel {
    HistoryModel { entries: vec![
        HistoryEntry { manga: "Demo Manga A".into(), chapter: "Chapter 12".into(), read_at: 1_700_000_200, progress_pct: 100 },
        HistoryEntry { manga: "Sample Series C".into(), chapter: "Chapter 3".into(), read_at: 1_700_000_100, progress_pct: 45 },
    ] }
}

pub fn demo_updates() -> UpdatesModel {
    UpdatesModel { entries: vec![
        UpdateEntry { manga: "Demo Manga A".into(), chapter: "Chapter 13".into(), fetched_at: 1_700_000_300, downloaded: false },
        UpdateEntry { manga: "Demo Manga B".into(), chapter: "Chapter 41".into(), fetched_at: 1_700_000_250, downloaded: true },
    ] }
}

pub fn demo_feed() -> FeedModel {
    FeedModel { source_filter: None, entries: vec![
        FeedEntry { manga: "Demo Manga A".into(), source: "MangaDex".into(), chapter: "Chapter 13".into(), published_at: 1_700_000_300 },
        FeedEntry { manga: "Sample Series C".into(), source: "Mangabat".into(), chapter: "Chapter 4".into(), published_at: 1_700_000_150 },
    ] }
}

#[cfg(test)]
mod ui2_tests {
    use super::*;

    #[test]
    fn extensions_installed_updates_first_and_nsfw_hidden() {
        let mut m = demo_extensions();
        m.entries.push(ExtensionEntry { name: "Adult".into(), lang: "en".into(), version: "1".into(), installed: false, update_available: false, nsfw: true });
        let names: Vec<&str> = m.visible().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Mangabat", "MangaDex", "Example Source"]);
        assert_eq!(m.pending_updates(), 1);
        m.show_nsfw = true;
        assert_eq!(m.visible().len(), 4);
        m.query = "id".into();
        assert_eq!(m.visible().len(), 1);
    }

    #[test]
    fn search_groups_by_source_library_first() {
        let m = demo_search();
        let g = m.grouped();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].0, "MangaDex");
        assert!(g[0].1[0].in_library);
        assert_eq!(m.total(), 2);
        assert!(SearchModel::default().grouped().is_empty());
    }

    #[test]
    fn history_recent_first_and_remove() {
        let mut m = demo_history();
        assert_eq!(m.ordered()[0].manga, "Demo Manga A");
        m.remove("Demo Manga A");
        assert_eq!(m.entries.len(), 1);
    }

    #[test]
    fn updates_recent_first_counts_pending() {
        let m = demo_updates();
        assert_eq!(m.ordered()[0].chapter, "Chapter 13");
        assert_eq!(m.not_downloaded(), 1);
    }

    #[test]
    fn feed_filter_and_order() {
        let mut m = demo_feed();
        assert_eq!(m.visible()[0].source, "MangaDex");
        m.source_filter = Some("Mangabat".into());
        assert_eq!(m.visible().len(), 1);
        assert_eq!(BrowseTab::default(), BrowseTab::Sources);
    }
}
