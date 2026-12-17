use super::*;

#[test]
fn all_retired_seeds_apply_cleanly_to_production_swift() {
    let reg = registry();
    assert_eq!(reg.schema_version, 1);
    assert_eq!(reg.retired_seeds.len(), 240);

    let swift_dir = crate::root().join("apple/swift");
    let mut covered = BTreeSet::new();
    for file in reg.files() {
        let clean = fs::read_to_string(swift_dir.join(file))
            .unwrap_or_else(|e| panic!("read apple/swift/{file}: {e}"));
        let patched = reg
            .apply_to_source(file, &clean, SeedSelection::All)
            .unwrap_or_else(|e| panic!("apply all patches to {file}: {e}"));
        assert_ne!(patched, clean, "{file} should change when seeded");
        let seeds: BTreeSet<_> = reg
            .patches
            .iter()
            .filter(|p| p.file == file)
            .flat_map(|p| &p.seeds)
            .collect();
        for seed in seeds {
            covered.insert(seed);
            let patched = reg
                .apply_to_source(file, &clean, SeedSelection::Only(seed))
                .unwrap_or_else(|e| panic!("apply single seed {seed} to {file}: {e}"));
            assert!(
                patched.contains(seed),
                "missing seed {seed} in patched {file}"
            );
        }
    }
    assert_eq!(covered, reg.retired_seeds.iter().collect());
}

#[test]
fn seeded_missing_duplicate_and_unknown_patches_are_refused() {
    let reg = registry();
    let err = reg
        .apply_to_source("Applier.swift", "", SeedSelection::Only("no-such-seed"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown W1 Apple Swift seed"), "{err}");

    let head = fs::read_to_string(crate::root().join("apple/swift/Head.swift")).unwrap();
    let missing = head.replace("screen.sessions.first === self", "false");
    let selection = SeedSelection::Only("head-drops-title");
    for (source, count) in [(missing, 0), (format!("{head}\n{head}"), 2)] {
        let err = reg
            .apply_to_source("Head.swift", &source, selection)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(&format!("expected 1 anchor match, found {count}")),
            "{err}"
        );
    }
}
