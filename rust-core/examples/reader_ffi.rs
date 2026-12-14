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
fn reader_half(width:u32, rtl:bool, inserted:bool, invert:bool)->u32 {
    prefetch::reader_half_start(width,rtl,inserted,invert)
}
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn crop(w in 2u32..=u32::MAX) {
        assert_eq!(reader_half(w,true,false,false)+w/2,w);
    }
}

#[uniffi::export]
fn reader_ocr(raw:&str)->String { ocr_post::merge_regions_json(raw) }
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn empty_ocr(n in 0usize..100) { assert_eq!(reader_ocr(&" ".repeat(n)),"[]"); }
}

#[uniffi::export]
fn reader_palette(pixels:Vec<u32>)->Option<u32> {palette::dominant_color_argb(&pixels)}
#[cfg(test)]
proptest::proptest! {
    #[test]
    fn alpha(p in 0u32..=u32::MAX) {assert_eq!(reader_palette(vec![p]).is_some(),p>>24>=125);}
}
