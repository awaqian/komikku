//! Slint shell: renders the pure-Rust view-models from `komikku_rust_ui`.
//! Builds where crates.io is reachable; the offline VM cannot download
//! Slint, so this crate is compile-verified in CI, not here.

slint::include_modules!();

use komikku_rust_ui::{demo_browse, demo_extensions, demo_feed, demo_history, demo_library, demo_search, demo_updates};
use slint::{ModelRc, VecModel};
use std::rc::Rc;

pub fn run() -> Result<(), slint::PlatformError> {
    let app = AppWindow::new()?;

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

    let extensions: Vec<ExtensionRow> = demo_extensions().visible().into_iter().map(|e| ExtensionRow {
        name: e.name.clone().into(), lang: e.lang.clone().into(), version: e.version.clone().into(),
        installed: e.installed, update_available: e.update_available,
    }).collect();
    app.set_extensions(ModelRc::new(Rc::new(VecModel::from(extensions))));

    let hits: Vec<SearchRow> = demo_search().hits.iter().map(|h| SearchRow {
        title: h.title.clone().into(), source: h.source.clone().into(), in_library: h.in_library,
    }).collect();
    app.set_search_hits(ModelRc::new(Rc::new(VecModel::from(hits))));

    let history: Vec<HistoryRow> = demo_history().ordered().into_iter().map(|e| HistoryRow {
        manga: e.manga.clone().into(), chapter: e.chapter.clone().into(), progress_pct: e.progress_pct,
    }).collect();
    app.set_history(ModelRc::new(Rc::new(VecModel::from(history))));

    let updates: Vec<UpdateRow> = demo_updates().ordered().into_iter().map(|e| UpdateRow {
        manga: e.manga.clone().into(), chapter: e.chapter.clone().into(), downloaded: e.downloaded,
    }).collect();
    app.set_updates(ModelRc::new(Rc::new(VecModel::from(updates))));

    let feed: Vec<FeedRow> = demo_feed().visible().into_iter().map(|e| FeedRow {
        manga: e.manga.clone().into(), source: e.source.clone().into(), chapter: e.chapter.clone().into(),
    }).collect();
    app.set_feed(ModelRc::new(Rc::new(VecModel::from(feed))));

    app.set_chapter_title("Chapter 1".into());
    app.set_page_count(35);
    app.set_page(0);

    app.run()
}

#[cfg(all(target_os = "android", feature = "android"))]
#[no_mangle]
pub extern "C" fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).expect("slint android init");
    let _ = run();
}
