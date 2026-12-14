use crate::{ocr_post::*, overlay::*, palette::*, prefetch::*};
use proptest::prelude::*;

proptest! {
    #[test]
    fn ocr_utf16(c in 0x10000u32..=0x10ffff) {
        let text = char::from_u32(c).unwrap().to_string();
        let raw = format!(r#"{{"bubbles":[{{"left":0,"top":0,"right":0.1,"bottom":0.1}}],"blocks":[{{"rect":{{"left":0.5,"top":0.5,"right":1,"bottom":1}},"text":"{text}"}}]}}"#);
        let regions:Vec<OcrRegion> = serde_json::from_str(&merge_regions_json(&raw)).unwrap();
        prop_assert_eq!(regions.len(),1);
        prop_assert_eq!(&regions[0].text,&text);
    }
    #[test]
    fn bounded_order(i in 0u32..200, n in 0u32..200, f in any::<u32>(), b in any::<u32>()) {
        let plan = plan_prefetch(i,n,f,b);
        let expected: Vec<_> = (i+1..n).take(f.min(32) as usize).chain((0..i.min(n)).rev().take(b.min(32) as usize)).filter(|_| i<n).collect();
        prop_assert_eq!(plan.forward_len,expected.iter().filter(|&&p|p>i).count());
        prop_assert_eq!(plan.indices, expected);
    }
    #[test]
    fn fit_bounds(text in ".{1,50}", w in 1f32..400., h in 1f32..400.) {
        let (font,lines,fits)=fit_text(&text,w,h,24.,10.);
        prop_assert!(font<=fit_text(&text,w,h+50.,24.,10.).0);
        if fits {
            prop_assert!(lines.len() as f32 * LINE_HEIGHT_RATIO * font <= h+0.011);
            for l in lines { prop_assert!(l.chars().count() as f32 * CHAR_WIDTH_RATIO * font <= w+0.011); }
        } else { prop_assert_eq!(font,10.); }
    }
    #[test]
    fn palette_order(mut pixels in prop::collection::vec(any::<u32>(),0..128)) {
        let result=dominant_pair_argb(&pixels);
        pixels.reverse();
        prop_assert_eq!(dominant_pair_argb(&pixels),result);
    }
}
proptest! {
    #[test]
    fn halves(width in 2u32..=u32::MAX, rtl in any::<bool>(), invert in any::<bool>()) {
        let first = crate::prefetch::reader_half_start(width,rtl,false,invert);
        let second = crate::prefetch::reader_half_start(width,rtl,true,invert);
        prop_assert_eq!(first==0,rtl==invert);
        prop_assert_eq!(first.min(second),0);
        prop_assert!(first.min(second)+width/2<=first.max(second));
        prop_assert_eq!(first.max(second)+width/2,width);
    }
}

#[test]
fn excessive_font_is_bounded() {
    assert!(fit_text("a", 10000., 10000., 5000., 10.).0 <= 512.);
}
