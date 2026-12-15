//! Pure diff/merge core for library sync (backup ↔ local).
//!
//! The Kotlin side (`SyncManager`, `SyncService`) already knows how to talk to the
//! database, the HTTP sync service and the filesystem. What it does *not* need to do
//! in Kotlin is the part that is pure data→data:
//!
//! * "is the local manga different from the remote one?" (`areChaptersDifferent`)
//! * "merge two chapter lists, local wins on equal versions" (`mergeChapters`)
//! * "give me the minimal patch that turns the local list into the remote one"
//!
//! All three are O(n) set/map operations over `(url, version, sourceOrder)` triples,
//! so the boundary here is deliberately narrow: the caller sends only those three
//! fields and gets back *references* (`url` + which side won), never whole chapter
//! objects. That keeps the JSON crossing proportional to the key size instead of the
//! size of a `BackupChapter`, which is what makes this worth crossing at all.
//!
//! Merge semantics are copied verbatim from `SyncService.mergeChapters`:
//!
//! 1. key = `chapter.url`, duplicate keys keep the *first* position but the *last*
//!    value (that is what Kotlin's `associateBy` on a `LinkedHashMap` does);
//! 2. key order = local keys first (first-occurrence order), then remote-only keys;
//! 3. both sides → higher `version` wins, ties keep local;
//! 4. when local wins *and* `local.len() < remote.len()`, the local entry takes the
//!    remote `sourceOrder` (the upstream side-effect that keeps numbering in sync).
//!
//! The `logcat(DEBUG, …)` calls that dominate the Kotlin hot path are not part of the
//! computation and stay in Kotlin.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// One chapter reduced to the fields the merge actually compares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterKey {
    pub url: String,
    /// Sync version (`BackupChapter.version`). Higher wins.
    #[serde(default)]
    pub version: i64,
    /// `BackupChapter.sourceOrder`; only read when the local entry wins the version
    /// comparison and the remote list is longer.
    #[serde(default)]
    pub source_order: i64,
}

impl ChapterKey {
    pub fn new(url: impl Into<String>, version: i64, source_order: i64) -> Self {
        Self {
            url: url.into(),
            version,
            source_order,
        }
    }
}

/// Which input list the merged entry came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MergeSide {
    Local,
    Remote,
}

/// A merged entry: pick `url` from `side`, and overwrite its `sourceOrder` when
/// `source_order` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergedChapterRef {
    pub url: String,
    pub side: MergeSide,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_order: Option<i64>,
}

/// Minimal patch that turns one chapter key list into another.
///
/// `added`/`updated` carry the *target* entry, so applying the patch needs no lookup
/// on the target side. Entries never overlap: a url appears in at most one field.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChapterPatch {
    #[serde(default)]
    pub added: Vec<ChapterKey>,
    #[serde(default)]
    pub removed: Vec<String>,
    #[serde(default)]
    pub updated: Vec<ChapterKey>,
}

impl ChapterPatch {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.updated.is_empty()
    }

    pub fn len(&self) -> usize {
        self.added.len() + self.removed.len() + self.updated.len()
    }
}

/// First-occurrence key order plus last-value wins, matching Kotlin's `associateBy`
/// on a `LinkedHashMap`.
fn index(keys: &[ChapterKey]) -> (Vec<&str>, HashMap<&str, &ChapterKey>) {
    let mut order: Vec<&str> = Vec::with_capacity(keys.len());
    let mut map: HashMap<&str, &ChapterKey> = HashMap::with_capacity(keys.len());
    for key in keys {
        if map.insert(key.url.as_str(), key).is_none() {
            order.push(key.url.as_str());
        }
    }
    (order, map)
}

/// Merge local and remote chapter keys, local wins on equal versions.
///
/// Equivalent to `SyncService.mergeChapters` minus the logging, the object copies and
/// the `BackupChapter` round-trip.
pub fn merge_chapters(local: &[ChapterKey], remote: &[ChapterKey]) -> Vec<MergedChapterRef> {
    let (local_order, local_map) = index(local);
    let (remote_order, remote_map) = index(remote);
    // Kotlin uses the original list sizes for this side effect, even when duplicate URLs
    // collapse in `associateBy`.
    let local_len = local.len();
    let remote_len = remote.len();

    let mut seen: HashSet<&str> = HashSet::with_capacity(local_len + remote_len);
    let mut merged: Vec<MergedChapterRef> = Vec::with_capacity(local_len + remote_len);

    for url in local_order.iter().chain(remote_order.iter()).copied() {
        if !seen.insert(url) {
            continue;
        }
        let entry = match (local_map.get(url), remote_map.get(url)) {
            (Some(_), None) => MergedChapterRef {
                url: url.to_owned(),
                side: MergeSide::Local,
                source_order: None,
            },
            (None, Some(_)) => MergedChapterRef {
                url: url.to_owned(),
                side: MergeSide::Remote,
                source_order: None,
            },
            (Some(l), Some(r)) => {
                if l.version >= r.version {
                    MergedChapterRef {
                        url: url.to_owned(),
                        side: MergeSide::Local,
                        // The upstream side-effect: only when local wins a longer
                        // remote list, so numbering follows the remote source.
                        source_order: if local_len < remote_len {
                            Some(r.source_order)
                        } else {
                            None
                        },
                    }
                } else {
                    MergedChapterRef {
                        url: url.to_owned(),
                        side: MergeSide::Remote,
                        source_order: None,
                    }
                }
            }
            (None, None) => continue,
        };
        merged.push(entry);
    }

    merged
}

/// Resolve merge references back into concrete keys.
///
/// Kotlin does the same with two maps; it exists here so the merge can be re-applied
/// to its own output in tests (idempotence) and in the benchmark.
pub fn resolve_merge(
    merged: &[MergedChapterRef],
    local: &[ChapterKey],
    remote: &[ChapterKey],
) -> Vec<ChapterKey> {
    let (_, local_map) = index(local);
    let (_, remote_map) = index(remote);

    let mut out: Vec<ChapterKey> = Vec::with_capacity(merged.len());
    for entry in merged {
        let source = match entry.side {
            MergeSide::Local => local_map.get(entry.url.as_str()),
            MergeSide::Remote => remote_map.get(entry.url.as_str()),
        };
        let Some(source) = source else { continue };
        let mut key = (*source).clone();
        if let Some(order) = entry.source_order {
            key.source_order = order;
        }
        out.push(key);
    }
    out
}

/// `SyncManager.areChaptersDifferent`: true when the two lists disagree on either the
/// chapter set or any chapter version.
pub fn chapters_differ(local: &[ChapterKey], remote: &[ChapterKey]) -> bool {
    let (local_order, local_map) = index(local);
    let (remote_order, remote_map) = index(remote);

    if local_order.len() != remote_order.len() {
        return true;
    }
    for url in &local_order {
        let Some(remote_chapter) = remote_map.get(url) else {
            return true;
        };
        let local_chapter = local_map[url];
        if local_chapter.version != remote_chapter.version {
            return true;
        }
    }
    false
}

/// Minimal patch from `base` to `target`.
///
/// Invariants (see the property suite at the bottom of this file):
/// * `diff(x, x)` is empty;
/// * `diff(apply(diff(x, y), x), y)` is empty — the patch is complete;
/// * every entry is necessary: `added` urls are absent from `base`, `removed` urls are
///   present in `base`, `updated` urls are present in both with a differing field.
pub fn diff_chapters(base: &[ChapterKey], target: &[ChapterKey]) -> ChapterPatch {
    let (base_order, base_map) = index(base);
    let (target_order, target_map) = index(target);

    let mut patch = ChapterPatch::default();
    for url in &target_order {
        let target_chapter = target_map[url];
        match base_map.get(url) {
            None => patch.added.push((*target_chapter).clone()),
            Some(base_chapter) => {
                if base_chapter.version != target_chapter.version
                    || base_chapter.source_order != target_chapter.source_order
                {
                    patch.updated.push((*target_chapter).clone());
                }
            }
        }
    }
    for url in &base_order {
        if !target_map.contains_key(url) {
            patch.removed.push((*url).to_owned());
        }
    }
    patch
}

/// Apply a patch produced by [`diff_chapters`].
///
/// Kept entries keep their base order, patched entries are replaced in place, and
/// `added` entries are appended in patch order. Duplicate urls are collapsed with the
/// same rule as [`index`] — first occurrence wins the slot, last occurrence wins the
/// value — so `chapters_differ(apply_patch(base, diff_chapters(base, target)), target)`
/// is always false.
pub fn apply_patch(base: &[ChapterKey], patch: &ChapterPatch) -> Vec<ChapterKey> {
    let (base_order, base_map) = index(base);
    let removed: HashSet<&str> = patch.removed.iter().map(String::as_str).collect();
    let updated: HashMap<&str, &ChapterKey> = patch
        .updated
        .iter()
        .map(|key| (key.url.as_str(), key))
        .collect();

    let mut out: Vec<ChapterKey> = Vec::with_capacity(base_order.len() + patch.added.len());
    let mut written: HashSet<&str> = HashSet::with_capacity(base_order.len() + patch.added.len());
    for url in &base_order {
        if removed.contains(url) || !written.insert(url) {
            continue;
        }
        match updated.get(url) {
            Some(replacement) => out.push((*replacement).clone()),
            None => out.push((*base_map[url]).clone()),
        }
    }
    for key in &patch.added {
        if written.insert(key.url.as_str()) {
            out.push(key.clone());
        }
    }
    out
}

// ------------------------------------------------------------------ JSON boundary

fn parse_keys(raw: &str) -> Result<Vec<ChapterKey>, String> {
    serde_json::from_str::<Vec<ChapterKey>>(raw).map_err(|e| format!("bad chapter key json: {e}"))
}

/// JSON boundary used by the JNI bridge: `[{"url":…,"version":…,"source_order":…}]` in,
/// merged references out.
pub fn merge_chapters_json(local_json: &str, remote_json: &str) -> Result<String, String> {
    let local = parse_keys(local_json)?;
    let remote = parse_keys(remote_json)?;
    serde_json::to_string(&merge_chapters(&local, &remote))
        .map_err(|e| format!("merge encode failed: {e}"))
}

pub fn chapters_differ_json(local_json: &str, remote_json: &str) -> Result<bool, String> {
    let local = parse_keys(local_json)?;
    let remote = parse_keys(remote_json)?;
    Ok(chapters_differ(&local, &remote))
}

pub fn diff_chapters_json(base_json: &str, target_json: &str) -> Result<String, String> {
    let base = parse_keys(base_json)?;
    let target = parse_keys(target_json)?;
    serde_json::to_string(&diff_chapters(&base, &target))
        .map_err(|e| format!("diff encode failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::{check, Rng};

    fn keys(pairs: &[(&str, i64, i64)]) -> Vec<ChapterKey> {
        pairs
            .iter()
            .map(|(url, version, order)| ChapterKey::new(*url, *version, *order))
            .collect()
    }

    fn gen_keys(rng: &mut Rng, max_len: usize) -> Vec<ChapterKey> {
        let len = rng.below(max_len + 1);
        (0..len)
            .map(|_| {
                // A small url alphabet forces duplicate keys and version ties, which is
                // where the merge rules actually bite.
                let url = format!("ch/{}", rng.below(6));
                ChapterKey::new(url, rng.i64_in(0, 4), rng.i64_in(0, 6))
            })
            .collect()
    }

    #[test]
    fn merge_keeps_every_url_exactly_once() {
        check(
            "merge_keeps_every_url_exactly_once",
            0x5A1C_0001,
            |r| (gen_keys(r, 12), gen_keys(r, 12)),
            |(local, remote)| {
                let merged = merge_chapters(local, remote);
                let mut seen = HashSet::new();
                for entry in &merged {
                    if !seen.insert(entry.url.as_str()) {
                        return Err(format!("duplicate url {} in merged output", entry.url));
                    }
                }
                let (local_order, _) = index(local);
                let (remote_order, _) = index(remote);
                for url in local_order.iter().chain(remote_order.iter()) {
                    if !seen.contains(url) {
                        return Err(format!("merged output lost url {url}"));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn merge_picks_the_higher_version_and_prefers_local_on_ties() {
        check(
            "merge_picks_the_higher_version_and_prefers_local_on_ties",
            0x5A1C_0002,
            |r| (gen_keys(r, 10), gen_keys(r, 10)),
            |(local, remote)| {
                let (_, local_map) = index(local);
                let (_, remote_map) = index(remote);
                for entry in merge_chapters(local, remote) {
                    let (Some(l), Some(r)) = (
                        local_map.get(entry.url.as_str()),
                        remote_map.get(entry.url.as_str()),
                    ) else {
                        continue;
                    };
                    let expected = if l.version >= r.version {
                        MergeSide::Local
                    } else {
                        MergeSide::Remote
                    };
                    if entry.side != expected {
                        return Err(format!(
                            "{}: local v{} vs remote v{}, picked {:?}",
                            entry.url, l.version, r.version, entry.side
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn source_order_is_taken_from_remote_only_when_local_wins_a_shorter_list() {
        check(
            "source_order_is_taken_from_remote_only_when_local_wins_a_shorter_list",
            0x5A1C_0003,
            |r| (gen_keys(r, 8), gen_keys(r, 8)),
            |(local, remote)| {
                let (_, local_map) = index(local);
                let (_, remote_map) = index(remote);
                let shorter_local = local.len() < remote.len();
                for entry in merge_chapters(local, remote) {
                    let (Some(l), Some(r)) = (
                        local_map.get(entry.url.as_str()),
                        remote_map.get(entry.url.as_str()),
                    ) else {
                        if entry.source_order.is_some() {
                            return Err(format!("{}: override on a single-sided entry", entry.url));
                        }
                        continue;
                    };
                    let expect_override = shorter_local && l.version >= r.version;
                    match (expect_override, entry.source_order) {
                        (true, Some(order)) if order == r.source_order => {}
                        (false, None) => {}
                        (true, other) => {
                            return Err(format!(
                                "{}: expected override {}, got {:?}",
                                entry.url, r.source_order, other
                            ));
                        }
                        (false, Some(order)) => {
                            return Err(format!("{}: unexpected override {order}", entry.url));
                        }
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn merge_is_idempotent() {
        check(
            "merge_is_idempotent",
            0x5A1C_0004,
            |r| (gen_keys(r, 12), gen_keys(r, 12)),
            |(local, remote)| {
                let once = merge_chapters(local, remote);
                let resolved = resolve_merge(&once, local, remote);
                let twice = merge_chapters(&resolved, remote);
                let resolved_twice = resolve_merge(&twice, &resolved, remote);
                // Collapsing duplicates can make the local list shorter on pass two.
                // Only sourceOrder may change then, and pass three must be stable.
                if local.len() >= remote.len() && resolved.len() < remote.len() {
                    assert!(!chapters_differ(&resolved, &resolved_twice));
                    let third = merge_chapters(&resolved_twice, remote);
                    assert_eq!(
                        resolve_merge(&third, &resolved_twice, remote),
                        resolved_twice
                    );
                } else if resolved != resolved_twice {
                    return Err(format!(
                        "second merge changed the result:\n  once  {resolved:?}\n  twice {resolved_twice:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    /// The merge is *not* fully commutative, and cannot be: on a version tie the local
    /// side wins, and the `sourceOrder` rewrite only happens when the local list is the
    /// shorter one. Both are upstream semantics, so what has to hold is the part that
    /// carries meaning — the winning **version** per url is the same no matter which
    /// side is passed first, and it is always the higher of the two.
    #[test]
    fn merge_agrees_on_the_winning_version_from_either_side() {
        check(
            "merge_agrees_on_the_winning_version_from_either_side",
            0x5A1C_0005,
            |r| (gen_keys(r, 10), gen_keys(r, 10)),
            |(local, remote)| {
                let forward = resolve_merge(&merge_chapters(local, remote), local, remote);
                let backward = resolve_merge(&merge_chapters(remote, local), remote, local);
                let versions = |keys: &[ChapterKey]| {
                    let mut v: Vec<(String, i64)> =
                        keys.iter().map(|k| (k.url.clone(), k.version)).collect();
                    v.sort();
                    v
                };
                if versions(&forward) != versions(&backward) {
                    return Err(format!(
                        "merge picked different versions:\n  local-first  {forward:?}\n  remote-first {backward:?}"
                    ));
                }

                let (_, local_map) = index(local);
                let (_, remote_map) = index(remote);
                for entry in &forward {
                    let Some(remote_chapter) = remote_map.get(entry.url.as_str()) else {
                        continue;
                    };
                    let Some(local_chapter) = local_map.get(entry.url.as_str()) else {
                        continue;
                    };
                    let expected = local_chapter.version.max(remote_chapter.version);
                    if entry.version != expected {
                        return Err(format!(
                            "{} merged to version {}, expected the higher of {} and {}",
                            entry.url, entry.version, local_chapter.version, remote_chapter.version
                        ));
                    }
                }

                let mut side_violations: Vec<(String, MergeSide)> = Vec::new();
                for entry in merge_chapters(local, remote) {
                    let (Some(l), Some(r)) = (
                        local_map.get(entry.url.as_str()),
                        remote_map.get(entry.url.as_str()),
                    ) else {
                        continue;
                    };
                    let expected = if l.version >= r.version {
                        MergeSide::Local
                    } else {
                        MergeSide::Remote
                    };
                    if entry.side != expected {
                        side_violations.push((entry.url, entry.side));
                    }
                }
                if !side_violations.is_empty() {
                    return Err(format!(
                        "side disagrees with the local-on-tie rule: {side_violations:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn identical_lists_never_differ() {
        check(
            "identical_lists_never_differ",
            0x5A1C_0006,
            |r| gen_keys(r, 16),
            |keys| {
                if chapters_differ(keys, keys) {
                    return Err(format!("chapters_differ(x, x) was true for {keys:?}"));
                }
                Ok(())
            },
        );
    }

    /// `chapters_differ` compares the deduplicated view (first position, last value), so
    /// the mutation has to land on the record that view actually keeps — bumping a
    /// shadowed duplicate is a no-op and proves nothing.
    #[test]
    fn version_bump_is_detected_as_a_difference() {
        check(
            "version_bump_is_detected_as_a_difference",
            0x5A1C_0007,
            |r| (gen_keys(r, 8), r.below(6), r.below(6)),
            |(base, delta_a, delta_b)| {
                if *delta_a == *delta_b {
                    return Ok(());
                }
                let (order, map) = index(base);
                let Some(first) = order.first() else {
                    return Ok(());
                };
                let mut other: Vec<ChapterKey> =
                    order.iter().map(|url| (*map[*url]).clone()).collect();
                other[0].version += (*delta_a as i64) - (*delta_b as i64);
                if other[0].version == map[*first].version {
                    return Ok(());
                }
                if !chapters_differ(base, &other) {
                    return Err(format!(
                        "version change {} -> {} was not detected",
                        map[*first].version, other[0].version
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn diff_of_a_list_with_itself_is_empty() {
        check(
            "diff_of_a_list_with_itself_is_empty",
            0x5A1C_0008,
            |r| gen_keys(r, 16),
            |keys| {
                let patch = diff_chapters(keys, keys);
                if !patch.is_empty() {
                    return Err(format!("diff(x, x) = {patch:?}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn applying_a_diff_makes_the_lists_indistinguishable() {
        check(
            "applying_a_diff_makes_the_lists_indistinguishable",
            0x5A1C_0009,
            |r| (gen_keys(r, 14), gen_keys(r, 14)),
            |(base, target)| {
                let patch = diff_chapters(base, target);
                let patched = apply_patch(base, &patch);
                let leftover = diff_chapters(&patched, target);
                if !leftover.is_empty() {
                    return Err(format!(
                        "patch was incomplete, {} entries left over: {leftover:?}",
                        leftover.len()
                    ));
                }
                if chapters_differ(&patched, target) {
                    return Err(format!(
                        "chapters_differ said {patched:?} != {target:?} after applying the patch"
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn every_patch_entry_is_necessary() {
        check(
            "every_patch_entry_is_necessary",
            0x5A1C_000A,
            |r| (gen_keys(r, 12), gen_keys(r, 12)),
            |(base, target)| {
                let (_, base_map) = index(base);
                let (_, target_map) = index(target);
                let patch = diff_chapters(base, target);

                for key in &patch.added {
                    if base_map.contains_key(key.url.as_str()) {
                        return Err(format!("added {} which is already in base", key.url));
                    }
                    if target_map.get(key.url.as_str()) != Some(&key) {
                        return Err(format!("added {} differs from the target entry", key.url));
                    }
                }
                for url in &patch.removed {
                    if !base_map.contains_key(url.as_str()) {
                        return Err(format!("removed {url} which is not in base"));
                    }
                    if target_map.contains_key(url.as_str()) {
                        return Err(format!("removed {url} which is still in the target"));
                    }
                }
                for key in &patch.updated {
                    let Some(old) = base_map.get(key.url.as_str()) else {
                        return Err(format!("updated {} which is not in base", key.url));
                    };
                    if target_map.get(key.url.as_str()) != Some(&key) {
                        return Err(format!("updated {} differs from the target entry", key.url));
                    }
                    if old.version == key.version && old.source_order == key.source_order {
                        return Err(format!("updated {} is identical in base", key.url));
                    }
                }
                // No url may be touched twice.
                let mut touched: HashSet<&str> = HashSet::new();
                for url in patch
                    .added
                    .iter()
                    .map(|k| k.url.as_str())
                    .chain(patch.removed.iter().map(String::as_str))
                    .chain(patch.updated.iter().map(|k| k.url.as_str()))
                {
                    if !touched.insert(url) {
                        return Err(format!("{url} appears in more than one patch field"));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn patch_round_trips_through_json() {
        check(
            "patch_round_trips_through_json",
            0x5A1C_000B,
            |r| (gen_keys(r, 10), gen_keys(r, 10)),
            |(base, target)| {
                let patch = diff_chapters(base, target);
                let encoded = serde_json::to_string(&patch).map_err(|e| e.to_string())?;
                let decoded: ChapterPatch =
                    serde_json::from_str(&encoded).map_err(|e| e.to_string())?;
                if decoded != patch {
                    return Err(format!("patch changed across JSON: {encoded}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn duplicate_keys_keep_first_position_and_last_value() {
        let local = keys(&[("a", 1, 0), ("b", 1, 0), ("a", 3, 0)]);
        let merged = merge_chapters(&local, &[]);
        let urls: Vec<&str> = merged.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(urls, vec!["a", "b"], "first-occurrence order is preserved");
        let resolved = resolve_merge(&merged, &local, &[]);
        assert_eq!(
            resolved[0].version, 3,
            "last duplicate wins, like associateBy"
        );
    }

    #[test]
    fn merge_places_local_keys_first_then_remote_only_keys() {
        let local = keys(&[("l1", 1, 0), ("shared", 1, 0)]);
        let remote = keys(&[("shared", 1, 0), ("r1", 1, 0), ("r2", 1, 0)]);
        let urls: Vec<String> = merge_chapters(&local, &remote)
            .into_iter()
            .map(|e| e.url)
            .collect();
        assert_eq!(urls, vec!["l1", "shared", "r1", "r2"]);
    }

    #[test]
    fn json_boundary_rejects_garbage() {
        assert!(merge_chapters_json("not json", "[]").is_err());
        assert!(chapters_differ_json("[]", "{}").is_err());
        assert!(diff_chapters_json("[]", "nope").is_err());
    }
}
