// KMK --> export sector bench: summarize/reencode vs per-item parse.
use komikku_rust_core::export_proto::*;
use std::time::Instant;

fn main() {
    for n in [10usize, 100, 1000] {
        let manga: Vec<_> = (0..n)
            .map(|i| ExportManga {
                source: i as i64,
                url: format!("/manga/{i}"),
                title: format!("Title {i}"),
                favorite: true,
                categories: vec![1, 2],
                chapters: (0..20)
                    .map(|c| ExportChapter {
                        url: format!("/c/{c}"),
                        name: format!("Chapter {c}"),
                        read: c % 2 == 0,
                        bookmark: false,
                        last_page_read: c,
                    })
                    .collect(),
            })
            .collect();
        let raw = build_backup(&manga, &[]);
        let payloads = vec![raw.clone(); 10];
        let t = Instant::now();
        let mut total = 0u32;
        for _ in 0..20 {
            total += summarize_backup_batch(&payloads)
                .iter()
                .map(|s| s.manga_count)
                .sum::<u32>();
        }
        let batch = t.elapsed();
        let t = Instant::now();
        for _ in 0..20 {
            for p in &payloads {
                total += summarize_backup(p).manga_count;
            }
        }
        let per_item = t.elapsed();
        let t = Instant::now();
        for _ in 0..20 {
            let (out, err) = &reencode_backup_batch(std::slice::from_ref(&raw))[0];
            assert!(err.is_empty() && out == &raw);
        }
        println!(
            "n={n} bytes={} batch10x20={batch:?} peritem10x20={per_item:?} reencode20={:?} total={total}",
            raw.len(),
            t.elapsed()
        );
    }
}
// KMK <--
