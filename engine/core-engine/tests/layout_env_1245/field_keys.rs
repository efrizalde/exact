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
