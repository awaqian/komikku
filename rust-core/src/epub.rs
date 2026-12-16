// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Pure-Rust EPUB container, OPF metadata, ISO-8601 date, and page-image
//! extractor.
//!
//! Replaces Kotlin's Jsoup + `SimpleDateFormat` EPUB metadata & spine parsing
//! (`EpubReader.kt` and `EpubReaderExtensions.kt`) using the `zip` crate
//! already linked into `komikku_rust_core`.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::comicinfo::decode_xml_entities_into;

/// Metadata extracted from an EPUB's OPF package document, mirroring
/// `EpubReader.fillMetadata(manga, chapter)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct EpubMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    /// Scanlator resolved with Kotlin parity: `publisher` if present, else `creator`.
    pub scanlator: Option<String>,
    /// Raw date string (`dc:date` or `meta[property=dcterms:modified]`).
    pub date_raw: Option<String>,
    /// Parsed UTC epoch milliseconds (`None` if missing or unparseable).
    pub date_upload_ms: Option<i64>,
    /// Ordered image entry paths inside the EPUB archive (relative to archive root).
    pub image_paths: Vec<String>,
}

/// Parses EPUB metadata and ordered image entry paths directly from raw EPUB
/// ZIP bytes without Jsoup or JVM `SimpleDateFormat`.
pub fn parse_epub_bytes(epub_bytes: &[u8]) -> Result<EpubMetadata, String> {
    let cursor = Cursor::new(epub_bytes);
    let mut archive = ZipArchive::new(cursor).map_err(|e| format!("invalid epub zip: {e}"))?;

    // 1. Read META-INF/container.xml to locate OPF rootfile path
    let container_xml = read_zip_text(&mut archive, "META-INF/container.xml")
        .ok_or_else(|| "META-INF/container.xml not found".to_string())?;
    let opf_path = extract_rootfile_full_path(&container_xml)
        .ok_or_else(|| "rootfile full-path not found in container.xml".to_string())?;

    // 2. Read OPF XML
    let opf_xml = read_zip_text(&mut archive, &opf_path)
        .ok_or_else(|| format!("OPF package not found: {opf_path}"))?;

    let opf_dir = match opf_path.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/"),
        None => String::new(),
    };

    let mut meta = parse_opf_metadata(&opf_xml);

    // 3. Extract ordered image paths from manifest + spine
    let manifest = parse_opf_manifest(&opf_xml);
    let spine_ids = parse_opf_spine(&opf_xml);
    let mut image_paths = Vec::new();

    for idref in &spine_ids {
        if let Some((href, media_type)) = manifest.get(idref) {
            let full_href = resolve_rel_path(&opf_dir, href);
            if media_type.starts_with("image/") {
                image_paths.push(full_href);
            } else if media_type.contains("html") || media_type.contains("xml") {
                if let Some(xhtml) = read_zip_text(&mut archive, &full_href) {
                    let page_dir = match full_href.rsplit_once('/') {
                        Some((dir, _)) => format!("{dir}/"),
                        None => String::new(),
                    };
                    for img_src in extract_img_srcs(&xhtml) {
                        image_paths.push(resolve_rel_path(&page_dir, &img_src));
                    }
                }
            }
        }
    }

    // Fallback: if spine yielded no images, collect image items from manifest in order
    if image_paths.is_empty() {
        for (href, media_type) in manifest.values() {
            if media_type.starts_with("image/") {
                image_paths.push(resolve_rel_path(&opf_dir, href));
            }
        }
        image_paths.sort();
    }

    meta.image_paths = image_paths;
    Ok(meta)
}

/// Extracts `full-path="..."` from `META-INF/container.xml`.
pub fn extract_rootfile_full_path(container_xml: &str) -> Option<String> {
    let mut search = container_xml;
    while let Some(idx) = search.find("<rootfile") {
        let after = &search[idx + 9..];
        if matches!(after.as_bytes().first(), Some(b' ' | b'\t' | b'\r' | b'\n' | b'>')) {
            let end = after.find('>')?;
            return extract_attr(&after[..end], "full-path");
        }
        search = after;
    }
    None
}

/// Parses OPF XML metadata tags (`dc:title`, `dc:creator`, `dc:publisher`,
/// `dc:description`, `dc:date`, `meta[property=dcterms:modified]`).
pub fn parse_opf_metadata(opf_xml: &str) -> EpubMetadata {
    let title = extract_first_tag_text(opf_xml, "dc:title");
    let author = extract_first_tag_text(opf_xml, "dc:creator");
    let publisher = extract_first_tag_text(opf_xml, "dc:publisher");
    let description = extract_first_tag_text(opf_xml, "dc:description");
    let scanlator = publisher.clone().or_else(|| author.clone());

    let date_raw = extract_first_tag_text(opf_xml, "dc:date")
        .or_else(|| extract_dcterms_modified(opf_xml));
    let date_upload_ms = date_raw.as_deref().and_then(parse_iso8601_epoch_ms);

    EpubMetadata {
        title,
        author,
        publisher,
        description,
        scanlator,
        date_raw,
        date_upload_ms,
        image_paths: Vec::new(),
    }
}

/// Parses ISO-8601 timestamps (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SSZ`,
/// `YYYY-MM-DDTHH:MM:SS+09:00`, `YYYY-MM-DDTHH:MM:SS+0900`) into UTC epoch
/// milliseconds without regex or `SimpleDateFormat`.
pub fn parse_iso8601_epoch_ms(input: &str) -> Option<i64> {
    let s = input.trim();
    if s.len() < 10 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let mut hour: i64 = 0;
    let mut min: i64 = 0;
    let mut sec: i64 = 0;
    let mut tz_offset_secs: i64 = 0;

    if s.len() >= 19 && (b[10] == b'T' || b[10] == b't' || b[10] == b' ') {
        if b[13] != b':' || b[16] != b':' {
            return None;
        }
        hour = s[11..13].parse().ok()?;
        min = s[14..16].parse().ok()?;
        sec = s[17..19].parse().ok()?;
        if !(0..=23).contains(&hour) || !(0..=59).contains(&min) || !(0..=60).contains(&sec) {
            return None;
        }
        let mut tz_start = 19;
        // Skip optional fractional seconds `.123`
        if tz_start < s.len() && b[tz_start] == b'.' {
            tz_start += 1;
            while tz_start < s.len() && b[tz_start].is_ascii_digit() {
                tz_start += 1;
            }
        }
        if tz_start < s.len() {
            let tz = &s[tz_start..];
            if tz == "Z" || tz == "z" {
                tz_offset_secs = 0;
            } else if tz.starts_with('+') || tz.starts_with('-') {
                let sign = if tz.starts_with('-') { -1i64 } else { 1i64 };
                let digits = &tz[1..];
                let (tzh, tzm): (i64, i64) = if digits.len() == 5 && digits.as_bytes()[2] == b':' {
                    (digits[0..2].parse().ok()?, digits[3..5].parse().ok()?)
                } else if digits.len() == 4 {
                    (digits[0..2].parse().ok()?, digits[2..4].parse().ok()?)
                } else {
                    return None;
                };
                tz_offset_secs = sign * (tzh * 3600 + tzm * 60);
            }
        }
    }

    let days = days_from_civil(year, month, day);
    let total_secs = days * 86_400 + hour * 3600 + min * 60 + sec - tz_offset_secs;
    Some(total_secs * 1000)
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn read_zip_text(archive: &mut ZipArchive<Cursor<&[u8]>>, path: &str) -> Option<String> {
    let mut file = archive.by_name(path).ok()?;
    let mut buf = String::new();
    file.read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn extract_first_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut search = xml;
    while let Some(pos) = search.find(&open_prefix) {
        let after = &search[pos + open_prefix.len()..];
        let next = after.as_bytes().first().copied();
        if matches!(next, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            let gt = after.find('>')?;
            let content = &after[gt + 1..];
            let end = content.find(&close_tag)?;
            let mut decoded = String::new();
            decode_xml_entities_into(content[..end].trim(), &mut decoded);
            return Some(decoded);
        }
        search = after;
    }
    None
}

fn extract_dcterms_modified(xml: &str) -> Option<String> {
    let mut search = xml;
    while let Some(pos) = search.find("<meta") {
        let rest = &search[pos..];
        let gt = rest.find('>')?;
        let open_tag = &rest[..gt];
        if extract_attr(open_tag, "property").as_deref() == Some("dcterms:modified") {
            let content = &rest[gt + 1..];
            let end = content.find("</meta>")?;
            let mut decoded = String::new();
            decode_xml_entities_into(content[..end].trim(), &mut decoded);
            return Some(decoded);
        }
        search = &rest[gt + 1..];
    }
    None
}

fn parse_opf_manifest(xml: &str) -> HashMap<String, (String, String)> {
    let mut map = HashMap::new();
    let mut search = xml;
    while let Some(pos) = search.find("<item") {
        let rest = &search[pos + 5..];
        let next = rest.as_bytes().first().copied();
        if matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n')) {
            if let Some(gt) = rest.find('>') {
                let tag = &rest[..gt];
                if let (Some(id), Some(href)) =
                    (extract_attr(tag, "id"), extract_attr(tag, "href"))
                {
                    let media_type = extract_attr(tag, "media-type").unwrap_or_default();
                    map.insert(id, (href, media_type));
                }
                search = &rest[gt + 1..];
                continue;
            }
        }
        search = rest;
    }
    map
}

fn parse_opf_spine(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut search = xml;
    while let Some(pos) = search.find("<itemref") {
        let rest = &search[pos + 8..];
        if let Some(gt) = rest.find('>') {
            if let Some(idref) = extract_attr(&rest[..gt], "idref") {
                out.push(idref);
            }
            search = &rest[gt + 1..];
        } else {
            break;
        }
    }
    out
}

fn extract_img_srcs(xhtml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut search = xhtml;
    while let Some(pos) = search.find("<img") {
        let rest = &search[pos + 4..];
        if let Some(gt) = rest.find('>') {
            if let Some(src) = extract_attr(&rest[..gt], "src") {
                out.push(src);
            }
            search = &rest[gt + 1..];
        } else {
            break;
        }
    }
    // Also support SVG `<image xlink:href="..." />` or `<image href="..." />`
    let mut search = xhtml;
    while let Some(pos) = search.find("<image") {
        let rest = &search[pos + 6..];
        if let Some(gt) = rest.find('>') {
            let tag = &rest[..gt];
            if let Some(src) = extract_attr(tag, "xlink:href").or_else(|| extract_attr(tag, "href"))
            {
                out.push(src);
            }
            search = &rest[gt + 1..];
        } else {
            break;
        }
    }
    out
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let attr_bytes = attr.as_bytes();
    let mut i = 0;
    while i + attr_bytes.len() < bytes.len() {
        if bytes[i..].starts_with(attr_bytes)
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            let mut j = i + attr_bytes.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let quote = bytes[j];
                    let start = j + 1;
                    if let Some(end) = bytes[start..].iter().position(|&b| b == quote) {
                        let mut decoded = String::new();
                        decode_xml_entities_into(&tag[start..start + end], &mut decoded);
                        return Some(decoded);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn resolve_rel_path(base_dir: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in base_dir.split('/').chain(rel.split('/')) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn build_sample_epub() -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            zw.start_file("META-INF/container.xml", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#,
            )
            .unwrap();

            zw.start_file("OEBPS/content.opf", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Volume 1 &amp; Prologue</dc:title>
    <dc:creator>Kentaro Miura</dc:creator>
    <dc:publisher>Dark Horse</dc:publisher>
    <dc:description>Black Swordsman arc.</dc:description>
    <meta property="dcterms:modified">2024-03-15T10:30:00Z</meta>
  </metadata>
  <manifest>
    <item id="p1" href="text/page1.xhtml" media-type="application/xhtml+xml"/>
    <item id="img1" href="images/001.jpg" media-type="image/jpeg"/>
  </manifest>
  <spine>
    <itemref idref="p1"/>
  </spine>
</package>"#,
            )
            .unwrap();

            zw.start_file("OEBPS/text/page1.xhtml", opts).unwrap();
            zw.write_all(br#"<html><body><img src="../images/001.jpg"/></body></html>"#)
                .unwrap();

            zw.start_file("OEBPS/images/001.jpg", opts).unwrap();
            zw.write_all(&[0xFF, 0xD8, 0xFF, 0xD9]).unwrap();
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn parses_epub_metadata_and_resolved_images() {
        let epub = build_sample_epub();
        let meta = parse_epub_bytes(&epub).unwrap();
        assert_eq!(meta.title.as_deref(), Some("Volume 1 & Prologue"));
        assert_eq!(meta.author.as_deref(), Some("Kentaro Miura"));
        assert_eq!(meta.publisher.as_deref(), Some("Dark Horse"));
        assert_eq!(meta.scanlator.as_deref(), Some("Dark Horse"));
        assert_eq!(meta.description.as_deref(), Some("Black Swordsman arc."));
        assert_eq!(meta.date_upload_ms, Some(1_710_498_600_000));
        assert_eq!(meta.image_paths, vec!["OEBPS/images/001.jpg"]);
    }

    #[test]
    fn parses_iso8601_variants() {
        assert_eq!(parse_iso8601_epoch_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso8601_epoch_ms("1970-01-01T09:00:00+0900"),
            Some(0)
        );
        assert_eq!(
            parse_iso8601_epoch_ms("1970-01-01T09:00:00+09:00"),
            Some(0)
        );
        assert_eq!(parse_iso8601_epoch_ms("bad-date"), None);
    }
}
