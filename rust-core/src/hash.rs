/// Fast deterministic BLAKE3 hashing for page bytes and translation cache keys.

pub fn hash_page_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn translation_cache_key(
    page_hash: &str,
    target_lang: &str,
    model_id: &str,
    prompt_version: u32,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"komikku-tr-v1\0");
    hasher.update(page_hash.trim().as_bytes());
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
    fn cache_key_normalizes_lang_and_varies_with_inputs() {
        let p = hash_page_bytes(b"sample");
        let k1 = translation_cache_key(&p, "ID", "gpt-4o-mini", 1);
        let k2 = translation_cache_key(&p, "id", "gpt-4o-mini", 1);
        let k3 = translation_cache_key(&p, "en", "gpt-4o-mini", 1);
        let k4 = translation_cache_key(&p, "id", "deepseek-chat", 1);
        let k5 = translation_cache_key(&p, "id", "gpt-4o-mini", 2);

        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
        assert_ne!(k1, k5);
    }
}
