// Settings batch bench: one batch call vs per-item calls (pure Rust side).
use komikku_rust_core::settings_rules::{normalize_setting, settings_normalize_batch, SettingInput};
use std::time::Instant;

fn rows(n: usize) -> Vec<SettingInput> {
    (0..n)
        .map(|i| SettingInput {
            kind: (i % 8) as i32,
            int_value: (i * 37 % 300) as i32 - 50,
            text_value: "https://api.example.test/v1/".to_string(),
        })
        .collect()
}

fn main() {
    for n in [8usize, 64, 512] {
        let inputs = rows(n);
        let iters = 20_000;
        let t = Instant::now();
        let mut acc = 0i64;
        for _ in 0..iters {
            acc += settings_normalize_batch(&inputs).iter().map(|o| o.int_value as i64).sum::<i64>();
        }
        let batch = t.elapsed();
        let t = Instant::now();
        for _ in 0..iters {
            acc += inputs.iter().map(|i| normalize_setting(i).int_value as i64).sum::<i64>();
        }
        let per = t.elapsed();
        println!(
            "n={n} batch={:.2}us per-item={:.2}us ratio={:.2}x acc={acc}",
            batch.as_secs_f64() * 1e6 / iters as f64,
            per.as_secs_f64() * 1e6 / iters as f64,
            per.as_secs_f64() / batch.as_secs_f64()
        );
    }
}
