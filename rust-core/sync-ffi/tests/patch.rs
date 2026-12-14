use komikku_rust_core::sync_diff::*;
use proptest::prelude::*;
use std::collections::BTreeMap;

proptest! {
    #[test]
    fn minimal_patch_reaches_target(
        a in prop::collection::btree_map(0u8..32, any::<i64>(), 0..20),
        b in prop::collection::btree_map(0u8..32, any::<i64>(), 0..20),
    ) {
        let rows = |m: &BTreeMap<u8, i64>| m.iter().map(|(k,v)| ChapterKey::new(k.to_string(), *v, 0)).collect::<Vec<_>>();
        let base = rows(&a);
        let target = rows(&b);
        let diff = |x, y| {
            let json = komikku_sync::chapter_patch(x, y).unwrap();
            serde_json::from_str::<ChapterPatch>(&json).unwrap()
        };
        let x = serde_json::to_string(&base).unwrap();
        let y = serde_json::to_string(&target).unwrap();
        prop_assert_eq!(diff(x.clone(), x.clone()), ChapterPatch::default());
        let merged = merge_chapters(&base, &target);
        let encoded = merge_chapters_json(&x, &y).unwrap();
        prop_assert_eq!(serde_json::from_str::<Vec<MergedChapterRef>>(&encoded).unwrap(), merged.clone());
        let resolved = resolve_merge(&merged, &base, &target);
        prop_assert_eq!(resolved.len(), a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>().len());
        prop_assert_eq!(chapters_differ_json(&x, &y).unwrap(), a != b);
        let p = diff(x, y);
        let changed = (0u8..32).filter(|k| a.get(k) != b.get(k)).count();
        prop_assert_eq!(p.added.len()+p.removed.len()+p.updated.len(), changed);
        let mut result = apply_patch(&base, &p);
        result.sort_by_key(|r| r.url.parse::<u8>().unwrap());
        prop_assert_eq!(result, target);
    }
}
