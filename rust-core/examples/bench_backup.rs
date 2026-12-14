//! Host-only kernel timings. Run with cargo run --release --example bench_backup.
use komikku_rust_core::{backup::*, phash::*};
use std::{hint::black_box, time::Instant};

fn main() {
    macro_rules! measure {
        ($name:literal, $n:expr, $op:expr) => {{
            black_box($op);
            let mut samples = [0.; 9];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..$n {
                    black_box($op);
                }
                *sample = start.elapsed().as_secs_f64() * 1e6 / $n as f64;
            }
            samples.sort_by(f64::total_cmp);
            println!("{} {:.4} us", $name, samples[4]);
        }};
    }
    let mut data = Vec::new();
    for id in 0..32768u32 {
        data.extend_from_slice(b"\x0a\x1e");
        data.extend_from_slice(format!("https://example.org/{id:010}").as_bytes());
    }
    let raw = data.as_slice();
    let gz = compress_backup(raw).unwrap();
    assert_eq!(decompress_backup(&gz).unwrap(), raw);
    println!("{} bytes -> {} bytes", raw.len(), gz.len());
    let hex = backup_digest_hex(raw);
    measure!("classify", 100000, classify_backup(black_box(&gz)));
    measure!("gzip", 3, compress_backup(black_box(raw)).unwrap());
    measure!("gunzip", 10, decompress_backup(black_box(&gz)).unwrap());
    measure!("digest hex", 20, backup_digest_hex(black_box(raw)));
    measure!("verify", 20, verify_backup_digest(black_box(raw), &hex));
    #[cfg(feature = "backup-codec")]
    {
        let seal = || seal_backup("benchmark", black_box(raw), SealParams::default()).unwrap();
        let blob = seal();
        assert_eq!(open_sealed("benchmark", &blob).unwrap(), raw);
        measure!("seal", 1, seal());
        measure!(
            "open",
            1,
            open_sealed("benchmark", black_box(&blob)).unwrap()
        );
    }
    let rgb = &raw[..384 * 512 * 3];
    let gray = luma_from_rgb(rgb, 384, 512).unwrap();
    measure!("luma", 10, luma_from_rgb(black_box(rgb), 384, 512).unwrap());
    measure!(
        "dHash RGB",
        10,
        dhash_rgb(black_box(rgb), 384, 512).unwrap()
    );
    measure!(
        "dHash L",
        10,
        dhash_luma(black_box(&gray), 384, 512).unwrap()
    );
    measure!(
        "aHash L",
        10,
        ahash_luma(black_box(&gray), 384, 512).unwrap()
    );
    let hashes: Vec<_> = raw
        .as_chunks::<1024>()
        .0
        .iter()
        .map(|x| u64::from_le_bytes(backup_digest(x)[..8].try_into().unwrap()))
        .collect();
    measure!(
        "distance",
        100000,
        hamming(black_box(hashes[0]), black_box(hashes[1]))
    );
    measure!(
        "nearest",
        100,
        nearest_matches(black_box(&hashes), hashes[0], 10)
    );
    measure!("groups", 5, duplicate_groups(black_box(&hashes), 10));
}
