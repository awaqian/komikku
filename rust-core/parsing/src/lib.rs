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
