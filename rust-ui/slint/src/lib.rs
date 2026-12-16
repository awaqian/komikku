//! Slint shell: renders the pure-Rust view-models from `komikku_rust_ui`.
//! Builds where crates.io is reachable; the offline VM cannot download
//! Slint, so this crate is compile-verified in CI, not here.

slint::include_modules!();

use komikku_rust_ui::{demo_browse, demo_library};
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
