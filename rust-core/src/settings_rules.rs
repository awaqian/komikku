// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Settings validation + normalization, ported from the Kotlin preference
//! layer so a whole settings screen crosses the bridge once.
//!
//! Parity sources (live Kotlin):
//! | Rust | Kotlin |
//! |------|--------|
//! | opacity slider clamp 60..=100 | `SettingsTranslateScreen` SliderPreference valueRange |
//! | overlay alpha clamp 55..=100 | `TranslationOverlayLayer` |
//! | font scale slider 75..=145, overlay 70..=150 | screen / overlay layer |
//! | models/chat URL normalization | `OpenAiCompatibleTranslator.normalize*Url` |
//! | endpoint configured check | `resolveEndpointOrThrow` blank checks |
//! | masked key summary | `SettingsTranslateScreen.maskedKeySummary` |
//! | webtoon padding 0..=25 | `ReaderPreferences.WEBTOON_PADDING_MIN/MAX` |

/// One settings row to validate/normalize. `kind` selects the rule:
/// 0 opacity slider, 1 overlay alpha, 2 font scale slider, 3 overlay font
/// scale, 4 webtoon side padding, 5 base URL (-> models+chat URLs),
/// 6 model id (trim), 7 api key (masked summary, never echoed whole).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingInput {
    pub kind: i32,
    pub int_value: i32,
    pub text_value: String,
}

/// Normalized result; unused fields are 0 / empty. `error` is "" when valid,
/// else a stable code: `unknown_kind`, `blank_url`, `blank_model`,
/// `blank_key`, `bad_scheme`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingOutput {
    pub int_value: i32,
    pub text_value: String,
    pub secondary_text: String,
    pub error: String,
}

fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    v.clamp(lo, hi)
}

/// Kotlin `trim().trimEnd('/')`.
fn trim_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

pub fn normalize_models_url(raw: &str) -> String {
    let t = trim_url(raw);
    if t.ends_with("/models") {
        t.to_string()
    } else if let Some(base) = t.strip_suffix("/chat/completions") {
        format!("{base}/models")
    } else if t.ends_with("/v1") {
        format!("{t}/models")
    } else {
        format!("{t}/v1/models")
    }
}

pub fn normalize_chat_url(raw: &str) -> String {
    let t = trim_url(raw);
    if t.ends_with("/chat/completions") {
        t.to_string()
    } else if t.ends_with("/v1") {
        format!("{t}/chat/completions")
    } else {
        format!("{t}/v1/chat/completions")
    }
}

fn out_int(v: i32) -> SettingOutput {
    SettingOutput { int_value: v, text_value: String::new(), secondary_text: String::new(), error: String::new() }
}
fn out_err(code: &str) -> SettingOutput {
    SettingOutput { int_value: 0, text_value: String::new(), secondary_text: String::new(), error: code.to_string() }
}

/// Per-item rule; [`settings_normalize_batch`] is exactly this mapped.
pub fn normalize_setting(input: &SettingInput) -> SettingOutput {
    match input.kind {
        0 => out_int(clamp(input.int_value, 60, 100)),
        1 => out_int(clamp(input.int_value, 55, 100)),
        2 => out_int(clamp(input.int_value, 75, 145)),
        3 => out_int(clamp(input.int_value, 70, 150)),
        4 => out_int(clamp(input.int_value, 0, 25)),
        5 => {
            let t = trim_url(&input.text_value);
            if t.is_empty() {
                out_err("blank_url")
            } else if !(t.starts_with("http://") || t.starts_with("https://")) {
                out_err("bad_scheme")
            } else {
                SettingOutput {
                    int_value: 1,
                    text_value: normalize_models_url(&input.text_value),
                    secondary_text: normalize_chat_url(&input.text_value),
                    error: String::new(),
                }
            }
        }
        6 => {
            let m = input.text_value.trim();
            if m.is_empty() {
                out_err("blank_model")
            } else {
                SettingOutput { int_value: 1, text_value: m.to_string(), secondary_text: String::new(), error: String::new() }
            }
        }
        7 => {
            let k = &input.text_value;
            if k.trim().is_empty() {
                out_err("blank_key")
            } else {
                // Kotlin takeLast(4) is by UTF-16 unit; keys are ASCII in practice.
                let tail: String = k.chars().rev().take(4).collect::<String>().chars().rev().collect();
                SettingOutput {
                    int_value: 1,
                    text_value: format!("Tersimpan (••••{tail})"),
                    secondary_text: String::new(),
                    error: String::new(),
                }
            }
        }
        _ => out_err("unknown_kind"),
    }
}

/// Whole settings screen in one bridge crossing; order preserved,
/// per-item errors isolated.
pub fn settings_normalize_batch(inputs: &[SettingInput]) -> Vec<SettingOutput> {
    inputs.iter().map(normalize_setting).collect()
}

/// Endpoint readiness mirroring `resolveEndpointOrThrow`: all three
/// non-blank after trim. Returns normalized chat URL or "".
pub fn endpoint_chat_url(base: &str, model: &str, key: &str) -> String {
    if base.trim().is_empty() || model.trim().is_empty() || key.trim().is_empty() {
        String::new()
    } else {
        normalize_chat_url(base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn inp(kind: i32, i: i32, t: &str) -> SettingInput {
        SettingInput { kind, int_value: i, text_value: t.to_string() }
    }

    #[test]
    fn clamps_match_kotlin_ranges() {
        assert_eq!(normalize_setting(&inp(0, 10, "")).int_value, 60);
        assert_eq!(normalize_setting(&inp(0, 200, "")).int_value, 100);
        assert_eq!(normalize_setting(&inp(1, 10, "")).int_value, 55);
        assert_eq!(normalize_setting(&inp(2, 10, "")).int_value, 75);
        assert_eq!(normalize_setting(&inp(2, 999, "")).int_value, 145);
        assert_eq!(normalize_setting(&inp(3, 999, "")).int_value, 150);
        assert_eq!(normalize_setting(&inp(4, 99, "")).int_value, 25);
    }

    #[test]
    fn url_normalization_matches_kotlin() {
        assert_eq!(normalize_models_url(" https://api.openai.com/v1/ "), "https://api.openai.com/v1/models");
        assert_eq!(normalize_models_url("https://x.test"), "https://x.test/v1/models");
        assert_eq!(normalize_models_url("https://x.test/v1/chat/completions"), "https://x.test/v1/models");
        assert_eq!(normalize_models_url("https://x.test/v1/models"), "https://x.test/v1/models");
        assert_eq!(normalize_chat_url("https://x.test/v1"), "https://x.test/v1/chat/completions");
        assert_eq!(normalize_chat_url("https://x.test/"), "https://x.test/v1/chat/completions");
    }

    #[test]
    fn errors_isolated_per_item() {
        let out = settings_normalize_batch(&[inp(5, 0, "  "), inp(0, 94, ""), inp(99, 0, "")]);
        assert_eq!(out[0].error, "blank_url");
        assert_eq!(out[1].int_value, 94);
        assert_eq!(out[2].error, "unknown_kind");
    }

    #[test]
    fn masked_key_never_echoes_whole() {
        let o = normalize_setting(&inp(7, 0, "sk-secret-1234"));
        assert_eq!(o.text_value, "Tersimpan (••••1234)");
        assert!(!o.text_value.contains("secret"));
    }

    proptest! {
        #[test]
        fn batch_equals_per_item(
            kinds in proptest::collection::vec(-2i32..10, 0..64),
            ints in proptest::collection::vec(any::<i32>(), 0..64),
            texts in proptest::collection::vec("[a-z0-9:/. _-]{0,40}", 0..64),
        ) {
            let n = kinds.len().min(ints.len()).min(texts.len());
            let inputs: Vec<_> = (0..n).map(|i| inp(kinds[i], ints[i], &texts[i])).collect();
            let batch = settings_normalize_batch(&inputs);
            let per: Vec<_> = inputs.iter().map(normalize_setting).collect();
            prop_assert_eq!(batch, per);
        }

        #[test]
        fn clamps_always_in_range(v in any::<i32>()) {
            prop_assert!((60..=100).contains(&normalize_setting(&inp(0, v, "")).int_value));
            prop_assert!((75..=145).contains(&normalize_setting(&inp(2, v, "")).int_value));
            prop_assert!((0..=25).contains(&normalize_setting(&inp(4, v, "")).int_value));
        }
    }
}
