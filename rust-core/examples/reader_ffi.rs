//! Standalone binding probe. The app keeps its existing native library.
use komikku_rust_core::{ocr_post, overlay, palette, prefetch};
uniffi::setup_scaffolding!();

#[uniffi::export]
fn reader_prefetch(current: u32, count: u32, forward: u32, backward: u32) -> Vec<u32> {
    prefetch::plan_prefetch(current, count, forward, backward).indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #[test]
        fn prefetch_window(i in 0u32..100, n in 0u32..100) {
            let pages = reader_prefetch(i,n,10,0);
            prop_assert_eq!(pages,(i+1..n).take(10).collect::<Vec<_>>());
        }
    }
}

#[uniffi::export]
fn reader_half(width: u32, rtl: bool, inserted: bool, invert: bool) -> u32 {
    prefetch::reader_half_start(width, rtl, inserted, invert)
}
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn crop(w in 2u32..=u32::MAX) {
        assert_eq!(reader_half(w,true,false,false)+w/2,w);
    }
}

#[uniffi::export]
fn reader_ocr(raw: &str) -> String {
    ocr_post::merge_regions_json(raw)
}
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn empty_ocr(n in 0usize..100) { assert_eq!(reader_ocr(&" ".repeat(n)),"[]"); }
}

#[uniffi::export]
fn reader_palette(pixels: Vec<u32>) -> Option<u32> {
    palette::dominant_color_argb(&pixels)
}
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn alpha(p in 0u32..=u32::MAX) {assert_eq!(reader_palette(vec![p]).is_some(),p>>24>=125);}
}

#[uniffi::export]
fn reader_overlay(raw: &str) -> String {
    overlay::place_overlays_json(raw)
}

#[cfg(test)]
const PAGE: &str = r#"{"viewport_width_px":360,"viewport_height_px":640,"bubbles":[{"id":"a","rect":{"left":0.1,"top":0.2,"right":0.8,"bottom":0.5},"lines":["Halo dunia"],"font_size_sp":16,"line_height_sp":20,"horizontal_padding_dp":6,"vertical_padding_dp":5}]}"#;
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn viewport(w in 1i64..4096) {
        let raw=PAGE.replace("360",&w.to_string());
        let boxes:serde_json::Value=serde_json::from_str(&reader_overlay(&raw)).unwrap();
        let b=&boxes[0];
        let x=b["x"].as_i64().unwrap();
        assert!(x>=0 && x+b["width"].as_i64().unwrap()<=w);
    }
}

#[test]
#[ignore = "release timing only"]
fn timings() {
    use std::{hint::black_box as bb, time::Instant};
    macro_rules! measure {
        ($label:literal,$n:expr,$call:expr) => {{
            let start = Instant::now();
            for _ in 0..$n {
                bb($call);
            }
            println!("{} {} ns/op", $label, start.elapsed().as_nanos() / $n);
        }};
    }
    let pixels = vec![0xff123456; 4096];
    let ocr = r#"{"bubbles":[{"left":0,"top":0,"right":1,"bottom":1}],"blocks":[{"rect":{"left":0.1,"top":0.2,"right":0.8,"bottom":0.5},"text":"Halo dunia"}]}"#;
    assert!(reader_ocr(ocr).contains("Halo dunia"));
    assert!(reader_overlay(PAGE).contains("font_size_sp"));
    measure!("prefetch", 100000, reader_prefetch(bb(50), 100, 10, 0));
    measure!(
        "crop",
        1000000,
        reader_half(bb(1081), bb(true), false, false)
    );
    measure!("ocr", 10000, reader_ocr(bb(ocr)));
    measure!("overlay", 10000, reader_overlay(bb(PAGE)));
    measure!("palette", 1000, reader_palette(bb(pixels.clone())));
}
