#![cfg(exact_native)]
use exact_apple_session::Session;
use exact_engine_api::{Answered, Engine, Event, Metrics, Platform, Question, Verdict};
use exact_scene::{NativeEvent, Target};
struct Measure;
impl Platform for Measure {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Metrics {
            width: (text.len() as f32 * size / 2.).min(width),
            height: size,
            baseline: size * 0.8,
        }
    }
}
fn boot(source: &str) -> Session {
    let plan = contract::compile(source).unwrap();
    let mut s =
        Session::boot::<true>(&plan.encode(), 1, 390., 844., 17., Box::new(Measure)).unwrap();
    assert!(s.open("/"));
    s
}
fn target(s: &mut Session, id: &str) -> Target {
    let e = s.engine().unwrap();
    let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap() else {
        panic!("target {id}")
    };
    let tables = e.engine.project_tables().unwrap().unwrap();
    let n = tables
        .items
        .iter()
        .find(|i| i.node.node == node)
        .unwrap()
        .node;
    Target::new(1, node, n.generation)
}
fn post(s: &mut Session, target: Target, kind: NativeEvent, request: u64) -> Verdict {
    let e = s.engine().unwrap();
    assert_eq!(
        e.post(Event::Native {
            target,
            kind,
            request,
            value: String::new()
        }),
        Verdict::Queued
    );
    e.run()
}
#[test]
fn activation_close_and_cancel_use_authored_handlers_and_refuse_stale_input() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/apple-alerts/app.contract"),
    )
    .unwrap();
    let mut s = boot(&source);
    let action = target(&mut s, "remove");
    let dialog = target(&mut s, "alert");
    assert_eq!(
        post(&mut s, action, NativeEvent::Activate, 1),
        Verdict::Accepted
    );
    assert!(s
        .engine()
        .unwrap()
        .turns(0)
        .last()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.slot == "chosen" && w.value == "\"remove\""));
    assert_eq!(
        post(&mut s, dialog, NativeEvent::Close, 2),
        Verdict::Accepted
    );
    assert!(s
        .engine()
        .unwrap()
        .turns(0)
        .last()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.slot == "closes" && w.value == "1"));
    let stale = Target {
        generation: action.generation + 1,
        ..action
    };
    assert_eq!(
        post(&mut s, stale, NativeEvent::Activate, 3),
        Verdict::Dropped
    );
    let mut s=boot("component App\n  state cancels = 0\n  action cancel\n    cancels = cancels + 1\n    preventDefault()\n  view\n    column\n      dialog id=\"sheet\" cancel=cancel testId=\"sheet\"\n        text \"Sheet\"\n");
    let dialog = target(&mut s, "sheet");
    assert_eq!(
        post(&mut s, dialog, NativeEvent::RequestClose, 4),
        Verdict::Accepted
    );
    let d = s.engine().unwrap().engine.native_decision();
    assert_eq!((d.request, d.allowed), (4, 0));
    assert!(s
        .engine()
        .unwrap()
        .turns(0)
        .last()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.slot == "cancels" && w.value == "1"));
}
#[test]
fn a_switch_presents_on_uikit_and_a_toggle_reaches_its_change_handler() {
    use exact_scene::{state, Authored, Host, Snapshot};
    let mut s = boot("component App\n  state on = false\n  action toggle(v: bool)\n    on = v\n  view\n    column\n      input type=\"checkbox\" switch checked=on change=toggle aria-label=\"Wi-Fi\" testId=\"wifi\"\n");
    let mut held = Snapshot::default();
    let first = s.engine().unwrap().take_revision().unwrap().unwrap();
    first.presentable(Host::Uikit).unwrap();
    held.apply(&first).unwrap();
    let h = first.header;
    let ack = exact_engine_api::Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(s.engine().unwrap().acknowledge(ack), Verdict::Accepted);
    let wifi = target(&mut s, "wifi");
    let checked = |held: &Snapshot| {
        held.row::<Authored>(wifi.node)
            .is_some_and(|(row, _)| row.state & state::CHECKED != 0)
    };
    assert!(!checked(&held));
    let e = s.engine().unwrap();
    for kind in [NativeEvent::ControlInput, NativeEvent::ControlChange] {
        let value = "true".into();
        let toggle = Event::Native {
            target: wifi,
            kind,
            request: 0,
            value,
        };
        assert_eq!(e.post(toggle), Verdict::Queued);
        assert_eq!(e.run(), Verdict::Accepted);
    }
    let turns = e.turns(0);
    let writes = &turns.last().unwrap().writes;
    assert!(writes.iter().any(|w| w.slot == "on" && w.value == "true"));
    let next = e.take_revision().unwrap().unwrap();
    next.presentable(Host::Uikit).unwrap();
    held.apply(&next).unwrap();
    assert!(checked(&held));
}

#[cfg(exact_markdown_runs)]
#[test]
fn markdown_label_publishes_the_lines_and_faces_measured_for_uikit() {
    use exact_apple_session::{
        exact_snapshot_apply, exact_snapshot_side_text, exact_snapshot_text, Held,
    };
    use exact_scene::{Revision, Table};
    const TEXT: &str = "bold and code\n\n• item one\n• item two";
    struct Label;
    impl exact_engine_api::StyledPlatform for Label {
        fn measure(&self, request: &exact_scene::text::Measurement<'_>) -> Metrics {
            let text: String = request.runs.iter().map(|run| run.text.as_ref()).collect();
            assert_eq!(text, TEXT);
            assert_eq!(
                request.paragraph.white_space,
                exact_schema::WhiteSpace::PreWrap
            );
            let face = |word: &str| {
                request
                    .runs
                    .iter()
                    .find(|r| r.text == word)
                    .unwrap_or_else(|| panic!("missing separate run for {word}"))
                    .style
            };
            assert_eq!(face("bold").font_weight, 700);
            assert_eq!(face("code").font_family, 6);
            Metrics::new(150., 80., 16.)
        }
    }
    let plan = contract::compile(
        r#"component App:
  view:
    column padding=40 padding-top=120:
      text "**bold** and `code`\n- item one\n- item two" markup="markdown"
"#,
    )
    .unwrap();
    let mut session =
        Session::boot_styled::<true>(&plan.encode(), 1, 390., 844., 17., Box::new(Label)).unwrap();
    let revision = session.take().unwrap();
    let node = revision
        .nodes
        .iter()
        .find(|n| n.kind == exact_scene::Kind::Text as u32)
        .unwrap();
    assert_eq!(node.height, 80.);
    let mut held = Held::default();
    let raw = std::ptr::from_mut(&mut held).cast();
    unsafe {
        assert!(exact_snapshot_apply(
            raw,
            (&revision as *const Revision).cast()
        ));
        let mut count = 0;
        let displayed = exact_snapshot_text(raw, node.node, &mut count);
        assert!(!displayed.is_null());
        assert_eq!(
            std::slice::from_raw_parts(displayed, count),
            TEXT.as_bytes()
        );
        let wire = exact_snapshot_side_text(
            raw,
            Table::MarkdownRuns as u32,
            node.node.into(),
            &mut count,
        );
        assert!(!wire.is_null() && count > 0);
    }
}
