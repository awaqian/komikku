// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! KMK --> export/import sector: protobuf wire codec for the library
//! backup (`Backup` model, kotlinx-serialization ProtoBuf, gzip-wrapped
//! on disk by the backup sector).
//!
//! Cross-compatibility contract with the Kotlin side, both directions:
//! * Kotlin -> Rust: bytes produced by kotlinx ProtoBuf parse here and
//!   re-encode byte-identically (canonical minimal varints, field order
//!   and unknown fields preserved), so a Kotlin backup can be inspected,
//!   validated and rewritten by Rust without loss.
//! * Rust -> Kotlin: [`build_backup`] emits exactly the field numbers
//!   and wire types of the Kotlin `@ProtoNumber` schema, so kotlinx
//!   ProtoBuf decodes a Rust-built backup as a normal `Backup`.
//!
//! The parser is schema-light on purpose: unknown fields (future SY/KMK
//! additions) survive a roundtrip instead of being dropped.

/// One raw protobuf field, order preserved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtoField {
    pub number: u32,
    pub value: ProtoValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtoValue {
    Varint(u64),
    Fixed64(u64),
    Bytes(Vec<u8>),
    Fixed32(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtoError(pub String);

fn read_varint(data: &[u8], pos: &mut usize) -> Result<u64, ProtoError> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    loop {
        let byte = *data
            .get(*pos)
            .ok_or_else(|| ProtoError("truncated varint".into()))?;
        *pos += 1;
        if shift == 63 && byte > 1 {
            return Err(ProtoError("varint overflow".into()));
        }
        result |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 70 {
            return Err(ProtoError("varint too long".into()));
        }
    }
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// Parse a whole protobuf message into ordered fields.
pub fn parse_message(data: &[u8]) -> Result<Vec<ProtoField>, ProtoError> {
    let mut fields = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let tag = read_varint(data, &mut pos)?;
        let number = (tag >> 3) as u32;
        if number == 0 {
            return Err(ProtoError("field number 0".into()));
        }
        let value = match tag & 0x7 {
            0 => ProtoValue::Varint(read_varint(data, &mut pos)?),
            1 => {
                let end = pos + 8;
                let slice = data
                    .get(pos..end)
                    .ok_or_else(|| ProtoError("truncated fixed64".into()))?;
                pos = end;
                ProtoValue::Fixed64(u64::from_le_bytes(slice.try_into().unwrap()))
            }
            2 => {
                let len = read_varint(data, &mut pos)? as usize;
                let end = pos
                    .checked_add(len)
                    .ok_or_else(|| ProtoError("length overflow".into()))?;
                let slice = data
                    .get(pos..end)
                    .ok_or_else(|| ProtoError("truncated length-delimited".into()))?;
                pos = end;
                ProtoValue::Bytes(slice.to_vec())
            }
            5 => {
                let end = pos + 4;
                let slice = data
                    .get(pos..end)
                    .ok_or_else(|| ProtoError("truncated fixed32".into()))?;
                pos = end;
                ProtoValue::Fixed32(u32::from_le_bytes(slice.try_into().unwrap()))
            }
            other => return Err(ProtoError(format!("unsupported wire type {other}"))),
        };
        fields.push(ProtoField { number, value });
    }
    Ok(fields)
}

/// Canonical re-encode: minimal varints, original field order.
pub fn encode_message(fields: &[ProtoField]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in fields {
        let wire = match &field.value {
            ProtoValue::Varint(_) => 0,
            ProtoValue::Fixed64(_) => 1,
            ProtoValue::Bytes(_) => 2,
            ProtoValue::Fixed32(_) => 5,
        };
        write_varint(&mut out, ((field.number as u64) << 3) | wire);
        match &field.value {
            ProtoValue::Varint(v) => write_varint(&mut out, *v),
            ProtoValue::Fixed64(v) => out.extend_from_slice(&v.to_le_bytes()),
            ProtoValue::Bytes(b) => {
                write_varint(&mut out, b.len() as u64);
                out.extend_from_slice(b);
            }
            ProtoValue::Fixed32(v) => out.extend_from_slice(&v.to_le_bytes()),
        }
    }
    out
}

fn bytes_field(number: u32, bytes: &[u8]) -> ProtoField {
    ProtoField {
        number,
        value: ProtoValue::Bytes(bytes.to_vec()),
    }
}
fn string_field(number: u32, s: &str) -> ProtoField {
    bytes_field(number, s.as_bytes())
}
fn varint_field(number: u32, v: u64) -> ProtoField {
    ProtoField {
        number,
        value: ProtoValue::Varint(v),
    }
}

/// Minimal manga record for building a backup in Rust. Field numbers
/// mirror `BackupManga`/`BackupChapter`/`BackupCategory` exactly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportChapter {
    pub url: String,
    pub name: String,
    pub read: bool,
    pub bookmark: bool,
    pub last_page_read: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportManga {
    pub source: i64,
    pub url: String,
    pub title: String,
    pub favorite: bool,
    pub categories: Vec<i64>,
    pub chapters: Vec<ExportChapter>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportCategory {
    pub name: String,
    pub order: i64,
    pub id: i64,
    pub hidden: bool,
}

/// Build a `Backup` protobuf payload (pre-gzip) byte-compatible with
/// kotlinx ProtoBuf decoding on the Kotlin side.
pub fn build_backup(manga: &[ExportManga], categories: &[ExportCategory]) -> Vec<u8> {
    let mut top = Vec::new();
    for m in manga {
        let mut f = vec![
            varint_field(1, m.source as u64),
            string_field(2, &m.url),
            string_field(3, &m.title),
        ];
        for ch in &m.chapters {
            let chapter = vec![
                string_field(1, &ch.url),
                string_field(2, &ch.name),
                varint_field(4, ch.read as u64),
                varint_field(5, ch.bookmark as u64),
                varint_field(6, ch.last_page_read as u64),
            ];
            f.push(bytes_field(16, &encode_message(&chapter)));
        }
        for cat in &m.categories {
            f.push(varint_field(17, *cat as u64));
        }
        f.push(varint_field(100, m.favorite as u64));
        top.push(bytes_field(1, &encode_message(&f)));
    }
    for c in categories {
        let f = vec![
            string_field(1, &c.name),
            varint_field(2, c.order as u64),
            varint_field(3, c.id as u64),
            varint_field(900, c.hidden as u64),
        ];
        top.push(bytes_field(2, &encode_message(&f)));
    }
    encode_message(&top)
}

/// Typed summary of one backup payload, for import preview/validation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackupSummary {
    pub manga_count: u32,
    pub category_count: u32,
    pub source_count: u32,
    pub preference_count: u32,
    pub source_preference_count: u32,
    pub extension_store_count: u32,
    pub saved_search_count: u32,
    pub feed_count: u32,
    pub chapter_count: u32,
    pub unknown_field_count: u32,
    pub manga_titles: Vec<String>,
    pub error: String,
}

pub fn summarize_backup(raw: &[u8]) -> BackupSummary {
    let mut summary = BackupSummary::default();
    let fields = match parse_message(raw) {
        Ok(f) => f,
        Err(e) => {
            summary.error = e.0;
            return summary;
        }
    };
    for field in &fields {
        match field.number {
            1 => {
                summary.manga_count += 1;
                if let ProtoValue::Bytes(inner) = &field.value {
                    match parse_message(inner) {
                        Ok(manga) => {
                            for mf in &manga {
                                match (mf.number, &mf.value) {
                                    (3, ProtoValue::Bytes(t)) => summary
                                        .manga_titles
                                        .push(String::from_utf8_lossy(t).into_owned()),
                                    (16, ProtoValue::Bytes(_)) => {
                                        summary.chapter_count += 1
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Err(e) => summary.error = format!("manga: {}", e.0),
                    }
                }
            }
            2 => summary.category_count += 1,
            101 => summary.source_count += 1,
            104 => summary.preference_count += 1,
            105 => summary.source_preference_count += 1,
            106 => summary.extension_store_count += 1,
            600 => summary.saved_search_count += 1,
            610 => summary.feed_count += 1,
            _ => summary.unknown_field_count += 1,
        }
    }
    summary
}

/// Batch: summarize many backups in one call, per-item error isolation.
pub fn summarize_backup_batch(payloads: &[Vec<u8>]) -> Vec<BackupSummary> {
    payloads.iter().map(|p| summarize_backup(p)).collect()
}

/// Batch: parse + canonical re-encode many backups. Empty vec + error
/// string per failed item; successes are byte-identical to canonical
/// Kotlin output.
pub fn reencode_backup_batch(payloads: &[Vec<u8>]) -> Vec<(Vec<u8>, String)> {
    payloads
        .iter()
        .map(|p| match parse_message(p) {
            Ok(fields) => (encode_message(&fields), String::new()),
            Err(e) => (Vec::new(), e.0),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample() -> (Vec<ExportManga>, Vec<ExportCategory>) {
        (
            vec![ExportManga {
                source: 42,
                url: "/manga/one".into(),
                title: "One".into(),
                favorite: true,
                categories: vec![1, 2],
                chapters: vec![ExportChapter {
                    url: "/c/1".into(),
                    name: "Chapter 1".into(),
                    read: true,
                    bookmark: false,
                    last_page_read: 12,
                }],
            }],
            vec![ExportCategory {
                name: "Reading".into(),
                order: 0,
                id: 1,
                hidden: false,
            }],
        )
    }

    #[test]
    fn rust_built_backup_summarizes() {
        let (manga, cats) = sample();
        let raw = build_backup(&manga, &cats);
        let s = summarize_backup(&raw);
        assert_eq!(s.error, "");
        assert_eq!(s.manga_count, 1);
        assert_eq!(s.category_count, 1);
        assert_eq!(s.chapter_count, 1);
        assert_eq!(s.manga_titles, vec!["One".to_string()]);
    }

    #[test]
    fn kotlin_style_bytes_roundtrip_identical() {
        // Hand-built exactly as kotlinx ProtoBuf emits: Backup field 1
        // (manga) containing source=7 (field1 varint), url (field2),
        // title (field3), favorite=true (field100 varint).
        let manga = encode_message(&[
            varint_field(1, 7),
            string_field(2, "/m"),
            string_field(3, "T"),
            varint_field(100, 1),
        ]);
        let raw = encode_message(&[bytes_field(1, &manga)]);
        let (out, err) = &reencode_backup_batch(std::slice::from_ref(&raw))[0];
        assert_eq!(err, "");
        assert_eq!(out, &raw);
        assert_eq!(summarize_backup(&raw).manga_titles, vec!["T".to_string()]);
    }

    #[test]
    fn unknown_fields_preserved() {
        let raw = encode_message(&[varint_field(999, 5), string_field(1234, "future")]);
        let (out, _) = &reencode_backup_batch(std::slice::from_ref(&raw))[0];
        assert_eq!(out, &raw);
        assert_eq!(summarize_backup(&raw).unknown_field_count, 2);
    }

    #[test]
    fn truncated_input_errors_not_panics() {
        assert_ne!(summarize_backup(&[0x0a, 0x05, 0x01]).error, "");
        assert_ne!(summarize_backup(&[0x00]).error, "");
    }

    fn field_strategy() -> impl Strategy<Value = ProtoField> {
        (1u32..2000, prop_oneof![
            any::<u64>().prop_map(ProtoValue::Varint),
            any::<u64>().prop_map(ProtoValue::Fixed64),
            prop::collection::vec(any::<u8>(), 0..32).prop_map(ProtoValue::Bytes),
            any::<u32>().prop_map(ProtoValue::Fixed32),
        ])
            .prop_map(|(number, value)| ProtoField { number, value })
    }

    proptest! {
        #[test]
        fn prop_wire_roundtrip(fields in prop::collection::vec(field_strategy(), 0..24)) {
            let raw = encode_message(&fields);
            prop_assert_eq!(parse_message(&raw).unwrap(), fields);
            let (out, err) = &reencode_backup_batch(std::slice::from_ref(&raw))[0];
            prop_assert_eq!(err, "");
            prop_assert_eq!(out, &raw);
        }

        #[test]
        fn prop_batch_equals_per_item(payloads in prop::collection::vec(
            prop::collection::vec(any::<u8>(), 0..64), 0..8)) {
            let batch = summarize_backup_batch(&payloads);
            let per_item: Vec<_> = payloads.iter().map(|p| summarize_backup(p)).collect();
            prop_assert_eq!(batch, per_item);
        }

        #[test]
        fn prop_build_then_summarize(
            titles in prop::collection::vec("[a-zA-Z0-9 ]{0,20}", 0..6),
            cats in prop::collection::vec("[a-z]{1,10}", 0..4),
        ) {
            let manga: Vec<_> = titles.iter().enumerate().map(|(i, t)| ExportManga {
                source: i as i64, url: format!("/m/{i}"), title: t.clone(),
                favorite: true, categories: vec![], chapters: vec![],
            }).collect();
            let categories: Vec<_> = cats.iter().enumerate().map(|(i, n)| ExportCategory {
                name: n.clone(), order: i as i64, id: i as i64, hidden: false,
            }).collect();
            let s = summarize_backup(&build_backup(&manga, &categories));
            prop_assert_eq!(s.error, "");
            prop_assert_eq!(s.manga_count as usize, titles.len());
            prop_assert_eq!(s.category_count as usize, cats.len());
            prop_assert_eq!(s.manga_titles, titles);
        }
    }
}
// KMK <--
