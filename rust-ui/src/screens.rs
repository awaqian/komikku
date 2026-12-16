//! UI-1 screens ported from Compose to Rust view-models + Slint:
//! Home, Library (categories/sort/display/selection), Manga detail
//! (metadata/chapters/favorite/download), Reader asli (reading modes,
//! zoom/pan, double page, translate overlay bubbles).
//! Pure Rust, no display needed; Slint shell renders this state.

use crate::{contains_ignore_case, MangaEntry};

// ---------- Home ----------
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinueReading {
    pub manga_title: String,
    pub chapter_name: String,
    pub page: i32,
    pub page_count: i32,
    pub last_read_unix: i64,
}
impl ContinueReading {
    pub fn progress_permille(&self) -> i32 {
        if self.page_count <= 0 {
            return 0;
        }
        ((self.page.clamp(0, self.page_count) as i64 * 1000) / self.page_count as i64) as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateEntry {
    pub manga_title: String,
    pub new_chapters: i32,
    pub fetched_unix: i64,
}

#[derive(Debug, Default)]
pub struct HomeModel {
    pub continue_reading: Vec<ContinueReading>,
    pub updates: Vec<UpdateEntry>,
    pub library_unread_total: i32,
}
impl HomeModel {
    /// Most recently read first, finished chapters dropped.
    pub fn continue_list(&self, limit: usize) -> Vec<&ContinueReading> {
        let mut rows: Vec<_> = self
            .continue_reading
            .iter()
            .filter(|c| c.page_count > 0 && c.page < c.page_count)
            .collect();
        rows.sort_by_key(|c| std::cmp::Reverse(c.last_read_unix));
        rows.truncate(limit);
        rows
    }
    pub fn updates_list(&self, limit: usize) -> Vec<&UpdateEntry> {
        let mut rows: Vec<_> = self.updates.iter().filter(|u| u.new_chapters > 0).collect();
        rows.sort_by_key(|u| std::cmp::Reverse(u.fetched_unix));
        rows.truncate(limit);
        rows
    }
    pub fn updates_badge(&self) -> i32 {
        self.updates.iter().map(|u| u.new_chapters.max(0)).sum()
    }
}

// ---------- Library extended ----------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySort {
    Alphabetical,
    LastRead,
    Unread,
    TotalChapters,
    LatestChapter,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    ComfortableGrid,
    CompactGrid,
    List,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEntry {
    pub manga: MangaEntry,
    pub category: String,
    pub last_read_unix: i64,
    pub total_chapters: i32,
    pub latest_chapter_unix: i64,
}

#[derive(Debug)]
pub struct LibraryScreenModel {
    pub entries: Vec<LibraryEntry>,
    pub query: String,
    pub category: Option<String>,
    pub sort: LibrarySort,
    pub ascending: bool,
    pub display: DisplayMode,
    pub selected: Vec<String>,
    pub unread_only: bool,
    pub downloaded_only: bool,
}
impl Default for LibraryScreenModel {
    fn default() -> Self {
        Self {
            entries: vec![],
            query: String::new(),
            category: None,
            sort: LibrarySort::Alphabetical,
            ascending: true,
            display: DisplayMode::ComfortableGrid,
            selected: vec![],
            unread_only: false,
            downloaded_only: false,
        }
    }
}
impl LibraryScreenModel {
    pub fn categories(&self) -> Vec<String> {
        let mut cats: Vec<String> = vec![];
        for e in &self.entries {
            if !cats.iter().any(|c| c.eq_ignore_ascii_case(&e.category)) {
                cats.push(e.category.clone());
            }
        }
        cats.sort_by_key(|c| c.to_lowercase());
        cats
    }
    pub fn visible(&self) -> Vec<&LibraryEntry> {
        let q = self.query.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                (q.is_empty() || contains_ignore_case(&e.manga.title, &q))
                    && self
                        .category
                        .as_ref()
                        .is_none_or(|c| e.category.eq_ignore_ascii_case(c))
                    && (!self.unread_only || e.manga.unread > 0)
                    && (!self.downloaded_only || e.manga.downloaded > 0)
            })
            .collect();
        rows.sort_by(|a, b| {
            let ord = match self.sort {
                LibrarySort::Alphabetical => a
                    .manga
                    .title
                    .to_lowercase()
                    .cmp(&b.manga.title.to_lowercase()),
                LibrarySort::LastRead => a.last_read_unix.cmp(&b.last_read_unix),
                LibrarySort::Unread => a.manga.unread.cmp(&b.manga.unread),
                LibrarySort::TotalChapters => a.total_chapters.cmp(&b.total_chapters),
                LibrarySort::LatestChapter => a.latest_chapter_unix.cmp(&b.latest_chapter_unix),
            };
            if self.ascending {
                ord
            } else {
                ord.reverse()
            }
        });
        rows
    }
    pub fn toggle_select(&mut self, title: &str) {
        if let Some(i) = self.selected.iter().position(|t| t == title) {
            self.selected.remove(i);
        } else {
            self.selected.push(title.to_string());
        }
    }
    pub fn columns(&self, width_px: i32) -> i32 {
        match self.display {
            DisplayMode::List => 1,
            DisplayMode::ComfortableGrid => (width_px / 140).clamp(2, 6),
            DisplayMode::CompactGrid => (width_px / 100).clamp(3, 8),
        }
    }
}

// ---------- Manga detail ----------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterDownload {
    NotDownloaded,
    Queued,
    Downloading,
    Downloaded,
    Error,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterEntry {
    pub name: String,
    pub number: f32,
    pub read: bool,
    pub bookmarked: bool,
    pub download: ChapterDownload,
    pub date_unix: i64,
    pub last_page_read: i32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterSort {
    ByNumber,
    ByDate,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChapterFilter {
    All,
    Unread,
    Downloaded,
    Bookmarked,
}

#[derive(Debug, Clone)]
pub struct MangaDetailModel {
    pub title: String,
    pub author: String,
    pub artist: String,
    pub description: String,
    pub genres: Vec<String>,
    pub status: String,
    pub source_name: String,
    pub favorite: bool,
    pub chapters: Vec<ChapterEntry>,
    pub chapter_sort: ChapterSort,
    pub chapter_ascending: bool,
    pub chapter_filter: ChapterFilter,
}
impl MangaDetailModel {
    pub fn visible_chapters(&self) -> Vec<&ChapterEntry> {
        let mut rows: Vec<_> = self
            .chapters
            .iter()
            .filter(|c| match self.chapter_filter {
                ChapterFilter::All => true,
                ChapterFilter::Unread => !c.read,
                ChapterFilter::Downloaded => c.download == ChapterDownload::Downloaded,
                ChapterFilter::Bookmarked => c.bookmarked,
            })
            .collect();
        rows.sort_by(|a, b| {
            let ord = match self.chapter_sort {
                ChapterSort::ByNumber => a
                    .number
                    .partial_cmp(&b.number)
                    .unwrap_or(std::cmp::Ordering::Equal),
                ChapterSort::ByDate => a.date_unix.cmp(&b.date_unix),
            };
            if self.chapter_ascending {
                ord
            } else {
                ord.reverse()
            }
        });
        rows
    }
    pub fn unread_count(&self) -> usize {
        self.chapters.iter().filter(|c| !c.read).count()
    }
    /// Continue button target: first unread in ascending number order,
    /// else the last chapter (reread), None when no chapters.
    pub fn continue_chapter(&self) -> Option<&ChapterEntry> {
        let mut by_number: Vec<_> = self.chapters.iter().collect();
        by_number.sort_by(|a, b| {
            a.number
                .partial_cmp(&b.number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        by_number
            .iter()
            .find(|c| !c.read)
            .copied()
            .or_else(|| by_number.last().copied())
    }
    pub fn toggle_favorite(&mut self) -> bool {
        self.favorite = !self.favorite;
        self.favorite
    }
    pub fn mark_all_read(&mut self) {
        for c in &mut self.chapters {
            c.read = true;
        }
    }
}

// ---------- Reader asli ----------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingMode {
    LeftToRight,
    RightToLeft,
    Vertical,
    Webtoon,
    ContinuousVertical,
}
impl ReadingMode {
    pub fn is_rtl(self) -> bool {
        self == ReadingMode::RightToLeft
    }
    pub fn is_continuous(self) -> bool {
        matches!(self, ReadingMode::Webtoon | ReadingMode::ContinuousVertical)
    }
    /// Tap-zone meaning: in RTL the left zone advances.
    pub fn tap_advances(self, tapped_left: bool) -> bool {
        if self.is_rtl() {
            tapped_left
        } else {
            !tapped_left
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TranslateBubble {
    pub page: i32,
    pub x_permille: i32,
    pub y_permille: i32,
    pub w_permille: i32,
    pub h_permille: i32,
    pub original: String,
    pub translated: String,
}

#[derive(Debug, Clone)]
pub struct ReaderScreenModel {
    pub manga_title: String,
    pub chapter_name: String,
    pub page: i32,
    pub page_count: i32,
    pub mode: ReadingMode,
    pub double_page: bool,
    pub zoom_permille: i32,
    pub pan_x_permille: i32,
    pub pan_y_permille: i32,
    pub overlay_visible: bool,
    pub translate_enabled: bool,
    pub bubbles: Vec<TranslateBubble>,
}
impl ReaderScreenModel {
    pub fn new(page_count: i32) -> Self {
        Self {
            manga_title: String::new(),
            chapter_name: String::new(),
            page: 0,
            page_count: page_count.max(1),
            mode: ReadingMode::LeftToRight,
            double_page: false,
            zoom_permille: 1000,
            pan_x_permille: 0,
            pan_y_permille: 0,
            overlay_visible: true,
            translate_enabled: false,
            bubbles: vec![],
        }
    }
    fn step(&self) -> i32 {
        if self.double_page && !self.mode.is_continuous() {
            2
        } else {
            1
        }
    }
    pub fn next_page(&mut self) -> bool {
        let n = (self.page + self.step()).min(self.page_count - 1);
        let moved = n != self.page;
        self.page = n;
        if moved {
            self.reset_zoom();
        }
        moved
    }
    pub fn prev_page(&mut self) -> bool {
        let n = (self.page - self.step()).max(0);
        let moved = n != self.page;
        self.page = n;
        if moved {
            self.reset_zoom();
        }
        moved
    }
    pub fn go_to(&mut self, page: i32) {
        self.page = page.clamp(0, self.page_count - 1);
        self.reset_zoom();
    }
    /// Pages currently on screen (1, or 2 in double-page except cover/last odd).
    pub fn visible_pages(&self) -> Vec<i32> {
        if self.double_page && !self.mode.is_continuous() && self.page + 1 < self.page_count {
            vec![self.page, self.page + 1]
        } else {
            vec![self.page]
        }
    }
    pub fn set_zoom(&mut self, permille: i32) {
        self.zoom_permille = permille.clamp(1000, 5000);
        self.clamp_pan();
    }
    pub fn double_tap_zoom(&mut self) {
        if self.zoom_permille > 1000 {
            self.reset_zoom();
        } else {
            self.set_zoom(2500);
        }
    }
    fn reset_zoom(&mut self) {
        self.zoom_permille = 1000;
        self.pan_x_permille = 0;
        self.pan_y_permille = 0;
    }
    pub fn pan(&mut self, dx: i32, dy: i32) {
        self.pan_x_permille += dx;
        self.pan_y_permille += dy;
        self.clamp_pan();
    }
    fn clamp_pan(&mut self) {
        let max = (self.zoom_permille - 1000) / 2;
        self.pan_x_permille = self.pan_x_permille.clamp(-max, max);
        self.pan_y_permille = self.pan_y_permille.clamp(-max, max);
    }
    pub fn progress_permille(&self) -> i32 {
        ((self.page + 1) * 1000) / self.page_count
    }
    pub fn prefetch_window(&self, radius: i32) -> Vec<i32> {
        let lo = (self.page - radius).max(0);
        let hi = (self.page + radius + self.step() - 1).min(self.page_count - 1);
        (lo..=hi)
            .filter(|p| !self.visible_pages().contains(p))
            .collect()
    }
    /// Translate overlay bubbles for visible pages, clamped inside page.
    pub fn visible_bubbles(&self) -> Vec<&TranslateBubble> {
        if !self.translate_enabled {
            return vec![];
        }
        let pages = self.visible_pages();
        self.bubbles
            .iter()
            .filter(|b| {
                pages.contains(&b.page)
                    && b.x_permille >= 0
                    && b.y_permille >= 0
                    && b.x_permille + b.w_permille <= 1000
                    && b.y_permille + b.h_permille <= 1000
                    && !b.translated.trim().is_empty()
            })
            .collect()
    }
}

// ---------- Demo data (seam for rust-core batch APIs) ----------
pub fn demo_home() -> HomeModel {
    HomeModel {
        continue_reading: vec![
            ContinueReading {
                manga_title: "Demo Manga A".into(),
                chapter_name: "Chapter 12".into(),
                page: 18,
                page_count: 35,
                last_read_unix: 300,
            },
            ContinueReading {
                manga_title: "Sample Series C".into(),
                chapter_name: "Chapter 3".into(),
                page: 35,
                page_count: 35,
                last_read_unix: 400,
            },
            ContinueReading {
                manga_title: "Demo Manga B".into(),
                chapter_name: "Chapter 40".into(),
                page: 2,
                page_count: 20,
                last_read_unix: 200,
            },
        ],
        updates: vec![
            UpdateEntry {
                manga_title: "Demo Manga A".into(),
                new_chapters: 2,
                fetched_unix: 500,
            },
            UpdateEntry {
                manga_title: "Demo Manga B".into(),
                new_chapters: 0,
                fetched_unix: 600,
            },
        ],
        library_unread_total: 20,
    }
}
pub fn demo_detail() -> MangaDetailModel {
    MangaDetailModel {
        title: "Demo Manga A".into(),
        author: "Author".into(),
        artist: "Artist".into(),
        description: "Demo description.".into(),
        genres: vec!["Action".into(), "Drama".into()],
        status: "Ongoing".into(),
        source_name: "MangaDex".into(),
        favorite: true,
        chapters: (1..=12)
            .map(|n| ChapterEntry {
                name: format!("Chapter {n}"),
                number: n as f32,
                read: n < 12,
                bookmarked: n == 5,
                download: if n <= 10 {
                    ChapterDownload::Downloaded
                } else {
                    ChapterDownload::NotDownloaded
                },
                date_unix: n as i64 * 100,
                last_page_read: 0,
            })
            .collect(),
        chapter_sort: ChapterSort::ByNumber,
        chapter_ascending: false,
        chapter_filter: ChapterFilter::All,
    }
}
pub fn demo_reader() -> ReaderScreenModel {
    let mut r = ReaderScreenModel::new(35);
    r.manga_title = "Demo Manga A".into();
    r.chapter_name = "Chapter 12".into();
    r.translate_enabled = true;
    r.bubbles = vec![TranslateBubble {
        page: 0,
        x_permille: 100,
        y_permille: 120,
        w_permille: 300,
        h_permille: 90,
        original: "demo".into(),
        translated: "contoh".into(),
    }];
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_continue_recent_first_finished_dropped() {
        let h = demo_home();
        let titles: Vec<_> = h
            .continue_list(10)
            .iter()
            .map(|c| c.manga_title.as_str())
            .collect();
        assert_eq!(titles, ["Demo Manga A", "Demo Manga B"]);
        assert_eq!(h.continue_list(1)[0].progress_permille(), 514);
        assert_eq!(h.updates_badge(), 2);
        assert_eq!(h.updates_list(10).len(), 1);
    }

    #[test]
    fn library_categories_sort_filter_selection() {
        let mut m = LibraryScreenModel {
            entries: vec![
                LibraryEntry {
                    manga: MangaEntry {
                        title: "Beta".into(),
                        unread: 5,
                        downloaded: 0,
                    },
                    category: "Reading".into(),
                    last_read_unix: 10,
                    total_chapters: 9,
                    latest_chapter_unix: 90,
                },
                LibraryEntry {
                    manga: MangaEntry {
                        title: "alpha".into(),
                        unread: 0,
                        downloaded: 3,
                    },
                    category: "Done".into(),
                    last_read_unix: 20,
                    total_chapters: 30,
                    latest_chapter_unix: 50,
                },
                LibraryEntry {
                    manga: MangaEntry {
                        title: "Gamma".into(),
                        unread: 1,
                        downloaded: 2,
                    },
                    category: "reading".into(),
                    last_read_unix: 30,
                    total_chapters: 4,
                    latest_chapter_unix: 99,
                },
            ],
            ..Default::default()
        };
        assert_eq!(m.categories(), ["Done", "Reading"]);
        let names: Vec<_> = m.visible().iter().map(|e| e.manga.title.as_str()).collect();
        assert_eq!(names, ["alpha", "Beta", "Gamma"]);
        m.sort = LibrarySort::Unread;
        m.ascending = false;
        assert_eq!(m.visible()[0].manga.title, "Beta");
        m.category = Some("READING".into());
        m.unread_only = true;
        assert_eq!(m.visible().len(), 2);
        m.toggle_select("Beta");
        m.toggle_select("Gamma");
        m.toggle_select("Beta");
        assert_eq!(m.selected, ["Gamma"]);
        assert_eq!(m.columns(420), 3);
        m.display = DisplayMode::List;
        assert_eq!(m.columns(420), 1);
    }

    #[test]
    fn detail_chapters_filter_sort_continue() {
        let mut d = demo_detail();
        assert_eq!(d.unread_count(), 1);
        assert_eq!(d.visible_chapters()[0].name, "Chapter 12");
        assert_eq!(d.continue_chapter().unwrap().name, "Chapter 12");
        d.chapter_filter = ChapterFilter::Bookmarked;
        assert_eq!(d.visible_chapters().len(), 1);
        d.chapter_filter = ChapterFilter::Downloaded;
        assert_eq!(d.visible_chapters().len(), 10);
        assert!(!d.toggle_favorite());
        d.mark_all_read();
        assert_eq!(d.continue_chapter().unwrap().name, "Chapter 12");
    }

    #[test]
    fn reader_modes_zoom_double_page_overlay() {
        assert!(ReadingMode::RightToLeft.tap_advances(true));
        assert!(!ReadingMode::LeftToRight.tap_advances(true));
        assert!(ReadingMode::Webtoon.is_continuous());
        let mut r = demo_reader();
        assert_eq!(r.visible_bubbles().len(), 1);
        r.translate_enabled = false;
        assert!(r.visible_bubbles().is_empty());
        r.double_page = true;
        assert_eq!(r.visible_pages(), [0, 1]);
        assert!(r.next_page());
        assert_eq!(r.page, 2);
        r.set_zoom(9999);
        assert_eq!(r.zoom_permille, 5000);
        r.pan(99999, -99999);
        assert_eq!(r.pan_x_permille, 2000);
        assert_eq!(r.pan_y_permille, -2000);
        r.double_tap_zoom();
        assert_eq!(r.zoom_permille, 1000);
        r.go_to(999);
        assert_eq!(r.page, 34);
        assert_eq!(r.visible_pages(), [34]);
        assert!(!r.next_page());
        assert_eq!(r.progress_permille(), 1000);
        assert!(r.prefetch_window(2).contains(&32));
    }
}
