use super::*;
use exact_scene::{NativeEvent, Target};

#[test]
fn native_actions_read_the_most_recently_displayed_frame() {
    let plan = contract::compile(r#"component App:
  state lines = ["a", "b"]
  state extent = 108
  state seen = 0
  action measure():
    let box = frame("sample")
    seen = box.width
    extent = extent + 24
  action hot(key: string, event: KeyboardEvent):
    measure()
  action drop(item: string, before: option<string>):
    measure()
  view:
    column:
      column id="sample" testId="sample" width=extent height=34
      input testId="item" aria-label="Item" keydown=hot
      column height=42 testId="hold" gesture="long-press(duration=0.35)" longpress=measure
      list id="rows" testId="rows" virtualized=true reorderdrop=drop estimated-item-height=40 height=96:
        for row in lines key=row:
          box reorderFor="rows" height=40 width=40
      text (`width=${seen}`) testId="result"
"#).unwrap();
    let mut inputs = host(VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.install_key_receiver();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let ack = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);

    for (id, kind, value, width) in [
        (
            "item",
            NativeEvent::Key,
            "PageDown\nPageDown\nfalse\nfalse",
            108,
        ),
        ("hold", NativeEvent::LongPress, "", 132),
        (
            "rows",
            NativeEvent::ReorderDrop,
            r#"["b","a","rows","rows"]"#,
            156,
        ),
    ] {
        let sample = find(&mut engine, "sample").unwrap();
        assert_eq!(scene.item(sample).unwrap().node.width, width as f32);
        let node = find(&mut engine, id).unwrap();
        let generation = scene.item(node).unwrap().node.generation;
        let event = Event::Native {
            target: Target::new(scene.header.revision, node, generation),
            kind,
            request: 0,
            value: value.into(),
        };
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let ack = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
        let result = find(&mut engine, "result").unwrap();
        assert_eq!(
            scene.row::<Text>(result).unwrap().1,
            format!("width={width}"),
            "{id}"
        );
    }
}
