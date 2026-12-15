// KMK -->
//! Batch vs per-item bench for the backup codec and perceptual hash.
//! Run: cargo run --locked --release --example bench_backup_batch -q
use komikku_rust_core::backup::{
    backup_digest_hex, backup_pack_batch, backup_unpack_batch, compress_backup,
    decompress_backup,
};
use komikku_rust_core::phash::{dhash_luma, dhash_luma_batch, LumaImage};
use std::hint::black_box;
use std::time::Instant;

fn median_ns(mut run: impl FnMut()) -> f64 {
    run();
    let mut samples = Vec::new();
    for _ in 0..9 {
        let start = Instant::now();
        run();
        samples.push(start.elapsed().as_nanos() as f64);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    samples[samples.len() / 2]
}

fn payload(seed: usize, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| ((i / 64 + seed) % 251) as u8)
        .collect()
}

fn main() {
    for (count, len) in [(100usize, 10_240usize), (10, 1_048_576), (1, 1_048_576)] {
        let payloads: Vec<Vec<u8>> = (0..count).map(|s| payload(s, len)).collect();
        let packed = backup_pack_batch(&payloads);
        let blobs: Vec<Vec<u8>> = packed
            .iter()
            .map(|p| p.as_ref().unwrap().gzip.clone())
            .collect();
        let pack_batch = median_ns(|| {
            black_box(backup_pack_batch(black_box(&payloads)));
        });
        let pack_item = median_ns(|| {
            for raw in &payloads {
                black_box(compress_backup(black_box(raw)).unwrap());
                black_box(backup_digest_hex(black_box(raw)));
            }
        });
        let unpack_batch = median_ns(|| {
            black_box(backup_unpack_batch(black_box(&blobs)));
        });
        let unpack_item = median_ns(|| {
            for blob in &blobs {
                let raw = decompress_backup(black_box(blob)).unwrap();
                black_box(backup_digest_hex(black_box(&raw)));
            }
        });
        println!(
            "pack   n={count} len={len}: batch {:.3} ms, per-item {:.3} ms, ratio {:.2}x",
            pack_batch / 1e6,
            pack_item / 1e6,
            pack_item / pack_batch
        );
        println!(
            "unpack n={count} len={len}: batch {:.3} ms, per-item {:.3} ms, ratio {:.2}x",
            unpack_batch / 1e6,
            unpack_item / 1e6,
            unpack_item / unpack_batch
        );
    }
    for count in [100usize, 1000] {
        let images: Vec<LumaImage> = (0..count)
            .map(|s| LumaImage {
                luma: payload(s, 384 * 512),
                width: 384,
                height: 512,
            })
            .collect();
        let batch = median_ns(|| {
            black_box(dhash_luma_batch(black_box(&images)));
        });
        let item = median_ns(|| {
            for image in &images {
                black_box(dhash_luma(
                    black_box(&image.luma),
                    image.width,
                    image.height,
                ));
            }
        });
        println!(
            "dhash  n={count} 384x512: batch {:.3} ms, per-item {:.3} ms, ratio {:.2}x",
            batch / 1e6,
            item / 1e6,
            item / batch
        );
    }
}
// KMK <--
