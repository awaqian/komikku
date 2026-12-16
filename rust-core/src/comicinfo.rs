// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Pure-Rust `ComicInfo.xml` v2.0 + Tachiyomi/Mihon/SY parser, serializer, and
//! `SManga` metadata merger.
//!
//! Mirrors `tachiyomi.core.metadata.comicinfo.ComicInfo` and
//! `ComicInfoPublishingStatus` without XML reflection or DOM allocations.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// SManga status constants matching `eu.kanade.tachiyomi.source.model.SManga`.
pub const SMANGA_UNKNOWN: i32 = 0;
pub const SMANGA_ONGOING: i32 = 1;
pub const SMANGA_COMPLETED: i32 = 2;
pub const SMANGA_LICENSED: i32 = 3;
pub const SMANGA_PUBLISHING_FINISHED: i32 = 4;
pub const SMANGA_CANCELLED: i32 = 5;
pub const SMANGA_ON_HIATUS: i32 = 6;

/// Parsed representation of `ComicInfo.xml` (v2.0 + Tachiyomi/Mihon/SY tags).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ComicInfoData {
    pub title: Option<String>,
    pub series: Option<String>,
    pub number: Option<String>,
    pub summary: Option<String>,
    pub writer: Option<String>,
    pub penciller: Option<String>,
    pub inker: Option<String>,
    pub colorist: Option<String>,
    pub letterer: Option<String>,
    pub cover_artist: Option<String>,
    pub translator: Option<String>,
    pub genre: Option<String>,
    pub tags: Option<String>,
    pub web: Option<String>,
    pub publishing_status: Option<String>,
    pub categories: Option<String>,
    pub source: Option<String>,
    pub padding: Option<String>,
}

/// Flattened manga metadata derived from `ComicInfoData`, matching
/// `SManga.copyFromComicInfo(comicInfo)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ComicInfoMangaPatch {
    pub title: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genre: Option<String>,
    pub status: i32,
}

/// Maps `SManga.status` integer to `ComicInfoPublishingStatus.comicInfoValue`.
pub fn status_to_comicinfo_value(status: i64) -> &'static str {
    match status {
        1 => "Ongoing",
        2 => "Completed",
        3 => "Licensed",
        4 => "Publishing finished",
        5 => "Cancelled",
        6 => "On hiatus",
        _ => "Unknown",
    }
}

/// Maps `ComicInfoPublishingStatus.comicInfoValue` string to `SManga.status`.
pub fn comicinfo_value_to_status(value: Option<&str>) -> i32 {
    match value {
        Some("Ongoing") => SMANGA_ONGOING,
        Some("Completed") => SMANGA_COMPLETED,
        Some("Licensed") => SMANGA_LICENSED,
        Some("Publishing finished") => SMANGA_PUBLISHING_FINISHED,
        Some("Cancelled") => SMANGA_CANCELLED,
        Some("On hiatus") => SMANGA_ON_HIATUS,
        _ => SMANGA_UNKNOWN,
    }
}

/// Parses a `ComicInfo.xml` document in a single linear byte scan.
///
/// Handles XML declarations, comments (`<!-- ... -->`), CDATA sections,
/// namespace prefixes (`ty:PublishingStatusTachiyomi`, `mh:SourceMihon`,
/// `tysy:PaddingTachiyomiSY`, etc.), self-closing tags, and standard + numeric
/// XML character entities.
pub fn parse_comicinfo_xml(xml: &str) -> ComicInfoData {
    let mut out = ComicInfoData::default();
    let bytes = xml.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // Seek next '<'
        let Some(rel_lt) = memchr_byte(&bytes[i..], b'<') else {
            break;
        };
        i += rel_lt;

        // Skip XML declaration / processing instruction `<?...?>`
        if i + 1 < len && bytes[i + 1] == b'?' {
            if let Some(end) = find_bytes(&bytes[i + 2..], b"?>") {
                i = i + 2 + end + 2;
                continue;
            } else {
                break;
            }
        }
        // Skip comments `<!--...-->`
        if bytes[i..].starts_with(b"<!--") {
            if let Some(end) = find_bytes(&bytes[i + 4..], b"-->") {
                i = i + 4 + end + 3;
                continue;
            } else {
                break;
            }
        }
        // Skip DOCTYPE / CDATA at top level
        if i + 1 < len && bytes[i + 1] == b'!' {
            if let Some(end) = memchr_byte(&bytes[i + 2..], b'>') {
                i = i + 2 + end + 1;
                continue;
            } else {
                break;
            }
        }
        // Skip closing tags `</...>`
        if i + 1 < len && bytes[i + 1] == b'/' {
            if let Some(end) = memchr_byte(&bytes[i + 2..], b'>') {
                i = i + 2 + end + 1;
                continue;
            } else {
                break;
            }
        }

        // Opening tag `<Name ...>`
        let tag_start = i + 1;
        let Some(rel_gt) = memchr_byte(&bytes[tag_start..], b'>') else {
            break;
        };
        let tag_end = tag_start + rel_gt;
        let self_closing = tag_end > tag_start && bytes[tag_end - 1] == b'/';

        // Extract raw tag name up to whitespace or '/'
        let mut name_end = tag_start;
        while name_end < tag_end
            && !bytes[name_end].is_ascii_whitespace()
            && bytes[name_end] != b'/'
        {
            name_end += 1;
        }
        let full_name = &xml[tag_start..name_end];
        let local_name = match full_name.rsplit_once(':') {
            Some((_, local)) => local,
            None => full_name,
        };

        i = tag_end + 1;
        if self_closing {
            assign_field(&mut out, local_name, String::new());
            continue;
        }

        // Only collect text for leaf ComicInfo fields we care about
        if !is_tracked_field(local_name) {
            continue;
        }

        let content_start = i;
        let mut value = String::new();
        let mut found_close = false;

        while i < len {
            if bytes[i..].starts_with(b"<![CDATA[") {
                let cdata_start = i + 9;
                if let Some(end) = find_bytes(&bytes[cdata_start..], b"]]>") {
                    value.push_str(&xml[cdata_start..cdata_start + end]);
                    i = cdata_start + end + 3;
                    continue;
                } else {
                    value.push_str(&xml[cdata_start..]);
                    i = len;
                    break;
                }
            }
            if bytes[i] == b'<' && i + 1 < len && bytes[i + 1] == b'/' {
                let close_start = i + 2;
                if let Some(rel_close_gt) = memchr_byte(&bytes[close_start..], b'>') {
                    let close_raw = xml[close_start..close_start + rel_close_gt].trim();
                    let close_local = match close_raw.rsplit_once(':') {
                        Some((_, local)) => local,
                        None => close_raw,
                    };
                    if close_local == local_name {
                        if value.is_empty() {
                            decode_xml_entities_into(&xml[content_start..i], &mut value);
                        }
                        i = close_start + rel_close_gt + 1;
                        found_close = true;
                        break;
                    }
                }
            }
            let Some(next_lt) = memchr_byte(&bytes[i..], b'<') else {
                decode_xml_entities_into(&xml[i..], &mut value);
                i = len;
                break;
            };
            if next_lt > 0 {
                decode_xml_entities_into(&xml[i..i + next_lt], &mut value);
                i += next_lt;
            } else {
                // Unexpected '<' inside text
                value.push('<');
                i += 1;
            }
        }

        if found_close {
            assign_field(&mut out, local_name, value);
        }
    }

    out
}

/// Batch form of [`parse_comicinfo_xml`]: parses an entire folder scan in a
/// single UniFFI call.
pub fn parse_comicinfo_batch(xmls: &[String]) -> Vec<ComicInfoData> {
    xmls.iter().map(|x| parse_comicinfo_xml(x)).collect()
}

/// Derives `SManga` field updates from [`ComicInfoData`], matching Kotlin's
/// `SManga.copyFromComicInfo(comicInfo)` semantics verbatim.
pub fn comicinfo_to_manga_patch(info: &ComicInfoData) -> ComicInfoMangaPatch {
    let mut genre_seen: HashSet<&str> = HashSet::new();
    let mut genres: Vec<&str> = Vec::new();
    for raw in [&info.genre, &info.tags, &info.categories]
        .into_iter()
        .flatten()
    {
        if genre_seen.insert(raw.as_str()) {
            genres.push(raw.trim());
        }
    }
    let genre = if genres.is_empty() {
        None
    } else {
        let joined = genres.join(", ");
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
    };

    let mut artist_seen: HashSet<&str> = HashSet::new();
    let mut artists: Vec<&str> = Vec::new();
    for raw in [
        &info.penciller,
        &info.inker,
        &info.colorist,
        &info.letterer,
        &info.cover_artist,
    ]
    .into_iter()
    .flatten()
    {
        for part in raw.split(", ") {
            if artist_seen.insert(part) {
                artists.push(part.trim());
            }
        }
    }
    let artist = if artists.is_empty() {
        None
    } else {
        let joined = artists.join(", ");
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
    };

    ComicInfoMangaPatch {
        title: info.series.clone(),
        author: info.writer.clone(),
        artist,
        description: info.summary.clone(),
        genre,
        status: comicinfo_value_to_status(info.publishing_status.as_deref()),
    }
}

/// Batch parse + patch extraction in one call for local library scans.
pub fn parse_comicinfo_patches_batch(xmls: &[String]) -> Vec<ComicInfoMangaPatch> {
    xmls.iter()
        .map(|x| comicinfo_to_manga_patch(&parse_comicinfo_xml(x)))
        .collect()
}

/// Serializes [`ComicInfoData`] to standard `ComicInfo.xml` v2.0 with
/// Tachiyomi/Mihon/SY namespace declarations.
pub fn serialize_comicinfo_xml(info: &ComicInfoData) -> String {
    let mut out = String::with_capacity(512);
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str(
        "<ComicInfo xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n",
    );

    write_tag(&mut out, "Title", info.title.as_deref());
    write_tag(&mut out, "Series", info.series.as_deref());
    write_tag(&mut out, "Number", info.number.as_deref());
    write_tag(&mut out, "Summary", info.summary.as_deref());
    write_tag(&mut out, "Writer", info.writer.as_deref());
    write_tag(&mut out, "Penciller", info.penciller.as_deref());
    write_tag(&mut out, "Inker", info.inker.as_deref());
    write_tag(&mut out, "Colorist", info.colorist.as_deref());
    write_tag(&mut out, "Letterer", info.letterer.as_deref());
    write_tag(&mut out, "CoverArtist", info.cover_artist.as_deref());
    write_tag(&mut out, "Translator", info.translator.as_deref());
    write_tag(&mut out, "Genre", info.genre.as_deref());
    write_tag(&mut out, "Tags", info.tags.as_deref());
    write_tag(&mut out, "Web", info.web.as_deref());
    write_ns_tag(
        &mut out,
        "ty:PublishingStatusTachiyomi",
        "xmlns:ty=\"http://www.w3.org/2001/XMLSchema\"",
        info.publishing_status.as_deref(),
    );
    write_ns_tag(
        &mut out,
        "ty:Categories",
        "xmlns:ty=\"http://www.w3.org/2001/XMLSchema\"",
        info.categories.as_deref(),
    );
    write_ns_tag(
        &mut out,
        "mh:SourceMihon",
        "xmlns:mh=\"http://www.w3.org/2001/XMLSchema\"",
        info.source.as_deref(),
    );
    write_ns_tag(
        &mut out,
        "tysy:PaddingTachiyomiSY",
        "xmlns:tysy=\"http://www.w3.org/2001/XMLSchema\"",
        info.padding.as_deref(),
    );

    out.push_str("</ComicInfo>\n");
    out
}

fn write_tag(out: &mut String, tag: &str, value: Option<&str>) {
    if let Some(val) = value {
        out.push_str("  <");
        out.push_str(tag);
        out.push('>');
        encode_xml_entities_into(val, out);
        out.push_str("</");
        out.push_str(tag);
        out.push_str(">\n");
    }
}

fn write_ns_tag(out: &mut String, tag: &str, ns: &str, value: Option<&str>) {
    if let Some(val) = value {
        out.push_str("  <");
        out.push_str(tag);
        out.push(' ');
        out.push_str(ns);
        out.push('>');
        encode_xml_entities_into(val, out);
        out.push_str("</");
        out.push_str(tag);
        out.push_str(">\n");
    }
}

fn is_tracked_field(local: &str) -> bool {
    matches!(
        local,
        "Title"
            | "Series"
            | "Number"
            | "Summary"
            | "Writer"
            | "Penciller"
            | "Inker"
            | "Colorist"
            | "Letterer"
            | "CoverArtist"
            | "Translator"
            | "Genre"
            | "Tags"
            | "Web"
            | "PublishingStatusTachiyomi"
            | "Categories"
            | "SourceMihon"
            | "PaddingTachiyomiSY"
    )
}

fn assign_field(out: &mut ComicInfoData, local: &str, value: String) {
    match local {
        "Title" => out.title = Some(value),
        "Series" => out.series = Some(value),
        "Number" => out.number = Some(value),
        "Summary" => out.summary = Some(value),
        "Writer" => out.writer = Some(value),
        "Penciller" => out.penciller = Some(value),
        "Inker" => out.inker = Some(value),
        "Colorist" => out.colorist = Some(value),
        "Letterer" => out.letterer = Some(value),
        "CoverArtist" => out.cover_artist = Some(value),
        "Translator" => out.translator = Some(value),
        "Genre" => out.genre = Some(value),
        "Tags" => out.tags = Some(value),
        "Web" => out.web = Some(value),
        "PublishingStatusTachiyomi" => out.publishing_status = Some(value),
        "Categories" => out.categories = Some(value),
        "SourceMihon" => out.source = Some(value),
        "PaddingTachiyomiSY" => out.padding = Some(value),
        _ => {}
    }
}

#[inline]
fn memchr_byte(haystack: &[u8], needle: u8) -> Option<usize> {
    haystack.iter().position(|&b| b == needle)
}

#[inline]
fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn decode_xml_entities_into(input: &str, out: &mut String) {
    if !input.as_bytes().contains(&b'&') {
        out.push_str(input);
        return;
    }
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut last = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi) = memchr_byte(&bytes[i + 1..], b';') {
                let entity = &input[i + 1..i + 1 + semi];
                if let Some(decoded) = decode_entity(entity) {
                    out.push_str(&input[last..i]);
                    out.push(decoded);
                    i = i + 1 + semi + 1;
                    last = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push_str(&input[last..]);
}

fn decode_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
        }
        _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
        _ => None,
    }
}

fn encode_xml_entities_into(input: &str, out: &mut String) {
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <!-- generated -->
  <Title>Chapter 1: Romance Dawn</Title>
  <Series>One Piece &amp; Friends</Series>
  <Number>1.0</Number>
  <Summary><![CDATA[A pirate's <great> journey!]]></Summary>
  <Writer>Eiichiro Oda</Writer>
  <Penciller>Eiichiro Oda, Assistant A</Penciller>
  <Inker>Assistant A, Assistant B</Inker>
  <Genre>Action, Adventure</Genre>
  <Tags>Shonen</Tags>
  <ty:PublishingStatusTachiyomi xmlns:ty="http://www.w3.org/2001/XMLSchema">Ongoing</ty:PublishingStatusTachiyomi>
  <ty:Categories xmlns:ty="http://www.w3.org/2001/XMLSchema">Favorites</ty:Categories>
  <mh:SourceMihon xmlns:mh="http://www.w3.org/2001/XMLSchema">MangaDex</mh:SourceMihon>
</ComicInfo>"#;

    #[test]
    fn parses_comicinfo_with_entities_cdata_and_namespaces() {
        let parsed = parse_comicinfo_xml(SAMPLE_XML);
        assert_eq!(parsed.title.as_deref(), Some("Chapter 1: Romance Dawn"));
        assert_eq!(parsed.series.as_deref(), Some("One Piece & Friends"));
        assert_eq!(parsed.number.as_deref(), Some("1.0"));
        assert_eq!(
            parsed.summary.as_deref(),
            Some("A pirate's <great> journey!")
        );
        assert_eq!(parsed.writer.as_deref(), Some("Eiichiro Oda"));
        assert_eq!(parsed.publishing_status.as_deref(), Some("Ongoing"));
        assert_eq!(parsed.categories.as_deref(), Some("Favorites"));
        assert_eq!(parsed.source.as_deref(), Some("MangaDex"));
    }

    #[test]
    fn patch_matches_kotlin_copy_from_comic_info() {
        let parsed = parse_comicinfo_xml(SAMPLE_XML);
        let patch = comicinfo_to_manga_patch(&parsed);
        assert_eq!(patch.title.as_deref(), Some("One Piece & Friends"));
        assert_eq!(patch.author.as_deref(), Some("Eiichiro Oda"));
        assert_eq!(
            patch.artist.as_deref(),
            Some("Eiichiro Oda, Assistant A, Assistant B")
        );
        assert_eq!(
            patch.genre.as_deref(),
            Some("Action, Adventure, Shonen, Favorites")
        );
        assert_eq!(patch.status, SMANGA_ONGOING);
    }

    #[test]
    fn round_trips_serialize_and_parse() {
        let original = parse_comicinfo_xml(SAMPLE_XML);
        let xml = serialize_comicinfo_xml(&original);
        let reparsed = parse_comicinfo_xml(&xml);
        assert_eq!(original, reparsed);
    }

    #[test]
    fn status_round_trip() {
        for code in 0..=6 {
            let label = status_to_comicinfo_value(code);
            assert_eq!(comicinfo_value_to_status(Some(label)), code as i32);
        }
        assert_eq!(comicinfo_value_to_status(None), SMANGA_UNKNOWN);
        assert_eq!(comicinfo_value_to_status(Some("Other")), SMANGA_UNKNOWN);
    }
}
