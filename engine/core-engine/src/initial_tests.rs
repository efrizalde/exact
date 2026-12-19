use exact_schema::{ControlKind, NodeType, Paragraph, TextStyle};

/// What a product writes out instead of linking matches `exact_schema`'s initial values.
#[test]
fn the_written_initial_values_are_the_kernels() {
    let base = super::viewport::measure_style();
    assert_eq!(base, TextStyle::initial());
    assert_eq!(
        super::viewport::measure_paragraph(base),
        Paragraph::initial(base)
    );
    assert_eq!(
        Some(super::publication::UNNAMED_CONTROL),
        ControlKind::from_parts(NodeType::Control, None, None, false).map(Into::into)
    );
}

/// Each written value is compared: changed, it is not the initial value.
#[test]
fn a_changed_initial_value_is_refused() {
    let kernel = TextStyle::initial();
    let mut base = super::viewport::measure_style();
    base.font_stretch += 1.;
    assert_ne!(base, kernel);
    let mut plain = super::viewport::measure_paragraph(kernel);
    plain.line_clamp += 1;
    assert_ne!(plain, Paragraph::initial(kernel));
}

#[test]
fn engine_retire_step_releases_open_session_incrementally() {
    use exact_engine_api::{Deadlines, Engine, Metrics, StyledPlatform, Verdict, Viewport};
    struct Fixed;
    impl StyledPlatform for Fixed {
        fn measure(&self, _r: &exact_scene::text::Measurement<'_>) -> Metrics {
            Metrics {
                width: 40.,
                height: 16.,
                baseline: 12.,
            }
        }
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract");
    let plan = exact_plan::Plan::decode(&contract::compile_path(&path).unwrap().encode()).unwrap();
    let mut engine = super::CoreEngine::new(
        &plan,
        1,
        super::HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 16.,
            },
            platform: Box::new(Fixed),
            column: exact_core_plan::StyleColumn::Web,
        },
    )
    .unwrap();
    assert_eq!(engine.live_clock(Box::new(|| 100.)), Verdict::Accepted);
    engine.open("/").unwrap();
    assert!(engine.session.is_some());
    let mut steps = 0usize;
    while !engine.retire_step() {
        steps += 1;
        assert!(steps < 10_000);
    }
    assert!(engine.session.is_none());
    assert!(engine.closed.is_none());
    assert!(engine.retire_step());
    assert_eq!(engine.live_clock(Box::new(|| 200.)), Verdict::Ended);
}

#[cfg(exact_host_appkit)]
#[test]
fn opening_follow_end_clamps_before_testing_the_measured_gap() {
    use super::failure_tests::grid_engine;
    use exact_engine_api::Engine;

    for (top, height, expected) in [
        (-1., 359.5, 0.5),
        (0., 359.5, 0.5),
        (90., 180., 90.),
        (179.5, 180., 180.),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  view:
    list listStyle="none" virtualized=true estimated-item-height=90 width=240 height={height} scrollFollowEnd=true scrollTop={top}:
      for i in range(4) key=i:
        row height=90
"#
        ))
        .unwrap();
        let mut engine = grid_engine(&plan, 1, 640.);
        engine.open("/").unwrap();
        engine.prepare_list_viewports().unwrap();
        let session = engine.session.as_ref().unwrap();
        let list = session.virtualized_list_slots()[0];
        assert_eq!(
            session.window_position(list),
            Some((expected, 360. - height))
        );
        assert!(engine.take_revision().unwrap().is_some());
    }
}

#[test]
fn a_list_populated_and_revealed_in_one_turn_publishes_the_requested_row() {
    use super::*;
    use crate::failure_tests::{Host, Op};

    let plan = contract::compile(
        r#"component App
  state count = 0
  action load
    count = 200
    scrollIntoView("feed", 199, block="end", inline="center", behavior="smooth")
  action restore
    scrollIntoView("feed", 199, offset=-7)
  view
    column
      button "Load" press=load testId="load"
      button "Restore" press=restore testId="restore"
      list id="feed" listStyle="none" virtualized=true estimated-item-height=36 width=320 height=180
        for i in range(count) key=i
          view height=36 testId=`item-${i}`
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    host.apply(&Op::Press("load"));
    assert!(host.apply(&Op::Take).starts_with("taken"));
    assert!(host.engine.take_host_commands().is_empty());
    let ack = host.last.take().unwrap();
    assert_eq!(host.engine.acknowledge(ack), Verdict::Accepted);
    let item = host.node("item-199");
    let row = host.scene.parent(item).unwrap();
    let commands = host.engine.take_acknowledged_host_commands(ack);
    if !cfg!(any(
        exact_host_appkit,
        exact_list_reveals,
        target_os = "ios"
    )) {
        assert!(commands.is_empty());
        return;
    }
    assert_eq!(
        commands,
        [HostCommand::Reveal(
            row,
            RevealPosition::Align {
                block: 2,
                inline: 1,
                smooth: true,
            }
        )]
    );

    host.apply(&Op::Press("restore"));
    assert!(host.engine.take_revision().unwrap().is_none());
    assert_eq!(
        host.engine.take_host_commands(),
        [HostCommand::Reveal(
            row,
            RevealPosition::Offset((-7f32).to_bits())
        )]
    );
}

#[cfg(any(exact_host_appkit, target_os = "ios"))]
#[test]
fn select_text_targets_the_newly_presented_field_and_then_the_unchanged_field() {
    use super::*;
    use crate::failure_tests::{Host, Op};

    let plan = contract::compile(
        r#"component App:
  state searching = false
  action find:
    searching = true
    selectText("query")
  view:
    column:
      button "Find" press=find testId="find"
      if searching:
        input id="query" testId="editor" value="Soup" aria-label="Search"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    host.apply(&Op::Press("find"));
    host.apply(&Op::Take);
    assert!(host.engine.take_host_commands().is_empty());
    let ack = host.last.take().unwrap();
    assert_eq!(host.engine.acknowledge(ack), Verdict::Accepted);
    let selection = [HostCommand::SelectText(host.node("editor"))];
    assert_eq!(host.engine.take_acknowledged_host_commands(ack), selection);

    host.apply(&Op::Press("find"));
    assert!(host.engine.take_revision().unwrap().is_none());
    assert_eq!(host.engine.take_host_commands(), selection);
}

#[cfg(exact_host_appkit)]
#[test]
fn computed_icon_names_match_literal_symbols_in_the_window_and_its_rows() {
    use super::failure_tests::grid_engine;
    use super::*;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(
        path.join("app.json"),
        r#"{"app":{"id":"dev.test.icons","name":"Icons"},"host":{"macos":{}}}"#,
    )
    .unwrap();
    std::fs::write(path.join("app.forma"), "forma t\n\ntheme\n  ink = #000000\n\nicons\n  icon.reply = icon(sf \"bubble.left\")\n  icon.saved = icon(sf \"star.fill\")\n").unwrap();
    let source = path.join("app.contract");
    std::fs::write(
        &source,
        r#"component App
  state name = "reply"
  action save
    name = "saved"
  view
    column
      button press=save testId="save"
        text "Save"
      image "symbol:icon.reply"
      image `symbol:icon.${name}`
      for i in range(2) key=i
        image `symbol:icon.${i == 0 ? name : "saved"}`
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&source).unwrap();
    assert_eq!(plan.icons.len(), 2);
    let mut host = grid_engine(&plan, 7, 480.);
    host.open("/").unwrap();
    let h = host.take_revision().unwrap().unwrap().header;
    assert_eq!(
        host.acknowledge(Acknowledgement::new(7, h.revision, h.generation)),
        Verdict::Accepted
    );
    let sources = |host: &CoreEngine| {
        let mut icons: Vec<_> = host
            .image_and_vector_rows()
            .unwrap()
            .0
            .into_iter()
            .map(|im| im.source)
            .collect();
        icons.sort();
        icons
    };
    assert_eq!(
        sources(&host),
        ["bubble.left", "bubble.left", "bubble.left", "star.fill"]
    );
    let Answered::Node(Some(node)) = host
        .sync(Question::Find {
            test_id: "save".into(),
        })
        .unwrap()
    else {
        panic!("missing Save")
    };
    assert_eq!(host.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(host.run(), Verdict::Accepted);
    #[cfg(exact_canvas_images)]
    assert!(host.take_revision().unwrap().is_some());
    assert_eq!(
        sources(&host),
        ["bubble.left", "star.fill", "star.fill", "star.fill"]
    );
}

#[cfg(any(exact_host_appkit, target_os = "ios"))]
#[test]
fn ordered_range_replacement_resolves_the_newly_mounted_editor() {
    use super::*;
    use crate::failure_tests::{Host, Op};
    let plan = contract::compile(
        r#"component App:
  state visible = false
  state draft = "a🌊z"
  action show:
    visible = true
    focus("note")
    setRangeText("note", "x", 1, 3, "end")
    setRangeText("missing", "skip")
    setRangeText("note", "backwards", 2, 1)
  view:
    column:
      button "Show" press=show testId="show"
      if visible:
        textarea id="note" testId="editor" bind=draft aria-label="Note"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    host.apply(&Op::Press("show"));
    assert!(host.apply(&Op::Take).starts_with("taken"));
    assert!(host.engine.take_host_commands().is_empty());
    let ack = host.last.take().unwrap();
    assert_eq!(host.engine.acknowledge(ack), Verdict::Accepted);
    let id = host.node("editor");
    let expected = [
        HostCommand::Focus(id),
        HostCommand::ReplaceText(
            id,
            Box::new(TextReplacement {
                text: "x".into(),
                range: Some([1, 3]),
                selection: ReplacementSelection::End,
            }),
        ),
    ];
    assert_eq!(host.engine.take_acknowledged_host_commands(ack), expected);
    assert!(host.engine.take_host_commands().is_empty());
}

#[test]
fn keyboard_policy_reads_the_plan_once_including_an_absent_declaration() {
    use super::{failure_tests::test_host, CoreEngine, KeyboardPolicy};
    use exact_engine_api::Viewport;
    for (decl, expected) in [
        ("", None),
        (
            " interactive-widget=\"overlays-content\"",
            Some(KeyboardPolicy::Overlay),
        ),
        (
            " interactive-widget=\"resizes-content\"",
            Some(KeyboardPolicy::ResizeContent),
        ),
        (
            " interactive-widget=\"resizes-visual\"",
            Some(KeyboardPolicy::ResizeVisual),
        ),
    ] {
        let src = format!("component App\n  view\n    main{decl} width=390 height=844\n");
        let plan = contract::compile(&src).unwrap();
        let host = test_host(Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        });
        let engine = CoreEngine::new(&plan, 7, host).unwrap();
        assert_eq!(engine.tests.policy_scans.get(), 0);
        for _ in 0..64 {
            assert_eq!(engine.keyboard_policy(), expected);
        }
        assert_eq!(engine.tests.policy_scans.get(), 1, "{decl:?}");
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        {
            use exact_engine_api::Engine;
            let mut engine = engine;
            engine.open("/").unwrap();
            let different = contract::compile(&format!("{src}      text \"extra\"\n")).unwrap();
            assert!(engine.replace_design_plan(&different.encode()).is_err());
            assert_eq!(engine.keyboard_policy(), expected);
            assert_eq!(engine.tests.policy_scans.get(), 1);
            engine.replace_design_plan(&plan.encode()).unwrap();
            assert_eq!(engine.keyboard_policy(), expected);
            assert_eq!(engine.tests.policy_scans.get(), 2);
        }
    }
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn selection_only_accepts_the_current_editor_and_measured_range() {
    use super::*;
    use crate::failure_tests::{Host, Op};
    use HostCommand::{RemoveAllRanges, ReplaceText, TextRange};
    let plan = contract::compile(
        r#"component App:
  state width = 0
  action report(e: InputEvent):
    width = rangeFrame("draft", e.selectionStart, e.selectionEnd).width
  action inspect:
    width = rangeFrame("draft", 1, 3).width
  action select:
    setSelectionRange("draft", 1, 3, "backward")
    setRangeText("draft", "é", 1, 3, "select")
    setRangeText("draft", "", -1, 2)
    setSelectionRange("draft", -1, 2)
    setRangeText("draft", "x", 4294967297.9, 4294967299)
    removeAllRanges()
  view:
    column:
      input id="draft" testId="draft" value="a🌊" aria-label="Draft" selectionchange=report
      input id="other" testId="other" value="ab" aria-label="Other"
      button "Select" testId="select" press=select
      button "Inspect" testId="inspect" press=inspect
      text width
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    let node = host.node("draft");
    let target = Target {
        node,
        generation: host.scene.item(node).unwrap().node.generation,
        revision: host.scene.header.revision,
    };
    host.apply(&Op::Press("select"));
    let _ = host.apply(&Op::Take);
    let cmds = host.engine.take_host_commands();
    let [TextRange(n, a), ReplaceText(_, b), TextRange(_, selection), ReplaceText(_, replacement), RemoveAllRanges] =
        &cmds[..]
    else {
        panic!("unexpected command order {cmds:?}");
    };
    assert_eq!(*n, node);
    assert_eq!(a.mode, RangeMode::Backward);
    assert_eq!(a.offsets, [1, 3]);
    assert_eq!(a.generation, target.generation);
    assert_eq!(a.revision, target.revision);
    assert_eq!(b.text, "é");
    assert_eq!(selection.offsets, [u32::MAX, 2]);
    assert_eq!(replacement.range, Some([1, 3]));
    let send = |host: &mut Host, target, request| {
        let event = Event::Native {
            target,
            kind: exact_scene::NativeEvent::SelectionChange,
            request,
            value: "1 3 backward change 4 2 12 18 3 20 8 18\na🌊".into(),
        };
        assert_eq!(host.engine.post(event), Verdict::Queued);
        host.engine.run()
    };
    assert_eq!(
        send(
            &mut host,
            Target {
                generation: target.generation + 1,
                ..target
            },
            1
        ),
        Verdict::Dropped
    );
    assert_eq!(send(&mut host, target, 3), Verdict::Accepted);
    let width = |host: &Host| {
        host.engine
            .session
            .as_ref()
            .unwrap()
            .slot_by_name("width")
            .cloned()
    };
    assert_eq!(width(&host), Some(exact_plan::Value::Number(13.)));
    assert_eq!(send(&mut host, target, 2), Verdict::Dropped);
    // An unfocused field reports saved offsets without any glyphs.
    let other = host.node("other");
    let saved = Event::Native {
        target: Target::new(
            target.revision,
            other,
            host.scene.item(other).unwrap().node.generation,
        ),
        kind: exact_scene::NativeEvent::SelectionChange,
        request: 4,
        value: "0 1 forward change\nab".into(),
    };
    assert_eq!(host.engine.post(saved), Verdict::Queued);
    assert_eq!(host.engine.run(), Verdict::Accepted);
    assert_eq!(host.apply(&Op::Press("inspect")), "(Queued, Accepted)");
    assert_eq!(width(&host), Some(exact_plan::Value::Number(13.)));
    host.apply(&Op::Present);
    assert_eq!(send(&mut host, target, 5), Verdict::Dropped);
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn selection_replacement_publishes_the_final_input_once() {
    use super::*;
    use crate::failure_tests::{Host, Op};
    let plan = contract::compile(
        r#"component App:
  state count = 0
  state draft = ""
  action edit(value: string, e: InputEvent):
    if e.inputType == "insertReplacementText" && e.selectionStart == 1 && e.selectionEnd == 3:
      count = count + 1
    if value == e.value:
      draft = value
  view:
    textarea id="draft" testId="draft" value=draft aria-label="Draft" input=edit
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    let node = host.node("draft");
    let target = Target {
        node,
        generation: host.scene.item(node).unwrap().node.generation,
        revision: host.scene.header.revision,
    };
    let send = |host: &mut Host, value: &str| {
        let event = Event::Native {
            target,
            kind: exact_scene::NativeEvent::RangeReplacement,
            request: 1,
            value: value.into(),
        };
        assert_eq!(host.engine.post(event), Verdict::Queued);
        host.engine.run()
    };
    assert_eq!(
        send(&mut host, "1\n🌊1 3 none measure\na🌊"),
        Verdict::AppRefused
    );
    let record = "4\n🌊1 3 none measure\na🌊";
    assert_eq!(send(&mut host, record), Verdict::Accepted);
    assert_eq!(send(&mut host, record), Verdict::Dropped);
    let session = host.engine.session.as_ref().unwrap();
    assert_eq!(
        session.slot(exact_plan::SlotsId(0)),
        Some(&exact_plan::Value::Number(1.))
    );
    assert_eq!(
        session.slot(exact_plan::SlotsId(1)),
        Some(&exact_plan::Value::str("a🌊"))
    );
    // TextKit reports undo through the ordinary text path to the same input handler.
    host.apply(&Op::Present);
    assert_eq!(
        host.apply(&Op::Type("draft", "".into())),
        "(Queued, Accepted)"
    );
    let session = host.engine.session.as_ref().unwrap();
    assert_eq!(
        session.slot(exact_plan::SlotsId(1)),
        Some(&exact_plan::Value::str(""))
    );
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn change_only_text_uses_the_commit_handlers_arity() {
    use super::*;
    use crate::failure_tests::{Host, Op};
    let plan = contract::compile(
        r#"component App:
  state visits = ""
  action scalar(value: string):
    visits = visits + value
  action commit(value: string, e: InputEvent):
    match e.data:
      some(data):
        visits = "unexpected replacement"
      none:
        if value == e.value && e.inputType == "" && e.selectionStart == 0 && e.selectionEnd == 0 && e.selectionDirection == "none" && !e.checked && !e.cancelable && !e.isComposing:
          visits = visits + value
  view:
    column:
      input testId="scalar" change=scalar aria-label="Scalar"
      input testId="record" change=commit aria-label="Record"
      text visits
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    for field in ["scalar", "record"] {
        host.apply(&Op::Present);
        assert_eq!(
            host.apply(&Op::Type(field, field.into())),
            "(Queued, Accepted)",
            "{field}"
        );
    }
    let session = host.engine.session.as_ref().unwrap();
    assert_eq!(
        session.slot(exact_plan::SlotsId(0)),
        Some(&exact_plan::Value::str("scalarrecord"))
    );
}

/// A collapsing title repeats its report with the entire stack still mounted.
#[cfg(not(exact_native))]
#[test]
fn controller_reports_read_only_their_own_visit() {
    use super::failure_tests::{Host, Op};
    use exact_engine_api::{ContentOwnerId, Engine, OwnerSample, SafeAreaInsets, Verdict};

    let plan = contract::compile(
        r#"
routes nav
  home "/"
    item "/i/:id"
  notfound
component App
  state n = 0
  action deeper
    let next = n + 1
    n = next
    nav = push(nav, path("item", `${next}`))
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          button press=deeper testId="deeper"
            text "Deeper"
"#,
    )
    .unwrap();
    let mut h = Host::new(&plan);
    h.engine.open("/").unwrap();
    for depth in 1..=64 {
        if depth > 1 {
            assert!(h.apply(&Op::Press("deeper")).contains("Accepted"));
        }
        while h.apply(&Op::Present).starts_with("taken") {}
        if ![1, 8, 64].contains(&depth) {
            continue;
        }
        let entries = h.scene.entries();
        assert_eq!(entries.len(), depth);
        let node = entries.last().unwrap().0.node;
        let id = ContentOwnerId {
            node,
            generation: h.scene.item(node).unwrap().node.generation,
        };
        for top in [106., 98., 98.] {
            let sample = OwnerSample {
                width: 320.,
                height: 640.,
                safe_area: SafeAreaInsets {
                    top,
                    ..Default::default()
                },
                cover: 0,
            };
            let before = h.engine.tests.entries_read.get();
            let result = h.engine.update_controller(id, sample, None, [16., 16.]);
            assert!(matches!(result, Verdict::Accepted | Verdict::Idle));
            let read = h.engine.tests.entries_read.get() - before;
            assert_eq!(read, 1, "{depth} visits, top {top}");
            while h.apply(&Op::Present).starts_with("taken") {}
        }
        // Withdraw the projection as a design replacement does. This
        // forces the scan and proves the counter catches it.
        let held = h.engine.view.last.take().unwrap();
        let reads = &h.engine.tests.entries_read;
        let before = reads.get();
        assert_eq!(h.engine.view.owner_modal_route(&h.scene, node, reads), None);
        assert_eq!(reads.get() - before, depth as u64);
        h.engine.view.last = Some(held);
    }
}

#[test]
fn world_canvas_sites_are_independent_of_accessible_names() {
    use crate::failure_tests::{Host, Op};
    use exact_engine_api::Engine;

    let plan = contract::compile(
        r#"component App
  view
    column
      canvas surface=world() aria-label="Five dice" width=100 height=100
      for i in range(2) key=i
        canvas surface=other() aria-label="world" width=100 height=100
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    let children = &host.scene.item(host.scene.roots()[0]).unwrap().children;
    let [first, second, third] = children[..] else {
        panic!("expected three canvases, found {children:?}")
    };
    for (node, label, name) in [
        (first, "Five dice", "world"),
        (second, "world", "other"),
        (third, "world", "other"),
    ] {
        assert_eq!(host.scene.name(node).as_deref(), Some(label));
        let site = host
            .scene
            .row::<exact_scene::Site>(node)
            .expect("canvas site")
            .0
            .site;
        let surface = plan.node(exact_plan::NodesId(site)).surface.unwrap();
        assert_eq!(plan.str(plan.surface(surface).name), name);
    }
}
