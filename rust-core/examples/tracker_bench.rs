// KMK --> tracker bench: batch vs per-item host timing.
use komikku_rust_core::tracker_batch::parse_tracker_status_batch;
use std::time::Instant;
fn main() {
    for n in [10usize, 100, 1000, 10000] {
        let items: Vec<(i64, i64)> = (0..n).map(|i| ([60,1,2,3,4,5,6,7][i % 8], (i % 8) as i64)).collect();
        let t = Instant::now();
        let mut acc = 0i64;
        for _ in 0..1000 { acc += parse_tracker_status_batch(&items).iter().sum::<i64>(); }
        println!("n={n} batch {:?}/call acc={acc}", t.elapsed() / 1000);
    }
}
// KMK <--
