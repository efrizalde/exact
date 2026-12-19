use super::{
    apply_next, compile_app, Answered, CoreEngine, Engine, Event, FixedMeasure, HostInputs,
    Question, Snapshot, StyleColumn, Verdict, Viewport,
};

#[test]
fn search_field_hint_carries_input_type_through_trait_overrides() {
    let manifest = r#"{"name":"Search","app":{"id":"org.example.search","name":"Search"}}"#;
    let plan = compile_app(
        manifest,
        r#"component App:
  state query = ""
  state isSearch = false
  action edit(value: string):
    query = value
  action toggle:
    isSearch = !isSearch
  view:
    column:
      input type="search" value=query input=edit aria-label="Bare search" testId="bare-search"
      input type="search" value=query input=edit aria-label="Overridden search" enterkeyhint="done" inputmode="numeric" testId="override-search"
      input type="text" value=query input=edit aria-label="Text with search hints" enterkeyhint="search" inputmode="search" testId="text-search-hints"
      input type="search" appearance="none" value=query input=edit aria-label="Unstyled search" testId="appearance-none-search"
      input type="search" background-color="transparent" value=query input=edit aria-label="Custom search" testId="painted-search"
      input type="search" padding-top=6 padding-right=12 padding-bottom=8 padding-left=16 value=query input=edit aria-label="Padded search" testId="padded-search"
      input type=(isSearch ? "search" : "text") value=query input=edit aria-label="Dynamic field" testId="dynamic-field"
      button "Toggle" press=toggle testId="toggle"
"#,
    )
    .unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(FixedMeasure),
        column: StyleColumn::Ios,
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    let mut snapshot = Snapshot::default();
    engine.open("/").unwrap();
    apply_next(&mut engine, &mut snapshot);

    let find = |engine: &mut CoreEngine, id: &str| match engine
        .sync(Question::Find { test_id: id.into() })
    {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("missing testId `{id}`: {other:?}"),
    };
    let bare = find(&mut engine, "bare-search");
    let overridden = find(&mut engine, "override-search");
    let text_hints = find(&mut engine, "text-search-hints");
    let unstyled = find(&mut engine, "appearance-none-search");
    let painted = find(&mut engine, "painted-search");
    let padded = find(&mut engine, "padded-search");
    let dynamic = find(&mut engine, "dynamic-field");
    let toggle = find(&mut engine, "toggle");

    let hints = |snap: &Snapshot, node: u32| snap.row::<exact_scene::FieldHints>(node).unwrap().0;
    let flags = |snap: &Snapshot, node: u32| snap.item(node).unwrap().node.flags;

    let bare_h = hints(&snapshot, bare);
    assert_eq!(bare_h.search, 1, "bare input type=search sets search hint");
    assert_eq!(
        bare_h.keyboard,
        exact_scene::field_keyboard("search").unwrap()
    );
    assert_eq!(
        bare_h.returnkey,
        exact_scene::field_returnkey("search").unwrap()
    );
    assert_eq!(flags(&snapshot, bare) & exact_scene::flag::FIELDBARE, 0);

    let overridden_h = hints(&snapshot, overridden);
    assert_eq!(
        overridden_h.search, 1,
        "input type=search keeps search hint when inputmode and enterkeyhint override traits"
    );
    assert_eq!(
        overridden_h.keyboard,
        exact_scene::field_keyboard("numeric").unwrap()
    );
    assert_eq!(
        overridden_h.returnkey,
        exact_scene::field_returnkey("done").unwrap()
    );
    assert_eq!(
        flags(&snapshot, overridden) & exact_scene::flag::FIELDBARE,
        0
    );

    let text_h = hints(&snapshot, text_hints);
    assert_eq!(
        text_h.search, 0,
        "input type=text with search keyboard/return hints must not set search hint"
    );
    assert_eq!(
        text_h.keyboard,
        exact_scene::field_keyboard("search").unwrap()
    );
    assert_eq!(
        text_h.returnkey,
        exact_scene::field_returnkey("search").unwrap()
    );

    let unstyled_h = hints(&snapshot, unstyled);
    assert_eq!(unstyled_h.search, 1);
    assert_ne!(
        flags(&snapshot, unstyled) & exact_scene::flag::FIELDBARE,
        0,
        "appearance=none sets FIELDBARE so UIKit keeps the bare box"
    );

    assert_eq!(hints(&snapshot, painted).search, 1);
    assert_ne!(flags(&snapshot, painted) & exact_scene::flag::FIELDBARE, 0);

    let padded_h = hints(&snapshot, padded);
    assert_eq!(padded_h.search, 1);
    assert_eq!(flags(&snapshot, padded) & exact_scene::flag::FIELDBARE, 0);
    let (insets, _) = snapshot
        .row::<exact_scene::FieldInsets>(padded)
        .expect("padded search carries FieldInsets");
    assert_eq!(
        (insets.top, insets.right, insets.bottom, insets.left),
        (6.0, 12.0, 8.0, 16.0)
    );

    assert_eq!(hints(&snapshot, dynamic).search, 0);
    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);
    assert_eq!(
        hints(&snapshot, dynamic).search,
        1,
        "dynamic type flip to search sets FieldHints.search"
    );
    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut snapshot);
    assert_eq!(
        hints(&snapshot, dynamic).search,
        0,
        "dynamic type flip back to text clears FieldHints.search"
    );
}
