// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Komikku Apex 2026 Engine — high-speed, zero-dependency Rust implementations of:
//! 1. Boolean Library Search AST (`&&`, `||`, `!`, `(...)`, `"phrase"`, `tag:`, `author:`, `missing:>N`, `unread:>N`, `nsfw:`)
//! 2. Content Preferences 3-mode filter (`Safe` / `Mixed` / `Adult 18+`)
//! 3. Insights Heatmap (365-day activity grid) + Year in Review / Reading Wrap
//! 4. OCR Yomitan / JMdict local dictionary lookup with Japanese de-inflection
//! 5. Smart Cover Picker (resolution, 2:3 aspect fit, sharpness, non-blank scoring)
//! 6. Double-Page Spread Gutter Detector & Cropper
//! 7. WebView Ad Blocker (O(1) suffix host matching), HTTP Header Redactor & Fingerprint Spoofer JS
//! 8. Missing Chapter Analyzer + Library Repair & One-Tap Duplicate Merge Planner
//! 9. OPDS 1.2 Atom XML Catalog Parser
//! 10. Novel/EPUB TTS Sentence Chunker & Backup Streaming Chunker

use std::collections::{HashMap, HashSet};

// ============================================================================
// 1 & 2. BOOLEAN LIBRARY SEARCH AST + CONTENT PREFERENCES (SAFE / MIXED / 18+)
// ============================================================================

/// Content rating preference mode.
/// 0 = Safe (hide 18+/NSFW), 1 = Mixed (show all), 2 = Adult 18+ only.
pub const CONTENT_PREF_SAFE: i32 = 0;
pub const CONTENT_PREF_MIXED: i32 = 1;
pub const CONTENT_PREF_ADULT_ONLY: i32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ApexSearchItem {
    pub id: i64,
    pub title: String,
    pub author: String,
    pub artist: String,
    pub source_name: String,
    pub status: String,
    pub tags: Vec<String>,
    pub unread_count: i32,
    pub missing_chapters: i32,
    pub is_nsfw: bool,
    pub is_duplicate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    And,
    Or,
    Not,
    LParen,
    RParen,
    Word(String),
}

#[derive(Debug, Clone)]
enum Expr {
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Term(Predicate),
}

#[derive(Debug, Clone)]
enum Predicate {
    AnyText(String),
    Tag(String),
    Author(String),
    Artist(String),
    Source(String),
    Status(String),
    Nsfw(bool),
    Duplicate(bool),
    MissingCmp(CmpOp, i32),
    UnreadCmp(CmpOp, i32),
}

#[derive(Debug, Clone, Copy)]
enum CmpOp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
}

fn tokenize_boolean_query(q: &str) -> Vec<Tok> {
    let bytes = q.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut out = Vec::with_capacity(16);
    while i < n {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'(' {
            out.push(Tok::LParen);
            i += 1;
            continue;
        }
        if b == b')' {
            out.push(Tok::RParen);
            i += 1;
            continue;
        }
        if b == b'&' && i + 1 < n && bytes[i + 1] == b'&' {
            out.push(Tok::And);
            i += 2;
            continue;
        }
        if b == b'|' && i + 1 < n && bytes[i + 1] == b'|' {
            out.push(Tok::Or);
            i += 2;
            continue;
        }
        if b == b'!' || (b == b'-' && (i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b'(')) {
            out.push(Tok::Not);
            i += 1;
            continue;
        }
        if b == b'"' {
            i += 1;
            let start = i;
            while i < n && bytes[i] != b'"' {
                i += 1;
            }
            let phrase = q[start..i].to_lowercase();
            if !phrase.is_empty() {
                out.push(Tok::Word(phrase));
            }
            if i < n && bytes[i] == b'"' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < n {
            let c = bytes[i];
            if c.is_ascii_whitespace() || c == b'(' || c == b')' {
                break;
            }
            if (c == b'&' && i + 1 < n && bytes[i + 1] == b'&')
                || (c == b'|' && i + 1 < n && bytes[i + 1] == b'|')
            {
                break;
            }
            i += 1;
        }
        let raw = &q[start..i];
        match raw.to_ascii_uppercase().as_str() {
            "AND" => out.push(Tok::And),
            "OR" => out.push(Tok::Or),
            "NOT" => out.push(Tok::Not),
            _ => out.push(Tok::Word(raw.to_lowercase())),
        }
    }
    out
}

fn parse_cmp(s: &str) -> Option<(CmpOp, i32)> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix(">=") {
        return rest.parse::<i32>().ok().map(|v| (CmpOp::Ge, v));
    }
    if let Some(rest) = s.strip_prefix("<=") {
        return rest.parse::<i32>().ok().map(|v| (CmpOp::Le, v));
    }
    if let Some(rest) = s.strip_prefix('>') {
        return rest.parse::<i32>().ok().map(|v| (CmpOp::Gt, v));
    }
    if let Some(rest) = s.strip_prefix('<') {
        return rest.parse::<i32>().ok().map(|v| (CmpOp::Lt, v));
    }
    let rest = s.strip_prefix('=').unwrap_or(s);
    rest.parse::<i32>().ok().map(|v| (CmpOp::Eq, v))
}

fn parse_predicate(word: String) -> Predicate {
    if let Some((k, v)) = word.split_once(':') {
        let val = v.trim();
        if !val.is_empty() {
            match k {
                "tag" | "genre" => return Predicate::Tag(val.to_string()),
                "author" => return Predicate::Author(val.to_string()),
                "artist" => return Predicate::Artist(val.to_string()),
                "source" => return Predicate::Source(val.to_string()),
                "status" => return Predicate::Status(val.to_string()),
                "nsfw" | "18+" => {
                    return Predicate::Nsfw(matches!(val, "1" | "true" | "yes" | "on"));
                }
                "dup" | "duplicate" => {
                    return Predicate::Duplicate(matches!(val, "1" | "true" | "yes" | "on"));
                }
                "missing" => {
                    if let Some((op, n)) = parse_cmp(val) {
                        return Predicate::MissingCmp(op, n);
                    }
                }
                "unread" => {
                    if let Some((op, n)) = parse_cmp(val) {
                        return Predicate::UnreadCmp(op, n);
                    }
                }
                _ => {}
            }
        }
    }
    Predicate::AnyText(word)
}

struct AstParser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> AstParser<'a> {
    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }

    fn parse_or(&mut self) -> Option<Expr> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::Or)) {
            self.pos += 1;
            if let Some(rhs) = self.parse_and() {
                lhs = Expr::Or(Box::new(lhs), Box::new(rhs));
            }
        }
        Some(lhs)
    }

    fn parse_and(&mut self) -> Option<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Tok::And) => {
                    self.pos += 1;
                    if let Some(rhs) = self.parse_unary() {
                        lhs = Expr::And(Box::new(lhs), Box::new(rhs));
                    }
                }
                // Implicit AND between adjacent terms / parentheses / negations
                Some(Tok::Word(_)) | Some(Tok::LParen) | Some(Tok::Not) => {
                    if let Some(rhs) = self.parse_unary() {
                        lhs = Expr::And(Box::new(lhs), Box::new(rhs));
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<Expr> {
        if matches!(self.peek(), Some(Tok::Not)) {
            self.pos += 1;
            let inner = self.parse_unary()?;
            return Some(Expr::Not(Box::new(inner)));
        }
        if matches!(self.peek(), Some(Tok::LParen)) {
            self.pos += 1;
            let inner = self.parse_or();
            if matches!(self.peek(), Some(Tok::RParen)) {
                self.pos += 1;
            }
            return inner;
        }
        if let Some(Tok::Word(w)) = self.peek() {
            let w = w.clone();
            self.pos += 1;
            return Some(Expr::Term(parse_predicate(w)));
        }
        None
    }
}

#[inline]
fn contains_ci_fast(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        let first = n[0];
        for i in 0..=(h.len() - n.len()) {
            if h[i].to_ascii_lowercase() == first
                && h[i + 1..i + n.len()]
                    .iter()
                    .zip(&n[1..])
                    .all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                return true;
            }
        }
        return false;
    }
    haystack.to_lowercase().contains(needle_lower)
}

#[inline]
fn eval_cmp(val: i32, op: CmpOp, rhs: i32) -> bool {
    match op {
        CmpOp::Gt => val > rhs,
        CmpOp::Ge => val >= rhs,
        CmpOp::Lt => val < rhs,
        CmpOp::Le => val <= rhs,
        CmpOp::Eq => val == rhs,
    }
}

fn eval_expr(expr: &Expr, item: &ApexSearchItem) -> bool {
    match expr {
        Expr::And(a, b) => eval_expr(a, item) && eval_expr(b, item),
        Expr::Or(a, b) => eval_expr(a, item) || eval_expr(b, item),
        Expr::Not(a) => !eval_expr(a, item),
        Expr::Term(pred) => match pred {
            Predicate::AnyText(q) => {
                contains_ci_fast(&item.title, q)
                    || contains_ci_fast(&item.author, q)
                    || contains_ci_fast(&item.artist, q)
                    || contains_ci_fast(&item.source_name, q)
                    || item.tags.iter().any(|t| contains_ci_fast(t, q))
            }
            Predicate::Tag(q) => item.tags.iter().any(|t| contains_ci_fast(t, q)),
            Predicate::Author(q) => contains_ci_fast(&item.author, q),
            Predicate::Artist(q) => contains_ci_fast(&item.artist, q),
            Predicate::Source(q) => contains_ci_fast(&item.source_name, q),
            Predicate::Status(q) => contains_ci_fast(&item.status, q),
            Predicate::Nsfw(flag) => item.is_nsfw == *flag,
            Predicate::Duplicate(flag) => item.is_duplicate == *flag,
            Predicate::MissingCmp(op, n) => eval_cmp(item.missing_chapters, *op, *n),
            Predicate::UnreadCmp(op, n) => eval_cmp(item.unread_count, *op, *n),
        },
    }
}

/// Evaluates a Boolean AST query (`&&`, `||`, `!`, `(...)`, field filters) combined with
/// Content Preferences (`0=Safe`, `1=Mixed`, `2=Adult18+`) in a single FFI crossing.
pub fn filter_library_boolean_ast(
    items: &[ApexSearchItem],
    query: &str,
    content_pref: i32,
) -> Vec<i64> {
    let toks = tokenize_boolean_query(query);
    let ast = if toks.is_empty() {
        None
    } else {
        let mut p = AstParser { toks: &toks, pos: 0 };
        p.parse_or()
    };

    items
        .iter()
        .filter(|item| {
            let content_ok = match content_pref {
                CONTENT_PREF_SAFE => !item.is_nsfw,
                CONTENT_PREF_ADULT_ONLY => item.is_nsfw,
                _ => true,
            };
            if !content_ok {
                return false;
            }
            match &ast {
                Some(expr) => eval_expr(expr, item),
                None => true,
            }
        })
        .map(|i| i.id)
        .collect()
}

// ============================================================================
// 3. INSIGHTS HEATMAP + YEAR IN REVIEW / READING WRAP
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadingEvent {
    /// Epoch seconds (UTC) when the chapter/session was read.
    pub timestamp_sec: i64,
    pub pages_read: i32,
    pub duration_sec: i32,
    pub genres: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HeatmapDay {
    /// Days since Unix epoch (`timestamp_sec / 86400`).
    pub epoch_day: i64,
    pub chapters: i32,
    pub pages: i32,
    /// Visual intensity bucket 0..=4 (GitHub / Aidoku style).
    pub level: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadingWrapReport {
    pub total_chapters: i32,
    pub total_pages: i32,
    pub total_minutes: i32,
    pub active_days: i32,
    pub current_streak_days: i32,
    pub longest_streak_days: i32,
    pub peak_hour_utc: i32,
    pub peak_weekday: i32,
    pub top_genres: Vec<String>,
    pub heatmap: Vec<HeatmapDay>,
}

pub fn compute_reading_insights(events: &[ReadingEvent], now_epoch_sec: i64) -> ReadingWrapReport {
    let mut day_map: HashMap<i64, (i32, i32)> = HashMap::new();
    let mut hour_hist = [0i32; 24];
    let mut weekday_hist = [0i32; 7];
    let mut genre_counts: HashMap<String, i32> = HashMap::new();

    let mut total_chapters = 0i32;
    let mut total_pages = 0i32;
    let mut total_sec = 0i64;

    for ev in events {
        if ev.timestamp_sec <= 0 {
            continue;
        }
        let day = ev.timestamp_sec.div_euclid(86_400);
        let hour = (ev.timestamp_sec.div_euclid(3_600).rem_euclid(24)) as usize;
        // 1970-01-01 was Thursday (index 3 when Mon=0..Sun=6)
        let weekday = ((day + 3).rem_euclid(7)) as usize;
        let pages = ev.pages_read.max(0);
        let entry = day_map.entry(day).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += pages;
        hour_hist[hour] += 1;
        weekday_hist[weekday] += 1;
        total_chapters += 1;
        total_pages += pages;
        total_sec += ev.duration_sec.max(0) as i64;
        for g in &ev.genres {
            let trimmed = g.trim();
            if !trimmed.is_empty() {
                *genre_counts.entry(trimmed.to_string()).or_insert(0) += 1;
            }
        }
    }

    let mut days: Vec<(i64, i32, i32)> = day_map
        .into_iter()
        .map(|(d, (c, p))| (d, c, p))
        .collect();
    days.sort_unstable_by_key(|d| d.0);

    let max_ch = days.iter().map(|d| d.1).max().unwrap_or(0).max(1);
    let mut longest_streak = 0i32;
    let mut cur_run = 0i32;
    let mut prev_day: Option<i64> = None;

    for &(d, _, _) in &days {
        if prev_day.is_some_and(|pd| d == pd + 1) {
            cur_run += 1;
        } else {
            cur_run = 1;
        }
        longest_streak = longest_streak.max(cur_run);
        prev_day = Some(d);
    }

    let today = now_epoch_sec.div_euclid(86_400);
    let active_set: HashSet<i64> = days.iter().map(|d| d.0).collect();
    let mut current_streak = 0i32;
    let mut cursor = if active_set.contains(&today) {
        today
    } else {
        today - 1
    };
    while active_set.contains(&cursor) {
        current_streak += 1;
        cursor -= 1;
    }

    let peak_hour_utc = hour_hist
        .iter()
        .enumerate()
        .max_by_key(|&(_, v)| v)
        .map(|(i, _)| i as i32)
        .unwrap_or(0);
    let peak_weekday = weekday_hist
        .iter()
        .enumerate()
        .max_by_key(|&(_, v)| v)
        .map(|(i, _)| i as i32)
        .unwrap_or(0);

    let mut genres_sorted: Vec<(String, i32)> = genre_counts.into_iter().collect();
    genres_sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_genres = genres_sorted.into_iter().take(5).map(|(g, _)| g).collect();

    let heatmap = days
        .iter()
        .map(|&(epoch_day, chapters, pages)| {
            let ratio = chapters as f32 / max_ch as f32;
            let level = if chapters <= 0 {
                0
            } else if ratio <= 0.25 {
                1
            } else if ratio <= 0.50 {
                2
            } else if ratio <= 0.75 {
                3
            } else {
                4
            };
            HeatmapDay {
                epoch_day,
                chapters,
                pages,
                level,
            }
        })
        .collect();

    ReadingWrapReport {
        total_chapters,
        total_pages,
        total_minutes: (total_sec / 60) as i32,
        active_days: days.len() as i32,
        current_streak_days: current_streak,
        longest_streak_days: longest_streak,
        peak_hour_utc,
        peak_weekday,
        top_genres,
        heatmap,
    }
}

// ============================================================================
// 4. OCR YOMITAN / JMDICT LOCAL DICTIONARY LOOKUP
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct YomitanEntry {
    pub expression: String,
    pub reading: String,
    pub glossary: String,
}

fn jp_deinflect_candidates(term: &str) -> Vec<String> {
    let mut cands = Vec::with_capacity(8);
    let t = term.trim();
    if t.is_empty() {
        return cands;
    }
    cands.push(t.to_string());
    const RULES: &[(&str, &str)] = &[
        ("ました", "る"),
        ("ません", "る"),
        ("ます", "る"),
        ("ない", "る"),
        ("ている", "る"),
        ("てる", "る"),
        ("て", "る"),
        ("た", "る"),
        ("かった", "い"),
        ("くない", "い"),
        ("く", "い"),
    ];
    for &(suffix, repl) in RULES {
        if let Some(stem) = t.strip_suffix(suffix) {
            if !stem.is_empty() {
                cands.push(format!("{stem}{repl}"));
                cands.push(stem.to_string());
            }
        }
    }
    cands
}

/// Fast local Yomitan/JMdict lookup with Japanese de-inflection and exact/prefix ranking.
pub fn lookup_yomitan_terms(
    query: &str,
    dictionary: &[YomitanEntry],
    max_results: u32,
) -> Vec<YomitanEntry> {
    let limit = (max_results as usize).clamp(1, 50);
    let cands = jp_deinflect_candidates(query);
    if cands.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, usize)> = Vec::new();
    for (idx, e) in dictionary.iter().enumerate() {
        let mut best = 255u8;
        for (ci, cand) in cands.iter().enumerate() {
            if e.expression == *cand || e.reading == *cand {
                best = best.min(if ci == 0 { 0 } else { 1 });
            } else if e.expression.starts_with(cand) || e.reading.starts_with(cand) {
                best = best.min(2);
            }
        }
        if best < 255 {
            scored.push((best, idx));
        }
    }
    scored.sort_by_key(|&(rank, idx)| (rank, dictionary[idx].expression.len()));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, idx)| dictionary[idx].clone())
        .collect()
}

// ============================================================================
// 5. SMART COVER PICKER + 6. DOUBLE-PAGE GUTTER CROPPER
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct CoverCandidate {
    pub width: u32,
    pub height: u32,
    pub sharpness_score: f32,
    pub is_blank_or_solid: bool,
    pub source_priority: i32,
}

/// Picks the best cover index from multiple candidates using resolution, 2:3 aspect fit,
/// sharpness, and blank-cover rejection.
pub fn pick_smart_cover_index(candidates: &[CoverCandidate]) -> i32 {
    let mut best_idx = -1i32;
    let mut best_score = f32::NEG_INFINITY;
    for (i, c) in candidates.iter().enumerate() {
        if c.width == 0 || c.height == 0 || c.is_blank_or_solid {
            continue;
        }
        let area_mp = ((c.width as f32 * c.height as f32) / 1_000_000.0).min(4.0);
        let aspect = c.width as f32 / c.height as f32;
        // Ideal manga tankobon cover aspect ~ 0.68..0.72
        let aspect_fit = (1.0 - (aspect - 0.70).abs() * 2.0).clamp(0.0, 1.0);
        let sharp = c.sharpness_score.clamp(0.0, 100.0) / 100.0;
        let prio = (c.source_priority.clamp(-10, 10) as f32) * 0.05;
        let score = area_mp * 1.4 + aspect_fit * 2.2 + sharp * 1.8 + prio;
        if score > best_score {
            best_score = score;
            best_idx = i as i32;
        }
    }
    best_idx
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct GutterCropBounds {
    pub has_gutter: bool,
    pub left_page_end_x: u32,
    pub right_page_start_x: u32,
}

/// Detects a bright/dark vertical center gutter on a grayscale double-page spread buffer
/// (width x height, 1 byte per pixel) and returns crop bounds that remove the center seam.
pub fn detect_gutter_crop_bounds(luma: &[u8], width: u32, height: u32) -> GutterCropBounds {
    let w = width as usize;
    let h = height as usize;
    if w < 16 || h < 8 || luma.len() < w * h {
        return GutterCropBounds {
            has_gutter: false,
            left_page_end_x: width / 2,
            right_page_start_x: width / 2,
        };
    }
    let mid = w / 2;
    let search_half = (w / 10).max(2);
    let x_min = mid.saturating_sub(search_half);
    let x_max = (mid + search_half).min(w - 1);

    let mut is_seam = vec![false; w];
    for x in x_min..=x_max {
        let mut sum = 0u64;
        let mut sum_sq = 0u64;
        let step = (h / 64).max(1);
        let mut cnt = 0u64;
        let mut y = 0;
        while y < h {
            let v = luma[y * w + x] as u64;
            sum += v;
            sum_sq += v * v;
            cnt += 1;
            y += step;
        }
        let mean = sum as f64 / cnt.max(1) as f64;
        let var = (sum_sq as f64 / cnt.max(1) as f64) - mean * mean;
        // Flat near-white (>235) or near-black (<20) vertical strip
        if var < 45.0 && (mean > 235.0 || mean < 20.0) {
            is_seam[x] = true;
        }
    }

    if !is_seam[mid] {
        return GutterCropBounds {
            has_gutter: false,
            left_page_end_x: mid as u32,
            right_page_start_x: mid as u32,
        };
    }
    let mut l = mid;
    while l > x_min && is_seam[l - 1] {
        l -= 1;
    }
    let mut r = mid;
    while r + 1 <= x_max && is_seam[r + 1] {
        r += 1;
    }
    GutterCropBounds {
        has_gutter: (r - l + 1) >= 2,
        left_page_end_x: l as u32,
        right_page_start_x: (r + 1).min(w) as u32,
    }
}

// ============================================================================
// 7. WEBVIEW AD BLOCKER + HEADER REDACTOR + FINGERPRINT SPOOFER JS
// ============================================================================

const AD_HOST_SUFFIXES: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "exoclick.com",
    "juicyads.com",
    "trafficjunky.net",
    "taboola.com",
    "outbrain.com",
    "mgid.com",
    "adsterra.com",
    "adnxs.com",
    "criteo.com",
    "scorecardresearch.com",
    "mc.yandex.ru",
    "histats.com",
    "a-ads.com",
];

fn extract_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host_port = rest.split(&['/', '?', '#'][..]).next()?;
    let host = host_port.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// Fast O(1) WebView ad/tracker URL blocker for `shouldInterceptRequest`.
pub fn should_block_webview_url(url: &str, custom_blocked_hosts: &[String]) -> bool {
    let Some(host_raw) = extract_host(url) else {
        return false;
    };
    let host = host_raw.to_ascii_lowercase();
    let matches_suffix = |suffix: &str| {
        host == suffix
            || (host.len() > suffix.len()
                && host.ends_with(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.')
    };
    if AD_HOST_SUFFIXES.iter().any(|&s| matches_suffix(s)) {
        return true;
    }
    custom_blocked_hosts
        .iter()
        .any(|c| matches_suffix(&c.to_ascii_lowercase()))
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HttpHeaderPair {
    pub name: String,
    pub value: String,
}

/// Redacts sensitive HTTP headers (Authorization, Cookie, Set-Cookie, API keys, tokens)
/// before writing network logs or diagnostic bug reports.
pub fn redact_http_headers(headers: &[HttpHeaderPair]) -> Vec<HttpHeaderPair> {
    headers
        .iter()
        .map(|h| {
            let low = h.name.to_ascii_lowercase();
            let sensitive = low == "authorization"
                || low == "proxy-authorization"
                || low == "cookie"
                || low == "set-cookie"
                || low.contains("token")
                || low.contains("api-key")
                || low.contains("apikey")
                || low.contains("secret");
            HttpHeaderPair {
                name: h.name.clone(),
                value: if sensitive {
                    "[REDACTED]".to_string()
                } else {
                    h.value.clone()
                },
            }
        })
        .collect()
}

/// Generates a lightweight, deterministic per-session WebView fingerprint spoofing script.
pub fn build_fingerprint_spoof_js(session_seed: u64) -> String {
    let cores = 4 + (session_seed % 5) as u32;
    let mem = [4, 6, 8][(session_seed as usize) % 3];
    let noise = ((session_seed % 7) as i32) - 3;
    format!(
        "(function(){{try{{\
        Object.defineProperty(navigator,'webdriver',{{get:()=>false}});\
        Object.defineProperty(navigator,'hardwareConcurrency',{{get:()=>{cores}}});\
        Object.defineProperty(navigator,'deviceMemory',{{get:()=>{mem}}});\
        const orig=HTMLCanvasElement.prototype.toDataURL;\
        HTMLCanvasElement.prototype.toDataURL=function(){{\
        try{{const ctx=this.getContext('2d');if(ctx){{ctx.fillStyle='rgba(0,0,0,0.001)';ctx.fillRect({noise},0,1,1);}}}}catch(e){{}}\
        return orig.apply(this,arguments);}};\
        }}catch(e){{}}}})();"
    )
}

// ============================================================================
// 8. MISSING CHAPTER ANALYZER + LIBRARY REPAIR & ONE-TAP DUPLICATE MERGE PLANNER
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MissingChapterSummary {
    pub missing_count: i32,
    pub missing_numbers: Vec<i32>,
}

/// Detects missing integer chapter numbers between the lowest and highest chapter
/// (ignores negative/unnumbered chapters and handles `.5` extras cleanly).
pub fn analyze_missing_chapters(chapter_numbers: &[f32]) -> MissingChapterSummary {
    let mut ints: Vec<i32> = chapter_numbers
        .iter()
        .filter(|&&n| n.is_finite() && n >= 1.0)
        .map(|&n| n.floor() as i32)
        .collect();
    if ints.len() < 2 {
        return MissingChapterSummary {
            missing_count: 0,
            missing_numbers: Vec::new(),
        };
    }
    ints.sort_unstable();
    ints.dedup();
    let mut missing = Vec::new();
    for pair in ints.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b > a + 1 {
            // Cap per-gap enumeration to avoid giant vectors on corrupt chapter numbers (e.g., 999999)
            let span = (b - a - 1).min(200);
            for k in 1..=span {
                missing.push(a + k);
            }
        }
    }
    MissingChapterSummary {
        missing_count: missing.len() as i32,
        missing_numbers: missing,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LibraryRepairCandidate {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub read_chapters: i32,
    pub tracker_count: i32,
    pub missing_chapters: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DuplicateMergePlan {
    pub primary_id: i64,
    pub merge_ids: Vec<i64>,
    pub normalized_title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LibraryRepairReport {
    pub broken_url_ids: Vec<i64>,
    pub missing_chapter_manga_ids: Vec<i64>,
    pub duplicate_merge_plans: Vec<DuplicateMergePlan>,
}

fn normalize_title_key(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Scans the entire library in O(n) to find broken entries, missing chapters,
/// and ready-to-execute One-Tap Duplicate Merge plans (picking the highest-progress entry as primary).
pub fn plan_library_repair(entries: &[LibraryRepairCandidate]) -> LibraryRepairReport {
    let mut broken_url_ids = Vec::new();
    let mut missing_chapter_manga_ids = Vec::new();
    let mut groups: HashMap<String, Vec<&LibraryRepairCandidate>> = HashMap::new();

    for e in entries {
        if e.url.trim().is_empty() {
            broken_url_ids.push(e.id);
        }
        if e.missing_chapters > 0 {
            missing_chapter_manga_ids.push(e.id);
        }
        let key = normalize_title_key(&e.title);
        if !key.is_empty() {
            groups.entry(key).or_default().push(e);
        }
    }

    let mut duplicate_merge_plans = Vec::new();
    for (norm, mut members) in groups {
        if members.len() > 1 {
            members.sort_by(|a, b| {
                b.read_chapters
                    .cmp(&a.read_chapters)
                    .then_with(|| b.tracker_count.cmp(&a.tracker_count))
                    .then_with(|| a.id.cmp(&b.id))
            });
            let primary_id = members[0].id;
            let merge_ids = members[1..].iter().map(|m| m.id).collect();
            duplicate_merge_plans.push(DuplicateMergePlan {
                primary_id,
                merge_ids,
                normalized_title: norm,
            });
        }
    }
    duplicate_merge_plans.sort_by_key(|p| p.primary_id);

    LibraryRepairReport {
        broken_url_ids,
        missing_chapter_manga_ids,
        duplicate_merge_plans,
    }
}

// ============================================================================
// 9. OPDS 1.2 ATOM XML CATALOG PARSER (ZERO DEPENDENCY)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpdsEntry {
    pub title: String,
    pub author: String,
    pub summary: String,
    pub cover_url: String,
    pub download_url: String,
}

fn extract_xml_tag(block: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    if let Some(s) = block.find(&open) {
        let after_open = &block[s + open.len()..];
        if let Some(gt) = after_open.find('>') {
            let content = &after_open[gt + 1..];
            if let Some(e) = content.find(&close) {
                return content[..e]
                    .replace("&amp;", "&")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .trim()
                    .to_string();
            }
        }
    }
    String::new()
}

fn extract_attr(tag_str: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag_str.find(&needle)? + needle.len();
    let end = tag_str[start..].find('"')?;
    Some(tag_str[start..start + end].replace("&amp;", "&"))
}

/// Parses an OPDS 1.2 Atom XML feed into structured book/manga entries.
pub fn parse_opds_catalog(xml: &str) -> Vec<OpdsEntry> {
    let mut entries = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<entry") {
        let after = &rest[start..];
        let Some(end) = after.find("</entry>") else {
            break;
        };
        let block = &after[..end];
        let title = extract_xml_tag(block, "title");
        let author = extract_xml_tag(&extract_xml_tag(block, "author"), "name");
        let summary = extract_xml_tag(block, "summary");

        let mut cover_url = String::new();
        let mut download_url = String::new();
        let mut lrest = block;
        while let Some(ls) = lrest.find("<link") {
            let lafter = &lrest[ls..];
            let Some(le) = lafter.find('>') else { break };
            let ltag = &lafter[..le];
            let rel = extract_attr(ltag, "rel").unwrap_or_default();
            let href = extract_attr(ltag, "href").unwrap_or_default();
            if !href.is_empty() {
                if rel.contains("image") && cover_url.is_empty() {
                    cover_url = href.clone();
                } else if rel.contains("acquisition") && download_url.is_empty() {
                    download_url = href.clone();
                }
            }
            lrest = &lafter[le + 1..];
        }

        if !title.is_empty() {
            entries.push(OpdsEntry {
                title,
                author,
                summary,
                cover_url,
                download_url,
            });
        }
        rest = &after[end + 8..];
    }
    entries
}

// ============================================================================
// 10. NOVEL / EPUB TTS SENTENCE CHUNKER & STREAMING BACKUP CHUNKER
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TtsChunk {
    pub text: String,
    pub char_start: i32,
    pub estimated_ms: i32,
}

/// Splits novel/EPUB text into natural Android TTS chunks (bounded by `max_chars`)
/// with character offsets and speech duration estimates.
pub fn chunk_novel_for_tts(text: &str, max_chars: u32, words_per_minute: u32) -> Vec<TtsChunk> {
    let max_len = (max_chars as usize).clamp(40, 1000);
    let wpm = (words_per_minute as usize).clamp(80, 400);
    let mut chunks = Vec::new();
    let mut start_idx = 0usize;
    let mut current = String::new();

    for (idx, ch) in text.char_indices() {
        if current.is_empty() {
            start_idx = idx;
        }
        current.push(ch);
        let at_sentence_end = matches!(ch, '.' | '!' | '?' | '。' | '！' | '？' | '\n');
        if (at_sentence_end && current.len() >= max_len / 2) || current.len() >= max_len {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                let words = trimmed.split_whitespace().count().max(1);
                let est_ms = ((words * 60_000) / wpm).max(400) as i32;
                chunks.push(TtsChunk {
                    text: trimmed.to_string(),
                    char_start: start_idx as i32,
                    estimated_ms: est_ms,
                });
            }
            current.clear();
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        let words = trimmed.split_whitespace().count().max(1);
        let est_ms = ((words * 60_000) / wpm).max(400) as i32;
        chunks.push(TtsChunk {
            text: trimmed.to_string(),
            char_start: start_idx as i32,
            estimated_ms: est_ms,
        });
    }
    chunks
}

/// Splits a large backup payload into bounded streaming chunks (with BLAKE3 per-chunk digest)
/// so Android backup/restore never allocates a giant contiguous heap buffer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StreamingBackupChunk {
    pub index: u32,
    pub total_chunks: u32,
    pub blake3_hex: String,
    pub data: Vec<u8>,
}

pub fn split_backup_streaming_chunks(payload: &[u8], chunk_size: u32) -> Vec<StreamingBackupChunk> {
    let sz = (chunk_size as usize).clamp(4 * 1024, 2 * 1024 * 1024);
    if payload.is_empty() {
        return Vec::new();
    }
    let total = payload.len().div_ceil(sz) as u32;
    payload
        .chunks(sz)
        .enumerate()
        .map(|(i, slice)| {
            let digest = blake3::hash(slice).to_hex().to_string();
            StreamingBackupChunk {
                index: i as u32,
                total_chunks: total,
                blake3_hex: digest,
                data: slice.to_vec(),
            }
        })
        .collect()
}

/// Reassembles and verifies BLAKE3 integrity of streaming backup chunks.
pub fn reassemble_backup_streaming_chunks(chunks: &[StreamingBackupChunk]) -> Option<Vec<u8>> {
    if chunks.is_empty() {
        return Some(Vec::new());
    }
    let expected_total = chunks[0].total_chunks as usize;
    if expected_total != chunks.len() {
        return None;
    }
    let mut ordered: Vec<&StreamingBackupChunk> = chunks.iter().collect();
    ordered.sort_by_key(|c| c.index);
    let total_bytes: usize = ordered.iter().map(|c| c.data.len()).sum();
    let mut out = Vec::with_capacity(total_bytes);
    for (expected_idx, ch) in ordered.into_iter().enumerate() {
        if ch.index as usize != expected_idx {
            return None;
        }
        let actual_hex = blake3::hash(&ch.data).to_hex().to_string();
        if actual_hex != ch.blake3_hex {
            return None;
        }
        out.extend_from_slice(&ch.data);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boolean_ast_and_content_preferences_work() {
        let items = vec![
            ApexSearchItem {
                id: 1,
                title: "Solo Leveling".into(),
                author: "Chugong".into(),
                artist: "Dubu".into(),
                source_name: "Asura".into(),
                status: "completed".into(),
                tags: vec!["Action".into(), "Fantasy".into()],
                unread_count: 0,
                missing_chapters: 0,
                is_nsfw: false,
                is_duplicate: false,
            },
            ApexSearchItem {
                id: 2,
                title: "Isekai Harem".into(),
                author: "Anon".into(),
                artist: "Anon".into(),
                source_name: "MangaDex".into(),
                status: "ongoing".into(),
                tags: vec!["Isekai".into(), "Action".into()],
                unread_count: 12,
                missing_chapters: 2,
                is_nsfw: true,
                is_duplicate: true,
            },
            ApexSearchItem {
                id: 3,
                title: "Frieren".into(),
                author: "Kanehito".into(),
                artist: "Tsukasa".into(),
                source_name: "MangaDex".into(),
                status: "ongoing".into(),
                tags: vec!["Fantasy".into(), "Slice of Life".into()],
                unread_count: 5,
                missing_chapters: 1,
                is_nsfw: false,
                is_duplicate: false,
            },
        ];

        assert_eq!(
            filter_library_boolean_ast(&items, "(action || fantasy) && !isekai", CONTENT_PREF_MIXED),
            vec![1, 3]
        );
        assert_eq!(
            filter_library_boolean_ast(&items, "missing:>0 && unread:>=5", CONTENT_PREF_SAFE),
            vec![3]
        );
        assert_eq!(
            filter_library_boolean_ast(&items, "dup:true", CONTENT_PREF_ADULT_ONLY),
            vec![2]
        );
        assert_eq!(
            filter_library_boolean_ast(&items, "\"slice of life\"", CONTENT_PREF_SAFE),
            vec![3]
        );
    }

    #[test]
    fn reading_insights_heatmap_and_streaks_accurate() {
        let day0 = 20_000 * 86_400 + 3600 * 21; // 21:00 UTC
        let events = vec![
            ReadingEvent {
                timestamp_sec: day0 - 2 * 86_400,
                pages_read: 20,
                duration_sec: 300,
                genres: vec!["Action".into(), "Fantasy".into()],
            },
            ReadingEvent {
                timestamp_sec: day0 - 86_400,
                pages_read: 35,
                duration_sec: 600,
                genres: vec!["Action".into()],
            },
            ReadingEvent {
                timestamp_sec: day0,
                pages_read: 40,
                duration_sec: 900,
                genres: vec!["Action".into()],
            },
        ];
        let rep = compute_reading_insights(&events, day0);
        assert_eq!(rep.total_chapters, 3);
        assert_eq!(rep.total_pages, 95);
        assert_eq!(rep.total_minutes, 30);
        assert_eq!(rep.current_streak_days, 3);
        assert_eq!(rep.longest_streak_days, 3);
        assert_eq!(rep.peak_hour_utc, 21);
        assert_eq!(rep.top_genres[0], "Action");
        assert_eq!(rep.heatmap.len(), 3);
    }

    #[test]
    fn yomitan_deinflection_finds_dictionary_root() {
        let dict = vec![
            YomitanEntry {
                expression: "食べる".into(),
                reading: "たべる".into(),
                glossary: "to eat".into(),
            },
            YomitanEntry {
                expression: "高い".into(),
                reading: "たかい".into(),
                glossary: "tall; expensive".into(),
            },
        ];
        let hits = lookup_yomitan_terms("食べました", &dict, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].expression, "食べる");
        let hits2 = lookup_yomitan_terms("高かった", &dict, 5);
        assert_eq!(hits2[0].expression, "高い");
    }

    #[test]
    fn smart_cover_and_gutter_crop_work() {
        let covers = vec![
            CoverCandidate { width: 200, height: 300, sharpness_score: 20.0, is_blank_or_solid: false, source_priority: 0 },
            CoverCandidate { width: 1400, height: 2000, sharpness_score: 88.0, is_blank_or_solid: false, source_priority: 1 },
            CoverCandidate { width: 2000, height: 2000, sharpness_score: 99.0, is_blank_or_solid: true, source_priority: 5 },
        ];
        assert_eq!(pick_smart_cover_index(&covers), 1);

        // 40x16 spread with a 6px white gutter at x=17..=22
        let mut luma = vec![100u8; 40 * 16];
        for y in 0..16 {
            for x in 0..40 {
                luma[y * 40 + x] = if (17..=22).contains(&x) { 250 } else if (x + y) % 2 == 0 { 40 } else { 180 };
            }
        }
        let g = detect_gutter_crop_bounds(&luma, 40, 16);
        assert!(g.has_gutter);
        assert_eq!(g.left_page_end_x, 17);
        assert_eq!(g.right_page_start_x, 23);
    }

    #[test]
    fn adblock_redactor_and_fingerprint_spoof_work() {
        assert!(should_block_webview_url("https://pagead2.googlesyndication.com/pagead/js", &[]));
        assert!(!should_block_webview_url("https://api.mangadex.org/manga", &[]));
        assert!(should_block_webview_url("https://ads.custom.test/banner", &["custom.test".into()]));

        let redacted = redact_http_headers(&[
            HttpHeaderPair { name: "Authorization".into(), value: "Bearer secret123".into() },
            HttpHeaderPair { name: "User-Agent".into(), value: "Komikku".into() },
            HttpHeaderPair { name: "Cookie".into(), value: "cf_clearance=xyz".into() },
        ]);
        assert_eq!(redacted[0].value, "[REDACTED]");
        assert_eq!(redacted[1].value, "Komikku");
        assert_eq!(redacted[2].value, "[REDACTED]");

        let js = build_fingerprint_spoof_js(42);
        assert!(js.contains("webdriver") && js.contains("hardwareConcurrency"));
    }

    #[test]
    fn missing_chapters_and_library_repair_work() {
        let m = analyze_missing_chapters(&[1.0, 2.0, 2.5, 4.0, 6.0]);
        assert_eq!(m.missing_numbers, vec![3, 5]);

        let rep = plan_library_repair(&[
            LibraryRepairCandidate { id: 10, title: "One Piece".into(), url: "/m/1".into(), read_chapters: 100, tracker_count: 1, missing_chapters: 0 },
            LibraryRepairCandidate { id: 20, title: "one-piece!".into(), url: "/m/2".into(), read_chapters: 1050, tracker_count: 2, missing_chapters: 1 },
            LibraryRepairCandidate { id: 30, title: "Broken".into(), url: "".into(), read_chapters: 0, tracker_count: 0, missing_chapters: 0 },
        ]);
        assert_eq!(rep.broken_url_ids, vec![30]);
        assert_eq!(rep.missing_chapter_manga_ids, vec![20]);
        assert_eq!(rep.duplicate_merge_plans.len(), 1);
        assert_eq!(rep.duplicate_merge_plans[0].primary_id, 20);
        assert_eq!(rep.duplicate_merge_plans[0].merge_ids, vec![10]);
    }

    #[test]
    fn opds_tts_and_streaming_backup_work() {
        let xml = r#"<feed><entry><title>Dune</title><author><name>Frank Herbert</name></author><summary>Sci-Fi</summary><link rel="http://opds-spec.org/image" href="https://ex/c.jpg"/><link rel="http://opds-spec.org/acquisition" href="https://ex/dune.epub"/></entry></feed>"#;
        let books = parse_opds_catalog(xml);
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].title, "Dune");
        assert_eq!(books[0].download_url, "https://ex/dune.epub");

        let chunks = chunk_novel_for_tts("Bab satu dimulai di malam hujan. Angin berhembus kencang di kota tua.", 45, 180);
        assert!(chunks.len() >= 2);

        let payload = vec![0x5Au8; 10_000];
        let parts = split_backup_streaming_chunks(&payload, 4096);
        assert_eq!(parts.len(), 3);
        let restored = reassemble_backup_streaming_chunks(&parts).unwrap();
        assert_eq!(restored, payload);
    }
}
