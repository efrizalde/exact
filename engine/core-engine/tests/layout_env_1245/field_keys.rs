use super::*;

#[test]
fn multiline_fields_offer_a_newline_unless_the_author_selects_another_key() {
    let plan = compile(
        r#"component App
  view
    column
      input aria-label="Title" testId="title"
      textarea aria-label="Body" testId="body"
      textarea aria-label="Message" enterkeyhint="send" testId="message"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    for (id, key) in [("title", "done"), ("body", "enter"), ("message", "send")] {
        let node = node_id(&mut engine, id);
        let row = revision.fields.iter().find(|row| row.node == node).unwrap();
        assert_eq!(
            row.returnkey,
            exact_scene::field_returnkey(key).unwrap(),
            "{id}"
        );
    }
}

#[test]
fn header_search_distinguishes_native_defaults_from_authored_keyboard_traits() {
    let source = r#"
routes nav:
  home "/"
component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Library"
            input type="search" PLACEHOLDER aria-label="Find" testId="find"
          text "Results"
"#;
    for (attrs, flags) in [
        ("", 0),
        (r#"inputmode="search""#, 8),
        (r#"autocorrect="on""#, 16),
        (r#"autocorrect="off" inputmode="text""#, 24),
    ] {
        let plan = compile(&source.replace("PLACEHOLDER", attrs));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let id = node_id(&mut engine, "find");
        let item = revision
            .chrome_items
            .iter()
            .find(|row| row.node == id)
            .unwrap();
        assert_eq!(item.flags & 24, flags, "{attrs}");
        let hints = revision.fields.iter().find(|row| row.node == id).unwrap();
        assert_eq!(
            hints.returnkey,
            exact_scene::field_returnkey("search").unwrap()
        );
    }
}
