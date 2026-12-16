//! Property tests for invariants that no single example pins down.
//!
//! Each block states the invariant as a sentence, then generates inputs that try to
//! break it. Every failure prints the seed and case index, so a counterexample can be
//! replayed with `KMK_PROP_SEED=<seed> cargo test <name>`.
//!
//! The hash and queue blocks are regression tests for bugs that were actually shipped
//! and then fixed (see `git log -- rust-core/`); the rest are invariants the callers on
//! the Kotlin side already assume.

use crate::prop::{check, Rng};

// ---------------------------------------------------------------- hash.rs

/// A cache key identifies *content*, not its spelling: ASCII case and surrounding
/// whitespace of the page hash and the language must not change it.
///
/// Regression: `translation_cache_key` lowercased only `target_lang`, so a page hash
/// arriving uppercase (or padded by a JNI round-trip) produced a second cache entry
/// for the same page.
#[test]
fn cache_key_ignores_case_and_padding() {
    check(
        "cache_key_ignores_case_and_padding",
        0xC0FFEE,
        |r| {
            let lang = r.pick(&["id", "en", "ja", "pt-BR"]).to_string();
            let model = r.pick(&["gpt-4o-mini", "deepseek-chat"]).to_string();
            let n = r.below(64);
            let hash = crate::hash::hash_page_bytes(&r.bytes(n));
            let version = r.below(5) as u32;
            (hash, lang, model, version, r.bool())
        },
        |(hash, lang, model, version, upper)| {
            let (h, l) = if *upper {
                (
                    format!("  {}  ", hash.to_ascii_uppercase()),
                    format!("\t{} ", lang.to_ascii_uppercase()),
                )
            } else {
                (
                    format!(" {} ", hash.to_ascii_lowercase()),
                    format!("{}  ", lang.to_ascii_lowercase()),
                )
            };
            let canonical = crate::hash::translation_cache_key(hash, lang, model, *version);
            let respelled = crate::hash::translation_cache_key(&h, &l, model, *version);
            if canonical != respelled {
                return Err(format!(
                    "case/whitespace changed the key: {canonical} != {respelled} ({h:?}, {l:?})"
                ));
            }
            Ok(())
        },
    );
}

/// Changing any one component of a cache key must change the key, or two different
/// translations collide in the cache.
#[test]
fn cache_key_separates_every_component() {
    check(
        "cache_key_separates_every_component",
        0xBADF00D,
        |r| {
            let n = 8 + r.below(24);
            let hash = crate::hash::hash_page_bytes(&r.bytes(n));
            let lang = r.pick(&["id", "en"]).to_string();
            let model = r.pick(&["gpt-4o-mini", "deepseek-chat"]).to_string();
            (hash, lang, model, r.below(3) as u32)
        },
        |(hash, lang, model, version)| {
            let base = crate::hash::translation_cache_key(hash, lang, model, *version);
            let other_hash = crate::hash::hash_page_bytes(hash.as_bytes());
            let other_lang = if lang == "id" { "en" } else { "id" };
            let other_model = if model == "gpt-4o-mini" {
                "deepseek-chat"
            } else {
                "gpt-4o-mini"
            };
            let variants = [
                (
                    "page hash",
                    crate::hash::translation_cache_key(&other_hash, lang, model, *version),
                ),
                (
                    "target lang",
                    crate::hash::translation_cache_key(hash, other_lang, model, *version),
                ),
                (
                    "model id",
                    crate::hash::translation_cache_key(hash, lang, other_model, *version),
                ),
                (
                    "prompt version",
                    crate::hash::translation_cache_key(hash, lang, model, version + 1),
                ),
            ];
            for (what, key) in variants {
                if key == base {
                    return Err(format!("changing {what} left the key unchanged: {base}"));
                }
            }
            Ok(())
        },
    );
}

/// `hash_page_bytes` is a lowercase hex BLAKE3 digest, and any single-bit change in the
/// input changes it. The reader uses it as a page identity, so a collision silently
/// reuses another page's translation.
#[test]
fn page_hash_is_hex_and_sensitive_to_one_bit() {
    check(
        "page_hash_is_hex_and_sensitive_to_one_bit",
        0x1234_5678,
        |r| {
            let n = 1 + r.below(96);
            r.bytes(n)
        },
        |bytes| {
            let h = crate::hash::hash_page_bytes(bytes);
            if h.len() != 64
                || !h
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(format!("not a lowercase 64-char hex digest: {h}"));
            }
            if bytes.is_empty() {
                return Ok(());
            }
            let bit = 1usize << (bytes[0] % 8);
            let mut flipped = bytes.clone();
            flipped[0] ^= bit as u8;
            if crate::hash::hash_page_bytes(&flipped) == h {
                return Err("flipping one bit did not change the digest".to_string());
            }
            Ok(())
        },
    );
}

/// Normalized text hashing must be blind to whitespace *shape* but not to token
/// boundaries: `"a  b"` and `"a b"` are the same text, `"ab"` is not.
#[test]
fn normalized_text_hash_is_whitespace_blind_but_token_aware() {
    check(
        "normalized_text_hash_is_whitespace_blind_but_token_aware",
        0xFEED,
        |r| {
            let words: Vec<String> = (0..1 + r.below(5))
                .map(|_| {
                    let n = 1 + r.below(4);
                    (0..n)
                        .map(|_| (b'a' + (r.below(26) as u8)) as char)
                        .collect()
                })
                .collect();
            let sep = r.pick(&[" ", "  ", "\t", "\n", " \t\n "]).to_string();
            (words, sep)
        },
        |(words, sep)| {
            let joined = words.join(sep);
            let canonical = words.join(" ");
            let a = crate::hash::hash_text_normalized(&joined);
            let b = crate::hash::hash_text_normalized(&format!("  {canonical}\n"));
            if a != b {
                return Err(format!("whitespace shape changed the hash: {joined:?}"));
            }
            if words.len() >= 2 {
                let merged = format!("{}{}", words[0], words[1]);
                let mut rest = words[2..].to_vec();
                let mut merged_words = vec![merged];
                merged_words.append(&mut rest);
                if crate::hash::hash_text_normalized(&merged_words.join(" ")) == b {
                    return Err(format!("token boundary was not hashed: {words:?}"));
                }
            }
            Ok(())
        },
    );
}

// -------------------------------------------------------------- layout.rs

fn random_rect(r: &mut Rng) -> crate::image_ops::NormalizedRect {
    // Tall rects are the interesting ones: the overlap pass shifts `top` down and
    // clamps it against `0.99 - height`, which used to go negative.
    let tall = r.bool();
    let left = (r.below(1000) as f32) / 1000.0;
    let top = if tall {
        0.0
    } else {
        (r.below(1000) as f32) / 1000.0
    };
    let max_h = if tall { 1000 } else { 400 };
    crate::image_ops::NormalizedRect {
        left,
        top,
        right: (left + (r.below(400) as f32) / 1000.0).min(1.0),
        bottom: (top + (r.below(max_h) as f32) / 1000.0).min(1.0),
    }
}

fn random_bubbles(r: &mut Rng) -> Vec<crate::layout::LayoutInputBubble> {
    let n = r.below(5);
    (0..n)
        .map(|i| crate::layout::LayoutInputBubble {
            id: format!("b{i}"),
            rect: random_rect(r),
            text: r
                .pick(&[
                    "",
                    " ",
                    "halo",
                    "selamat pagi semua",
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "kata \u{4f60}\u{597d} campur unicode",
                    "  leading and trailing  ",
                ])
                .to_string(),
            font_scale: *r.pick(&[1.0f32, 0.7, 1.6, 0.0, -3.0, f32::NAN, f32::INFINITY, 2.5]),
        })
        .collect()
}

/// One layout per input bubble, in order, with the same ids — the Kotlin side indexes
/// the result against the OCR list it sent.
#[test]
fn layout_preserves_count_and_ids() {
    check(
        "layout_preserves_count_and_ids",
        0x1A2B,
        random_bubbles,
        |bubbles| {
            let out = crate::layout::compute_bubble_layouts(bubbles, 360.0, 640.0);
            if out.len() != bubbles.len() {
                return Err(format!(
                    "{} layouts for {} bubbles",
                    out.len(),
                    bubbles.len()
                ));
            }
            for (i, (got, want)) in out.iter().zip(bubbles).enumerate() {
                if got.id != want.id {
                    return Err(format!(
                        "layout {i} has id {:?}, want {:?}",
                        got.id, want.id
                    ));
                }
            }
            Ok(())
        },
    );
}

/// Every emitted rectangle is inside the page and non-degenerate, every metric is
/// finite and positive, and no line is empty-handed: these are what the overlay
/// renderer draws with.
#[test]
fn layout_output_is_drawable() {
    check(
        "layout_output_is_drawable",
        0x2B3C,
        |r| {
            let bubbles = random_bubbles(r);
            let vw = *r.pick(&[
                360.0f32,
                240.0,
                1080.0,
                0.0,
                -100.0,
                f32::NAN,
                f32::INFINITY,
            ]);
            let vh = *r.pick(&[
                640.0f32,
                320.0,
                1920.0,
                0.0,
                -100.0,
                f32::NAN,
                f32::INFINITY,
            ]);
            (bubbles, vw, vh)
        },
        |(bubbles, vw, vh)| {
            for b in crate::layout::compute_bubble_layouts(bubbles, *vw, *vh) {
                let rect = &b.rect;
                for (name, v) in [
                    ("left", rect.left),
                    ("top", rect.top),
                    ("right", rect.right),
                    ("bottom", rect.bottom),
                    ("font_size_sp", b.font_size_sp),
                    ("line_height_sp", b.line_height_sp),
                    ("horizontal_padding_dp", b.horizontal_padding_dp),
                    ("vertical_padding_dp", b.vertical_padding_dp),
                ] {
                    if !v.is_finite() {
                        return Err(format!("{} is {v} for {:?}", name, b.id));
                    }
                }
                if !(0.0..=1.0).contains(&rect.left) || !(0.0..=1.0).contains(&rect.right) {
                    return Err(format!(
                        "horizontal bounds escaped for {:?}: {rect:?}",
                        b.id
                    ));
                }
                if !(0.0..=1.0).contains(&rect.top) || !(0.0..=1.0).contains(&rect.bottom) {
                    return Err(format!("vertical bounds escaped for {:?}: {rect:?}", b.id));
                }
                if !(rect.left < rect.right && rect.top < rect.bottom) {
                    return Err(format!("degenerate rect for {:?}: {rect:?}", b.id));
                }
                if b.font_size_sp <= 0.0 || b.line_height_sp <= 0.0 {
                    return Err(format!("non-positive metrics for {:?}: {:?}", b.id, b));
                }
                if b.lines.is_empty() {
                    return Err(format!("no lines for {:?}", b.id));
                }
                if b.lines.iter().all(|l| l.is_empty()) && !b.lines.is_empty() {
                    // A blank bubble legitimately yields one empty line; more than one
                    // empty line would mean the wrapper emitted padding.
                    if b.lines.len() > 1 {
                        return Err(format!("{} empty lines for {:?}", b.lines.len(), b.id));
                    }
                }
            }
            Ok(())
        },
    );
}

/// No laid-out line may exceed the character budget the font-size search settled on,
/// measured in chars (not bytes) so CJK is not double-counted.
#[test]
fn layout_lines_respect_the_character_budget() {
    check(
        "layout_lines_respect_the_character_budget",
        0x3C4D,
        random_bubbles,
        |bubbles| {
            for b in crate::layout::compute_bubble_layouts(bubbles, 360.0, 640.0) {
                // Recompute the budget the way `compute_bubble_layouts` does.
                let box_w = (b.rect.width() * 360.0f32.max(240.0) - 12.0).max(28.0);
                let limit = (box_w / (b.font_size_sp * 0.56)).floor().max(4.0) as usize;
                for line in &b.lines {
                    if line.chars().count() > limit.max(4) {
                        return Err(format!(
                            "line {:?} has {} chars, budget {limit} (font {} for {:?})",
                            line,
                            line.chars().count(),
                            b.font_size_sp,
                            b.id
                        ));
                    }
                }
            }
            Ok(())
        },
    );
}

/// Two laid-out bubbles must never cover each other: the overlap pass exists so a
/// translation never hides its neighbour.
///
/// Precondition: the page has room for both boxes (short rects, at most two bubbles).
/// With more boxes the shift budget and the page bottom can bind, and then a residual
/// overlap is the intended outcome — `layout_overlap_resolution_moves_the_lower_box`
/// in `layout.rs` pins what the pass guarantees in that case.
///
/// The old pass capped the shift at 0.06 and ran a single forward sweep, so a box that
/// needed 0.28 to clear its neighbour stayed on top of it: that is the counterexample
/// this test was written from.
#[test]
fn layout_outputs_do_not_overlap() {
    check(
        "layout_outputs_do_not_overlap",
        0x0F1A_2B3C,
        |r| {
            let n = 2;
            let bubbles = (0..n)
                .map(|i| {
                    let left = (r.below(700) as f32) / 1000.0;
                    let top = (r.below(120) as f32) / 1000.0;
                    crate::layout::LayoutInputBubble {
                        id: format!("b{i}"),
                        rect: crate::image_ops::NormalizedRect {
                            left,
                            top,
                            right: (left + 0.05 + (r.below(400) as f32) / 1000.0).min(1.0),
                            bottom: (top + 0.02 + (r.below(80) as f32) / 1000.0).min(1.0),
                        },
                        text: r
                            .pick(&["halo", "selamat pagi semua", "aaaaaaaaaaaa"])
                            .to_string(),
                        font_scale: *r.pick(&[1.0f32, 0.7, 1.6]),
                    }
                })
                .collect::<Vec<_>>();
            (
                bubbles,
                240.0f32 + r.below(600) as f32,
                320.0f32 + r.below(900) as f32,
            )
        },
        |(bubbles, vw, vh)| {
            let out = crate::layout::compute_bubble_layouts(bubbles, *vw, *vh);
            const EPS: f32 = 1e-4;
            for i in 0..out.len() {
                for j in (i + 1)..out.len() {
                    let a = out[i].rect;
                    let b = out[j].rect;
                    let x_hit = a.left < b.right - EPS && b.left < a.right - EPS;
                    let y_hit = a.top < b.bottom - EPS && b.top < a.bottom - EPS;
                    if x_hit && y_hit {
                        return Err(format!(
                            "{} [{:.3},{:.3}..{:.3},{:.3}] overlaps {} [{:.3},{:.3}..{:.3},{:.3}] on {vw}x{vh}",
                            out[i].id,
                            a.left,
                            a.top,
                            a.right,
                            a.bottom,
                            out[j].id,
                            b.left,
                            b.top,
                            b.right,
                            b.bottom,
                        ));
                    }
                }
            }
            Ok(())
        },
    );
}

// ----------------------------------------------------------- image_ops.rs

/// Arbitrary bytes never panic the decoder or the bubble detector: both are fed
/// whatever the network returned.
#[test]
fn image_entry_points_never_panic_on_arbitrary_bytes() {
    check(
        "image_entry_points_never_panic_on_arbitrary_bytes",
        0x4D5E,
        |r| {
            let len = r.below(96);
            let mut bytes = r.bytes(len);
            // Half the cases start with a real signature so they get past the probe.
            if r.bool() && bytes.len() >= 8 {
                bytes[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
            }
            let max_w = *r.pick(&[0u32, 1, 64, 4096, u32::MAX]);
            let max_h = *r.pick(&[0u32, 1, 64, 4096, u32::MAX]);
            (bytes, max_w, max_h)
        },
        |(bytes, max_w, max_h)| {
            let _ = crate::image_ops::decode_and_resize(bytes, *max_w, *max_h, 82);
            let _ = crate::image_ops::decode_and_resize(bytes, *max_w, *max_h, 0);
            let _ = crate::image_ops::probe_dimensions(bytes);
            Ok(())
        },
    );
}

/// Bubble candidates always fit the requested cap and are always inside the page.
#[test]
fn bubble_candidates_respect_cap_and_bounds() {
    check(
        "bubble_candidates_respect_cap_and_bounds",
        0x5E6F,
        |r| {
            let n = r.below(512);
            let bytes = r.bytes(n);
            let cap = r.below(6);
            let rtl = r.bool();
            (bytes, cap, rtl)
        },
        |(bytes, cap, rtl)| {
            // Garbage in, error out: that is a legitimate answer. The invariant is
            // about what happens on the success path, and that nothing panics.
            let Ok(rects) = crate::image_ops::detect_bubble_candidates(bytes, *cap, *rtl) else {
                return Ok(());
            };
            if rects.len() > *cap {
                return Err(format!("{} candidates for cap {}", rects.len(), cap));
            }
            for rect in &rects {
                if !(0.0..=1.0).contains(&rect.left)
                    || !(0.0..=1.0).contains(&rect.right)
                    || !(0.0..=1.0).contains(&rect.top)
                    || !(0.0..=1.0).contains(&rect.bottom)
                {
                    return Err(format!("candidate escaped the page: {rect:?}"));
                }
                if !(rect.left < rect.right && rect.top < rect.bottom) {
                    return Err(format!("degenerate candidate: {rect:?}"));
                }
            }
            Ok(())
        },
    );
}

// ----------------------------------------------------------- resample.rs

/// The single-channel and three-channel resamplers agree when the colour channels are
/// identical, which is what lets `decode_and_resize` route achromatic pages through the
/// cheaper path without changing a single output byte.
#[test]
fn luma_and_rgb_resamplers_agree_on_achromatic_input() {
    check(
        "luma_and_rgb_resamplers_agree_on_achromatic_input",
        0x6F70,
        |r| {
            let sw = 1 + r.below(24) as u32;
            let sh = 1 + r.below(24) as u32;
            let dw = 1 + r.below(24) as u32;
            let dh = 1 + r.below(24) as u32;
            let luma = r.bytes((sw * sh) as usize);
            (sw, sh, dw, dh, luma)
        },
        |(sw, sh, dw, dh, luma)| {
            let rgb: Vec<u8> = luma.iter().flat_map(|&v| [v, v, v]).collect();
            let from_luma = crate::resample::resample_luma(luma, *sw, *sh, *dw, *dh);
            let from_rgb = crate::resample::resample_rgb(&rgb, *sw, *sh, *dw, *dh);
            match (from_luma, from_rgb) {
                (None, None) => Ok(()),
                (Some(l), Some(c)) => {
                    let collapsed: Vec<u8> = c
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|p| {
                            debug_assert!(p[0] == p[1] && p[1] == p[2]);
                            p[0]
                        })
                        .collect();
                    if collapsed != l {
                        return Err(format!(
                            "luma and rgb paths diverged for {sw}x{sh}->{dw}x{dh}"
                        ));
                    }
                    Ok(())
                }
                (l, c) => Err(format!(
                    "one path refused the input: luma={:?} rgb={:?}",
                    l.is_some(),
                    c.is_some()
                )),
            }
        },
    );
}
