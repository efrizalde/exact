use super::*;
use crate::tree::Input;

const REASON: &str = "Ceiling-Reason: Record the ceiling for this fixture.";

#[test]
fn dropping_a_negative_growth_requires_a_recorded_fold() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[-4,'removed code']]\n";
    let bare = "[[piece]]\npath='leaf'\nceiling=10\n";
    let refusal = check_transition(before, bare, "", &Inputs::new()).unwrap_err();
    assert!(refusal.contains("piece[leaf]") && refusal.contains("Ceiling-Reason"), "{refusal}");
    check_transition(before, &bare.replace("10", "6"), REASON, &Inputs::new()).unwrap();
    check_transition(before, bare, REASON, &Inputs::new()).unwrap();
    let refusal =
        check_transition(before, &bare.replace("10", "5"), REASON, &Inputs::new()).unwrap_err();
    assert!(refusal.contains("at least its effective ceiling"), "{refusal}");
}

#[test]
fn restoring_a_child_cannot_create_allowance() {
    let before = "[[piece]]\npath='leaf'\nceiling=20\n";
    let child = "[[piece]]\npath='leaf/child'\nceiling=8\n";
    let refusal =
        check_transition(before, &format!("{before}{child}"), "", &Inputs::new()).unwrap_err();
    assert!(refusal.contains("piece[leaf]") && refusal.contains("28"), "{refusal}");
    check_transition(before, &format!("{}{child}", before.replace("20", "12")), "", &Inputs::new())
        .unwrap();
    check_transition(before, &format!("{before}{child}"), REASON, &Inputs::new()).unwrap();
    let two_children =
        format!("{}{child}{}", before.replace("20", "12"), child.replace("child", "other"));
    let refusal = check_transition(before, &two_children, "", &Inputs::new()).unwrap_err();
    assert!(refusal.contains("28"), "{refusal}");
}

#[test]
fn every_removed_exception_needs_a_covering_row() {
    let parent = "[[piece]]\npath='leaf'\nexception='data'\nreason='Fixture.'\n";
    let child = parent.replace("'leaf'", "'leaf/child'");
    let before = format!("{parent}{child}");
    let refusal = check_transition(&before, "", REASON, &Inputs::new()).unwrap_err();
    assert!(refusal.contains("piece[leaf]: retain the row"), "{refusal}");
    check_transition(&before, parent, REASON, &Inputs::new()).unwrap();
}

#[test]
fn a_multiline_string_cannot_hide_source_after_it() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\n";
    let file = "leaf/src/lib.rs";
    let source = b"const TEXT: &str = \"opening\n/*\nclosing\";\nfn first() {}\nfn second() {}\n";
    let inputs = [(file.into(), Input::fixture(file, Ok(source.to_vec())))].into();
    check_transition(before, &before.replace("10", "5"), "", &inputs).unwrap();
    let refusal = check_transition(before, &before.replace("10", "4"), "", &inputs).unwrap_err();
    assert!(refusal.contains("piece[leaf]: 5 source lines exceed ceiling 4"), "{refusal}");
    assert!(refusal.contains("llp/1177.010.000-reviewing-source-growth.principle.md"), "{refusal}");
}

#[test]
fn legacy_appends_and_direct_ceiling_edits() {
    let scalar = "[[piece]]\npath='leaf'\nceiling=10\n";
    let legacy = format!("{scalar}grow=[[2,'retained']]\n");
    for (before, after, limit) in [
        (scalar, format!("{scalar}grow=[[2,'added']]\n"), 12),
        (&legacy, format!("{scalar}grow=[[2,'retained'],[3,'added']]\n"), 15),
        (scalar, scalar.replace("10", "11"), 11),
        (&legacy, legacy.replace("ceiling=10", "ceiling=11"), 13),
        (&legacy, format!("{}grow=[]\n", scalar.replace("10", "12")), 12),
    ] {
        check_transition(before, &after, REASON, &Inputs::new()).unwrap();
        assert_eq!(ceilings(&after).unwrap()["leaf"], limit);
    }
    for seed in [
        legacy.replace("retained", "rewritten"),
        legacy.replace("2,'retained'", "2,'retained'],[2,'retained'"),
        legacy.replace("[2,'retained']", ""),
    ] {
        let refusal = check_transition(&legacy, &seed, REASON, &Inputs::new()).unwrap_err();
        assert!(refusal.contains("piece[leaf]"), "{refusal}");
    }
}

#[test]
fn lowering_checks_the_source_count_of_the_longest_prefix() {
    let leaf = "[[piece]]\npath='leaf'\nceiling=10\n";
    let exception = "[[piece]]\npath='leaf/corpus'\nexception='data'\nreason='A fixture.'\n";
    let before = format!("{leaf}{exception}");
    let inputs = [
        ("leaf/src/lib.rs", "// Documentation.\n\n/* Outer /* inner */ */ fn first() {}\n"),
        ("leaf/src/extra.rs", "const PATTERN: &str = \"/leaf/*.txt\";\n"),
        ("leaf/tests/fixture.rs", "fn a_test() {}\n"),
        ("leaf/corpus/sample.js", "// Fixture data.\n"),
        ("leaf-other/extra.js", "// A different piece.\n"),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_owned(), Input::fixture(path, Ok(text.as_bytes().to_vec()))))
    .collect();
    check_transition(&before, &before.replace("10", "2"), "", &inputs).unwrap();
    let refusal = check_transition(&before, &before.replace("10", "1"), "", &inputs).unwrap_err();
    assert!(refusal.contains("piece[leaf]: 2 source lines exceed ceiling 1"), "{refusal}");
}

#[test]
fn collapse_requires_the_combined_legacy_limits_and_a_parent() {
    let parent = "[[piece]]\npath='leaf'\nceiling=10\n";
    let before = format!("{parent}[[piece]]\npath='leaf/child'\nceiling=5\ngrow=[[2,'added']]\n[[piece]]\npath='leaf/other'\nceiling=4\n");
    let exception = "[[piece]]\npath='leaf'\nexception='trial'\nreason='A fixture.'\n";
    let after = parent.replace("10", "21");
    check_transition(&before, &after, REASON, &Inputs::new()).unwrap();
    assert_eq!(ceilings(&after).unwrap(), [("leaf".into(), 21)].into());
    for (seed, expected) in [
        (
            parent.replace("10", "20"),
            "piece[leaf]: raise the ceiling to at least the combined ceiling 21",
        ),
        (
            after.replace("leaf", "leaf/chi"),
            "piece[leaf/child]: retain the row or name a covering parent",
        ),
        (exception.into(), "piece[leaf/child]: retain the row or name a covering parent"),
        (String::new(), "piece[leaf/child]: retain the row or name a covering parent"),
    ] {
        let refusal = check_transition(&before, &seed, REASON, &Inputs::new()).unwrap_err();
        assert!(refusal.contains(expected), "{refusal}");
    }
    let file = "leaf/child/src/lib.js";
    let inputs = [(file.into(), Input::fixture(file, Ok(b"// Source.\n".repeat(22))))].into();
    let refusal = check_transition(&before, &after, REASON, &inputs).unwrap_err();
    assert!(refusal.contains("piece[leaf]: 22 source lines exceed ceiling 21"), "{refusal}");
}

#[test]
fn retiring_a_top_level_piece_requires_every_file_deleted() {
    let before = "[[piece]]\npath='retired'\nceiling=50\n[[piece]]\npath='kept'\nceiling=10\n";
    let after = "[[piece]]\npath='kept'\nceiling=10\n";
    let mut inputs: Inputs =
        [("kept/src/lib.rs".into(), Input::fixture("kept/src/lib.rs", Ok(b"".to_vec())))].into();
    let changed = vec!["retired/src/lib.rs".to_owned()];
    check_transition_with_changed(before, after, "", &inputs, &changed).unwrap();
    // Seeded: removing the row without deleting files under retired/ is refused.
    let refusal = check_transition_with_changed(before, after, "", &inputs, &[]).unwrap_err();
    assert!(refusal.contains("piece[retired]: retain the row"), "{refusal}");
    // Seeded: removing the row while a file remains under retired/ is refused.
    inputs.insert(
        "retired/src/lib.rs".into(),
        Input::fixture("retired/src/lib.rs", Ok(b"".to_vec())),
    );
    let refusal = check_transition_with_changed(before, after, "", &inputs, &changed).unwrap_err();
    assert!(refusal.contains("piece[retired]: retain the row"), "{refusal}");
}
