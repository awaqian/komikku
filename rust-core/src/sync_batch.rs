// KMK -->
//! Batch API for the sync sector: one call for the whole library.
//!
//! Rust50 left three per-manga/per-track functions (`plan_enqueue`,
//! `diff_chapters`/`merge_chapters`, tracker payload builders) un-wired
//! because a UniFFI crossing per manga costs more than the Kotlin work it
//! replaces. These wrappers take the *entire* list of manga/track updates in
//! a single call so the bridge overhead is divided by the whole library,
//! and return every result at once. Semantics are exactly the per-item
//! functions applied in order; the property tests below pin
//! `batch(xs) == xs.map(per_item)`.

use crate::download_plan::{plan_enqueue, EnqueueInput, EnqueuePlan};
use crate::sync_diff::{
    chapters_differ, diff_chapters, merge_chapters, ChapterKey, ChapterPatch, MergedChapterRef,
};
use crate::tracker_payload::{
    anilist_update_vars_json, mal_update_form_pairs, AnilistUpdateVars, MalUpdateFields,
};

/// Download plan for every manga being queued at once (e.g. "download all
/// unread in library"): one `EnqueueInput` per manga, one plan back each,
/// in input order.
pub fn plan_enqueue_batch(inputs: &[EnqueueInput]) -> Vec<EnqueuePlan> {
    inputs.iter().map(plan_enqueue).collect()
}

/// One manga in a whole-library enqueue where the queue snapshot and the
/// warning thresholds are shared, so they cross the bridge once instead of
/// once per manga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEnqueueManga {
    pub candidates: Vec<crate::download_plan::QueueCandidate>,
    pub new_source_id: i64,
    pub new_source_unmetered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEnqueueInput {
    pub queued: Vec<crate::download_plan::QueuedEntry>,
    pub warn_queued_threshold: i64,
    pub warn_per_source_threshold: i64,
    pub manga: Vec<LibraryEnqueueManga>,
}

/// Whole-library download plan with a shared queue snapshot. Equal to
/// `plan_enqueue_batch` on inputs expanded with the shared fields.
pub fn plan_enqueue_library(input: &LibraryEnqueueInput) -> Vec<EnqueuePlan> {
    input
        .manga
        .iter()
        .map(|manga| {
            plan_enqueue(&EnqueueInput {
                candidates: manga.candidates.clone(),
                queued: input.queued.clone(),
                new_source_id: manga.new_source_id,
                new_source_unmetered: manga.new_source_unmetered,
                warn_queued_threshold: input.warn_queued_threshold,
                warn_per_source_threshold: input.warn_per_source_threshold,
            })
        })
        .collect()
}

/// Merge-only whole-library batch: skips the diff/patch passes and their
/// output marshalling when the caller only needs the merged order.
pub fn chapter_merge_batch(pairs: &[ChapterPair]) -> Vec<Vec<MergedChapterRef>> {
    pairs
        .iter()
        .map(|pair| merge_chapters(&pair.local, &pair.remote))
        .collect()
}

/// One manga's local/remote chapter lists for a whole-library sync diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterPair {
    pub local: Vec<ChapterKey>,
    pub remote: Vec<ChapterKey>,
}

/// Everything `SyncService.mergeChapters` + `areChaptersDifferent` need for
/// one manga, computed in the same pass over the pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterDiffOutcome {
    pub differ: bool,
    pub patch: ChapterPatch,
    pub merged: Vec<MergedChapterRef>,
}

fn chapter_diff_one(pair: &ChapterPair) -> ChapterDiffOutcome {
    ChapterDiffOutcome {
        differ: chapters_differ(&pair.local, &pair.remote),
        patch: diff_chapters(&pair.local, &pair.remote),
        merged: merge_chapters(&pair.local, &pair.remote),
    }
}

/// Diff/merge for the whole library in one call: one pair per manga.
pub fn chapter_diff_batch(pairs: &[ChapterPair]) -> Vec<ChapterDiffOutcome> {
    pairs.iter().map(chapter_diff_one).collect()
}

/// AniList update variables JSON for every track being pushed at once.
/// `None` where the per-item builder failed, so the caller falls back to
/// Kotlin for that track only.
pub fn anilist_update_vars_batch(tracks: &[AnilistUpdateVars]) -> Vec<Option<String>> {
    tracks
        .iter()
        .map(|track| anilist_update_vars_json(track).ok())
        .collect()
}

/// MyAnimeList form pairs for every track being pushed at once.
pub fn mal_update_form_batch(tracks: &[MalUpdateFields]) -> Vec<Vec<(String, String)>> {
    tracks.iter().map(mal_update_form_pairs).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download_plan::{QueueCandidate, QueuedEntry};
    use crate::prop::Rng;
    use crate::tracker_payload::FuzzyDate;

    fn gen_enqueue_input(rng: &mut Rng) -> EnqueueInput {
        let candidates = (0..rng.below(24))
            .map(|_| QueueCandidate::new(rng.i64_in(0, 16), rng.i64_in(-4, 32), rng.bool()))
            .collect();
        let queued = (0..rng.below(12))
            .map(|_| QueuedEntry::new(rng.i64_in(0, 16), rng.i64_in(0, 4), rng.bool()))
            .collect();
        EnqueueInput {
            candidates,
            queued,
            new_source_id: rng.i64_in(0, 4),
            new_source_unmetered: rng.bool(),
            warn_queued_threshold: rng.i64_in(0, 40),
            warn_per_source_threshold: rng.i64_in(0, 20),
        }
    }

    fn gen_keys(rng: &mut Rng) -> Vec<ChapterKey> {
        (0..rng.below(20))
            .map(|_| {
                ChapterKey::new(
                    format!("/c{}", rng.below(10)),
                    rng.i64_in(0, 4),
                    rng.i64_in(0, 20),
                )
            })
            .collect()
    }

    #[test]
    fn batch_equals_per_item() {
        let mut rng = Rng::new(0x5359_4e43);
        for _ in 0..400 {
            let rng = &mut rng;
            // Download plan: whole library at once.
            let inputs: Vec<EnqueueInput> =
                (0..rng.below(9)).map(|_| gen_enqueue_input(rng)).collect();
            let expected: Vec<EnqueuePlan> = inputs.iter().map(plan_enqueue).collect();
            assert_eq!(plan_enqueue_batch(&inputs), expected);

            // Shared-queue library plan equals expanded per-manga inputs.
            let library = LibraryEnqueueInput {
                queued: (0..rng.below(12))
                    .map(|_| QueuedEntry::new(rng.i64_in(0, 16), rng.i64_in(0, 4), rng.bool()))
                    .collect(),
                warn_queued_threshold: rng.i64_in(0, 40),
                warn_per_source_threshold: rng.i64_in(0, 20),
                manga: inputs
                    .iter()
                    .map(|input| LibraryEnqueueManga {
                        candidates: input.candidates.clone(),
                        new_source_id: input.new_source_id,
                        new_source_unmetered: input.new_source_unmetered,
                    })
                    .collect(),
            };
            let expanded: Vec<EnqueueInput> = library
                .manga
                .iter()
                .map(|manga| EnqueueInput {
                    candidates: manga.candidates.clone(),
                    queued: library.queued.clone(),
                    new_source_id: manga.new_source_id,
                    new_source_unmetered: manga.new_source_unmetered,
                    warn_queued_threshold: library.warn_queued_threshold,
                    warn_per_source_threshold: library.warn_per_source_threshold,
                })
                .collect();
            assert_eq!(plan_enqueue_library(&library), plan_enqueue_batch(&expanded));

            // Chapter diff/merge: whole library at once.
            let pairs: Vec<ChapterPair> = (0..rng.below(9))
                .map(|_| ChapterPair {
                    local: gen_keys(rng),
                    remote: gen_keys(rng),
                })
                .collect();
            let expected: Vec<ChapterDiffOutcome> = pairs.iter().map(chapter_diff_one).collect();
            assert_eq!(chapter_diff_batch(&pairs), expected);
            assert_eq!(
                chapter_merge_batch(&pairs),
                expected.iter().map(|o| o.merged.clone()).collect::<Vec<_>>()
            );
            for (pair, outcome) in pairs.iter().zip(&expected) {
                assert_eq!(outcome.differ, chapters_differ(&pair.local, &pair.remote));
                assert_eq!(outcome.patch, diff_chapters(&pair.local, &pair.remote));
                assert_eq!(outcome.merged, merge_chapters(&pair.local, &pair.remote));
            }

            // Tracker payloads: every track at once.
            let anilist: Vec<AnilistUpdateVars> = (0..rng.below(9))
                .map(|_| AnilistUpdateVars {
                    list_id: rng.i64_in(0, 1_000_000),
                    progress: rng.i64_in(0, 500),
                    status: "CURRENT".to_owned(),
                    score: rng.i64_in(0, 100),
                    private: rng.bool(),
                    started_at: FuzzyDate::default(),
                    completed_at: FuzzyDate::default(),
                })
                .collect();
            let expected: Vec<Option<String>> = anilist
                .iter()
                .map(|track| anilist_update_vars_json(track).ok())
                .collect();
            assert_eq!(anilist_update_vars_batch(&anilist), expected);

            let mal: Vec<MalUpdateFields> = (0..rng.below(9))
                .map(|_| MalUpdateFields {
                    status: "reading".to_owned(),
                    is_rereading: rng.bool(),
                    score: rng.i64_in(0, 10) as f64,
                    last_chapter_read: rng.i64_in(0, 500) as f64,
                    start_date: rng.bool().then(|| "2026-01-01".to_owned()),
                    finish_date: None,
                })
                .collect();
            let expected: Vec<Vec<(String, String)>> =
                mal.iter().map(mal_update_form_pairs).collect();
            assert_eq!(mal_update_form_batch(&mal), expected);
        }
    }

    #[test]
    fn empty_library_is_empty_batch() {
        assert!(plan_enqueue_batch(&[]).is_empty());
        assert!(chapter_diff_batch(&[]).is_empty());
        assert!(anilist_update_vars_batch(&[]).is_empty());
        assert!(mal_update_form_batch(&[]).is_empty());
    }
}
// KMK <--
