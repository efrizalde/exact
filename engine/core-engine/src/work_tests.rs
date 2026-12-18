use super::*;

use crate::failure_tests::{grid_engine, sized, test_host};
use std::time::Instant;

fn present_revision(host: &mut CoreEngine, session: u64) -> u64 {
    let h = host.take_revision().unwrap().unwrap().header;
    assert_eq!(
        host.acknowledge(Acknowledgement::new(session, h.revision, h.generation)),
        Verdict::Accepted
    );
    h.revision
}

/// Rows the adapter reads from the core: the reader's and the pending delta's.
fn observed_reads(engine: &CoreEngine) -> u64 {
    let counters = engine.session.as_ref().unwrap().core().counters();
    counters.reader_row_reads + counters.delta_row_reads
}

/// A revision built in place equals a cold projection of the same state.
fn in_place_equals_rebuild(engine: &mut CoreEngine) {
    let session = engine.session.as_ref().unwrap();
    let mut numbers = engine.view.numbers.clone();
    let cold = engine
        .view
        .sites
        .project::<true>(&session.style_reader(), &engine.view.entries, &mut numbers)
        .unwrap();
    assert_eq!(engine.view.last.as_ref().unwrap().tables, cold.tables);
}

fn accept(reads: u64, expected: u64) -> Result<(), String> {
    if reads == expected {
        Ok(())
    } else {
        Err(format!(
            "adapter read {reads} reader rows, expected {expected}"
        ))
    }
}

#[cfg(any(exact_host_appkit, target_os = "ios"))]
#[test]
fn reveal_spacing_follows_the_new_style_and_stays_with_its_command() {
    let plan = contract::compile(
        r#"component App
  state wide = false
  action reveal
    wide = true
    scrollIntoView("target", block="nearest")
    scrollIntoView("other", block="end")
  task loaded mount
    after(10, reveal)
  view
    scroll width=320 height=180 scroll-padding-top="10%"
      column width=320 height=600
        scroll width=200 height=100 scroll-padding-left=(wide ? 16 : 8)
          column id="target" width=400 height=200 scroll-margin-bottom="-4px"
        column id="other" height=100
"#,
    )
    .unwrap();
    let mut host = grid_engine(&plan, 7, 180.);
    host.open("/").unwrap();
    let h = host.take_revision().unwrap().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(host.acknowledge(ack), Verdict::Accepted);
    assert_eq!(host.clock_due(Some(10.)), Some(Verdict::Accepted));
    let commands = if let Some(frame) = host.take_revision().unwrap() {
        let h = frame.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(host.acknowledge(ack), Verdict::Accepted);
        host.take_acknowledged_host_commands(ack)
    } else {
        host.take_host_commands()
    };
    use HostCommand::{Reveal, RevealInsets};
    let [RevealInsets(target, [0, 0, -256, 0]), RevealInsets(inner, [0, 0, 0, 1024]), RevealInsets(outer, [1152, 0, 0, 0]), Reveal(first, _), RevealInsets(again, [1152, 0, 0, 0]), Reveal(second, _)] =
        commands.as_slice()
    else {
        panic!("wrong reveal spacing: {commands:?}");
    };
    assert_eq!(target, first);
    assert_eq!(outer, again);
    assert_ne!(inner, outer);
    assert_ne!(first, second);
}

#[cfg(any(exact_host_appkit, target_os = "ios"))]
#[test]
fn timed_list_reveal_publishes_its_row_before_the_host_command() {
    let plan = contract::compile(r#"component App
  action reveal
    scrollIntoView("threads", 199, block="center", behavior="instant")
  task loaded mount
    after(10, reveal)
  view
    list id="threads" testId="rows" listStyle="none" virtualized=true estimated-item-height=36 width=320 height=180 scroll-padding-top=72 scroll-padding-bottom=72
      for i in range(200) key=i
        view height=36 testId=`thread-${i}`
          text `Subject ${i}`
"#).unwrap();
    let mut host = grid_engine(&plan, 7, 180.);
    host.open("/").unwrap();
    let h = host.take_revision().unwrap().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(host.acknowledge(ack), Verdict::Accepted);
    assert!(host
        .session
        .as_ref()
        .unwrap()
        .target("thread-199")
        .is_none());
    #[cfg(exact_host_appkit)]
    let reads = host.view.sites.repeated_reads.get();
    assert_eq!(host.clock_due(Some(10.)), Some(Verdict::Accepted));
    let next = host
        .take_revision()
        .unwrap()
        .expect("mount the requested row");
    assert!(host
        .session
        .as_ref()
        .unwrap()
        .target("thread-199")
        .is_some());
    assert!(host.take_host_commands().is_empty());
    let h = next.header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(host.acknowledge(ack), Verdict::Accepted);
    let commands = host.take_acknowledged_host_commands(ack);
    let [HostCommand::RevealInsets(list, [4608, 0, 4608, 0]), HostCommand::Reveal(
        id,
        RevealPosition::Align {
            block: 1,
            inline: 3,
            smooth: false,
        },
    )] = commands.as_slice()
    else {
        panic!("missing timed reveal: {commands:?}");
    };
    assert_ne!(list, id);
    assert!(next.nodes.iter().any(|node| node.node == *id));
    assert!(host.take_host_commands().is_empty());
    #[cfg(exact_host_appkit)]
    {
        assert_eq!(
            reads, 2,
            "read each declaration once across the first window"
        );
        assert_eq!(
            host.view.sites.repeated_reads.get(),
            reads,
            "reread declarations after the jump"
        );
        // Repeating the projection with a cold cache must read both again.
        host.view.sites.repeated.get_mut().clear();
        in_place_equals_rebuild(&mut host);
        assert_eq!(host.view.sites.repeated_reads.get(), reads + 2);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn repeated_controls_read_the_role_of_each_mounted_row() {
    use crate::failure_tests::{Host, Op};
    use exact_scene::Kind::{Checkbox, Switch};
    let plan = contract::compile(r#"component App
  view
    list listStyle="none" virtualized=true estimated-item-height=36 width=320 height=180
      for i in range(200) key=i
        input type="checkbox" checked=false aria-label=`Flag ${i}` role=(i == 0 ? "switch" : "checkbox") testId=`item-${i}` height=36
"#).unwrap();
    let mut host = Host::new(&plan);
    host.apply(&Op::Open("/"));
    assert!(host.apply(&Op::Present).starts_with("taken"));
    for (name, kind) in [("item-0", Switch), ("item-1", Checkbox)] {
        let id = host.node(name);
        assert_eq!(host.scene.item(id).unwrap().node.kind, kind as u32);
    }
    assert_eq!(host.engine.view.sites.repeated_reads.get(), 1);
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn frame_reveals_leave_ordered_commands_on_the_worker() {
    let plan = contract::compile("component App\n  view\n    text \"Row\"\n").unwrap();
    let mut host = crate::failure_tests::grid_engine(&plan, 1, 180.);
    let ack = Acknowledgement::new(1, 7, 3);
    let align = |smooth| {
        HostCommand::Reveal(
            2,
            RevealPosition::Align {
                block: 1,
                inline: 3,
                smooth,
            },
        )
    };
    for commands in [
        vec![align(true)],
        vec![HostCommand::Reveal(2, RevealPosition::Offset(0))],
        vec![HostCommand::Blur, align(false)],
        vec![align(false), HostCommand::Focus(5)],
    ] {
        host.window.in_flight_host_commands = Some((ack, commands.clone()));
        assert!(host.take_frame_reveals(ack).is_empty());
        assert_eq!(host.take_acknowledged_host_commands(ack), commands);
    }
    let reveals = vec![HostCommand::RevealInsets(1, [64; 4]), align(false)];
    host.window.in_flight_host_commands = Some((ack, reveals.clone()));
    host.view.dialogs.in_flight = Some((
        ack,
        vec![DialogCommand {
            target: 3,
            action: DialogAction::Close,
        }],
    ));
    assert!(host.take_frame_reveals(ack).is_empty());
    host.view.dialogs.in_flight = None;
    assert!(host
        .take_frame_reveals(Acknowledgement::new(1, 6, 3))
        .is_empty());
    assert_eq!(host.take_frame_reveals(ack), reveals);
    assert!(host.take_acknowledged_host_commands(ack).is_empty());
}

#[test]
fn command_only_drain_waits_while_a_scene_is_in_flight() {
    let plan = contract::compile("component App\n  view\n    text \"Inbox\"\n").unwrap();
    let mut host = grid_engine(&plan, 7, 640.);
    host.open("/").unwrap();
    let h = host.take_revision().unwrap().unwrap().header;
    // Another turn can finish after main takes a frame but before it acknowledges it.
    host.window
        .pending_host_commands
        .push(state::PendingHostCommand::Blur);
    assert!(host.take_revision().unwrap().is_none());
    assert!(host.take_host_commands().is_empty());
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(host.acknowledge(ack), Verdict::Accepted);
    assert!(host.take_acknowledged_host_commands(ack).is_empty());
    assert!(host.take_revision().unwrap().is_none());
    assert_eq!(host.take_host_commands(), [HostCommand::Blur]);
    assert!(host.take_host_commands().is_empty());
}

#[test]
fn a_batch_of_sender_images_uses_one_layout_turn_and_retires_with_its_rows() {
    let plan = contract::compile(
        r#"component Inbox
  state visible = true
  action hide
    visible = false
  view
    column
      button press=hide testId="hide"
        text "Hide"
      if visible
        for i in range(24) key=i
          image "assets/sender.png" width=24 testId=`sender-${i}`
"#,
    )
    .unwrap();
    let mut host = grid_engine(&plan, 7, 640.);
    host.open("/").unwrap();
    let revision = present_revision(&mut host, 7);
    let sizes: Vec<_> = host
        .image_and_vector_rows()
        .unwrap()
        .0
        .into_iter()
        .map(|image| exact_image_api::ImageSize {
            session: 7,
            revision,
            node: image.node,
            generation: host.node_generation(image.node).unwrap(),
            source: image.source,
            width: 40.,
            height: 20.,
        })
        .collect();
    assert_eq!(sizes.len(), 24);
    let turns = |host: &CoreEngine| {
        let (_, stamp) = host.session.as_ref().unwrap().core().clocks();
        stamp.0
    };
    let before = turns(&host);
    assert_eq!(host.image_sizes(&sizes), Verdict::Accepted);
    assert_eq!(turns(&host) - before, 1);
    present_revision(&mut host, 7);
    for size in &sizes {
        let node = host.view.scene.snapshot().item(size.node).unwrap().node;
        assert_eq!((node.width, node.height), (24., 12.));
    }
    assert_eq!(host.image_sizes(&sizes), Verdict::Idle);
    let Answered::Node(Some(node)) = host
        .sync(Question::Find {
            test_id: "hide".into(),
        })
        .unwrap()
    else {
        panic!("missing button")
    };
    assert_eq!(host.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(host.run(), Verdict::Accepted);
    present_revision(&mut host, 7);
    assert!(host.host.image_intrinsics.is_empty());
    assert_eq!(host.image_sizes(&sizes), Verdict::Dropped);
}

#[test]
fn host_work_bounds_cover_cold_blocked_idle_and_recovery() {
    for rows in [8, 64] {
        let source = format!(
            "component App\n  view\n    view\n{}",
            "      text \"retained\"\n".repeat(rows - 1)
        );
        let plan = contract::compile(&source).unwrap();
        let viewport = Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        };
        let mut engine = CoreEngine::new(&plan, 7, test_host(viewport)).unwrap();
        engine.open("/").unwrap();
        let timed = |e: &mut CoreEngine, name, expected, operation: fn(&mut CoreEngine)| {
            let before = observed_reads(e);
            let start = Instant::now();
            operation(e);
            let reads = observed_reads(e) - before;
            let micros = start.elapsed().as_micros();
            println!("{rows} nodes, {name}: {reads} reads in {micros} us");
            accept(reads, expected).unwrap();
        };
        timed(&mut engine, "cold", rows as u64, |e| {
            assert!(e.take_revision().unwrap().is_some());
        });
        timed(&mut engine, "geometry", 0, |e| e.sync_geometry_frames());
        timed(&mut engine, "blocked", 0, |e| {
            assert!(e.take_revision().unwrap().is_none());
        });
        engine.tests.seed = Seed::BlockedWalk;
        let before = observed_reads(&engine);
        let start = Instant::now();
        assert!(engine.take_revision().unwrap().is_none());
        engine.tests.seed = Seed::None;
        let seeded = observed_reads(&engine) - before;
        let failure = accept(seeded, 0).unwrap_err();
        assert_eq!(seeded, rows as u64);
        println!(
            "{rows} nodes, blocked-walk seed in {} us: {failure}",
            start.elapsed().as_micros()
        );
        timed(&mut engine, "refusal", 0, |e| {
            assert_eq!(
                e.refuse(Acknowledgement::new(7, 1, e.view.generation)),
                Verdict::Accepted
            );
        });
        timed(&mut engine, "recovery", rows as u64, |e| {
            assert_eq!(e.take_revision().unwrap().unwrap().header.whole, 1);
        });
        timed(&mut engine, "acknowledgement", 0, |e| {
            assert_eq!(
                e.acknowledge(Acknowledgement::new(7, 2, e.view.generation)),
                Verdict::Accepted
            );
        });
        timed(&mut engine, "idle", 0, |e| {
            assert_eq!(e.run(), Verdict::Idle);
            assert_eq!(
                e.resize(Viewport {
                    width: 320.,
                    height: 640.,
                    font: 16.
                }),
                Verdict::Accepted
            );
            assert!(e.take_revision().unwrap().is_none());
        });
    }
}

#[cfg(exact_native)]
#[test]
fn dialog_commands_follow_action_order_across_closes_and_reopens() {
    use crate::failure_tests::{Host, Op};
    use exact_engine_api::{
        DialogAction::{Close, ShowModal},
        DialogCommands,
    };

    let plan = contract::compile(
        r#"component App
  action cycle
    close("editor")
    showModal("editor")
    showModal("other")
    close("other")
    close("other")
  view
    column
      button press=cycle testId="cycle"
        text "Reopen"
      dialog id="editor" testId="editor"
        text "Edit"
      dialog id="other" testId="other"
        text "Details"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    assert!(host.engine.select_dialog_commands().unwrap());
    host.apply(&Op::Open("/"));
    assert!(host.apply(&Op::Present).starts_with("taken"));
    let editor = host.node("editor");
    let other = host.node("other");
    for open in [true, false] {
        host.engine.set_presented_dialogs(if open {
            std::slice::from_ref(&editor)
        } else {
            &[]
        });
        host.apply(&Op::Press("cycle"));
        let revision = host.engine.take_revision().unwrap().unwrap();
        host.scene.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        let commands = host.engine.acknowledge_dialogs(ack).unwrap();
        let expected = [
            (editor, Close),
            (editor, ShowModal),
            (other, ShowModal),
            (other, Close),
        ];
        let actual: Vec<_> = commands.iter().map(|c| (c.target, c.action)).collect();
        assert_eq!(actual, expected[usize::from(!open)..]);
    }
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn list_changes_do_not_compare_the_window_for_an_unrelated_dialog() {
    use crate::failure_tests::{Host, Op};
    let mut counts = Vec::new();
    for retained in [8, 160] {
        let plan = contract::compile(&format!(
            r#"component App
  state count = 0
  state extra = false
  state title = "Commands"
  state details = false
  state menu = true
  action rename
    title = "Help"
  action expand
    details = !details
  action toggle
    menu = !menu
  action advance
    count = count + 1
  action swap
    extra = !extra
  action aim
    count = 0
  view
    column
      button press=advance testId="advance"
        text "Next"
      button press=swap testId="swap"
        text "Toggle"
      button press=rename testId="rename"
        text "Rename"
      button press=expand testId="expand"
        text "Details"
      button press=toggle testId="toggle"
        text "Menu"
      column width=200 height=40 contextmenu=aim contextPopover="menu"
        if extra
          row background-color="red"
            text "Unread" color="white"
            text "Today" color="yellow"
      dialog id="help"
        text title
        if details
          text "More commands"
      if menu
        column id="menu" popover="auto" role="menu"
          button press=aim popovertarget="menu" popovertargetaction="hide"
            text "Reset"
{}      row contextmenu=aim contextPopover="menu" background-color=(count == 1 ? "red" : "blue")
        text `Thread ${{count}}`
      if extra
        row contextmenu=aim contextPopover="menu"
          text "Another thread"
"#,
            "      text \"retained\"\n".repeat(retained)
        ))
        .unwrap();
        let mut expected = Vec::new();
        for full in [true, false] {
            let mut host = Host::new(&plan);
            host.apply(&Op::Open("/"));
            assert!(host.apply(&Op::Present).starts_with("taken"));
            assert!(host.engine.view.sites.dialogs);
            assert!(host.engine.view.scene.acknowledged_tables().is_none());
            if full {
                host.engine.tests.seed = Seed::FullProjection;
            }
            let mut work = Vec::new();
            let steps = [
                ("advance", 2),
                ("swap", 3),
                ("advance", 3),
                ("swap", 2),
                ("rename", 2),
                ("expand", 2),
                ("toggle", 0),
                ("swap", 0),
                ("toggle", 3),
                ("swap", 2),
            ];
            for (index, (op, menus)) in steps.into_iter().enumerate() {
                host.engine
                    .view
                    .last
                    .as_mut()
                    .unwrap()
                    .dialogs
                    .refuse_rebuild = !full && matches!(op, "advance" | "swap");
                // A live design edit discards the projection before the next walk.
                if !full && op == "rename" && retained == 8 {
                    host.engine.view.last = None;
                }
                host.apply(&Op::Press(op));
                let before = host.engine.table_work().unwrap();
                let mut revision = host.engine.take_revision().unwrap().unwrap();
                host.scene.apply(&revision).unwrap();
                let h = revision.header;
                let ack = Acknowledgement::new(h.session, h.revision, h.generation);
                assert_eq!(host.engine.acknowledge(ack), Verdict::Accepted);
                revision.header.generation = 0;
                if full {
                    expected.push(revision);
                } else {
                    assert_eq!(revision, expected[index]);
                }
                assert_eq!(host.scene.tables().sides.context_menus.len(), menus);
                let after = host.engine.table_work().unwrap();
                let compared = after.entries_compared - before.entries_compared;
                println!("{op}, {retained} retained, full {full}: {compared} entries");
                in_place_equals_rebuild(&mut host.engine);
                if matches!(op, "advance" | "swap") {
                    assert!(
                        host.engine.view.scene.acknowledged_tables().is_none(),
                        "{op} retained a second copy of the projection"
                    );
                    assert!(host.engine.view.scene.based());
                    work.push(compared);
                }
            }
            counts.push(work);
        }
    }
    assert_ne!(
        counts[0], counts[2],
        "full comparisons must expose the extra rows"
    );
    assert_eq!(counts[1], counts[3], "unrelated rows entered the delta");
}

#[test]
fn a_changed_label_reaches_the_host_at_one_node() {
    changed_label("");
}

#[test]
fn a_changed_label_keeps_the_positioned_scene_rows() {
    changed_label(" position=\"relative\" z-index=2");
}

fn changed_label(position: &str) {
    for nodes in [8, 64] {
        let source = format!("component App\n  state name = \"#112233\"\n  action edit(value: string)\n    name = value\n  view\n    view\n      text \"edit\" testId=\"edit\" input=edit aria-label=name{position}\n{}", "      text \"retained\" aria-label=\"retained\"\n".repeat(nodes - 2));
        let plan = contract::compile(&source).unwrap();
        let mut outputs = Vec::new();
        for seed in [false, true] {
            let mut host = grid_engine(&plan, 1, 640.);
            host.open("/").unwrap();
            let mut scene = exact_scene::Snapshot::default();
            let cold = host.take_revision().unwrap().unwrap();
            scene.apply(&cold).unwrap();
            assert_eq!(
                host.acknowledge(Acknowledgement::new(
                    1,
                    cold.header.revision,
                    cold.header.generation
                )),
                Verdict::Accepted
            );
            let Answered::Node(Some(node)) = host
                .sync(Question::Find {
                    test_id: "edit".into(),
                })
                .unwrap()
            else {
                panic!("missing editor")
            };
            assert_eq!(
                host.post(Event::Text {
                    node,
                    text: "#345678".into()
                }),
                Verdict::Queued
            );
            assert_eq!(host.run(), Verdict::Accepted);
            if seed {
                host.tests.seed = Seed::FullProjection;
            }
            let before = observed_reads(&host);
            let start = Instant::now();
            let mut edit = host.take_revision().unwrap().unwrap();
            let visits = observed_reads(&host) - before;
            println!(
            "{nodes} nodes, changed label, seed {seed}: {visits} rows read, {} label row in {} us",
            edit.labels.len(),
            start.elapsed().as_micros()
        );
            // The seed is refused on the count alone: its revision is the same.
            assert_eq!(accept(visits, 1).is_ok(), !seed);
            in_place_equals_rebuild(&mut host);
            assert_eq!(edit.header.whole, 0);
            assert_eq!(edit.labels.len(), 1);
            assert_eq!(edit.labels[0].node, node);
            scene.apply(&edit).unwrap();
            assert_eq!(scene.row::<exact_scene::Label>(node).unwrap().1, "#345678");
            if !position.is_empty() {
                assert_eq!(
                    scene.row::<exact_scene::PaintOrder>(node).unwrap().0.rank,
                    4
                );
            }
            assert_eq!(scene.tables().sides.labels.len(), nodes - 1);
            edit.header.generation = 0;
            outputs.push(format!("{edit:?}"));
        }
        assert_eq!(outputs[0], outputs[1]);
    }
}

#[test]
fn scroll_reports_do_not_read_the_retained_children() {
    // An absolutely positioned box entirely before the left edge cannot extend
    // vertical overflow. A horizontal port and a box without bounds still need
    // their children's frames.
    for (style, children, maximum) in [
        ("", "        view height=10\n".repeat(8), 40.),
        (
            "position=\"relative\"",
            "        view height=10\n".repeat(64)
                + "        view position=\"absolute\" left=-50 top=900 width=20 height=10\n",
            600.,
        ),
        (
            "display=\"flex\" flex-direction=\"row\"",
            "        view width=400 height=20 flex-shrink=0\n".into(),
            200.,
        ),
        (
            "overflow-y=\"visible\"",
            "        view height=100\n".into(),
            60.,
        ),
    ] {
        let source = format!(
            "component App\n  view\n    view\n      scroll testId=\"port\" width=200 height=40 {style}\n{children}"
        );
        let plan = contract::compile(&source).unwrap();
        let mut host = crate::failure_tests::Host::new(&plan).engine;
        host.open("/").unwrap();
        let rev = host.take_revision().unwrap().unwrap();
        assert_eq!(
            host.acknowledge(Acknowledgement::new(
                7,
                rev.header.revision,
                rev.header.generation
            )),
            Verdict::Accepted
        );
        let Ok(Answered::Node(Some(node))) = host.sync(Question::Find {
            test_id: "port".into(),
        }) else {
            panic!("missing scroll")
        };
        for seed in [false, true] {
            let before = observed_reads(&host);
            let start = Instant::now();
            if seed {
                host.tests.seed = Seed::ChildWalk;
            }
            assert_eq!(
                host.post(Event::Scroll {
                    node,
                    motion: ScrollMotion::End,
                    position: None
                }),
                Verdict::Queued
            );
            assert_eq!(host.run(), Verdict::Accepted);
            let reads = observed_reads(&host) - before;
            let Cause::Event(Event::Scroll {
                position: Some(pos),
                ..
            }) = host.log.turns.last().unwrap().cause
            else {
                panic!("missing position")
            };
            assert_eq!(pos.maximum, maximum, "{style}");
            assert_eq!(pos.offset, pos.maximum);
            println!(
                "{style}, scroll seed {seed}: {reads} reader rows in {:?}",
                start.elapsed()
            );
            assert_eq!(reads <= 1, !seed, "at most the target row");
        }
    }
}

/// What several scrolls cost against one held revision, on a routed plan with a list in
/// each of two entries' panels and `rows` nodes beside them: the live scene's nodes
/// projected to judge them, and the reader's rows read, by one scroll and by eight.
///
/// - A revision held and an edit of anything else: the published scene judges, and no node
///   is projected, however many edits and scrolls wait.
/// - A push behind it: one projection, which eight scrolls share, with an edit between
///   each two of them.
/// - Nothing pending: no node projected and no reader row read beyond what the scroll of
///   its list reads, at every size.
///
/// Seed: the kept coverage is dropped at each scroll, and each projects the scene again.
#[cfg(not(exact_native))]
#[test]
fn scrolls_against_one_held_revision_share_one_projection() {
    use crate::failure_tests::{Host, Op};
    let source = |rows: usize| {
        format!(
            "routes nav\n  tab home \"/\"\n    item \"/item/:id\"\n  tab away \"/away\"\n  notfound\ncomponent App\n  state n = 0\n  action more\n    n = n + 1\n  action open\n    nav = push(nav, \"/item/1\")\n  view\n    main navigationKey=`${{top(nav).id}}`\n      button press=more testId=\"more\"\n        text `${{n}}`\n      button press=open testId=\"open\"\n        text \"open\"\n{}      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${{e.id}}`\n            if e.name == \"home\"\n              list height=40 overflow-y=\"auto\" testId=\"first\"\n                text \"row\"\n",
            "      text \"retained\"\n".repeat(rows)
        )
    };
    let mut held = Vec::new();
    for rows in [8, 64, 512] {
        let plan = contract::compile(&source(rows)).unwrap();
        let mut taken = Vec::new();
        for (pending, seed, scrolls) in [
            ("nothing", Seed::None, 1),
            ("nothing", Seed::None, 8),
            ("edit", Seed::None, 1),
            ("edit", Seed::None, 8),
            ("push", Seed::None, 1),
            ("push", Seed::None, 8),
            ("push", Seed::RepeatedCoverage, 8),
        ] {
            let mut h = Host::new(&plan);
            h.engine.open("/").unwrap();
            while h.apply(&Op::Present).starts_with("taken") {}
            if pending != "nothing" {
                h.apply(&Op::Press("more"));
                assert!(h.apply(&Op::Take).starts_with("taken"));
                h.apply(&Op::Press(if pending == "push" { "open" } else { "more" }));
            }
            h.engine.tests.seed = seed;
            let verdict = match pending {
                "push" => "(Queued, Dropped)",
                _ => "(Queued, Accepted)",
            };
            let (work, reads) = (h.engine.table_work().unwrap(), observed_reads(&h.engine));
            for _ in 0..scrolls {
                assert_eq!(h.apply(&Op::Scroll("first")), verdict, "{pending}");
                if pending == "push" {
                    h.apply(&Op::Press("more"));
                }
            }
            let after = h.engine.table_work().unwrap();
            let projected = after.pending_projected - work.pending_projected;
            assert_eq!(after.sites_projected - work.sites_projected, projected);
            let reads = observed_reads(&h.engine) - reads;
            println!(
                "{rows} rows, {pending}, {seed_name}, {scrolls} scrolls: {projected} nodes projected, {reads} reader rows",
                seed_name = if seed == Seed::None { "sound" } else { "seed" },
            );
            taken.push((projected, reads));
        }
        let nodes = taken[4].0;
        assert_eq!(
            (taken[0].0, taken[1].0, taken[2].0, taken[3].0),
            (0, 0, 0, 0)
        );
        assert_eq!(taken[5].0, nodes, "eight scrolls share one projection");
        assert!(
            nodes > rows as u64 && taken[6].0 == 8 * nodes,
            "the seed projects eight"
        );
        held.push((taken[0].1, taken[1].1, taken[2].1, taken[3].1));
    }
    assert!(held.windows(2).all(|pair| pair[0] == pair[1]), "{held:?}");
}

/// Declared in the awaited record (`host.shown-route-walk`): after an unpublished route
/// change a shown input's target is checked against a fresh projection of every node.
#[test]
fn a_shown_input_after_an_unpublished_route_change_reads_every_node() {
    for nodes in [8, 64] {
        let source = format!(
            "routes nav\n  home \"/\"\n  detail \"/items/:id\"\ncomponent App\n  state v = \"\"\n  action edit(x: string)\n    v = x\n  view\n    view\n      input value=v input=edit aria-label=\"field\" testId=\"field\"\n{}",
            "      text \"retained\"\n".repeat(nodes - 2)
        );
        let plan = contract::compile(&source).unwrap();
        let viewport = Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        };
        let mut host = CoreEngine::new(&plan, 7, test_host(viewport)).unwrap();
        host.open("/").unwrap();
        let cold = host.take_revision().unwrap().unwrap();
        let h = cold.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(host.acknowledge(shown), Verdict::Accepted);
        host.open("/items/1").unwrap();
        let Ok(Answered::Node(Some(node))) = host.sync(Question::Find {
            test_id: "field".into(),
        }) else {
            panic!("missing field")
        };
        let before = observed_reads(&host);
        let input = Box::new(Event::Text {
            node,
            text: "x".into(),
        });
        let event = Event::Shown {
            revision: h.revision,
            generation: 1,
            input,
        };
        assert_eq!(host.post(event), Verdict::Queued);
        assert_eq!(host.run(), Verdict::Accepted);
        let reads = observed_reads(&host) - before;
        println!("{nodes} nodes, shown input after a route change: {reads} rows read");
        assert!(reads >= nodes as u64, "{reads}");
    }
}

/// Each property-only revision built in place equals a cold projection of the same state.
#[test]
fn delta_built_revisions_equal_a_cold_projection() {
    let source = r#"component App
  state label = "first"
  state role = "status"
  state words = "short"
  state level = 2
  state value = "typed"
  action edit(v: string)
    label = v
    role = v == "b" ? "heading" : "status"
    words = v == "b" ? "a much longer line that wraps across the narrow viewport width" : v
    level = v == "c" ? 3 : 2
    value = v
  view
    view
      text "edit" input=edit testId="edit"
      text words role=role aria-label=label aria-level=level testId="target"
      input value=value aria-label="field"
      text "after"
"#;
    let plan = contract::compile(source).unwrap();
    let viewport = Viewport {
        width: 120.,
        height: 640.,
        font: 16.,
    };
    let mut host = CoreEngine::new(&plan, 7, test_host(viewport)).unwrap();
    host.open("/").unwrap();
    let mut scene = exact_scene::Snapshot::default();
    let present = |host: &mut CoreEngine, scene: &mut exact_scene::Snapshot| {
        let revision = host.take_revision().unwrap().unwrap();
        scene.apply(&revision).unwrap();
        let h = revision.header;
        let shown = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(host.acknowledge(shown), Verdict::Accepted);
        revision.header.whole
    };
    present(&mut host, &mut scene);
    let Ok(Answered::Node(Some(edit))) = host.sync(Question::Find {
        test_id: "edit".into(),
    }) else {
        panic!("missing editor")
    };
    for value in ["a", "b", "c", "", "d"] {
        let text = Event::Text {
            node: edit,
            text: value.into(),
        };
        assert_eq!(host.post(text), Verdict::Queued);
        assert_eq!(host.run(), Verdict::Accepted, "{value}");
        let updates = host.session.as_ref().unwrap().core().pending_updates();
        assert!(updates.is_some(), "{value} changes properties only");
        assert_eq!(present(&mut host, &mut scene), 0, "{value}");
        in_place_equals_rebuild(&mut host);
        let mut cold = CoreEngine::new(&plan, 7, test_host(viewport)).unwrap();
        cold.open("/").unwrap();
        let typed = Event::Text {
            node: edit,
            text: value.into(),
        };
        cold.post(typed);
        cold.run();
        let mut fresh = exact_scene::Snapshot::default();
        fresh
            .apply(&cold.take_revision().unwrap().unwrap())
            .unwrap();
        assert_eq!(scene.tables(), fresh.tables(), "{value}");
    }
}

#[test]
fn a_moved_row_republishes_only_the_rows_whose_published_frame_changes() {
    struct Grid;
    impl exact_scene::text::StyledPlatform for Grid {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
            let (text, ..) = sized(r);
            Metrics::new(10., 24. * text.len().max(1) as f32, 20.)
        }
    }
    for following in [8, 64] {
        let source = format!(
            "component App\n  state label = \"a\"\n  action edit(value: string)\n    label = value\n  view\n    column\n      text label input=edit testId=\"edit\"\n{}",
            "      view height=10\n        view height=4\n        view height=6\n".repeat(following)
        );
        let plan = contract::compile(&source).unwrap();
        let viewport = Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        };
        let host_inputs = HostInputs {
            viewport,
            platform: Box::new(Grid),
            column: exact_kernel_style::style::metrics::Column::Web,
        };
        let mut host = CoreEngine::new(&plan, 1, host_inputs).unwrap();
        host.open("/").unwrap();
        let cold = host.take_revision().unwrap().unwrap();
        let h = cold.header;
        host.acknowledge(Acknowledgement::new(1, h.revision, h.generation));
        let Answered::Node(Some(node)) = host
            .sync(Question::Find {
                test_id: "edit".into(),
            })
            .unwrap()
        else {
            panic!("missing editor")
        };
        let text = Event::Text {
            node,
            text: "ab".into(),
        };
        assert_eq!(host.post(text), Verdict::Queued);
        assert_eq!(host.run(), Verdict::Accepted);
        let before = host.view.last.as_ref().unwrap().tables.items.clone();
        let republished = host.take_revision().unwrap().unwrap().nodes.len();
        let last = host.view.last.as_ref().unwrap();
        let changed = before
            .iter()
            .zip(&last.tables.items)
            .filter(|(a, b)| a != b)
            .count();
        // The edited text, its moved siblings and the column; the root fills the viewport,
        // and the rows under each sibling keep their places in it.
        assert_eq!(changed, following + 2);
        assert_eq!(republished, changed);
        in_place_equals_rebuild(&mut host);
    }
}

/// One visit per active composition per produced revision. Blocked and idle takes
/// cost zero visits. Doubling the identical overlay leaves the bytes unchanged.
#[cfg(exact_native)]
#[test]
fn publication_visits_only_the_compositions_held() {
    use crate::failure_tests::{Host, Op};
    use exact_scene::{Observed, Phase};
    fn value(h: &Host, node: u32) -> Option<&str> {
        h.scene.row::<exact_scene::Text>(node).map(|r| r.1.as_str())
    }
    for n in [8, 64] {
        let mut source = "component App\n  state count = 0\n  action change\n    count = count + 1\n  view\n    column\n      button \"Edit\" press=change testId=\"go\"\n      text count.toString()\n".to_owned();
        for i in 0..n {
            source.push_str(&format!(
                "      input value=(count == {i} ? \"\" : count.toString()) aria-label=\"Field {i}\" submit=change testId=\"f{i}\"\n"
            ));
        }
        let plan = contract::compile(&source).unwrap();
        for active in 0..=3 {
            for seed in [false, true] {
                let mut h = Host::new(&plan);
                h.apply(&Op::Open("/"));
                h.apply(&Op::Present);
                let identity = h.engine.shown_identity();
                let compose = |h: &mut Host, i: u32, phase: Phase| {
                    let node = h.node(&format!("f{i}"));
                    let header = h.scene.header;
                    let gen = h.scene.item(node).unwrap().node.generation;
                    let obs = Observation::new(
                        header.session,
                        header.revision,
                        header.generation,
                        node,
                        gen,
                        i,
                        Observed::Composition as u32,
                        phase as u32,
                    );
                    assert_eq!(
                        h.engine.post_shown(
                            identity,
                            header.revision,
                            gen,
                            ShownInput::observation(obs, vec![], false)
                        ),
                        Verdict::Queued
                    );
                    assert_eq!(h.engine.run(), Verdict::Accepted);
                    node
                };
                for i in 0..active {
                    compose(&mut h, i, Phase::Began);
                }
                if seed {
                    h.engine.tests.seed = Seed::RevisitComposition;
                }
                let before = h.engine.receiver.held_visits;
                let start = Instant::now();
                assert!(h.apply(&Op::Press("go")).contains("Accepted"));
                let rev = h.engine.take_revision().unwrap().unwrap();
                h.scene.apply(&rev).unwrap();
                assert!(h.engine.take_revision().unwrap().is_none());
                let head = rev.header;
                assert_eq!(
                    h.engine.acknowledge(Acknowledgement::new(
                        head.session,
                        head.revision,
                        head.generation
                    )),
                    Verdict::Accepted
                );
                assert!(h.engine.take_revision().unwrap().is_none());
                let visits = h.engine.receiver.held_visits - before;
                assert_eq!(h.engine.turns(0).last().unwrap().writes[0].value, "1");
                println!(
                    "{n} fields, {active} composing, seed={seed}, {visits} visits in {:?}",
                    start.elapsed()
                );
                assert_eq!(visits == active as usize, !seed || active == 0);
                for i in 0..active {
                    let node = compose(&mut h, i, Phase::Cancelled);
                    assert_eq!(value(&h, node), (i != 0).then_some("0"));
                    h.apply(&Op::Present);
                    assert_eq!(value(&h, node), (i != 1).then_some("1"));
                }
            }
        }
    }
}

/// The receiver's refused revisions are bounded by their construction: one entry per
/// refused publication of a submit plan, and a remount, which is a new construction,
/// starts with none and refuses a Return carrying the earlier construction's identity
/// before its list is read. No tighter bound holds: a target may name any revision at
/// or below the held one (`styles::a_refused_revision_is_dropped_after_later_acknowledgements_and_a_remount`).
#[cfg(exact_native)]
#[test]
fn refused_revisions_live_and_end_with_their_construction() {
    use crate::failure_tests::{Host, Op};
    let source = "component App\n  state count = 0\n  action send\n    count = count + 1\n  view\n    column\n      input submit=send aria-label=\"Name\" testId=\"owner\"\n      button \"Go\" press=send testId=\"go\"\n      text count.toString()\n";
    let plan = contract::compile(source).unwrap();
    let mut h = Host::new(&plan);
    h.engine.install_field_submit();
    h.apply(&Op::Open("/"));
    h.apply(&Op::Present);
    let identity = h.engine.shown_identity();
    let Ok(Answered::Node(Some(node))) = h.engine.sync(Question::Find {
        test_id: "owner".into(),
    }) else {
        panic!("missing field")
    };
    let generation = h.scene.item(node).unwrap().node.generation;
    let mut refused = Vec::new();
    for _ in 0..3 {
        assert!(h.apply(&Op::Press("go")).contains("Accepted"));
        let taken = h.apply(&Op::Take);
        let receipt = h.last.take().unwrap_or_else(|| panic!("{taken}"));
        refused.push(receipt.revision);
        assert_eq!(h.engine.refuse(receipt), Verdict::Accepted);
        h.apply(&Op::Present);
    }
    assert_eq!(h.engine.receiver.refused, refused);
    let lost = exact_scene::Target::new(refused[0], node, generation);
    let submit = Event::Submit { target: lost };
    let viewport = Viewport {
        width: 320.,
        height: 640.,
        font: 16.,
    };
    let mut remounted = CoreEngine::new(&plan, 8, test_host(viewport)).unwrap();
    remounted.install_field_submit();
    remounted.open("/").unwrap();
    assert!(remounted.receiver.refused.is_empty());
    assert_eq!(
        remounted.post_shown(identity, lost.revision, generation, submit),
        Verdict::WrongSession
    );
}

/// A product that can neither edit nodes nor change its route has no visit a row decides:
/// a property update on its back action's node projects that one site, at 8 and 64 static
/// rows, and builds nothing from the whole projection.
#[cfg(not(exact_native))]
#[test]
fn a_property_update_without_edits_projects_only_its_site() {
    let mut taken = vec![];
    for rows in [8, 64] {
        let source = format!(
            "component App\n  state label = \"a\"\n  action go(v: string)\n    label = v\n  view\n    main navigationBack=\"back\" aria-label=label\n      text \"go\" input=go testId=\"go\"\n{}",
            "      text \"static\"\n".repeat(rows)
        );
        let plan = contract::compile(&source).unwrap();
        let viewport = Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        };
        let links = exact_core_link::DYNAMIC;
        let mut engine =
            CoreEngine::<true, false>::product(&plan, 7, test_host(viewport), links).unwrap();
        engine.open("/").unwrap();
        let settle = |e: &mut CoreEngine<true, false>| {
            while let Some(r) = e.take_revision().unwrap() {
                let h = r.header;
                let a = Acknowledgement::new(h.session, h.revision, h.generation);
                assert_eq!(e.acknowledge(a), Verdict::Accepted);
            }
        };
        settle(&mut engine);
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
            test_id: "go".into(),
        }) else {
            panic!("the input")
        };
        let before = engine.table_work().unwrap();
        engine.post(Event::Text {
            node,
            text: "b".into(),
        });
        engine.run();
        settle(&mut engine);
        let after = engine.table_work().unwrap();
        let whole = after.whole_projections - before.whole_projections;
        let sites = after.sites_projected - before.sites_projected;
        println!("{rows} static rows: {sites} sites, {whole} whole projections");
        taken.push((whole, sites));
    }
    assert_eq!(taken[0], taken[1], "the same work at both sizes");
    assert_eq!(taken[0].0, 0, "no whole projection");
}

/// A routed plan with `visits` visits, each with its own keyed column, all relabelled in one
/// turn: the entries' recomputation compares and inspects in proportion to the visits, at 4
/// and 32 visits, not their square.
#[cfg(not(exact_native))]
#[test]
fn relabelling_every_visit_recomputes_entries_in_proportion() {
    let source = "routes nav\n  home \"/\"\n    item \"/i/:id\"\n  notfound\ncomponent App\n  state n = 0\n  state mark = \"m\"\n  action deeper\n    let next = n + 1\n    n = next\n    nav = push(nav, path(\"item\", `${next}`))\n  action remark\n    mark = `${mark}!`\n  view\n    main navigationKey=`${top(nav).id}` width=\"100%\" height=\"100%\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${e.id}` position=\"absolute\" inset=0 aria-label=mark\n          button press=deeper testId=\"deeper\"\n            text \"Deeper\"\n          button press=remark testId=\"remark\"\n            text \"Remark\"\n";
    let plan = contract::compile(source).unwrap();
    let mut per = vec![];
    for visits in [4u64, 32] {
        let mut host = crate::failure_tests::Host::new(&plan);
        let settle = |host: &mut crate::failure_tests::Host| {
            use crate::failure_tests::Op;
            while host.apply(&Op::Present).starts_with("taken") {}
        };
        use crate::failure_tests::Op;
        assert_eq!(host.apply(&Op::Open("/")), "Ok(\"/\")");
        settle(&mut host);
        for _ in 1..visits {
            assert!(host.apply(&Op::Press("deeper")).contains("Accepted"));
            settle(&mut host);
        }
        let before = host.engine.table_work().unwrap();
        assert!(host.apply(&Op::Press("remark")).contains("Accepted"));
        settle(&mut host);
        let after = host.engine.table_work().unwrap();
        assert_eq!(after.whole_projections, before.whole_projections);
        let compared = (after.entries_compared - before.entries_compared)
            + (after.keys_compared - before.keys_compared);
        println!("{visits} visits: {compared} entries compared and candidates inspected");
        per.push(compared);
    }
    // Linear: the work at 32 visits is at most eight times the work at 4, and a little.
    assert!(per[1] <= 8 * per[0] + 8, "{per:?}");
}

#[test]
fn a_member_reply_counts_the_aggregate_at_the_engine_boundary() {
    let count = 10_000;
    for http in [false, true] {
        let declaration = if http {
            "source read(id: number) -> number:\n  url \"https://requests.example/{id}\"\n"
        } else {
            ""
        };
        let source = format!("{declaration}component App\n  state keys = range({count})\n  resource answers = read(id) for id in keys as shape number\n  view\n    text pending(answers).toString() height=24\n");
        let plan = contract::compile(&source).unwrap();
        let host = test_host(Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        });
        let mut engine = CoreEngine::new(&plan, 7, host).unwrap();
        engine.open("/").unwrap();
        let (cap, reply) = if http {
            let work = engine.take_work();
            assert_eq!(work.len(), count);
            (
                work.into_iter().nth(count / 2).unwrap().capability,
                Reply::Response {
                    status: 200,
                    headers: vec![],
                    body: b"7".to_vec(),
                },
            )
        } else {
            let calls = engine.take_calls();
            assert_eq!(calls.len(), count);
            (
                calls.into_iter().nth(count / 2).unwrap().capability,
                Reply::Called(Ok(exact_plan::Value::Number(7.).to_bytes())),
            )
        };
        let start = engine.next_turn_index();
        let before = engine.session.as_ref().unwrap().member_work(0).unwrap();
        assert_eq!(engine.deliver(&cap, reply), Verdict::Accepted);
        let after = engine.session.as_ref().unwrap().member_work(0).unwrap();
        let turns = engine.turns(start);
        let [turn] = turns.as_slice() else {
            panic!("one delivery turn")
        };
        let encoded = if http {
            assert!(turn.writes.is_empty());
            0
        } else {
            let [write] = turn.writes.as_slice() else {
                panic!("one aggregate write")
            };
            assert_eq!(write.slot, "answers");
            let values: Vec<u8> = serde_json::from_str(&write.value).unwrap();
            assert_eq!(values[count / 2], 7);
            values.len()
        };
        let (reads, writes) = (after.0 - before.0, after.1 - before.1);
        println!("{count} members, HTTP {http}: {reads} record reads, {writes} reply writes, {encoded} encoded elements");
        assert_eq!(
            (reads, writes, encoded),
            if http {
                (2, 1, 0)
            } else {
                (count + 1, 1, count)
            }
        );
    }
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn label_projection_shares_stacking_inputs_until_opacity_changes() {
    // Law: an accepted label edit, with its publication and acknowledgement, copies no
    // retained stacking input, whatever the number of retained rows: the count holds every
    // entry inserted into a map and every entry a clone of a map copies. One seed publishes
    // the same edit by a full projection, which writes each of the retained + 1 inputs
    // again; the other copies the whole map during the turn and drops the copy, so the turn
    // still publishes the map it held.
    for retained in [8, 64] {
        for (seed, copy) in [
            (Seed::None, false),
            (Seed::FullProjection, false),
            (Seed::None, true),
        ] {
            let source = include_str!("../tests/fixtures/opacity-label.contract").to_owned()
                + &"      view opacity=(dim ? 0.75 : 1) width=32 height=1\n".repeat(retained);
            let plan = contract::compile(&source).unwrap();
            let mut engine = grid_engine(&plan, 7, 640.);
            let find = |engine: &mut CoreEngine, test_id: &str| {
                let Answered::Node(Some(node)) = engine
                    .sync(Question::Find {
                        test_id: test_id.into(),
                    })
                    .unwrap()
                else {
                    panic!("missing {test_id}")
                };
                node
            };
            engine.open("/").unwrap();
            present_revision(&mut engine, 7);
            let held = engine
                .view
                .last
                .as_ref()
                .unwrap()
                .stacking_inputs
                .clone()
                .unwrap();
            assert_eq!(held.len(), retained + 1);
            assert_eq!(
                engine.view.sites.stacking_written.get(),
                retained as u64 + 1
            );
            engine.tests.seed = seed;
            engine.view.sites.copy_stacking = copy;
            let before = engine.view.sites.stacking_written.get();
            let node = find(&mut engine, "edit");
            let start = Instant::now();
            assert_eq!(
                engine.post(Event::Text {
                    node,
                    text: "after".into()
                }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            present_revision(&mut engine, 7);
            let elapsed = start.elapsed();
            let copied = engine.view.sites.stacking_written.get() - before;
            println!(
                "{retained} retained, full projection seed {}, copy seed {copy}: {copied} stacking inputs copied in {} ns",
                seed == Seed::FullProjection,
                elapsed.as_nanos()
            );
            let next = engine
                .view
                .last
                .as_ref()
                .unwrap()
                .stacking_inputs
                .as_ref()
                .unwrap();
            let kept = std::rc::Rc::ptr_eq(&held, next);
            if seed == Seed::FullProjection {
                assert_eq!(copied, retained as u64 + 1);
                continue;
            }
            assert!(kept, "the turn publishes the map it held");
            if copy {
                assert_eq!(copied, retained as u64 + 1);
                continue;
            }
            assert_eq!(copied, 0);

            let node = find(&mut engine, "lighten");
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            present_revision(&mut engine, 7);
            let next = engine
                .view
                .last
                .as_ref()
                .unwrap()
                .stacking_inputs
                .as_ref()
                .unwrap();
            assert!(
                held.as_ref() != next.as_ref(),
                "opacity must replace the map"
            );
            in_place_equals_rebuild(&mut engine);
        }
    }
}

/// The page of the scrolls below: a list in the first entry's panel of each of two declared
/// tabs, or of none, with `rows` nodes beside the panels.
#[cfg(not(exact_native))]
fn panels(tab: &str, rows: usize) -> Plan {
    let source = format!(
        "routes nav\n  {tab}home \"/\"\n    item \"/item/:id\"\n  {tab}away \"/away\"\n  notfound\ncomponent App\n  state n = 0\n  action more\n    n = n + 1\n  action open\n    nav = push(nav, \"/item/1\")\n  action pick(name: string)\n    nav = select(nav, name)\n  view\n    main navigationKey=`${{top(nav).id}}`\n      button press=more testId=\"more\"\n        text `${{n}}`\n      button press=open testId=\"open\"\n        text \"open\"\n      button press=pick(\"home\") testId=\"home\"\n        text \"home\"\n      button press=pick(\"away\") testId=\"away\"\n        text \"away\"\n{}      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${{e.id}}`\n            if e.name == \"home\"\n              list height=40 overflow-y=\"auto\" testId=\"first\"\n                text \"row\"\n",
        "      text \"retained\"\n".repeat(rows)
    );
    contract::compile(&source).unwrap()
}

/// The entries a clean scroll reads, at 1, 8 and 64 visits. The list of the selected tab's
/// one visit reads its own, whatever another tab holds; the list under pushed pages reads
/// its own and the one over it; and a router with no declared tab reads none. Seed: the
/// visits of every tab in one order are the scene's, and no entry is read.
#[cfg(not(exact_native))]
#[test]
fn a_clean_scroll_reads_the_same_entries_whatever_was_visited() {
    use crate::failure_tests::{Host, Op};
    let run = |tab: &str, away: bool, visits: usize, seed: Seed| {
        let mut h = Host::new(&panels(tab, 1));
        h.engine.open("/").unwrap();
        h.apply(&Op::Present);
        if away {
            h.apply(&Op::Press("away"));
        }
        for _ in 0..visits {
            h.apply(&Op::Press("open"));
        }
        if away {
            h.apply(&Op::Press("home"));
        }
        while h.apply(&Op::Present).starts_with("taken") {}
        h.engine.tests.seed = seed;
        let before = h.engine.tests.entries_read.get();
        let said = h.apply(&Op::Scroll("first"));
        assert_eq!(
            said.contains("Dropped"),
            !away || seed == Seed::FlatTabs,
            "{said}"
        );
        h.engine.tests.entries_read.get() - before
    };
    for visits in [1, 8, 64] {
        assert_eq!(run("tab ", true, visits, Seed::None), 1, "{visits} visits");
        assert_eq!(run("tab ", false, visits, Seed::None), 2, "{visits} visits");
        assert_eq!(run("", false, visits, Seed::None), 0, "{visits} visits");
        assert_eq!(
            run("tab ", true, visits, Seed::FlatTabs),
            0,
            "{visits} visits"
        );
    }
}

/// The route declarations a clean scroll reads. A routed plan with no declared tab reads
/// none, at 1, 8 and 64 visits: its links hold no choice between tabs. One with tabs reads to
/// the first declaration of its selected tab. Seed: the plan with no tab reads every
/// declaration to learn that.
#[cfg(not(exact_native))]
#[test]
fn a_clean_scroll_with_no_tab_reads_no_declaration() {
    use crate::failure_tests::{Host, Op};
    let run = |tab: &str, visits: usize, seed: Seed| {
        let mut h = Host::new(&panels(tab, 1));
        h.engine.tests.seed = seed;
        h.engine.open("/").unwrap();
        for _ in 1..visits {
            h.apply(&Op::Press("open"));
        }
        while h.apply(&Op::Present).starts_with("taken") {}
        let before = h.engine.tests.declarations_read.get();
        let said = h.apply(&Op::Scroll("first"));
        assert_eq!(said.contains("Dropped"), visits > 1, "{said}");
        h.engine.tests.declarations_read.get() - before
    };
    for visits in [1, 8, 64] {
        assert_eq!(run("", visits, Seed::None), 0, "{visits} visits");
        assert_eq!(run("tab ", visits, Seed::None), 1, "{visits} visits");
        assert_eq!(run("", visits, Seed::ScannedRoutes), 4, "{visits} visits");
    }
}

#[test]
fn a_label_update_keeps_the_verified_rank() {
    use exact_scene::{Label, PaintOrder, Sides, Table};
    let mut held = Sides::default();
    held.stacking
        .insert(7, (PaintOrder::new(7, 4, 0, 0), String::new()));
    let mut fresh = Sides::default();
    fresh.labels.insert(7, (Label::default(), String::new()));
    for keep in [true, false] {
        let mut rows = Sides::default();
        let mut removed = Vec::new();
        let count =
            crate::carried::diff_node_sides(7, keep, &held, &fresh, &mut rows, &mut removed);
        assert_eq!(rows.labels, fresh.labels);
        assert!(rows.stacking.is_empty());
        assert_eq!(removed.len(), usize::from(!keep));
        if !keep {
            assert_eq!(removed[0].table, Table::PaintOrder as u32);
        }
        assert_eq!(count, 1 + u64::from(!keep));
    }
}
