use super::*;

#[test]
fn secure_key_captured_by_parent_is_absent_from_the_recorder() {
    let source = r#"component App:
  state saved = ""
  action save(value: string):
    saved = value
  view:
    column keycapture=save:
      input type="password" testId="field" aria-label="Field"
"#;
    let (mut session, shown, target, _) = field_reader_plan(source, Some(true));
    let key = "private-capture";
    assert_eq!(
        post_key(&mut session, &shown, &target, key.as_bytes()),
        (true, true)
    );
    let turn = assert_private_turn(&mut session, key);
    assert_eq!(turn["cause"]["Event"]["Native"]["value"], "");
}

#[test]
fn a_shown_key_has_one_capture_and_bubble_path() {
    let source = r#"component App:
  state path = ""
  state locked = false
  action caption(prefix: string, k: string, e: KeyboardEvent):
    path = path + prefix
  action panel(k: string, e: KeyboardEvent):
    path = path + "P"
    if e.metaKey && k == "k":
      stopPropagation()
    elif k == "Escape":
      locked = true
  view:
    column keycapture=caption("R") keydown=caption("B"):
      column keycapture=panel keydown=caption("A"):
        input disabled=locked keydown=caption("I") aria-label="Search" testId="field"
"#;
    for (key, expected) in [
        ("ArrowDown\nArrowDown\nfalse\nfalse", "\"RPIAB\""),
        ("Escape\nEscape\nfalse\nfalse", "\"RP\""),
        ("Meta+k\nKeyK\nfalse\nfalse", "\"RP\""),
    ] {
        let (mut session, shown, target, _) = field_reader_plan(source, Some(true));
        assert_eq!(
            post_key(&mut session, &shown, &target, key.as_bytes()),
            (true, true)
        );
        assert!(session.run());
        let engine = &mut session.engine().unwrap().engine;
        assert_eq!(engine.next_turn_index(), 2);
        assert_eq!(engine.state(&["path".into()]).unwrap(), [expected]);
    }
}

#[test]
fn a_shown_page_can_capture_a_key_without_an_editor() {
    let source = r#"component App:
  state last = ""
  action capture(key: string, event: KeyboardEvent):
    if !event.repeat && !event.isComposing && event.metaKey:
      last = event.code
  view:
    column keycapture=capture testId="field":
      text "Page"
"#;
    for (payload, expected) in [
        ("Meta+j\nKeyJ\nfalse\nfalse", "\"KeyJ\""),
        ("Meta+j\nKeyJ\ntrue\nfalse", "\"\""),
        ("Meta+j\nKeyJ\nfalse\ntrue", "\"\""),
    ] {
        let (mut session, shown, target, _) = field_reader_plan(source, Some(true));
        assert_eq!(
            post_key(&mut session, &shown, &target, payload.as_bytes()),
            (true, true)
        );
        session.run();
        let engine = &mut session.engine().unwrap().engine;
        assert_eq!(engine.state(&["last".into()]).unwrap(), [expected]);
    }
}
