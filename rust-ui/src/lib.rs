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
    MangaDetailModel, ReaderScreenModel, ReadingMode, TranslateBubble, UpdateEntry,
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
