//! Fast deterministic BLAKE3 hashing for page bytes, normalized text, and translation cache keys.

pub fn hash_page_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Computes a deterministic BLAKE3 hex digest for whitespace-trimmed text.
pub fn hash_text_normalized(text: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"komikku-txt-v1\0");
    for (idx, token) in text.split_whitespace().enumerate() {
        if idx > 0 {
            hasher.update(b" ");
        }
        hasher.update(token.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

pub fn translation_cache_key(
    page_hash: &str,
    target_lang: &str,
    model_id: &str,
    prompt_version: u32,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"komikku-tr-v1\0");
    hasher.update(page_hash.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b"\0");
    hasher.update(target_lang.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b"\0");
    hasher.update(model_id.trim().as_bytes());
    hasher.update(b"\0");
    hasher.update(&prompt_version.to_le_bytes());
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_page_bytes_is_deterministic_and_sensitive() {
        let a = hash_page_bytes(b"manga-page-001");
        let b = hash_page_bytes(b"manga-page-001");
        let c = hash_page_bytes(b"manga-page-002");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn hash_page_bytes_handles_empty_and_large_payloads() {
        let empty = hash_page_bytes(b"");
        assert_eq!(empty.len(), 64);

        let large_a = vec![0xABu8; 256 * 1024];
        let mut large_b = large_a.clone();
        large_b[200_000] ^= 0x01;

        assert_eq!(hash_page_bytes(&large_a), hash_page_bytes(&large_a));
        assert_ne!(hash_page_bytes(&large_a), hash_page_bytes(&large_b));
        assert_ne!(empty, hash_page_bytes(&large_a));
    }

    #[test]
    fn cache_key_normalizes_lang_hash_and_whitespace() {
        let p = hash_page_bytes(b"sample");
        let k1 = translation_cache_key(&p, "ID", "gpt-4o-mini", 1);
        let k2 = translation_cache_key(
            &format!("  {}  ", p.to_ascii_uppercase()),
            " id ",
            " gpt-4o-mini ",
            1,
        );
        let k3 = translation_cache_key(&p, "en", "gpt-4o-mini", 1);
        let k4 = translation_cache_key(&p, "id", "deepseek-chat", 1);
        let k5 = translation_cache_key(&p, "id", "gpt-4o-mini", 2);

        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
        assert_ne!(k1, k5);
    }

    #[test]
    fn cache_key_prevents_delimiter_collision() {
        let k1 = translation_cache_key("ab", "c", "m", 1);
        let k2 = translation_cache_key("a", "bc", "m", 1);
        assert_ne!(k1, k2);

        let k_zero = translation_cache_key("abc", "id", "m", 0);
        let k_max = translation_cache_key("abc", "id", "m", u32::MAX);
        assert_ne!(k_zero, k_max);
    }

    #[test]
    fn hash_text_normalized_collapses_whitespace() {
        let a = hash_text_normalized("  Halo   dunia \n manga! ");
        let b = hash_text_normalized("Halo dunia manga!");
        let c = hash_text_normalized("Halo dunia komik!");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }
}
