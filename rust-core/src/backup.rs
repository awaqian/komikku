//! Backup containers for opaque Kotlin protobuf bytes. Legacy files are raw or
//! gzip. The optional KMBK v2 envelope authenticates its header and encrypts
//! the supplied bytes directly. Only open_sealed requires authentication.
//! BLAKE3 checks require a separately trusted digest.

use std::io::{Read, Write};

/// First two bytes of any gzip stream, as peeked by `BackupDecoder`.
pub const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Magic prefix of the sealed (encrypted) envelope.
pub const SEALED_MAGIC: [u8; 4] = *b"KMBK";

/// Envelope version written by [`seal_backup`]. Version 1 is the implicit
/// "plain gzip protobuf" format that has no header at all.
pub const SEALED_VERSION: u8 = 2;

/// KDF identifier stored in the header: Argon2id with explicit cost parameters.
#[cfg(feature = "backup-codec")]
const KDF_ARGON2ID: u8 = 1;

#[cfg(feature = "backup-codec")]
const SALT_LEN: usize = 16;
#[cfg(feature = "backup-codec")]
const NONCE_LEN: usize = 12;
#[cfg(feature = "backup-codec")]
const KEY_LEN: usize = 32;
/// magic + version + kdf + m_cost + t_cost + p_cost + salt_len + salt + nonce
#[cfg(feature = "backup-codec")]
const HEADER_LEN: usize = 4 + 1 + 1 + 4 + 4 + 4 + 1 + SALT_LEN + NONCE_LEN;

/// Upper bound on a decompressed backup. A restore that wants more than this is
/// a zip bomb, not a library export; the limit is enforced before allocating.
pub const MAX_BACKUP_BYTES: usize = 512 * 1024 * 1024;

/// Detected on-disk shape of a backup blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupFormat {
    /// Zero-length file.
    Empty,
    /// Gzip-wrapped protobuf — what `BackupCreator` writes today.
    Gzip,
    /// Uncompressed protobuf, the pre-gzip fallback `BackupDecoder` still accepts.
    Protobuf,
    /// Sealed envelope written by [`seal_backup`].
    Sealed,
    /// One of the JSON signatures the Kotlin decoder rejects explicitly.
    Json,
    /// Nothing recognizable.
    Unknown,
}

impl BackupFormat {
    /// Stable code for the JNI surface: keep in sync with `KomikkuRustNative`.
    pub fn code(self) -> i32 {
        match self {
            BackupFormat::Empty => 0,
            BackupFormat::Protobuf => 1,
            BackupFormat::Gzip => 2,
            BackupFormat::Sealed => 3,
            BackupFormat::Json => 4,
            BackupFormat::Unknown => 5,
        }
    }
}

/// Failure modes. Every variant maps to a distinct code so the Kotlin side can
/// pick the right `MR.strings` message without parsing text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupError {
    /// Input was empty.
    Empty,
    /// gzip container or protobuf body is malformed / truncated.
    Corrupt,
    /// Decompressed size would exceed [`MAX_BACKUP_BYTES`].
    TooLarge,
    /// File is the old JSON backup that this app never supported.
    JsonFormat,
    /// Sealed envelope with an unknown version byte.
    UnsupportedVersion(u8),
    /// Envelope header is malformed.
    BadHeader,
    /// Wrong password, or ciphertext/header tampering (GCM cannot tell them apart).
    Crypto,
    /// A sealed file was opened without a password.
    PasswordRequired,
    /// Randomness source failed.
    Rng,
    /// Argon2 rejected the cost parameters.
    Kdf,
}

impl BackupError {
    pub fn code(self) -> i32 {
        match self {
            BackupError::Empty => 10,
            BackupError::Corrupt => 11,
            BackupError::TooLarge => 12,
            BackupError::JsonFormat => 13,
            BackupError::UnsupportedVersion(_) => 14,
            BackupError::BadHeader => 15,
            BackupError::Crypto => 16,
            BackupError::PasswordRequired => 17,
            BackupError::Rng => 18,
            BackupError::Kdf => 19,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            BackupError::Empty => "backup blob is empty",
            BackupError::Corrupt => "backup container is corrupt or truncated",
            BackupError::TooLarge => "backup exceeds the maximum decompressed size",
            BackupError::JsonFormat => "json backups are not supported",
            BackupError::UnsupportedVersion(_) => "unsupported backup container version",
            BackupError::BadHeader => "malformed backup container header",
            BackupError::Crypto => "wrong password or tampered backup",
            BackupError::PasswordRequired => "backup is encrypted and needs a password",
            BackupError::Rng => "secure randomness unavailable",
            BackupError::Kdf => "invalid key-derivation parameters",
        }
    }
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackupError::UnsupportedVersion(v) => {
                write!(f, "{}: {}", self.message(), v)
            }
            _ => f.write_str(self.message()),
        }
    }
}

impl std::error::Error for BackupError {}

/// Classifies a blob the same way `BackupDecoder` does, plus the sealed envelope.
pub fn classify_backup(blob: &[u8]) -> BackupFormat {
    if blob.is_empty() {
        return BackupFormat::Empty;
    }
    if blob.len() >= 2 && blob[0..2] == GZIP_MAGIC {
        return BackupFormat::Gzip;
    }
    if blob.len() >= 4 && blob[0..4] == SEALED_MAGIC {
        return BackupFormat::Sealed;
    }
    if is_json_signature(blob) {
        return BackupFormat::Json;
    }
    BackupFormat::Protobuf
}

fn is_json_signature(blob: &[u8]) -> bool {
    // `{}`, `{"`, `{\n` — the three magics `BackupDecoder` special-cases.
    blob.len() >= 2 && blob[0] == b'{' && matches!(blob[1], b'}' | b'"' | b'\n')
}

/// True when the blob is a sealed envelope (independent of version validity).
pub fn is_sealed(blob: &[u8]) -> bool {
    blob.len() >= 4 && blob[0..4] == SEALED_MAGIC
}

/// Compresses `raw` into a deterministic gzip stream.
///
/// The header is pinned to `mtime = 0` and `OS = 255` (unknown) so the output is
/// byte-identical across platforms and runs — the property okio gives us today
/// and the one a byte-level dedupe of backup files needs.
pub fn compress_backup(raw: &[u8]) -> Result<Vec<u8>, BackupError> {
    let builder = flate2::GzBuilder::new().mtime(0).operating_system(255);
    let mut encoder = builder.write(Vec::new(), flate2::Compression::default());
    encoder.write_all(raw).map_err(|_| BackupError::Corrupt)?;
    encoder.finish().map_err(|_| BackupError::Corrupt)
}

/// Decompresses a legacy gzip backup, or passes raw protobuf through unchanged.
///
/// This is the read path `BackupDecoder` needs: gzip when the magic says so,
/// identity otherwise, with the JSON signatures and the sealed envelope reported
/// as explicit errors instead of a generic `SerializationException`.
pub fn decompress_backup(blob: &[u8]) -> Result<Vec<u8>, BackupError> {
    decompress_backup_limited(blob, MAX_BACKUP_BYTES)
}

/// [`decompress_backup`] with an explicit output cap, for tests and callers that
/// know their backup is small.
pub fn decompress_backup_limited(blob: &[u8], max_bytes: usize) -> Result<Vec<u8>, BackupError> {
    match classify_backup(blob) {
        BackupFormat::Empty => Err(BackupError::Empty),
        BackupFormat::Gzip => gunzip(blob, max_bytes),
        BackupFormat::Sealed => Err(BackupError::PasswordRequired),
        BackupFormat::Json => Err(BackupError::JsonFormat),
        BackupFormat::Protobuf => {
            if blob.len() > max_bytes {
                return Err(BackupError::TooLarge);
            }
            Ok(blob.to_vec())
        }
        BackupFormat::Unknown => Err(BackupError::Corrupt),
    }
}

fn gunzip(blob: &[u8], max_bytes: usize) -> Result<Vec<u8>, BackupError> {
    let mut decoder = flate2::bufread::GzDecoder::new(blob);
    // Check each decoded chunk so an over-limit stream is detected without
    // trusting the (attacker-controlled) ISIZE trailer.
    let mut out = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        match decoder.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() + n > max_bytes {
                    return Err(BackupError::TooLarge);
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(_) => return Err(BackupError::Corrupt),
        }
    }
    if !decoder.into_inner().is_empty() {
        return Err(BackupError::Corrupt);
    }
    Ok(out)
}

/// BLAKE3 digest of the *decompressed* payload.
///
/// Compressor-independent by construction, so a digest recorded by the Kotlin
/// path can be verified by Rust and vice versa.
pub fn backup_digest(raw: &[u8]) -> [u8; 32] {
    *blake3::hash(raw).as_bytes()
}

pub fn backup_digest_hex(raw: &[u8]) -> String {
    blake3::hash(raw).to_hex().to_string()
}

/// Constant-time digest comparison.
pub fn verify_backup_digest(raw: &[u8], expected_hex: &str) -> bool {
    let expected = expected_hex.trim();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let actual = backup_digest_hex(raw);
    let a = actual.as_bytes();
    let b = expected.to_ascii_lowercase();
    let b = b.as_bytes();
    let mut diff = 0u8;
    for i in 0..64 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Argon2id cost parameters. Defaults follow the OWASP recommendation
/// (19 MiB, t=2, p=1) with device latency to be measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SealParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for SealParams {
    fn default() -> Self {
        Self {
            m_cost_kib: 19_456,
            t_cost: 2,
            p_cost: 1,
        }
    }
}

#[cfg(feature = "backup-codec")]
impl SealParams {
    /// Cheap parameters for tests and benchmarks; never written by the app.
    #[cfg(test)]
    fn fast() -> Self {
        Self {
            m_cost_kib: 8,
            t_cost: 1,
            p_cost: 1,
        }
    }

    fn validate(self) -> Result<Self, BackupError> {
        // The header is untrusted until after key derivation.
        if !(1..=8).contains(&self.p_cost)
            || !(1..=6).contains(&self.t_cost)
            || !(8 * self.p_cost..=65536).contains(&self.m_cost_kib)
        {
            return Err(BackupError::Kdf);
        }
        Ok(self)
    }
}

#[cfg(feature = "backup-codec")]
fn write_header(params: SealParams, salt: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(&SEALED_MAGIC);
    header.push(SEALED_VERSION);
    header.push(KDF_ARGON2ID);
    header.extend_from_slice(&params.m_cost_kib.to_le_bytes());
    header.extend_from_slice(&params.t_cost.to_le_bytes());
    header.extend_from_slice(&params.p_cost.to_le_bytes());
    header.push(salt.len() as u8);
    header.extend_from_slice(salt);
    header.extend_from_slice(nonce);
    header
}

#[cfg(feature = "backup-codec")]
fn derive_key(
    password: &str,
    salt: &[u8],
    params: SealParams,
) -> Result<[u8; KEY_LEN], BackupError> {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(
        params.m_cost_kib,
        params.t_cost,
        params.p_cost,
        Some(KEY_LEN),
    )
    .map_err(|_| BackupError::Kdf)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; KEY_LEN];
    argon
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|_| BackupError::Kdf)?;
    Ok(key)
}

#[cfg(feature = "backup-codec")]
fn fill_random(buf: &mut [u8]) -> Result<(), BackupError> {
    getrandom::getrandom(buf).map_err(|_| BackupError::Rng)
}

/// Wraps `raw` in the sealed envelope (format version 2).
///
/// Layout: `KMBK | ver | kdf | m_cost | t_cost | p_cost | salt_len | salt | nonce | ciphertext+tag`,
/// with the whole header authenticated as AES-GCM associated data — so downgrading
/// the KDF cost or flipping the version byte fails decryption instead of being
/// silently ignored.
#[cfg(feature = "backup-codec")]
pub fn seal_backup(password: &str, raw: &[u8], params: SealParams) -> Result<Vec<u8>, BackupError> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Nonce};

    if password.is_empty() {
        return Err(BackupError::PasswordRequired);
    }
    if raw.len() > MAX_BACKUP_BYTES {
        return Err(BackupError::TooLarge);
    }
    let params = params.validate()?;
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    fill_random(&mut salt)?;
    fill_random(&mut nonce_bytes)?;

    let header = write_header(params, &salt, &nonce_bytes);
    let key = derive_key(password, &salt, params)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| BackupError::Kdf)?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: raw,
                aad: &header,
            },
        )
        .map_err(|_| BackupError::Crypto)?;

    let mut out = Vec::with_capacity(header.len() + ciphertext.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Unwraps a sealed envelope, or falls back to the legacy read path.
///
/// Passing a non-sealed blob returns exactly what [`decompress_backup`] returns,
/// so restore can call this unconditionally.
#[cfg(feature = "backup-codec")]
pub fn open_backup(password: &str, blob: &[u8]) -> Result<Vec<u8>, BackupError> {
    if !is_sealed(blob) {
        return decompress_backup(blob);
    }
    open_sealed(password, blob)
}

/// Unwraps a sealed envelope without the legacy fallback.
#[cfg(feature = "backup-codec")]
pub fn open_sealed(password: &str, blob: &[u8]) -> Result<Vec<u8>, BackupError> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Nonce};

    if blob.len() < HEADER_LEN + 16 {
        return Err(BackupError::BadHeader);
    }
    if !is_sealed(blob) {
        return Err(BackupError::BadHeader);
    }
    if blob.len() > HEADER_LEN + 16 + MAX_BACKUP_BYTES {
        return Err(BackupError::TooLarge);
    }
    let version = blob[4];
    if version != SEALED_VERSION {
        return Err(BackupError::UnsupportedVersion(version));
    }
    if blob[5] != KDF_ARGON2ID {
        return Err(BackupError::BadHeader);
    }
    let m_cost_kib = u32::from_le_bytes([blob[6], blob[7], blob[8], blob[9]]);
    let t_cost = u32::from_le_bytes([blob[10], blob[11], blob[12], blob[13]]);
    let p_cost = u32::from_le_bytes([blob[14], blob[15], blob[16], blob[17]]);
    let salt_len = blob[18] as usize;
    if salt_len != SALT_LEN {
        return Err(BackupError::BadHeader);
    }
    let salt = &blob[19..19 + SALT_LEN];
    let nonce_bytes = &blob[19 + SALT_LEN..HEADER_LEN];
    let header = &blob[..HEADER_LEN];
    let ciphertext = &blob[HEADER_LEN..];

    if password.is_empty() {
        return Err(BackupError::PasswordRequired);
    }
    let params = SealParams {
        m_cost_kib,
        t_cost,
        p_cost,
    }
    .validate()?;
    let key = derive_key(password, salt, params)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| BackupError::Kdf)?;
    let plain = cipher
        .decrypt(
            Nonce::from_slice(nonce_bytes),
            Payload {
                msg: ciphertext,
                aad: header,
            },
        )
        .map_err(|_| BackupError::Crypto)?;

    Ok(plain)
}

/// Reads the cost parameters out of a sealed header without decrypting, so the
/// restore UI can warn before a multi-second KDF run.
#[cfg(feature = "backup-codec")]
pub fn sealed_params(blob: &[u8]) -> Option<SealParams> {
    if blob.len() < HEADER_LEN || !is_sealed(blob) || blob[4] != SEALED_VERSION {
        return None;
    }
    Some(SealParams {
        m_cost_kib: u32::from_le_bytes([blob[6], blob[7], blob[8], blob[9]]),
        t_cost: u32::from_le_bytes([blob[10], blob[11], blob[12], blob[13]]),
        p_cost: u32::from_le_bytes([blob[14], blob[15], blob[16], blob[17]]),
    })
}

// KMK -->
/// One packed backup: deterministic gzip plus the BLAKE3 digest of the raw
/// payload, computed in the same pass over the caller's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupPack {
    pub gzip: Vec<u8>,
    pub digest_hex: String,
}

/// Packs every payload in one call: gzip + digest per item, order preserved.
/// A failing item yields its own `Err` and never aborts the rest of the list,
/// so one corrupt entry cannot lose a whole auto-backup sweep.
pub fn backup_pack_batch(payloads: &[Vec<u8>]) -> Vec<Result<BackupPack, BackupError>> {
    payloads
        .iter()
        .map(|raw| {
            Ok(BackupPack {
                gzip: compress_backup(raw)?,
                digest_hex: backup_digest_hex(raw),
            })
        })
        .collect()
}

/// BLAKE3 digest of every payload in one call, order preserved.
pub fn backup_digest_batch(payloads: &[Vec<u8>]) -> Vec<String> {
    payloads.iter().map(|raw| backup_digest_hex(raw)).collect()
}

/// One unpacked backup: the raw payload plus its BLAKE3 digest, so the caller
/// can verify integrity against a recorded digest without a second call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupUnpack {
    pub raw: Vec<u8>,
    pub digest_hex: String,
}

/// Unpacks every blob in one call (gzip or raw protobuf, same rules as
/// [`decompress_backup`]), order preserved, per-item errors isolated.
pub fn backup_unpack_batch(blobs: &[Vec<u8>]) -> Vec<Result<BackupUnpack, BackupError>> {
    blobs
        .iter()
        .map(|blob| {
            let raw = decompress_backup(blob)?;
            let digest_hex = backup_digest_hex(&raw);
            Ok(BackupUnpack { raw, digest_hex })
        })
        .collect()
}
// KMK <--

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::collection::vec;
    use proptest::prelude::*;

    fn gzip_with_default_header(raw: &[u8]) -> Vec<u8> {
        // Exercise optional filename and a nonzero timestamp.
        let mut enc = flate2::GzBuilder::new()
            .mtime(123)
            .filename("backup")
            .write(Vec::new(), flate2::Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        #[test]
        fn round_trip_is_lossless(raw in vec(any::<u8>(), 0..64 * 1024)) {
            let blob = compress_backup(&raw).unwrap();
            prop_assert_eq!(&blob[0..2], &GZIP_MAGIC);
            prop_assert_eq!(decompress_backup(&blob).unwrap(), raw);
        }

        #[test]
        fn compression_is_deterministic(raw in vec(any::<u8>(), 0..8 * 1024)) {
            let a = compress_backup(&raw).unwrap();
            let b = compress_backup(&raw).unwrap();
            prop_assert_eq!(a, b);
        }

        #[test]
        fn foreign_gzip_headers_decode(raw in vec(any::<u8>(), 0..16 * 1024)) {
            let blob = gzip_with_default_header(&raw);
            prop_assert_eq!(decompress_backup(&blob).unwrap(), raw);
        }

        #[test]
        fn raw_protobuf_passes_through(raw in vec(any::<u8>(), 1..4096)) {
            // Anything that is not gzip / json / sealed must survive unchanged,
            // which is the legacy "uncompressed protobuf" branch of BackupDecoder.
            prop_assume!(!is_json_signature(&raw));
            prop_assume!(raw.len() < 2 || raw[0..2] != GZIP_MAGIC);
            prop_assume!(raw.len() < 4 || raw[0..4] != SEALED_MAGIC);
            prop_assert_eq!(decompress_backup(&raw).unwrap(), raw);
        }

        #[test]
        fn any_single_bit_flip_is_detected_or_harmless(
            raw in vec(any::<u8>(), 1..4096),
            index in any::<usize>(),
            bit in 0u8..8,
        ) {
            let blob = compress_backup(&raw).unwrap();
            let mut broken = blob.clone();
            let i = index % broken.len();
            broken[i] ^= 1 << bit;
            match gunzip(&broken, MAX_BACKUP_BYTES) {
                Err(_) => {}
                Ok(decoded) => {
                    // Header bytes (mtime/OS/flags) are not covered by the CRC, so a
                    // flip there can decode to the same payload — never to a
                    // different one.
                    prop_assert_eq!(decoded, raw);
                }
            }
        }

        #[test]
        fn truncation_never_yields_a_short_payload(raw in vec(any::<u8>(), 16..4096), keep in 0usize..16) {
            let blob = compress_backup(&raw).unwrap();
            let cut = blob.len() - 1 - (keep % blob.len().max(1));
            let truncated = &blob[..cut];
            if let Ok(decoded) = decompress_backup(truncated) {
                prop_assert_eq!(decoded, raw);
            }
        }

        #[test]
        fn digest_ignores_compression(raw in vec(any::<u8>(), 0..32 * 1024)) {
            let blob = compress_backup(&raw).unwrap();
            let decoded = decompress_backup(&blob).unwrap();
            prop_assert_eq!(backup_digest(&decoded), backup_digest(&raw));
            prop_assert!(verify_backup_digest(&decoded, &backup_digest_hex(&raw)));
        }

        #[test]
        fn digest_rejects_mutation(raw in vec(any::<u8>(), 1..4096), index in 0usize..4096) {
            let expected = backup_digest_hex(&raw);
            let mut mutated = raw.clone();
            let i = index % mutated.len();
            mutated[i] ^= 0x01;
            prop_assert!(!verify_backup_digest(&mutated, &expected));
        }

        #[test]
        fn digest_detects_corrupted_gzip_magic(raw in vec(any::<u8>(), 1..4096)) {
            let expected = backup_digest_hex(&raw);
            let mut blob = compress_backup(&raw).unwrap();
            blob[0] ^= 1;
            let decoded = decompress_backup(&blob).unwrap();
            prop_assert!(!verify_backup_digest(&decoded, &expected));
        }
    }

    #[test]
    fn empty_and_json_are_reported_explicitly() {
        assert_eq!(classify_backup(&[]), BackupFormat::Empty);
        assert_eq!(decompress_backup(&[]), Err(BackupError::Empty));
        for magic in [b"{}".as_slice(), b"{\"".as_slice(), b"{\n".as_slice()] {
            assert_eq!(classify_backup(magic), BackupFormat::Json);
            assert_eq!(decompress_backup(magic), Err(BackupError::JsonFormat));
        }
    }

    #[cfg(feature = "backup-codec")]
    #[test]
    fn invalid_cost_is_rejected_before_derivation() {
        let mut blob = seal_backup("pw", b"x", SealParams::fast()).unwrap();
        blob[10..14].fill(0);
        assert_eq!(open_sealed("pw", &blob), Err(BackupError::Kdf));
    }

    #[cfg(feature = "backup-codec")]
    #[test]
    fn sealed_blob_is_not_mistaken_for_protobuf() {
        let blob = seal_backup("hunter2", b"payload", SealParams::fast()).unwrap();
        assert_eq!(classify_backup(&blob), BackupFormat::Sealed);
        assert_eq!(decompress_backup(&blob), Err(BackupError::PasswordRequired));
        assert_eq!(sealed_params(&blob), Some(SealParams::fast()));
    }

    #[cfg(feature = "backup-codec")]
    #[test]
    fn sealed_round_trip_and_wrong_password() {
        let raw = b"protobuf bytes that look like a library".to_vec();
        let blob = seal_backup("correct horse", &raw, SealParams::fast()).unwrap();
        assert_eq!(open_sealed("correct horse", &blob).unwrap(), raw);
        assert_eq!(open_backup("correct horse", &blob).unwrap(), raw);
        assert_eq!(open_sealed("wrong horse", &blob), Err(BackupError::Crypto));
        assert_eq!(open_sealed("", &blob), Err(BackupError::PasswordRequired));
    }

    #[cfg(feature = "backup-codec")]
    #[test]
    fn legacy_blobs_still_restore_through_open_backup() {
        let raw = b"v1 library".to_vec();
        let gz = compress_backup(&raw).unwrap();
        assert_eq!(open_backup("", &gz).unwrap(), raw);
        assert_eq!(open_backup("ignored", &raw).unwrap(), raw);
    }

    #[cfg(feature = "backup-codec")]
    #[test]
    fn tampering_with_header_or_ciphertext_fails_authentication() {
        let raw = b"sealed".to_vec();
        let blob = seal_backup("pw", &raw, SealParams::fast()).unwrap();
        for i in [4usize, 6, 18, HEADER_LEN] {
            let mut broken = blob.clone();
            broken[i] ^= 0x01;
            assert!(
                open_sealed("pw", &broken).is_err(),
                "byte {i} tampering must fail"
            );
        }
    }

    #[cfg(feature = "backup-codec")]
    #[test]
    fn unknown_version_is_rejected_by_number() {
        let mut blob = seal_backup("pw", b"x", SealParams::fast()).unwrap();
        blob[4] = 7;
        assert_eq!(
            open_sealed("pw", &blob),
            Err(BackupError::UnsupportedVersion(7))
        );
    }

    #[test]
    fn gzip_rejects_trailing_bytes() {
        let mut blob = compress_backup(b"test").unwrap();
        blob.push(1);
        assert_eq!(decompress_backup(&blob), Err(BackupError::Corrupt));
    }

    #[test]
    fn decompression_bomb_is_capped() {
        let raw = vec![0u8; 1 << 20];
        let blob = compress_backup(&raw).unwrap();
        assert_eq!(
            decompress_backup_limited(&blob, 4096),
            Err(BackupError::TooLarge)
        );
    }

    #[test]
    fn digest_hex_shape_is_validated() {
        assert!(!verify_backup_digest(b"x", ""));
        assert!(!verify_backup_digest(b"x", "zz"));
        assert!(verify_backup_digest(
            b"x",
            &backup_digest_hex(b"x").to_uppercase()
        ));
    }

    #[test]
    fn okio_style_gzip_header_round_trips() {
        // okio's `sink().gzip().buffer()` emits the 10-byte header with
        // mtime = 0 and OS = 0. Reading that exact header shape proves the Rust
        // decoder accepts what the shipping Kotlin writer produces, not only the
        // bytes `compress_backup` itself emits (OS = 255).
        let raw = b"komikku-backup-v1".to_vec();
        let mut enc = flate2::GzBuilder::new()
            .mtime(0)
            .operating_system(0)
            .write(Vec::new(), flate2::Compression::default());
        enc.write_all(&raw).unwrap();
        let blob = enc.finish().unwrap();
        assert_eq!(&blob[0..4], &[0x1f, 0x8b, 0x08, 0x00]);
        assert_eq!(&blob[4..8], &[0x00, 0x00, 0x00, 0x00]);
        assert_eq!(blob[9], 0x00);
        assert_eq!(decompress_backup(&blob).unwrap(), raw);
    }
}

// KMK -->
#[cfg(test)]
mod batch_tests {
    use super::*;
    use proptest::collection::vec;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]
        #[test]
        fn pack_batch_equals_per_item(payloads in vec(vec(any::<u8>(), 0..600), 0..12)) {
            prop_assert_eq!(
                backup_digest_batch(&payloads),
                payloads.iter().map(|raw| backup_digest_hex(raw)).collect::<Vec<_>>(),
            );
            let batch = backup_pack_batch(&payloads);
            prop_assert_eq!(batch.len(), payloads.len());
            for (raw, packed) in payloads.iter().zip(&batch) {
                let packed = packed.as_ref().unwrap();
                prop_assert_eq!(&packed.gzip, &compress_backup(raw).unwrap());
                prop_assert_eq!(&packed.digest_hex, &backup_digest_hex(raw));
            }
            // Round-trip through the batch unpacker restores every payload.
            let blobs: Vec<Vec<u8>> = batch.iter().map(|p| p.as_ref().unwrap().gzip.clone()).collect();
            for (raw, unpacked) in payloads.iter().zip(backup_unpack_batch(&blobs)) {
                let unpacked = unpacked.unwrap();
                prop_assert_eq!(&unpacked.raw, raw);
                prop_assert!(verify_backup_digest(&unpacked.raw, &unpacked.digest_hex));
            }
        }

        #[test]
        fn unpack_batch_equals_per_item(blobs in vec(vec(any::<u8>(), 0..300), 0..12)) {
            for (blob, unpacked) in blobs.iter().zip(backup_unpack_batch(&blobs)) {
                match (decompress_backup(blob), unpacked) {
                    (Ok(raw), Ok(unpacked)) => {
                        prop_assert_eq!(&unpacked.raw, &raw);
                        prop_assert_eq!(unpacked.digest_hex, backup_digest_hex(&raw));
                    }
                    (Err(a), Err(b)) => prop_assert_eq!(a, b),
                    _ => prop_assert!(false, "batch/per-item mismatch"),
                }
            }
        }
    }

    #[test]
    fn batch_isolates_bad_items() {
        let good = compress_backup(b"payload").unwrap();
        let out = backup_unpack_batch(&[good, Vec::new(), b"{}".to_vec()]);
        assert!(out[0].is_ok());
        assert_eq!(out[1], Err(BackupError::Empty));
        assert_eq!(out[2], Err(BackupError::JsonFormat));
        assert!(backup_pack_batch(&[]).is_empty());
        assert!(backup_unpack_batch(&[]).is_empty());
    }
}
// KMK <--
