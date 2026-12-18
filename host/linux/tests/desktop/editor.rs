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

#[test]
fn seeded_field_groups_receive_the_original_target_in_order() {
    let source = r#"component App
  state log = ""
  state show = true
  action note(tag: string)
    log = log + tag
  action visit(tag: string, e: FocusEvent)
    log = log + tag + e.target + match e.relatedTarget { case some(id) => id, case none => "-" }
  action retire
    show = false
  view
    column
      column focusin=note("I") focusout=note("O")
        column focusin=visit("in") focusout=visit("out")
          input id="a" aria-label="First"
          input id="b" aria-label="Second" focus=note("F") blur=note("B")
          if show
            column focusin=note("retired")
              input id="c" aria-label="Third" focus=retire
      input testId="anonymous" aria-label="Unnamed" focusout=visit("self")
      text log testId="log"
"#;
    let mut host: Host = Host::boot_product(
        contract::compile(source).unwrap(),
        "/",
        (),
        (),
        (420, 400),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let mut expected = String::new();
    for (i, (name, entered, left)) in [
        ("a", "ina-I", "outa-O"),
        ("b", "Finb-I", "Boutb-O"),
        ("c", "inc-I", ""),
        ("anonymous", "", "self-"),
    ]
    .into_iter()
    .enumerate()
    {
        let node = host.find(name).unwrap();
        let field = Editor {
            node,
            generation: host.snapshot().item(node).unwrap().node.generation,
            serial: i as u64 + 1,
        };
        for (entering, suffix) in [(true, entered), (false, left)] {
            host.editor_focus(field, entering).unwrap();
            host.frame().unwrap();
            expected.push_str(suffix);
            assert_eq!(host.text("log").as_deref(), Some(expected.as_str()));
        }
    }
}

#[test]
fn seeded_field_groups_require_a_capable_presenter() {
    use exact_linux_api::{decode, describe, encode};
    use sha2::{Digest, Sha256};

    let (root, plain) = super::app("hello");
    let app = describe(&root, &plain, false).unwrap();
    let source = r#"component App
  state show = false
  action dismiss
    show = false
  view
    column
      if show
        column focusout=dismiss
          input aria-label="Search"
"#;
    let plan = contract::compile(source).unwrap();
    let bundle = encode(&app, &plan).unwrap();
    decode(&bundle).unwrap();
    let header = |bytes: &[u8]| bytes[32..].split(|b| *b == b'\n').next().unwrap().to_vec();
    let legacy = encode(&app, &plain).unwrap();
    assert_ne!(header(&bundle), header(&legacy));
    let mut old = legacy[..33 + header(&legacy).len()].to_vec();
    old.extend_from_slice(&plan.encode());
    let digest = Sha256::digest(&old[32..]);
    old[..32].copy_from_slice(&digest);
    assert_eq!(
        decode(&old).err().unwrap(),
        "incompatible Linux application"
    );
}

#[test]
fn seeded_text_commands_require_the_command_presenter() {
    use exact_linux_api::{decode_desktop, describe, encode, Provider};
    let dir = tempfile::tempdir().unwrap();
    for command in [
        r#"selectText("note")"#,
        r#"setSelectionRange("note", 1, 3, "backward")"#,
        r#"setRangeText("note", "new")"#,
        r#"setRangeText("note", "", 1, 3, "end")"#,
        r#"focus("note")"#,
    ] {
        let source = format!(
            r#"component App:
  action apply:
    {command}
  view:
    column:
      input id="note" aria-label="Note" value="a😀b"
      button "Apply" press=apply
"#
        );
        let plan = contract::compile(&source).unwrap();
        let app = describe(dir.path(), &plan, false).unwrap();
        let expected = if command.starts_with("focus") {
            Provider::Plain
        } else {
            Provider::Commands
        };
        assert_eq!(app.provider(&plan), expected, "{command}");
        let bytes = encode(&app, &plan).unwrap();
        let (app, loaded) = decode_desktop::<false, false>(&bytes).unwrap();
        assert_eq!(app.provider(&loaded), expected, "{command}");
    }
}
