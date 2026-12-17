//! W1 verification of `postMessage(text, target)` draining and `exactSurface("world")` updates
//! on `CoreEngine` (`LLP 1221.000` D4.3).

use exact_core_engine::{CoreEngine, HostInputs, SurfaceMessage};
use exact_core_plan::StyleColumn;
use exact_engine_api::{Answered, Engine, Event, Question, StyledPlatform, Verdict, Viewport};
use exact_plan::Plan;
use exact_scene::{Acknowledgement, Metrics};
use std::path::Path;

struct FixedMeasure;
impl StyledPlatform for FixedMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.0,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs[0].style.font_size;
        let advance = size * 0.5;
        let per_line = ((width / advance).floor() as usize).max(1);
        let (mut widest, mut lines) = (0, 0);
        for line in text.split('\n') {
            let chars = line.chars().count();
            widest = widest.max(chars.min(per_line));
            lines += chars.max(1).div_ceil(per_line);
        }
        Metrics::new(
            (advance * widest as f32).min(width),
            size * 1.25 * lines as f32,
            size * 0.75,
        )
    }
}

fn present(engine: &mut CoreEngine) {
    if let Some(rev) = engine.take_revision().unwrap() {
        assert_eq!(
            engine.acknowledge(Acknowledgement {
                session: rev.header.session,
                generation: rev.header.generation,
                revision: rev.header.revision,
            }),
            Verdict::Accepted
        );
    }
}

fn boot_contract(rel: &str) -> CoreEngine {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let plan = Plan::decode(&contract::compile_path(&path).unwrap().encode()).unwrap();
    boot_plan(plan)
}

fn boot_plan(plan: Plan) -> CoreEngine {
    let missing = exact_core_link::admit(&plan).unwrap().missing;
    assert!(missing.is_empty(), "admit: {missing:?}");
    let host = HostInputs {
        viewport: Viewport {
            width: 1280.0,
            height: 800.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Web,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    present(&mut engine);
    engine
}

fn tap(engine: &mut CoreEngine, test_id: &str) {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: test_id.into(),
    }) else {
        panic!("expected node with testId={test_id}");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(engine);
}

fn check_fifo_order(actual: &[SurfaceMessage], expected: &[(&str, &str)]) -> Result<(), String> {
    let want: Vec<SurfaceMessage> = expected
        .iter()
        .map(|(target, text)| SurfaceMessage {
            target: (*target).into(),
            text: (*text).into(),
        })
        .collect();
    if actual == want.as_slice() {
        Ok(())
    } else {
        Err(format!("surface messages {actual:?} != expected {want:?}"))
    }
}

#[test]
fn a_timer_posts_to_the_world_without_another_input() {
    for edit in ["", "    label = \"sent\"\n"] {
        let source = format!(
            r#"component App:
  state label = "ready"
  action measure:
{edit}    postMessage("layout", "world")
    postMessage("roll", "world")
  task measureLayout mount:
    after(16, measure)
  view:
    canvas surface=world() width=200 height=200:
      text label
"#
        );
        let mut engine = boot_plan(contract::compile(&source).unwrap());
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(16.) }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine);
        let first = engine
            .pop_surface_message()
            .expect("timer command before a tap");
        check_fifo_order(&[first], &[("world", "layout")]).unwrap();
        check_fifo_order(&engine.take_surface_messages(), &[("world", "roll")]).unwrap();
        assert_eq!(engine.pop_surface_message(), None);
    }
}

#[test]
fn the_first_task_can_post_before_a_timer_changes_the_hud() {
    let source = r#"component App:
  state label = "ready"
  action start:
    postMessage("start", "world")
  action resize:
    label = "resized"
    postMessage("layout", "world")
  task startup when true key=1:
    change(start)
  task measureLayout mount:
    after(16, resize)
  view:
    canvas surface=world() width=200 height=200:
      text label
"#;
    let mut engine = boot_plan(contract::compile(source).unwrap());
    for (by_ms, text) in [(0., "start"), (16., "layout")] {
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(by_ms) }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine);
        check_fifo_order(&engine.take_surface_messages(), &[("world", text)]).unwrap();
    }
}

#[test]
fn taps_and_a_timer_share_one_fifo() {
    let source = r#"component App:
  action tick:
    postMessage("timer", "world")
  action tapWorld:
    postMessage("tap", "world")
  task measureLayout mount:
    after(16, tick)
  view:
    canvas surface=world() width=200 height=200:
      button "Send" press=tapWorld testId="send"
"#;
    let mut engine = boot_plan(contract::compile(source).unwrap());
    tap(&mut engine, "send");
    assert_eq!(
        engine.post(Event::Clock { by_ms: Some(16.) }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine);
    let first = engine.pop_surface_message().unwrap();
    let second = engine
        .pop_surface_message()
        .expect("timer before the next tap");
    tap(&mut engine, "send");
    let third = engine.pop_surface_message().unwrap();
    assert_eq!(engine.pop_surface_message(), None);
    check_fifo_order(
        &[first, second, third],
        &[("world", "tap"), ("world", "timer"), ("world", "tap")],
    )
    .unwrap();
}

#[test]
fn chronobounce_post_message_drains_fifo_and_surface_updates_hud() {
    let mut engine = boot_contract("../../apps/chronobounce/app.contract");
    assert!(engine.take_surface_messages().is_empty());

    let v = engine.set_surface_record(
        "world",
        Some(r#"{"score":42,"combo":3,"bestStreak":5,"shotsLeft":2,"chimesRemaining":1,"aimDeg":30,"shardsCarried":4,"inFlight":true,"won":false,"note":"Nice shot!"}"#),
    );
    assert_eq!(v, Verdict::Accepted);
    present(&mut engine);
    let Ok(Answered::Node(Some(score))) = engine.sync(Question::Find {
        test_id: "score".into(),
    }) else {
        panic!("expected score node");
    };
    let Ok(Answered::Texts(texts)) = engine.sync(Question::Text { node: score }) else {
        panic!("expected score text");
    };
    assert_eq!(texts, vec!["Score 42".to_owned()]);

    tap(&mut engine, "btn-aim-left");
    tap(&mut engine, "btn-fire");
    tap(&mut engine, "btn-reset");

    let drained = engine.take_surface_messages();
    assert_eq!(
        drained.len(),
        3,
        "expected 3 queued postMessage commands: {drained:?}"
    );
    assert!(drained.iter().all(|m| m.target == "world"));
    assert_eq!(drained[0].text, "aim_left");
    assert_eq!(drained[1].text, "fire");
    assert_eq!(drained[2].text, "reset");
    assert!(
        engine.take_surface_messages().is_empty(),
        "drain clears queue"
    );

    tap(&mut engine, "btn-aim-left");
    tap(&mut engine, "btn-fire");
    assert_eq!(
        engine.pop_surface_message(),
        Some(SurfaceMessage {
            target: "world".into(),
            text: "aim_left".into(),
        })
    );
    assert_eq!(
        engine.pop_surface_message(),
        Some(SurfaceMessage {
            target: "world".into(),
            text: "fire".into(),
        })
    );
    assert_eq!(engine.pop_surface_message(), None);
}

#[cfg(exact_canvas_images)]
#[test]
fn plant_life_post_message_drains_fifo_and_surface_updates_hud() {
    let mut engine = boot_contract("../../apps/plant-life/app.contract");
    assert!(engine.take_surface_messages().is_empty());

    let v = engine.set_surface_record(
        "world",
        Some(r#"{"coins":125,"heldName":"Turnip","heldCount":3,"water":4,"waterMax":5,"food":2,"foodMax":5,"bag":1,"bagValue":18,"timeLabel":"Day 2","sky":"Clear","lookName":"Golden","prompt":"Plant Seed","note":"Harvested!"}"#),
    );
    assert_eq!(v, Verdict::Accepted);
    present(&mut engine);
    let Ok(Answered::Node(Some(prompt))) = engine.sync(Question::Find {
        test_id: "prompt".into(),
    }) else {
        panic!("expected prompt node");
    };
    let Ok(Answered::Texts(texts)) = engine.sync(Question::Text { node: prompt }) else {
        panic!("expected prompt text");
    };
    assert_eq!(texts, vec!["Plant Seed".to_owned()]);

    tap(&mut engine, "btn-act");
    tap(&mut engine, "btn-water");
    tap(&mut engine, "btn-feed");
    tap(&mut engine, "btn-harvest-all");

    let drained = engine.take_surface_messages();
    check_fifo_order(
        &drained,
        &[
            ("world", "act"),
            ("world", "water"),
            ("world", "feed"),
            ("world", "harvest_all"),
        ],
    )
    .unwrap();
    assert!(
        engine.take_surface_messages().is_empty(),
        "drain clears queue"
    );
}

#[test]
fn seeded_dropped_or_reordered_surface_messages_are_refused() {
    let mut engine = boot_contract("../../apps/chronobounce/app.contract");
    tap(&mut engine, "btn-aim-left");
    tap(&mut engine, "btn-fire");
    let mut drained = engine.take_surface_messages();
    drained.reverse();
    assert!(check_fifo_order(&drained, &[("world", "aim_left"), ("world", "fire")]).is_err());
    assert!(check_fifo_order(&drained[..1], &[("world", "aim_left"), ("world", "fire")]).is_err());
}

#[test]
fn surface_record_enforces_size_limit_unread_ignore_and_duplicate_key_refusal() {
    let mut engine = boot_contract("../../apps/chronobounce/app.contract");

    // Oversized (>16 MiB) surface payload must be refused before copying.
    let huge = "x".repeat(exact_core_plan::host_facts::MAX_SURFACE_BYTES + 1);
    assert_eq!(
        engine.set_surface_record("world", Some(&huge)),
        Verdict::AppRefused
    );

    // Unread surface name is accepted without storing/copying or triggering a revision.
    assert_eq!(
        engine.set_surface_record("unread_surface", Some(r#"{"x":1}"#)),
        Verdict::Accepted
    );
    assert!(engine.take_revision().unwrap().is_none());

    // Duplicate JSON keys in a declared surface record must be refused rather than silently overwritten.
    assert_eq!(
        engine.set_surface_record("world", Some(r#"{"score": 1, "score": 2}"#)),
        Verdict::AppRefused
    );
    assert!(engine.take_revision().unwrap().is_none());
}
