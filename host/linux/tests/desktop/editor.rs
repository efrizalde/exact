use exact_linux::{host::Editor, Host};

// A delayed blur for the same field must not dismiss a newer edit.
#[test]
fn seeded_focus_cycles_deliver_the_final_edit_once() {
    let source = r#"component App:
  state draft = ""
  state trace = ""
  action entered:
    trace = trace + "in "
  action write(value: string):
    draft = value
  action committed(value: string):
    trace = trace + "commit[" + value + "] "
  action left:
    trace = trace + "out[" + draft + "] "
  action dismiss:
    blur()
  action refocus:
    focus("editor")
  view:
    column:
      button "Refocus" press=refocus width=220 height=60
      input id="editor" aria-label="Editor" focus=entered blur=left input=write change=committed value=draft width=280 height=50
      button "Dismiss" press=dismiss testId="dismiss" retainFocus=true width=220 height=60
      text `Log ${trace}(${draft})` testId="trace"
"#;
    let plan = contract::compile(source).unwrap();
    let mut host: Host = Host::boot_product(
        plan,
        "/",
        (),
        (),
        (420, 300),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    host.take_native_aim();
    let node = host.find("editor").unwrap();
    let first = Editor {
        node,
        generation: host.snapshot().item(node).unwrap().node.generation,
        serial: 1,
    };
    let stale = Editor {
        generation: first.generation + 1,
        ..first
    };
    let second = Editor { serial: 2, ..first };
    host.editor_focus(stale, true).unwrap();
    host.editor_focus(first, true).unwrap();
    host.editor_focus(first, true).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("trace").as_deref(), Some("Log in ()"));
    host.enter(node, "a".into()).unwrap();
    host.frame().unwrap();
    host.press(host.find("dismiss").unwrap()).unwrap();
    host.frame().unwrap();
    assert_eq!(host.take_native_blur(), Some(first));
    assert_eq!(host.take_native_blur(), None);
    host.editor_focus(first, false).unwrap();
    host.frame().unwrap();
    assert_eq!(
        host.text("trace").as_deref(),
        Some("Log in commit[a] out[a] (a)")
    );
    host.editor_focus(second, true).unwrap();
    host.editor_focus(first, false).unwrap();
    host.frame().unwrap();
    assert_eq!(
        host.text("trace").as_deref(),
        Some("Log in commit[a] out[a] in (a)")
    );
    host.press(host.find("dismiss").unwrap()).unwrap();
    assert_eq!(host.take_native_blur(), Some(second));
    for text in ["ab", "a"] {
        host.enter(node, text.into()).unwrap();
        host.frame().unwrap();
    }
    host.editor_focus(second, false).unwrap();
    host.frame().unwrap();
    assert_eq!(
        host.text("trace").as_deref(),
        Some("Log in commit[a] out[a] in out[a] (a)")
    );
}
