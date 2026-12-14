//! Deterministic property-test harness.
//!
//! `proptest` is deliberately not a dependency: this crate is built for Android
//! through `cargo-ndk`, and every dev-dependency still has to resolve from the
//! crates.io index at build time. `proptest` pulls in a dozen transitive crates
//! for a test suite that needs three things — a seeded generator, many cases,
//! and a reproducible reproducer. That is all this module provides.
//!
//! Failure reporting is seed-replay rather than shrinking: a failing case prints
//! the seed and the case index, and re-running with `KMK_PROP_SEED` set replays
//! exactly that case with the input's `Debug` output. Shrinking would be nicer,
//! but a replayable seed is enough to turn any counterexample into a unit test.

#![cfg(test)]
// Every helper exists for the property suites spread across the crate, so a helper
// that only one module uses today is still part of the public test surface.
#![allow(dead_code)]

use std::fmt::Debug;

/// xorshift64\* — small, fast, and deterministic across platforms. Quality is
/// irrelevant here beyond "not obviously periodic"; the properties under test are
/// structural, not statistical.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // A zero state is absorbing for xorshift, so force a non-zero seed.
        Self(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform-ish value in `0..n`; `n == 0` yields 0.
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    /// Value in `lo..hi` (half-open). `hi <= lo` yields `lo`.
    pub fn range(&mut self, lo: usize, hi: usize) -> usize {
        if hi <= lo {
            lo
        } else {
            lo + self.below(hi - lo)
        }
    }

    pub fn i64_in(&mut self, lo: i64, hi: i64) -> i64 {
        if hi <= lo {
            lo
        } else {
            lo + (self.next_u64() % (hi - lo) as u64) as i64
        }
    }

    pub fn bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    pub fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| (self.next_u64() & 0xFF) as u8).collect()
    }
}

/// Number of cases per property. Override with `KMK_PROP_CASES` for a deeper run.
pub fn cases() -> usize {
    std::env::var("KMK_PROP_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256)
}

/// Runs `prop` over `cases()` generated inputs.
///
/// On failure the panic message carries the seed and case index, so the exact
/// input can be replayed with `KMK_PROP_SEED=<seed> cargo test <name>`.
pub fn check<T, G, P>(name: &str, seed: u64, gen: G, prop: P)
where
    T: Debug,
    G: Fn(&mut Rng) -> T,
    P: Fn(&T) -> Result<(), String>,
{
    let seed = std::env::var("KMK_PROP_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(seed);
    let mut rng = Rng::new(seed);
    for case in 0..cases() {
        let input = gen(&mut rng);
        if let Err(why) = prop(&input) {
            panic!(
                "property `{name}` failed\n  seed: {seed}\n  case: {case}\n  input: {input:?}\n  {why}\n\
                 replay: KMK_PROP_SEED={seed} cargo test {name}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_deterministic_and_seed_sensitive() {
        let a: Vec<u64> = (0..8).map(|_| Rng::new(1).next_u64()).collect();
        assert!(a.windows(2).all(|w| w[0] == w[1]), "same seed, same stream");
        let b: Vec<u64> = {
            let mut r = Rng::new(2);
            (0..8).map(|_| r.next_u64()).collect()
        };
        let c: Vec<u64> = {
            let mut r = Rng::new(1);
            (0..8).map(|_| r.next_u64()).collect()
        };
        assert_ne!(b, c, "different seeds, different streams");
    }

    #[test]
    fn range_stays_inside_bounds_and_covers_them() {
        check(
            "range_stays_inside_bounds_and_covers_them",
            0x5EED,
            |r| (r.range(3, 9), r.range(0, 1), r.range(5, 5)),
            |&(a, b, c)| {
                if !(3..9).contains(&a) {
                    return Err(format!("range(3,9) produced {a}"));
                }
                if b != 0 {
                    return Err(format!("range(0,1) produced {b}"));
                }
                if c != 5 {
                    return Err(format!("range(5,5) produced {c}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn below_never_reaches_the_bound() {
        check(
            "below_never_reaches_the_bound",
            0xBEEF,
            |r| (r.below(7), r.below(0), r.below(1)),
            |&(a, b, c)| {
                if a >= 7 {
                    return Err(format!("below(7) produced {a}"));
                }
                if b != 0 || c != 0 {
                    return Err(format!("below(0)={b}, below(1)={c}"));
                }
                Ok(())
            },
        );
    }
}
