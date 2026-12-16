//! Slint shell: renders the pure-Rust view-models from `komikku_rust_ui`
//! (Home, Library, Browse, Manga detail, Reader). Builds where
//! crates.io is reachable; the offline VM cannot download Slint, so
//! this crate is compile-verified in CI, not here.

slint::include_modules!();

use komikku_rust_ui::{
    demo_browse, demo_detail, demo_home, demo_library, demo_reader, ChapterDownload,
};
use slint::{ModelRc, VecModel};
use std::rc::Rc;

pub fn run() -> Result<(), slint::PlatformError> {
    let app = AppWindow::new()?;

    let home = demo_home();
    let continue_rows: Vec<ContinueRow> = home
        .continue_list(20)
        .into_iter()
        .map(|c| ContinueRow {
            title: c.manga_title.clone().into(),
            chapter: c.chapter_name.clone().into(),
            progress_permille: c.progress_permille(),
        })
        .collect();
    app.set_continue_rows(ModelRc::new(Rc::new(VecModel::from(continue_rows))));
    app.set_updates_badge(home.updates_badge());
    app.set_unread_total(home.library_unread_total);

    let cards: Vec<MangaCard> = demo_library()
        .visible()
        .into_iter()
        .map(|e| MangaCard {
            title: e.title.clone().into(),
            unread: e.unread,
            downloaded: e.downloaded,
        })
        .collect();
    app.set_cards(ModelRc::new(Rc::new(VecModel::from(cards))));

    let sources: Vec<SourceRow> = demo_browse()
        .ordered()
        .into_iter()
        .map(|s| SourceRow {
            name: s.name.clone().into(),
            lang: s.lang.clone().into(),
            pinned: s.pinned,
        })
        .collect();
    app.set_sources(ModelRc::new(Rc::new(VecModel::from(sources))));

    let detail = demo_detail();
    app.set_detail_title(detail.title.clone().into());
    app.set_detail_author(detail.author.clone().into());
    app.set_detail_description(detail.description.clone().into());
    app.set_detail_status(detail.status.clone().into());
    app.set_detail_source(detail.source_name.clone().into());
    app.set_detail_favorite(detail.favorite);
    let chapters: Vec<ChapterRow> = detail
        .visible_chapters()
        .into_iter()
        .map(|c| ChapterRow {
            name: c.name.clone().into(),
            read: c.read,
            bookmarked: c.bookmarked,
            downloaded: c.download == ChapterDownload::Downloaded,
        })
        .collect();
    app.set_chapters(ModelRc::new(Rc::new(VecModel::from(chapters))));

    let reader = demo_reader();
    app.set_chapter_title(reader.chapter_name.clone().into());
    app.set_page_count(reader.page_count);
    app.set_page(reader.page);
    app.set_translate_enabled(reader.translate_enabled);
    let bubbles: Vec<BubbleRow> = reader
        .visible_bubbles()
        .into_iter()
        .map(|b| BubbleRow {
            x_permille: b.x_permille,
            y_permille: b.y_permille,
            w_permille: b.w_permille,
            h_permille: b.h_permille,
            translated: b.translated.clone().into(),
        })
        .collect();
    app.set_bubbles(ModelRc::new(Rc::new(VecModel::from(bubbles))));

    app.run()
}

#[cfg(all(target_os = "android", feature = "android"))]
#[no_mangle]
pub extern "C" fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).expect("slint android init");
    let _ = run();
}
