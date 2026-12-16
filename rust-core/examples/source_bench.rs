use komikku_rust_core::source_batch::*;
use std::time::Instant;
fn main() {
    for n in [10usize, 100, 1000, 5000] {
        let rows: Vec<_> = (0..n)
            .map(|i| ChapterNameRow {
                manga_title: "One Piece".into(),
                chapter_name: format!("One Piece Vol.{} Ch. {}.5 special", i % 50, i),
                known_number: f64::NAN,
            })
            .collect();
        let t = Instant::now();
        let mut acc = 0.0;
        for _ in 0..20 {
            acc += parse_chapter_numbers_batch(&rows).iter().sum::<f64>();
        }
        let batch = t.elapsed() / 20;
        let t = Instant::now();
        for _ in 0..20 {
            for r in &rows {
                acc += parse_chapter_number(&r.manga_title, &r.chapter_name, None);
            }
        }
        let per = t.elapsed() / 20;
        println!("n={n} batch={batch:?} per-item={per:?} acc={acc}");
    }
}
