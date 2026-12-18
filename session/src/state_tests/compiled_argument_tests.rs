use super::*;
use crate::Resolved;

#[test]
fn compiled_argument_edits_replay_the_same_source_and_driver_answers() {
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let source = r#"component App
  view
    column
      Badge(label="a", alpha=0.25)
      Badge(label="b", alpha=0.5)
component Badge
  props
    label: string
    alpha: number
  view
    text label testId=label opacity=alpha
"#;
    std::fs::write(&entry, source).unwrap();
    let made = entry.clone();
    let make = move || exact_core_engine::CoreEngine::from_app(&made, 7);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        Some(app.path()),
        String::new(),
    );
    assert!(matches!(
        state.handle(Op::Open("/".into())).unwrap(),
        Answer::Opened(Ok(_))
    ));
    let opened = state.checkpoint();
    let refused = state
        .handle(Op::EditStyle {
            host: None,
            test_id: Some("b".into()),
            property: "opacity".into(),
            value: "0.75".into(),
            expect: Some("0.25".into()),
        })
        .unwrap();
    assert!(
        matches!(refused, Answer::StyleEdited(Err(_))),
        "{refused:?}"
    );
    assert_eq!(state.checkpoint(), opened);
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), source);
    let edit = |property: &str, value: &str| Op::SetStyle {
        test_id: "b".into(),
        property: property.into(),
        value: value.into(),
    };
    for (property, value) in [("opacity", "0.75"), ("testId", "c")] {
        let result = state.handle(edit(property, value)).unwrap();
        assert!(matches!(result, Answer::StyleSet(Ok(_))), "{result:?}");
    }
    let edited = state.checkpoint();
    let after = source.replace("label=\"b\", alpha=0.5", "label=\"c\", alpha=0.75");
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), after);
    let opacity = |state: &mut State<exact_core_engine::CoreEngine>, id: &str| {
        let Answer::Answered(Answered::Node(node)) = state
            .handle(Op::Sync(Question::Find { test_id: id.into() }))
            .unwrap()
        else {
            panic!("the driver did not answer {id}");
        };
        node.map(|node| {
            state.engine.style_trace(node, "opacity").unwrap()[0]
                .value
                .clone()
        })
    };
    let edited_scene = |state: &mut State<_>| {
        assert_eq!(opacity(state, "a").as_deref(), Some("0.25"));
        assert_eq!(opacity(state, "c").as_deref(), Some("0.75"));
        assert_eq!(opacity(state, "b"), None);
    };
    edited_scene(&mut state);
    assert!(matches!(
        state.handle(Op::Reopen(edited)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), after);
    edited_scene(&mut state);
    assert!(matches!(
        state.handle(Op::Reopen(opened)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), source);
    assert_eq!(opacity(&mut state, "a").as_deref(), Some("0.25"));
    assert_eq!(opacity(&mut state, "b").as_deref(), Some("0.5"));
    assert_eq!(opacity(&mut state, "c"), None);
}

fn badge_state(source: &str) -> (tempfile::TempDir, State<exact_core_engine::CoreEngine>) {
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    let make = move || exact_core_engine::CoreEngine::from_app(&entry, 1);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        Some(app.path()),
        String::new(),
    );
    assert!(matches!(
        state.handle(Op::Open("/".into())).unwrap(),
        Answer::Opened(Ok(_))
    ));
    (app, state)
}

#[test]
fn a_held_selection_edits_the_addressed_call() {
    use exact_session_host::selection::{Query, Selection, Target};
    let source = r#"component App
  view
    column
      Badge(id="a", alpha=0.25)
      Badge(id="b", alpha=0.5)
component Badge
  props
    id: string
    alpha: number
  view
    text id testId=id opacity=alpha margin-top=4
"#;
    let (app, mut state) = badge_state(source);
    let picked = state
        .select(Query::Select(Target::TestId("b".into())))
        .unwrap();
    assert!(
        matches!(picked, Selection::Mounted(selected) if selected.node.test_id.as_deref() == Some("b"))
    );
    let entry = app.path().join("app.contract");
    let edit = |state: &mut State<_>, property: &str, before: &str, value: &str| {
        let answer = state
            .handle(Op::EditStyle {
                host: None,
                test_id: None,
                property: property.into(),
                value: value.into(),
                expect: Some(before.into()),
            })
            .unwrap();
        assert!(matches!(answer, Answer::StyleEdited(Ok(_))), "{answer:?}");
    };
    edit(&mut state, "opacity", "0.5", "0.75");
    let edited = source.replace("alpha=0.5", "alpha=0.75");
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), edited);
    edit(&mut state, "margin-top", "4", "8");
    assert_eq!(
        std::fs::read_to_string(&entry).unwrap(),
        edited.replace("margin-top=4", "margin-top=8")
    );
}

#[test]
fn a_rebound_selection_edits_the_literal_in_its_current_caller() {
    use exact_session_host::selection::{Query, Selection, Target};
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let badge = app.path().join("badge.contract");
    let declaration =
        "component Badge\n  props\n    id: string\n    alpha: number\n  view\n    text id testId=id opacity=alpha\n";
    std::fs::write(&badge, declaration).unwrap();
    let source = r#"use Badge from "./badge.contract"
component App
  view
    column
      Badge(id="a", alpha=0.25)
      Badge(id="b", alpha=0.5)
"#;
    std::fs::write(&entry, source).unwrap();
    let mounted_entry = entry.clone();
    let make = move || exact_core_engine::CoreEngine::from_app(&mounted_entry, 1);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        Some(app.path()),
        String::new(),
    );
    assert!(matches!(
        state.handle(Op::Open("/".into())).unwrap(),
        Answer::Opened(Ok(_))
    ));
    let selected = state
        .select(Query::Select(Target::TestId("b".into())))
        .unwrap();
    assert!(matches!(selected, Selection::Mounted(selected) if selected.node.use_id.is_some()));
    let checkpoint = state.checkpoint();
    let commented = format!("{source}// A trailing comment\n");
    std::fs::write(&entry, &commented).unwrap();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint)).unwrap(),
        Answer::Url(_)
    ));
    let current = state.select(Query::Current).unwrap();
    assert!(
        matches!(current, Selection::Mounted(selected) if selected.node.test_id.as_deref() == Some("b"))
    );
    let request = Op::EditStyle {
        host: None,
        test_id: None,
        property: "opacity".into(),
        value: "0.75".into(),
        expect: Some("0.5".into()),
    };
    let checkpoint = state.checkpoint();
    let later = format!("{commented}// A second change\n");
    std::fs::write(&entry, &later).unwrap();
    let refusal = state.handle(request.clone()).unwrap();
    assert!(
        matches!(refusal, Answer::StyleEdited(Err(_))),
        "{refusal:?}"
    );
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), later);
    assert_eq!(state.checkpoint(), checkpoint);
    std::fs::write(&entry, &commented).unwrap();
    let edit = state.handle(request).unwrap();
    assert!(matches!(edit, Answer::StyleEdited(Ok(_))), "{edit:?}");
    assert_eq!(
        std::fs::read_to_string(&entry).unwrap(),
        commented.replace("alpha=0.5", "alpha=0.75")
    );
    // The accepted edit keeps its own selection: a held read and a second held edit follow.
    for (before, after) in [("0.75", "0.9"), ("0.9", "0.25")] {
        let shown = state.handle(Op::Show(None)).unwrap();
        assert!(
            matches!(&shown, Answer::Shown(Ok(Some((_, Selection::Mounted(selected)))))
                if selected.node.test_id.as_deref() == Some("b")),
            "{shown:?}"
        );
        let edit = state
            .handle(Op::EditStyle {
                host: None,
                test_id: None,
                property: "opacity".into(),
                value: after.into(),
                expect: Some(before.into()),
            })
            .unwrap();
        assert!(matches!(edit, Answer::StyleEdited(Ok(_))), "{edit:?}");
        assert_eq!(
            std::fs::read_to_string(&entry).unwrap(),
            commented.replace("alpha=0.5", &format!("alpha={after}"))
        );
    }
    assert_eq!(std::fs::read_to_string(badge).unwrap(), declaration);
}

#[test]
fn why_cites_the_turn_that_mounted_the_second_use() {
    let source = r#"component App
  state show = false
  action reveal
    show = true
  view
    column
      button "show" testId="show" press=reveal
      Badge(id="a")
      if show
        Badge(id="b")
component Badge
  props
    id: string
  view
    text id testId=id
"#;
    let (_app, mut state) = badge_state(source);
    let Answer::Answered(Answered::Node(Some(reveal))) = state
        .handle(Op::Sync(Question::Find {
            test_id: "show".into(),
        }))
        .unwrap()
    else {
        panic!("the reveal button is absent")
    };
    state
        .handle(Op::Input(Event::Press { node: reveal }))
        .unwrap();
    let crate::api::Why::Node(a) = state.why("a").unwrap() else {
        panic!("a is absent")
    };
    let crate::api::Why::Node(b) = state.why("b").unwrap() else {
        panic!("b is absent")
    };
    assert_eq!(a.mount.site, b.mount.site);
    assert_eq!(a.mount.keys, b.mount.keys);
    assert_ne!(a.mount, b.mount);
    assert!(b.mounted.as_ref().unwrap().turn > a.mounted.as_ref().unwrap().turn);
}

#[test]
fn reordered_calls_in_the_entry_stale_a_selection_of_an_imported_body() {
    use exact_session_host::selection::{Query, Selection, Target};

    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let source = r#"use Badge from "./badge.contract"
component App
  view
    column
      Badge(id="a", alpha=0.5)
      Badge(id="b", alpha=0.5)
"#;
    std::fs::write(&entry, source).unwrap();
    std::fs::write(
        app.path().join("badge.contract"),
        "component Badge\n  props\n    id: string\n    alpha: number\n  view\n    text id testId=id opacity=alpha\n",
    )
    .unwrap();
    let path = entry.clone();
    let make = move || exact_core_engine::CoreEngine::from_app(&path, 1);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        Some(app.path()),
        String::new(),
    );
    state.handle(Op::Open("/".into())).unwrap();
    assert!(matches!(
        state.select(Query::Select(Target::TestId("b".into()))).unwrap(),
        Selection::Mounted(selected) if selected.node.test_id.as_deref() == Some("b") && selected.node.use_id.is_some()
    ));
    let checkpoint = state.checkpoint();
    let appended = format!("{source}\n// end of view\n");
    std::fs::write(&entry, &appended).unwrap();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint.clone())).unwrap(),
        Answer::Url(_)
    ));
    assert!(matches!(
        state.select(Query::Current).unwrap(),
        Selection::Mounted(selected) if selected.node.test_id.as_deref() == Some("b") && selected.node.use_id.is_some()
    ));
    assert_eq!(state.checkpoint(), checkpoint);
    let reversed = appended.replace(
        "Badge(id=\"a\", alpha=0.5)\n      Badge(id=\"b\", alpha=0.5)",
        "Badge(id=\"b\", alpha=0.5)\n      Badge(id=\"a\", alpha=0.5)",
    );
    assert_eq!(reversed.len(), appended.len());
    assert_ne!(reversed, appended);
    std::fs::write(&entry, &reversed).unwrap();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint.clone())).unwrap(),
        Answer::Url(_)
    ));
    let result = state
        .handle(Op::EditStyle {
            host: None,
            test_id: None,
            property: "opacity".into(),
            value: "0.75".into(),
            expect: Some("0.5".into()),
        })
        .unwrap();
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), reversed);
    assert!(matches!(result, Answer::StyleEdited(Err(_))), "{result:?}");
    assert!(
        matches!(state.select(Query::Current).unwrap(), Selection::Stale(stale)
        if stale.reason == exact_session_host::selection::Stale::ComponentUse
            && stale.file == "app.contract" && stale.from_revision != stale.to_revision)
    );
    assert_eq!(state.checkpoint(), checkpoint);
}

#[test]
fn an_explicit_id_replays_a_shared_declaration_edit() {
    let source = r#"component App
  view
    column
      Badge(id="a")
      Badge(id="b")
component Badge
  props
    id: string
  view
    text id testId=id margin-top=4
"#;
    let (app, mut state) = badge_state(source);
    let before = state.checkpoint();
    let result = state
        .handle(Op::SetStyle {
            test_id: "b".into(),
            property: "margin-top".into(),
            value: "8".into(),
        })
        .unwrap();
    assert!(matches!(result, Answer::StyleSet(Ok(_))), "{result:?}");
    let after = state.checkpoint();
    assert!(matches!(
        state.handle(Op::Reopen(after)).unwrap(),
        Answer::Url(_)
    ));
    let entry = app.path().join("app.contract");
    assert_eq!(
        std::fs::read_to_string(&entry).unwrap(),
        source.replace("margin-top=4", "margin-top=8")
    );
    for id in ["a", "b"] {
        let Answer::Answered(Answered::Node(Some(node))) = state
            .handle(Op::Sync(Question::Find { test_id: id.into() }))
            .unwrap()
        else {
            panic!("{id} is absent")
        };
        assert_eq!(
            state.engine.style_trace(node, "margin_top").unwrap()[0].value,
            "8px"
        );
    }
    assert!(matches!(
        state.handle(Op::Reopen(before)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(std::fs::read_to_string(entry).unwrap(), source);
}

#[test]
fn a_shared_selection_refuses_ambiguous_outer_calls_and_rebinds_a_unique_inner_call() {
    use exact_session_host::selection::{Query, Selection, Stale, Target};

    let source = r#"use Panel, Badge from "./panel.contract"
component App
  view
    column
      text "Editor" testId="editor" opacity=1
      Panel(id="a")
      Panel(id="b")
"#;
    let panel = r#"component Panel
  props
    id: string
  view
    column
      Badge(id=id)
component Badge
  props
    id: string
  view
    text id testId=id
"#;
    let single_inner_call = source.replace("Panel(id=\"a\")", "Badge(id=\"a\")");
    let removed_selected_call = source.replace("Panel(id=\"b\")", "Badge(id=\"b\")");
    let replaced_enclosing_call = single_inner_call.replace("Panel(id=\"b\")", "Panel(id=\"c\")");
    let reversed = source.replace(
        "Panel(id=\"a\")\n      Panel(id=\"b\")",
        "Panel(id=\"b\")\n      Panel(id=\"a\")",
    );
    let inserted = single_inner_call.replace(
        "      Panel(id=\"b\")",
        "      Badge(id=\"first\")\n      Panel(id=\"b\")",
    );
    for (before, changed, edit, unique) in [
        (source, &reversed, false, false),
        (source, &removed_selected_call, false, false),
        (
            single_inner_call.as_str(),
            &replaced_enclosing_call,
            false,
            false,
        ),
        (single_inner_call.as_str(), &inserted, false, true),
        (source, &reversed, true, false),
    ] {
        let app = tempfile::tempdir().unwrap();
        let entry = app.path().join("app.contract");
        let caller = app.path().join("panel.contract");
        std::fs::write(&entry, before).unwrap();
        std::fs::write(&caller, panel).unwrap();
        let path = entry.clone();
        let make = move || exact_core_engine::CoreEngine::from_app(&path, 1);
        let mut state = State::new(
            make().unwrap(),
            Box::new(make),
            Some(app.path()),
            String::new(),
        );
        assert!(matches!(
            state.handle(Op::Open("/".into())).unwrap(),
            Answer::Opened(Ok(_))
        ));
        let picked = state
            .select(Query::Select(Target::TestId("b".into())))
            .unwrap();
        let Selection::Mounted(picked) = picked else {
            panic!("{picked:?}")
        };
        assert_eq!(picked.node.test_id.as_deref(), Some("b"));
        assert!(picked.node.use_id.is_some());
        assert_eq!(picked.node.keys, Some(vec![]));
        let checkpoint = state.checkpoint();
        assert_eq!(
            state.select(Query::Current).unwrap(),
            Selection::Mounted(picked.clone())
        );
        assert_eq!(
            state
                .select(Query::Select(Target::Node(picked.node.node.unwrap())))
                .unwrap(),
            Selection::Mounted(picked.clone())
        );
        assert_eq!(state.checkpoint(), checkpoint);
        assert_ne!(changed, before);
        std::fs::write(&entry, changed).unwrap();
        let checkpoint = if edit {
            let result = state
                .handle(Op::SetStyle {
                    test_id: "editor".into(),
                    property: "opacity".into(),
                    value: "0.5".into(),
                })
                .unwrap();
            assert!(matches!(result, Answer::StyleSet(Ok(_))), "{result:?}");
            state.checkpoint()
        } else {
            assert!(matches!(
                state.handle(Op::Reopen(checkpoint.clone())).unwrap(),
                Answer::Url(_)
            ));
            checkpoint
        };
        let current = state.select(Query::Current).unwrap();
        if unique {
            let Selection::Mounted(current) = current else {
                panic!("{current:?}")
            };
            assert_eq!(current.place, picked.place);
            assert_eq!(current.node.test_id, picked.node.test_id);
            assert_ne!(current.node.use_id, picked.node.use_id);
        } else {
            assert!(
                matches!(&current, Selection::Stale(stale)
                if stale.reason == Stale::ComponentUse && stale.from_revision != stale.to_revision),
                "{current:?}"
            );
        }
        assert_eq!(state.checkpoint(), checkpoint);
        assert_eq!(std::fs::read_to_string(caller).unwrap(), panel);
        if edit {
            let collision = source.replace("Panel(id=\"b\")", "Panel(id=\"editor\")");
            std::fs::write(&entry, &collision).unwrap();
            let refused = crate::edit::check(app.path(), "editor", "opacity", "0.5").unwrap_err();
            assert!(refused.message().contains("computed component argument"));
            assert_eq!(std::fs::read_to_string(entry).unwrap(), collision);
        }
    }
}

#[test]
fn a_design_only_rebuild_rebinds_the_badge_after_two_labels_inline() {
    check_design_only_rebuild(false);
}

#[test]
fn a_design_only_rebuild_stales_an_ambiguous_inner_badge() {
    check_design_only_rebuild(true);
}

fn check_design_only_rebuild(nested: bool) {
    use exact_session_host::selection::{Query, Selection, Target};

    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let design = app.path().join("app.forma");
    let generic = "forma app\n\ntheme\n  appFace: family = serif\n";
    std::fs::write(&design, generic).unwrap();
    std::fs::create_dir(app.path().join("assets")).unwrap();
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../layout/corpus/data/flow-square.ttf"
        ),
        app.path().join("assets/fixture.ttf"),
    )
    .unwrap();
    let source = r#"font "Bundled"
  400 = "assets/fixture.ttf"
component App
  view
    column
      Label(weight=400)
      Label(weight=400)
      Badge(id="first")
      Badge(id="second")
      Badge(id="third")
component Label
  props
    weight: number
  view
    text "Label" font-family="appFace" font-weight=weight
component Badge
  props
    id: string
  view
    text id testId=id
"#;
    let source = if nested {
        source.replace("Badge(id=\"", "Panel(id=\"")
            + "component Panel\n  props\n    id: string\n  view\n    column\n      Badge(id=id)\n"
    } else {
        source.to_owned()
    };
    std::fs::write(&entry, source).unwrap();
    let make = move || exact_core_engine::CoreEngine::from_app(&entry, 1);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        Some(app.path()),
        String::new(),
    );
    state.handle(Op::Open("/".into())).unwrap();
    let Selection::Mounted(before) = state
        .select(Query::Select(Target::TestId("first".into())))
        .unwrap()
    else {
        panic!("the first badge must be selectable");
    };
    let outer_call = |scene: Vec<exact_core_engine::SelectionMount>, id: &str| {
        let (node, _, outer) = scene
            .into_iter()
            .find(|(node, _, _)| node.test_id.as_deref() == Some(id))
            .unwrap();
        assert_eq!(outer.len(), usize::from(nested));
        outer.first().copied().or(node.use_id)
    };
    let old_call = outer_call(state.engine.selection_scene(), "first");
    assert_eq!(old_call, Some(2));
    let checkpoint = state.checkpoint();
    std::fs::write(design, generic.replace("serif", "\"Bundled\"")).unwrap();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint.clone())).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(
        outer_call(state.engine.selection_scene(), "third"),
        old_call
    );
    let current = state.select(Query::Current).unwrap();
    if nested {
        assert!(
            matches!(&current, Selection::Stale(stale)
        if stale.reason == exact_session_host::selection::Stale::ComponentUse),
            "{current:?}"
        );
    } else {
        assert!(
            matches!(&current, Selection::Mounted(after)
    if after.node.test_id.as_deref() == Some("first")
        && after.node.use_id == Some(0) && after.place == before.place),
            "{current:?}"
        );
    }
    assert_eq!(state.checkpoint(), checkpoint);
}

#[test]
fn held_caller_ancestry_survives_token_edits_visibility_and_comments() {
    use exact_session_host::selection::{Absence, Query, Selection, Target};

    for (token, hide, caller_comment) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let app = tempfile::tempdir().unwrap();
        let entry = app.path().join("app.contract");
        let footer = app.path().join("footer.contract");
        std::fs::write(&footer, "component Footer\n  view\n    text \"Footer\"\n").unwrap();
        std::fs::write(
            app.path().join("badge.contract"),
            "component Badge\n  props\n    id: string\n  view\n    text id testId=id\n",
        )
        .unwrap();
        let design = app.path().join("app.forma");
        std::fs::write(&design, "forma app\n\ntheme\n  badge.ink = #111111\n").unwrap();
        std::fs::write(
            &entry,
            r#"use Badge from "./badge.contract"
use Footer from "./footer.contract"
component App
  state shown = true
  action toggle
    shown = !shown
  view
    column
      text "Status" color="badge.ink"
      button "Toggle" testId="toggle" press=toggle
      Badge(id="sibling")
      if shown
        Panel()
      Footer()
component Panel
  view
    column
      Badge(id="x")
"#,
        )
        .unwrap();
        let mounted_entry = entry.clone();
        let make = move || exact_core_engine::CoreEngine::from_app(&mounted_entry, 1);
        let mut state = State::new(
            make().unwrap(),
            Box::new(make),
            Some(app.path()),
            String::new(),
        );
        state.handle(Op::Open("/".into())).unwrap();
        if token {
            let edited = state
                .handle(Op::Sync(Question::SetToken {
                    name: "badge.ink".into(),
                    value: "#222222".into(),
                }))
                .unwrap();
            assert!(matches!(edited, Answer::Answered(_)), "{edited:?}");
            assert!(std::fs::read_to_string(&design)
                .unwrap()
                .contains("#222222"));
        }
        let Selection::Mounted(before) = state
            .select(Query::Select(Target::TestId("x".into())))
            .unwrap()
        else {
            panic!("the nested badge must be selectable");
        };
        assert!(before.node.use_id.is_some());
        if hide {
            let button = state
                .engine
                .scene()
                .iter()
                .find(|node| node.test_id.as_deref() == Some("toggle"))
                .unwrap()
                .node
                .unwrap();
            state
                .handle(Op::Input(Event::Press { node: button }))
                .unwrap();
            assert_eq!(
                state.select(Query::Current).unwrap(),
                Selection::Absent {
                    reason: Absence::NotMounted
                }
            );
        }
        let (file, comment) = if caller_comment {
            (&entry, "// Badge(id=\"x\")\n")
        } else {
            (&footer, "// Footer label\n")
        };
        let text = std::fs::read_to_string(file).unwrap();
        std::fs::write(file, format!("{text}{comment}")).unwrap();
        let checkpoint = state.checkpoint();
        assert!(matches!(
            state.handle(Op::Reopen(checkpoint.clone())).unwrap(),
            Answer::Url(_)
        ));
        let current = state.select(Query::Current).unwrap();
        if hide {
            assert_eq!(
                current,
                Selection::Absent {
                    reason: Absence::NotMounted
                }
            );
        } else {
            assert!(
                matches!(&current, Selection::Mounted(after) if after.node.test_id == before.node.test_id
                && after.place == before.place && after.node.keys == before.node.keys),
                "{current:?}"
            );
        }
        assert_eq!(state.checkpoint(), checkpoint);
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_comment_in_a_third_file_rebinds_shared_siblings_with_one_scan() {
    use exact_session_host::selection::{Query, Selection, Target};

    for (siblings, generated_child) in [(50, false), (50, true), (400, false), (400, true)] {
        let app = tempfile::tempdir().unwrap();
        std::fs::write(
            app.path().join("badge.contract"),
            "component Badge\n  props\n    id: string\n  view\n    text id testId=id\n",
        )
        .unwrap();
        let path = app.path().join("footer.contract");
        let footer = "component Footer\n  view\n    text \"Footer\"\n";
        std::fs::write(&path, footer).unwrap();
        let entry = app.path().join("app.contract");
        let mut source = String::from(
            r#"use Badge from "./badge.contract"
use Footer from "./footer.contract"
component App
  view
    column
"#,
        );
        for i in 0..siblings {
            source.push_str(&format!("      Badge(id=\"badge-{i}\")\n"));
        }
        source.push_str("      Footer()\n");
        if generated_child {
            source.push_str("      button \"Action\" testId=\"action\"\n");
        }
        std::fs::write(&entry, source).unwrap();
        let make = move || exact_core_engine::CoreEngine::from_app(&entry, 1);
        let mut state = State::new(
            make().unwrap(),
            Box::new(make),
            Some(app.path()),
            String::new(),
        );
        state.handle(Op::Open("/".into())).unwrap();
        let target = if generated_child {
            "action".to_owned()
        } else {
            format!("badge-{}", siblings - 1)
        };
        let Selection::Mounted(before) = state
            .select(Query::Select(Target::TestId(target.clone())))
            .unwrap()
        else {
            panic!("the last call must be mounted");
        };
        assert_eq!(before.node.use_id.is_some(), !generated_child);
        if generated_child {
            assert!(
                state
                    .engine
                    .scene()
                    .iter()
                    .filter(|node| node.use_id.is_some())
                    .count()
                    >= siblings
            );
            let sites = state.engine.development_locations().unwrap().0;
            assert_eq!(
                sites
                    .node_locations()
                    .filter(|(_, location)| location.path == before.place.file
                        && location.range == [before.place.start, before.place.end])
                    .count(),
                2
            );
        }
        let checkpoint = state.checkpoint();
        std::fs::write(path, format!("// Footer label\n{footer}")).unwrap();
        assert!(matches!(
            state.handle(Op::Reopen(checkpoint.clone())).unwrap(),
            Answer::Url(_)
        ));

        // The caller and declaration tables plus one pass over the mounted records.
        // Each mounted node is visited once in each tree, with no point reads.
        let (site_rows, mounted_nodes) = if generated_child {
            (5, siblings + 4)
        } else {
            (2, siblings + 2)
        };
        let caller_rows = if generated_child { 0 } else { siblings + 1 };
        let bound = [caller_rows + site_rows, mounted_nodes, 0];
        let node_bound = 2 * mounted_nodes;
        for rescan in [false, true] {
            state.seed_selection_rescan = rescan;
            state.selection_work.set([0; 3]);
            state.engine.take_development_visits();
            let started = std::time::Instant::now();
            let current = state.select(Query::Current).unwrap();
            let elapsed = started.elapsed();
            let work = state.selection_work.get();
            let visits = state.engine.take_development_visits();
            let Selection::Mounted(after) = current else {
                panic!("{current:?}");
            };
            assert_eq!(after.node.test_id.as_deref(), Some(target.as_str()));
            assert_eq!(after.place, before.place);
            assert_eq!(after.node.keys, before.node.keys);
            assert_ne!(after.source_revision, before.source_revision);
            assert_eq!(state.checkpoint(), checkpoint);
            eprintln!("{siblings} siblings, rescan {rescan}: {work:?} table rows, mount records, and point reads, {visits} node visits, bound {node_bound}, {elapsed:?}");
            assert_eq!(visits <= node_bound, !rescan);
            assert_eq!(work, bound);
            assert_eq!(visits, node_bound + usize::from(rescan) * mounted_nodes);
        }
    }
}

#[test]
fn deleting_the_first_of_three_identical_calls_stales_its_selection() {
    use exact_session_host::selection::Stale;
    let source = "component App\n  view\n    column\n      Badge()\n      Badge()\n      Badge()\ncomponent Badge\n  view\n    text \"Badge\" testId=\"badge\"\n";
    let (app, mut state) = badge_state(source);
    let scene = state.engine.scene();
    let badges: Vec<_> = scene
        .iter()
        .filter(|n| n.test_id.as_deref() == Some("badge"))
        .collect();
    assert_eq!(badges.len(), 3);
    assert!(badges.iter().all(|n| n.use_id.is_some()));
    let checkpoint = select_number(&mut state, badges[0].node.unwrap());
    std::fs::write(
        app.path().join("app.contract"),
        source.replacen("      Badge()\n", "", 1),
    )
    .unwrap();
    assert_stale_after_reopen(&mut state, &checkpoint, Stale::ComponentUse);
}

#[test]
fn deleting_the_first_identical_declaration_stales_its_selection() {
    use exact_session_host::selection::Stale;
    let (app, mut state) = badge_state("component App\n  view\n    text \"Before\"\n");
    let entry = app.path().join("app.contract");
    std::fs::write(&entry, "use Badge from \"./badge.contract\"\ncomponent App\n  view\n    column\n      Badge()\n      Badge()\n").unwrap();
    let badge = app.path().join("badge.contract");
    let text = "component Badge\n  view\n    column\n      text \"x\"\n      text \"x\"\n";
    std::fs::write(&badge, text).unwrap();
    assert!(matches!(
        state.handle(Op::Reopen(state.checkpoint())).unwrap(),
        Answer::Url(_)
    ));
    let scene = state.engine.scene();
    let first = scene
        .iter()
        .find(|n| {
            n.use_id.is_some() && {
                let line = state.engine.located(0, n.site).unwrap().line;
                line == 4
            }
        })
        .expect("first shared text must be mounted");
    let checkpoint = select_number(&mut state, first.node.unwrap());
    std::fs::write(badge, text.replacen("      text \"x\"\n", "", 1)).unwrap();
    assert_stale_after_reopen(&mut state, &checkpoint, Stale::Declaration);
}

fn select_number(state: &mut State<exact_core_engine::CoreEngine>, node: u32) -> String {
    use exact_session_host::selection::{Query, Selection, Target};
    let Selection::Mounted(selected) = state.select(Query::Select(Target::Node(node))).unwrap()
    else {
        panic!("node {node} must be selectable");
    };
    assert_eq!(selected.node.node, Some(node));
    assert!(selected.node.use_id.is_some());
    state.checkpoint()
}

fn assert_stale_after_reopen(
    state: &mut State<exact_core_engine::CoreEngine>,
    checkpoint: &str,
    reason: exact_session_host::selection::Stale,
) {
    use exact_session_host::selection::{Query, Selection};
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint.to_owned())).unwrap(),
        Answer::Url(_)
    ));
    let selection = state.select(Query::Current).unwrap();
    assert!(
        matches!(&selection, Selection::Stale(stale)
        if stale.reason == reason && stale.from_revision != stale.to_revision),
        "{selection:?}"
    );
    assert_eq!(state.checkpoint(), checkpoint);
}

#[test]
fn a_node_added_in_a_third_file_refuses_a_held_argument_edit() {
    use exact_session_host::selection::{Query, Selection, Target};
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let extra = app.path().join("extra.contract");
    let badge = app.path().join("badge.contract");
    let source = r#"use Extra from "./extra.contract"
use Badge from "./badge.contract"
component App
  view
    column
      Extra()
      Badge(id="a", alpha=0.25, beta=0.25)
      Badge(id="b", alpha=0.5, beta=0.5)
"#;
    let declaration = "component Badge\n  props\n    id: string\n    alpha: number\n    beta: number\n  view\n    column\n      text \"head\" opacity=beta\n      text id testId=id opacity=alpha\n";
    std::fs::write(&entry, source).unwrap();
    std::fs::write(&badge, declaration).unwrap();
    let one = "component Extra\n  view\n    column\n      text \"one\"\n";
    std::fs::write(&extra, one).unwrap();
    let mounted_entry = entry.clone();
    let make = move || exact_core_engine::CoreEngine::from_app(&mounted_entry, 1);
    let mut state = State::new(
        make().unwrap(),
        Box::new(make),
        Some(app.path()),
        String::new(),
    );
    state.handle(Op::Open("/".into())).unwrap();
    let selected = state
        .select(Query::Select(Target::TestId("a".into())))
        .unwrap();
    assert!(
        matches!(&selected, Selection::Mounted(selected) if selected.node.use_id.is_some()),
        "{selected:?}"
    );
    let (label, site) = state.style_selection().unwrap();
    let edit = |site: &crate::edit::SelectedSite| {
        let target = crate::edit::StyleTarget {
            test_id: &label,
            place: Some(&site.place),
            expect: Some("0.25"),
            revision: Some(&site.revision),
            component: site.component,
            call: site.call.as_ref(),
        };
        crate::edit::check_target(app.path(), target, "opacity", "0.75", None)
    };
    let control = edit(&site).unwrap();
    assert_eq!(
        control.after,
        source.replace("alpha=0.25, beta=0.25", "alpha=0.75, beta=0.25")
    );
    // A third file gains a node between the held read and the edit's own read.
    let added = format!("{one}      text \"two\"\n");
    std::fs::write(&extra, added).unwrap();
    let refusal = edit(&site).unwrap_err();
    assert!(
        refusal
            .message()
            .contains("The selected declaration changed"),
        "{}",
        refusal.message()
    );
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), source);
    assert_eq!(std::fs::read_to_string(&badge).unwrap(), declaration);
}

#[test]
fn why_after_a_reopen_cites_mount_turns_by_the_rebuilt_plan() {
    let source = r#"component App
  state show = false
  action reveal
    show = true
  view
    column
      button "show" testId="show" press=reveal
      Badge(id="a")
      if show
        Badge(id="b")
component Badge
  props
    id: string
  view
    text id testId=id
"#;
    let (app, mut state) = badge_state(source);
    let Answer::Answered(Answered::Node(Some(reveal))) = state
        .handle(Op::Sync(Question::Find {
            test_id: "show".into(),
        }))
        .unwrap()
    else {
        panic!("the reveal button is absent")
    };
    state
        .handle(Op::Input(Event::Press { node: reveal }))
        .unwrap();
    let mounted = |state: &mut State<_>, id: &str| {
        let crate::api::Why::Node(node) = state.why(id).unwrap() else {
            panic!("{id} is absent")
        };
        node.mounted.as_ref().unwrap().turn
    };
    let (opened, pressed) = (mounted(&mut state, "a"), mounted(&mut state, "b"));
    assert!(pressed > opened);
    let checkpoint = state.checkpoint();
    let inserted = source.replace(
        "      Badge(id=\"a\")\n",
        "      Badge(id=\"z\")\n      Badge(id=\"a\")\n",
    );
    assert_ne!(inserted, source);
    std::fs::write(app.path().join("app.contract"), inserted).unwrap();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(mounted(&mut state, "z"), opened);
    assert_eq!(mounted(&mut state, "a"), opened);
    assert_eq!(mounted(&mut state, "b"), pressed);
}
