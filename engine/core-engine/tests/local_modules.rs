#![cfg(all(exact_native, feature = "app-modules"))]
//! Exercise app-owned provider calls and typed view events through a published plan.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{
    Answered, Calls, Engine, Event, Measurement, Metrics, Question, Reply, StyledPlatform, Verdict,
    DEFAULT_VIEWPORT,
};
use exact_plan::{Plan, Value};
use exact_scene::{Acknowledgement, NativeEvent, NativeViewData, Snapshot, Target};
use std::fs;

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, _: &Measurement<'_>) -> Metrics {
        Metrics::new(32., 20., 15.)
    }
}

fn boot() -> (Plan, CoreEngine, Snapshot) {
    boot_with_dimensions("width=200 height=100")
}

fn boot_with_dimensions(dimensions: &str) -> (Plan, CoreEngine, Snapshot) {
    boot_with_source(&r#"use read as sample, mark, Sample, meter-view as app-meter from "local/meter"

component App:
  mutation result as shape string
  state status = ""
  action start:
    send result = sample(value="first", count=2)
  action both:
    send result = sample(value="first", count=2)
    mark()
    mark()
  action clear:
    status = "empty"
  action accept(item: Sample):
    status = item.code
  view:
    column:
      app-meter id="mounted" testId="meter" status=status changed=accept cleared=clear width=200 height=100
      button "Both" testId="both" press=both
      button "Start" testId="start" press=start
"#.replace("width=200 height=100", dimensions))
}

fn boot_with_source(contract: &str) -> (Plan, CoreEngine, Snapshot) {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let module = root.join("modules/meter");
    fs::create_dir_all(module.join("web")).unwrap();
    fs::write(
        module.join("web/index.mjs"),
        "export function read() { return '' }",
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"sample.meter","name":"Meter"},"packages":["local/meter"]}"#,
    )
    .unwrap();
    fs::write(
        module.join("module.contract"),
        r#"type Sample = {
  code: string,
}
module:
  async read(value: string, count: number) -> string
  async mark() -> unit
  view meter-view:
    prop paused: boolean = false
    prop status: string
    event changed(sample: Sample)
    event cleared()
"#,
    )
    .unwrap();
    let source = root.join("app.contract");
    fs::write(&source, contract).unwrap();
    let plan = contract::compile_path(&source).unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    let mut engine = CoreEngine::new(
        &plan,
        1,
        HostInputs {
            viewport: DEFAULT_VIEWPORT,
            platform: Box::new(Fixed),
            column: StyleColumn::Web,
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let mut snapshot = Snapshot::default();
    present(&mut engine, &mut snapshot);
    (plan, engine, snapshot)
}

fn present(engine: &mut CoreEngine, snapshot: &mut Snapshot) {
    let revision = engine.take_revision().unwrap().expect("scene changed");
    snapshot.apply(&revision).unwrap();
    let h = revision.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
}

fn find(engine: &mut CoreEngine, id: &str) -> u32 {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() }) else {
        panic!("no node with testId={id}");
    };
    node
}

#[test]
fn native_measurements_follow_only_the_live_mounted_revision() {
    let (_, mut engine, mut scene) = boot_with_dimensions("width=90");
    let node = find(&mut engine, "meter");
    let rev = scene.header.revision;
    let generation = scene.item(node).unwrap().node.generation;
    let live = Target::new(rev, node, generation);
    let button = find(&mut engine, "start");
    for stale in [
        Target::new(rev, button, scene.item(button).unwrap().node.generation),
        Target::new(rev, node, generation + 1),
        Target::new(rev + 1, node, generation),
    ] {
        assert_eq!(
            engine.set_native_intrinsic(stale, (90., 30.)),
            Verdict::Dropped
        );
    }
    assert_eq!(
        engine.set_native_intrinsic(live, (0., f32::NAN)),
        Verdict::AppRefused
    );
    assert_eq!(
        engine.set_native_intrinsic(live, (90., 30.)),
        Verdict::Accepted
    );
    present(&mut engine, &mut scene);
    assert_eq!(scene.item(node).unwrap().node.height, 30.);
    assert_eq!(
        engine.set_native_intrinsic(live, (90., 60.)),
        Verdict::Dropped
    );
    let next = Target::new(scene.header.revision, node, generation);
    assert_eq!(
        engine.set_native_intrinsic(next, (90., 60.)),
        Verdict::Accepted
    );
    present(&mut engine, &mut scene);
    assert_eq!(scene.item(node).unwrap().node.height, 60.);
}

#[test]
fn local_call_carries_its_qualified_identity_and_one_options_record() {
    let (plan, mut engine, _) = boot();
    let node = find(&mut engine, "start");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let [call] = engine
        .take_calls()
        .try_into()
        .ok()
        .expect("one provider call");
    let row = plan.module_named(&call.source).unwrap();
    assert_eq!(plan.str(row.package), "local/meter");
    assert_eq!(plan.str(row.declared), "read");
    assert_eq!(
        Value::from_bytes(&call.args).unwrap(),
        Value::list(vec![Value::record(vec![
            Value::Number(2.),
            Value::str("first")
        ])])
    );
    let reply = Reply::Called(Ok(Value::str("accepted").to_bytes()));
    assert_eq!(engine.deliver(&call.capability, reply), Verdict::Accepted);
    assert!(engine.take_calls().is_empty());
}

#[test]
fn local_event_decodes_a_record_and_updates_only_the_mounted_view() {
    let (_, mut engine, mut snapshot) = boot();
    let node = find(&mut engine, "meter");
    let (_, payload) = snapshot.row::<NativeViewData>(node).unwrap();
    assert_eq!(
        payload,
        "local-s5-meter-meter-view\0{\"@exact:id\":\"mounted\",\"paused\":\"false\",\"status\":\"\"}"
    );
    let target = Target::new(
        snapshot.header.revision,
        node,
        snapshot.item(node).unwrap().node.generation,
    );
    assert_eq!(
        engine.post(Event::Native {
            target,
            kind: NativeEvent::Message,
            request: 0,
            value: r#"{"exact:event":"changed","args":[{"code":"decoded"}]}"#.into(),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine, &mut snapshot);
    let (_, payload) = snapshot.row::<NativeViewData>(node).unwrap();
    assert_eq!(
        payload,
        "local-s5-meter-meter-view\0{\"@exact:id\":\"mounted\",\"paused\":\"false\",\"status\":\"decoded\"}"
    );
    let revision = snapshot.header.revision;
    let generation = snapshot.item(node).unwrap().node.generation;
    for (gen, payload) in [
        (
            generation,
            r#"{"exact:event":"changed","args":[{"code":3}]}"#,
        ),
        (generation, r#"{"exact:event":"unrecognized","args":[]}"#),
        (generation, r#"{"exact:event":"changed","args":[]}"#),
        (generation + 1, r#"{"exact:event":"cleared","args":[]}"#),
    ] {
        assert_eq!(
            engine.post(Event::Native {
                target: Target::new(revision, node, gen),
                kind: NativeEvent::Message,
                request: 0,
                value: payload.into()
            }),
            Verdict::Queued
        );
        let expected = if gen == generation {
            Verdict::CommitRefused
        } else {
            Verdict::Dropped
        };
        assert_eq!(engine.run(), expected, "{payload}");
        assert!(engine.take_revision().unwrap().is_none());
        assert!(engine.take_calls().is_empty());
    }
    assert_eq!(
        engine.post(Event::Native {
            target: Target::new(revision, node, generation),
            kind: NativeEvent::Message,
            request: 0,
            value: r#"{"exact:event":"cleared","args":[]}"#.into()
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine, &mut snapshot);
    let (_, payload) = snapshot.row::<NativeViewData>(node).unwrap();
    assert!(payload.contains(r#""status":"empty""#));
}

#[test]
fn typed_view_events_bind_the_mounted_child_and_its_current_props() {
    let (_, mut engine, mut scene) = boot_with_source(
        r#"use Sample, meter-view from "local/meter"
component App:
  state prefix = "before"
  action rename:
    prefix = "after"
  view:
    column:
      Meter(name="first", prefix="other")
      Meter(name="second", prefix=prefix)
      button prefix testId="rename" press=rename
component Meter(name: string, prefix: string):
  state status = "ready"
  action accept(item: Sample):
    status = prefix + item.code
  action clear:
    status = "cleared"
  view:
    meter-view(testId=name, status=status, cleared=clear, changed=accept, width=100, height=50)
"#,
    );
    let first = find(&mut engine, "first");
    let second = find(&mut engine, "second");
    let node = find(&mut engine, "rename");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine, &mut scene);
    for (value, status) in [
        (
            r#"{"exact:event":"changed","args":[{"code":"!"}]}"#,
            "after!",
        ),
        (r#"{"exact:event":"cleared","args":[]}"#, "cleared"),
    ] {
        let target = Target::new(
            scene.header.revision,
            second,
            scene.item(second).unwrap().node.generation,
        );
        assert_eq!(
            engine.post(Event::Native {
                target,
                kind: NativeEvent::Message,
                request: 0,
                value: value.into(),
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        present(&mut engine, &mut scene);
        for (node, expected) in [(first, "ready"), (second, status)] {
            let (_, props) = scene.row::<NativeViewData>(node).unwrap();
            assert!(
                props.contains(&format!(r#""status":"{expected}""#)),
                "{props}"
            );
        }
    }
}

#[test]
fn mixed_unit_and_result_calls_dispatch_once_per_statement() {
    let (plan, mut engine, _) = boot();
    let node = find(&mut engine, "both");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let calls = engine.take_calls();
    let declared: Vec<_> = calls
        .iter()
        .map(|call| plan.str(plan.module_named(&call.source).unwrap().declared))
        .collect();
    assert_eq!(declared, ["read", "mark", "mark"]);
    assert_eq!(
        Value::from_bytes(&calls[1].args).unwrap(),
        Value::list(vec![])
    );
    for (call, value) in calls
        .iter()
        .zip([Value::str("accepted"), Value::Unit, Value::Unit])
    {
        let reply = Reply::Called(Ok(value.to_bytes()));
        assert_eq!(engine.deliver(&call.capability, reply), Verdict::Accepted);
    }
    assert!(engine.take_calls().is_empty());
}

#[test]
fn live_samples_commit_in_order_and_retirement_revokes_the_producer() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::create_dir_all(app.join("modules/meter/web")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"test.live","name":"Live"},"packages":["local/meter"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("modules/meter/web/index.mjs"),
        "export function samples() {}",
    )
    .unwrap();
    fs::write(
        app.join("modules/meter/module.contract"),
        "module:\n  stream samples: string lossless(10)\n",
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"use samples from "local/meter"
component App:
  state shown = true
  resource last = samples() when shown as shape string else empty()
  action stop:
    shown = false
  view:
    column:
      text last
      button "Stop" testId="stop" press=stop
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    let mut engine = CoreEngine::new(
        plan,
        4,
        HostInputs {
            viewport: DEFAULT_VIEWPORT,
            platform: Box::new(Fixed),
            column: StyleColumn::Web,
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let mut snapshot = Snapshot::default();
    present(&mut engine, &mut snapshot);
    let cap = &engine.take_calls().remove(0).capability;
    assert_ne!(
        engine.publish_module_value(cap, 1, Value::Bool(true)),
        Verdict::Accepted
    );
    assert_eq!(
        engine.publish_module_value(cap, 1, Value::str("first")),
        Verdict::Accepted
    );
    present(&mut engine, &mut snapshot);
    assert_ne!(
        engine.publish_module_value(cap, 1, Value::str("duplicated")),
        Verdict::Accepted
    );
    assert_ne!(
        engine.publish_module_value(cap, 3, Value::str("skipped")),
        Verdict::Accepted
    );
    assert_eq!(
        engine.publish_module_value(cap, 2, Value::str("second")),
        Verdict::Accepted
    );
    present(&mut engine, &mut snapshot);
    assert!(engine.accepts_reply(cap));
    assert!(engine.take_calls().is_empty());
    let node = find(&mut engine, "stop");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(!engine.accepts_reply(cap));
    assert_ne!(
        engine.publish_module_value(cap, 3, Value::str("retired")),
        Verdict::Accepted
    );
}
