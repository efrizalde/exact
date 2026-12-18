use super::*;

#[test]
fn seeded_metadata_cannot_claim_a_gesture_or_a_native_view() {
    let swipe = r#"{"exact-gesture":"swipe(left)"}"#;
    assert!(exact_linux_api::check_dataset_for::<true>(swipe, true).is_ok());
    assert!(exact_linux_api::check_dataset_for::<false>(swipe, true).is_err());
    let source = r#"component App:
  state changed = false
  action change:
    changed = !changed
  view:
    column hatch="keyboard-route" data-note=(changed ? "clicked" : "exact-gesture") data-route="editor" testId="holder":
      button "Switch" press=change testId="button"
      text (changed ? "After" : "Before") testId="state"
"#;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("app.contract");
    std::fs::write(&path, source).unwrap();
    let manifest = r#"{
      "app":{"id":"org.exact.fixture.attributes","name":"Metadata"},
      "name":"Metadata",
      "hatches":{"keyboard-route":["ios"]},
      "data":["note","route"]
    }"#;
    std::fs::write(root.join("app.json"), manifest).unwrap();
    let plan = contract::compile_path(&path).unwrap();
    let info = describe(root, &plan, false).unwrap();
    assert_eq!(info.provider(&plan), Provider::Plain);
    let (_, mut plan) =
        exact_linux_api::decode_desktop::<false, false>(&encode(&info, &plan).unwrap()).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan.clone(),
        "/",
        (),
        (),
        (460, 450),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    for (expected, label) in [("exact-gesture", "Before"), ("clicked", "After")] {
        host.frame().unwrap();
        let holder = host.find("holder").unwrap();
        let meta = &host.companion().nodes[&holder];
        assert!(!meta.has_gesture);
        let actual = meta.dataset.as_deref().unwrap();
        assert!(exact_linux_api::check_dataset(actual, false).is_ok());
        assert!(exact_linux_api::check_dataset(actual, true).is_err());
        assert!(
            exact_linux_api::check_dataset(r#"{"exact-gesture":"swipe(left)"}"#, false).is_err()
        );
        let data: serde_json::Value = serde_json::from_str(actual).unwrap();
        assert_eq!(data["note"], expected);
        assert_eq!(host.text("state").as_deref(), Some(label));
        host.press(host.find("button").unwrap()).unwrap();
    }
    plan.hatches.clear();
    assert!(decode(&encode(&info, &plan).unwrap()).is_err());
    for (word, platform) in [("keyboard-route", "linux"), ("other", "ios")] {
        plan.hatches.clear();
        plan.add_hatch(word, exact_plan::Plan::hatch_platform_bit(platform));
        assert!(describe(root, &plan, false).is_err());
        assert!(decode(&encode(&info, &plan).unwrap()).is_err());
    }
    std::fs::write(
        &path,
        source.replace("data-route=", r#"gesture="swipe(left)" data-route="#),
    )
    .unwrap();
    let mixed = contract::compile_path(&path).unwrap();
    assert!(describe(root, &mixed, false).is_err());
}

#[test]
fn seeded_retain_focus_follows_the_mounted_toolbar() {
    let plan = contract::compile(
        r#"component App:
  state draft = ""
  state hold = true
  state taps = 0
  action write(value: string):
    draft = value
  action toggle:
    hold = !hold
  action count:
    taps = taps + 1
  view:
    column:
      input value=draft input=write aria-label="Editor" testId="editor" width=260 height=54
      column retainFocus=hold testId="toolbar":
        button "Count" press=count testId="count" width=200 height=60
      button "Change policy" retainFocus=true press=toggle testId="policy" width=200 height=60
      text `Count ${taps} saved ${draft}` testId="summary"
"#,
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let info = describe(dir.path(), &plan, false).unwrap();
    let (_, plan) = decode(&encode(&info, &plan).unwrap()).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (460, 450),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let policy = host.find("policy").unwrap();
    let count = host.find("count").unwrap();
    for expected in [true, false, true] {
        let has = |node| host.companion().retains_focus(host.snapshot(), node);
        assert!(has(policy));
        assert_eq!(has(count), expected);
        host.press(policy).unwrap();
        host.frame().unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn seeded_gtk_tables_keep_the_writer_when_the_scene_is_native() {
    let plan = contract::compile(
        r#"component App:
  action copy:
    copyText("lime")
  view:
    button "Copy" press=copy
"#,
    )
    .unwrap();
    let gtk = exact_core_plan::Links {
        clipboard: Some(exact_core_plan::admit_clipboard::<true>),
        ..exact_linux_api::desktop_links()
    };
    for linked in [true, false] {
        let result = gtk.with_clipboard_writer(linked).admit(&plan).unwrap();
        assert_eq!(result.missing.contains_key("command.copyText"), !linked);
    }
}

#[test]
fn seeded_focus_guide_keeps_the_same_controls_in_order() {
    let (root, _) = app("hello");
    for hint in ["", " focusGuide=\"auto\"", " focusGuide=guide"] {
        let source = format!(
            r#"component App:
  state guide = "auto"
  state clicked = false
  action choose:
    clicked = true
  view:
    column:
      button "Before" id="first" press=choose
      column id="group"{hint}:
        button "Middle" id="middle" press=choose
      button "After" id="last" press=choose
      text (clicked ? "Chosen" : "Ready") id="status"
"#
        );
        let plan = contract::compile(&source).unwrap();
        let info = describe(&root, &plan, false).unwrap();
        let (_, loaded) = decode(&encode(&info, &plan).unwrap()).unwrap();
        let mut host: exact_linux::Host =
            exact_linux::Host::boot(loaded, "/", (), (), (460, 450)).unwrap();
        host.frame().unwrap();
        let buttons = ["first", "middle", "last"].map(|id| host.find(id).unwrap());
        let order = host
            .presented()
            .unwrap()
            .controls
            .iter()
            .map(|c| c.node)
            .collect::<Vec<_>>();
        assert_eq!(order, buttons, "{hint}");
        host.press(buttons[1]).unwrap();
        host.frame().unwrap();
        assert_eq!(host.text("status").as_deref(), Some("Chosen"));
    }
}
