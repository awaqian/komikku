// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Batch port of the pure data-migration logic (`mihon.core.migration`).
//!
//! Kotlin mirrors, exact behaviour:
//! | Rust | Kotlin |
//! |------|--------|
//! | [`plan_migration_batch`] | `MigrationStrategyFactory.create` + `Initial/VersionRange/NoopMigrationStrategy` filter + `MigrationJobFactory` stable `sortedBy { version }` |
//! | [`remap_source_ids_batch`] | repeated `MigrateUtils.updateSourceId` row updates |
//! | [`remap_pinned_sources_batch`] | `MigrateUtils.updateSourceId` pinned-set minus/plus |
//!
//! The migration bodies themselves (preferences, database, jobs) stay Kotlin:
//! they are Android side effects, not logic. Only the *planning* crosses.

/// `Migration.ALWAYS`.
pub const ALWAYS: f32 = -1.0;
/// Strategy: run nothing, result `false` (`NoopMigrationStrategy(false)`).
pub const STRATEGY_NOOP: i32 = 0;
/// Strategy: first install, only `ALWAYS` migrations (`InitialMigrationStrategy`).
pub const STRATEGY_INITIAL: i32 = 1;
/// Strategy: upgrade, `ALWAYS` plus versions in `(old, new]`.
pub const STRATEGY_RANGE: i32 = 2;

/// One source-id rename. Kotlin: `MigrationSourceIdPair`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MigrationSourceIdPair {
    pub old_id: i64,
    pub new_id: i64,
}

/// Migration plan for one app start. Kotlin: `MigrationPlan`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MigrationPlan {
    /// One of `STRATEGY_*`.
    pub strategy: i32,
    /// Indices into the input version list, in execution order
    /// (stable sort by version, like `MigrationJobFactory`).
    pub run_indices: Vec<i64>,
}

/// Per-item predicate: does one migration run for `old -> new`?
/// Mirrors the strategy filters exactly, including `Float.toInt()`
/// truncation toward zero for fractional versions.
pub fn migration_runs(old: i32, new: i32, version: f32) -> bool {
    if old == 0 {
        version == ALWAYS
    } else if old >= new {
        false
    } else {
        version == ALWAYS || (old + 1..=new).contains(&(version as i32))
    }
}

/// Whole migration list planned in one crossing.
pub fn plan_migration_batch(old: i32, new: i32, versions: Vec<f32>) -> MigrationPlan {
    let strategy = if old == 0 {
        STRATEGY_INITIAL
    } else if old >= new {
        STRATEGY_NOOP
    } else {
        STRATEGY_RANGE
    };
    let mut run_indices: Vec<i64> = versions
        .iter()
        .enumerate()
        .filter(|(_, v)| migration_runs(old, new, **v))
        .map(|(i, _)| i as i64)
        .collect();
    // Stable sort by version, mirroring `sortedBy { it.version }`.
    // NaN versions never occur (constants); total_cmp keeps it deterministic.
    run_indices.sort_by(|a, b| {
        versions[*a as usize].total_cmp(&versions[*b as usize])
    });
    MigrationPlan {
        strategy,
        run_indices,
    }
}

/// Per-item source-id remap: pairs apply sequentially, like repeated
/// `updateSourceId` calls (a later pair can rename an earlier result).
pub fn remap_source_id(id: i64, pairs: &[MigrationSourceIdPair]) -> i64 {
    let mut current = id;
    for pair in pairs {
        if current == pair.old_id {
            current = pair.new_id;
        }
    }
    current
}

/// Format an `i64` into a stack buffer with zero heap allocation.
#[inline]
fn fmt_i64_stack(v: i64, buf: &mut [u8; 24]) -> &str {
    use std::io::Write;
    let mut cur = std::io::Cursor::new(&mut buf[..]);
    let _ = write!(cur, "{v}");
    let len = cur.position() as usize;
    std::str::from_utf8(&buf[..len]).expect("ascii digits")
}

/// Every row's source id remapped in one crossing.
///
/// Composes `pairs` backward into a single `O(M)` hash lookup table so the
/// batch runs in `O(N + M)` instead of `O(N * M)`, preserving chained renames
/// and cycles identically to sequential [`remap_source_id`].
pub fn remap_source_ids_batch(mut ids: Vec<i64>, pairs: Vec<MigrationSourceIdPair>) -> Vec<i64> {
    if pairs.is_empty() || ids.is_empty() {
        return ids;
    }
    if pairs.len() <= 4 {
        for id in &mut ids {
            *id = remap_source_id(*id, &pairs);
        }
        return ids;
    }
    let mut composed = std::collections::HashMap::with_capacity(pairs.len());
    for pair in pairs.iter().rev() {
        let dest = composed.get(&pair.new_id).copied().unwrap_or(pair.new_id);
        composed.insert(pair.old_id, dest);
    }
    for id in &mut ids {
        if let Some(&mapped) = composed.get(id) {
            *id = mapped;
        }
    }
    ids
}

/// Pinned-source set after sequential renames. Mirrors Kotlin
/// `pinned.minus(old).plus(new)` on an insertion-ordered set: a renamed
/// entry moves to the end; renaming onto an existing entry just removes
/// the old one; absent old ids change nothing.
///
/// Uses a hash-indexed tombstone table so deduplication and sequential renames
/// run in `O(N + M)` instead of `O(N^2 + N * M)`.
pub fn remap_pinned_sources_batch(
    pinned: Vec<String>,
    pairs: Vec<MigrationSourceIdPair>,
) -> Vec<String> {
    let mut slots: Vec<Option<String>> = Vec::with_capacity(pinned.len() + pairs.len());
    let mut pos_map: std::collections::HashMap<String, usize> =
        std::collections::HashMap::with_capacity(pinned.len());
    for entry in pinned {
        if !pos_map.contains_key(&entry) {
            let idx = slots.len();
            pos_map.insert(entry.clone(), idx);
            slots.push(Some(entry));
        }
    }
    let mut old_buf = [0u8; 24];
    let mut new_buf = [0u8; 24];
    for pair in &pairs {
        let old = fmt_i64_stack(pair.old_id, &mut old_buf);
        if let Some(old_pos) = pos_map.remove(old) {
            slots[old_pos] = None;
            let new_str = fmt_i64_stack(pair.new_id, &mut new_buf);
            if !pos_map.contains_key(new_str) {
                let idx = slots.len();
                let owned = new_str.to_owned();
                pos_map.insert(owned.clone(), idx);
                slots.push(Some(owned));
            }
        }
    }
    slots.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn pair(old_id: i64, new_id: i64) -> MigrationSourceIdPair {
        MigrationSourceIdPair { old_id, new_id }
    }

    #[test]
    fn initial_runs_only_always() {
        let plan = plan_migration_batch(0, 82, vec![71.0, ALWAYS, 82.0, ALWAYS]);
        assert_eq!(plan.strategy, STRATEGY_INITIAL);
        assert_eq!(plan.run_indices, vec![1, 3]);
    }

    #[test]
    fn noop_when_not_upgrading() {
        for (old, new) in [(82, 82), (82, 80)] {
            let plan = plan_migration_batch(old, new, vec![ALWAYS, 82.0]);
            assert_eq!(plan.strategy, STRATEGY_NOOP);
            assert!(plan.run_indices.is_empty());
        }
    }

    #[test]
    fn range_is_old_exclusive_new_inclusive_sorted() {
        let plan = plan_migration_batch(70, 82, vec![82.0, 70.0, ALWAYS, 71.5, 83.0]);
        assert_eq!(plan.strategy, STRATEGY_RANGE);
        // 70 excluded, 83 excluded, 71.5 truncates to 71, order by version.
        assert_eq!(plan.run_indices, vec![2, 3, 0]);
    }

    #[test]
    fn pinned_rename_moves_to_end() {
        let out = remap_pinned_sources_batch(
            vec!["1".into(), "2".into(), "3".into()],
            vec![pair(1, 9), pair(2, 3), pair(7, 8)],
        );
        assert_eq!(out, vec!["3".to_string(), "9".to_string()]);
    }

    proptest! {
        #[test]
        fn plan_batch_equals_per_item(
            old in -2i32..90,
            new in -2i32..90,
            versions in prop::collection::vec(
                prop_oneof![Just(ALWAYS), -5.0f32..90.0],
                0..40,
            ),
        ) {
            let plan = plan_migration_batch(old, new, versions.clone());
            let mut expected: Vec<i64> = versions.iter().enumerate()
                .filter(|(_, v)| migration_runs(old, new, **v))
                .map(|(i, _)| i as i64).collect();
            expected.sort_by(|a, b| versions[*a as usize].total_cmp(&versions[*b as usize]));
            prop_assert_eq!(plan.run_indices, expected);
        }

        #[test]
        fn remap_batch_equals_per_item(
            ids in prop::collection::vec(-5i64..20, 0..50),
            pairs in prop::collection::vec((-5i64..20, -5i64..20), 0..8),
        ) {
            let pairs: Vec<_> = pairs.into_iter().map(|(o, n)| pair(o, n)).collect();
            let batch = remap_source_ids_batch(ids.clone(), pairs.clone());
            let per_item: Vec<_> = ids.iter().map(|id| remap_source_id(*id, &pairs)).collect();
            prop_assert_eq!(batch, per_item);
        }

        #[test]
        fn pinned_batch_equals_sequential(
            pinned in prop::collection::vec(0i64..10, 0..20),
            pairs in prop::collection::vec((0i64..10, 0i64..10), 0..6),
        ) {
            let pinned: Vec<String> = pinned.iter().map(|i| i.to_string()).collect();
            let pairs: Vec<_> = pairs.into_iter().map(|(o, n)| pair(o, n)).collect();
            let batch = remap_pinned_sources_batch(pinned.clone(), pairs.clone());
            // Sequential one-pair-at-a-time application must agree. The
            // production input is a Kotlin Set, so start from the deduped set.
            let mut seq = remap_pinned_sources_batch(pinned, vec![]);
            for p in &pairs {
                seq = remap_pinned_sources_batch(seq, vec![*p]);
            }
            prop_assert_eq!(batch, seq);
        }
    }
}
