use super::*;

#[test]
fn edits_at_wraps_include_joining_letters_and_whole_graphemes() {
    let cluster = "e\u{301}";
    let word = "كتَب";
    let text = format!("{cluster}{word}  z");
    let state = ParagraphState::new(
        text,
        TextStyle {
            overflow_wrap: OverflowWrap::Anywhere,
            ..Default::default()
        },
        Settings {
            width: LayoutUnit::from_raw(64),
            ..Default::default()
        },
        Epoch(0),
        &mut DeterministicShaper { em: 1. },
        None,
    )
    .unwrap();
    let first = cluster.len();
    let inside = first + "ك".len();
    let end = first + word.len();
    assert!(state.lines().iter().any(|l| l.source.start == inside));
    assert_eq!(state.expanded_edge(1, false), first);
    assert_eq!(state.expanded_edge(first, true), 0);
    assert_eq!(state.expanded_edge(inside, true), first);
    assert_eq!(state.expanded_edge(inside, false), end);
    assert_eq!(state.expanded_edge(end + 1, true), end);
    assert_eq!(state.expanded_edge(end + 1, false), end + 2);
}

#[test]
fn seeded_numbered_restarts_require_a_resolved_prefix() {
    let permits = |prefix: &str| {
        let p = Prepared::new_editable(
            &Items::plain(&format!("{prefix}עברית tail")),
            &[TextStyle {
                white_space: WhiteSpace::PreWrap,
                ..Default::default()
            }],
            Settings::default(),
            &mut DeterministicShaper { em: 1. },
        )
        .unwrap();
        restart(&p, prefix.len()).is_some()
    };
    assert!(permits("L0042  "));
    for prefix in [
        "א0042 ",
        "ب0042 ",
        "L١٢ ",
        "L0,2 ",
        "L0\u{301}2 ",
        "L0042",
        "(L0042 ",
        "\u{2066}L0042 ",
    ] {
        assert!(!permits(prefix), "{prefix:?}");
    }
}
