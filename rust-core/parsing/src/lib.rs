uniffi::setup_scaffolding!();
const LIMIT: usize = 256 * 1024;
#[derive(Debug, PartialEq, thiserror::Error, uniffi::Error)]
pub enum MetadataError {
    #[error("metadata exceeds 256 KiB")]
    TooLarge,
    #[error("invalid UTF-8")]
    InvalidEncoding,
    #[error("expected a JSON object")]
    ExpectedObject,
    #[error("invalid manga JSON at {line}:{column}")]
    InvalidJson { line: u64, column: u64 },
}
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize, uniffi::Record)]
pub struct MangaDetails {
    pub title: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genre: Option<Vec<String>>,
    pub status: Option<i32>,
}
#[uniffi::export]
pub fn parse_manga_details(input: Vec<u8>) -> Result<MangaDetails, MetadataError> {
    if input.len() > LIMIT {
        return Err(MetadataError::TooLarge);
    }
    // Serde also accepts positional arrays for structs. Legacy files must be objects.
    let text = std::str::from_utf8(&input).map_err(|_| MetadataError::InvalidEncoding)?;
    if !text
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return Err(MetadataError::ExpectedObject);
    }
    serde_json::from_str(text).map_err(|e| MetadataError::InvalidJson {
        line: e.line() as u64,
        column: e.column() as u64,
    })
}
#[cfg(test)]
mod tests;
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct ComicFields {
    pub genre: Option<String>,
    pub status: i32,
}
/// ComicInfo.kt: distinct before trim. Keep empty fields in the join.
#[uniffi::export]
pub fn normalize_comic(
    genre: Option<String>,
    tags: Option<String>,
    categories: Option<String>,
    status: Option<String>,
) -> ComicFields {
    let mut fields = Vec::new();
    for field in [genre, tags, categories].into_iter().flatten() {
        if !fields.contains(&field) {
            fields.push(field);
        }
    }
    let joined = fields
        .iter()
        .map(|s| {
            s.trim_matches(|c: char| {
                (c.is_whitespace() && c != '\u{85}') || ('\u{1c}'..='\u{1f}').contains(&c)
            })
        })
        .collect::<Vec<_>>()
        .join(", ");
    let status = match status.as_deref() {
        Some("Ongoing") => 1,
        Some("Completed") => 2,
        Some("Licensed") => 3,
        Some("Publishing finished") => 4,
        Some("Cancelled") => 5,
        Some("On hiatus") => 6,
        _ => 0,
    };
    ComicFields {
        genre: (!joined.is_empty()).then_some(joined),
        status,
    }
}
