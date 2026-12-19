const _: &str = include_str!("../ratchets/control_checkbox.toml");
const _: &str = include_str!("../ratchets/control_mixed.toml");
const _: &str = include_str!("../ratchets/control_range.toml");
const _: &str = include_str!("../ratchets/control_select.toml");
const _: &str = include_str!("../ratchets/native_checkbox_page.toml");
const _: &str = include_str!("../ratchets/native_range.toml");
#[path = "support/core_engine.rs"]
mod core_engine;
#[path = "support/ratchets.rs"]
mod recorded;
use exact_static_web::{build, Build};
use std::{fs, path::Path};
fn publish_one(name: &str, source: &str, development: bool) -> String {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    fs::write(temp.path().join("app.contract"), source).unwrap();
    let out = temp.path().join("site");
    let result = build(&Build {
        app: temp.path().into(),
        out: out.clone(),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        html.contains("<body") && html.contains("</body>"),
        "{name} publishes a complete document"
    );
    if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
        fs::create_dir_all(&dest).unwrap();
        fs::write(Path::new(&dest).join(format!("{name}.html")), &html).unwrap();
        fn copy(from: &Path, to: &Path) {
            fs::create_dir_all(to).unwrap();
            for entry in fs::read_dir(from).unwrap() {
                let path = entry.unwrap().path();
                let target = to.join(path.file_name().unwrap());
                if path.is_dir() {
                    copy(&path, &target)
                } else {
                    fs::copy(path, target).unwrap();
                }
            }
        }
        copy(&out, &Path::new(&dest).join(format!("{name}.site")));
    }
    html
}
fn publish(name: &str, source: &str, development: bool) -> String {
    let html = publish_one(name, source, development);
    if std::env::var_os("EXACT_NATIVE_CONTROLS").is_some() {
        for dev in [false, true] {
            publish_one(
                &format!("{name}-{}", if dev { "development" } else { "release" }),
                source,
                dev,
            );
        }
    }
    html
}
#[test]
fn native_focus_outlines_use_the_browser_state() {
    let source = r##"style Ring:
  :focus-visible:
    outline="2px solid #3377ff"
    outline-offset=1

component App:
  view:
    column:
      input type="checkbox" id="preview" aria-label="Preview" style=Ring
      input type="range" aria-label="Gain" style=Ring
      select aria-label="Mode" style=Ring:
        option "Alpha" value="a"
        option "Beta" value="b"
      input type="checkbox" aria-label="Default"
"##;
    let html = publish("focus-outlines", source, false);
    assert!(html.contains(":focus-visible"));
    assert!(!html.contains("<script"));
}

#[test]
fn a_press_cue_selects_feedback_only_when_a_control_can_play_it() {
    let source = r#"component App:
  state count = 0
  action choose:
    count = count + 1
  view:
    column:
      button "Choose" testId="choose" press=choose -exact-press-haptic=(count == 0 ? "selection" : "impact-light")
      button "Quiet" testId="quiet" press=choose
      button "Off" testId="off" disabled=true press=choose -exact-press-haptic="impact-heavy"
      if count > 0:
        button "Again" testId="again" press=choose -exact-press-haptic="impact-rigid"
      text `${count}` testId="count"
"#;
    let html = publish("press-haptic", source, false);
    assert!(html.contains("navigator.vibrate"));
    let late = r#"component App:
  state shown = false
  action show:
    shown = true
  view:
    column:
      button "Show" press=show
      if shown:
        select value="a" aria-label="New" -exact-press-haptic="selection"
          option "Alpha" value="a"
"#;
    let html = publish_one("mounted-press-cue", late, false);
    assert!(html.contains("navigator.vibrate"));
    for (guard, cue) in [
        ("on", "none"),
        ("on", "selection"),
        ("query.isEmpty()", "none"),
        ("query.isEmpty()", "selection"),
    ] {
        let source = format!(
            r#"component App:
  state on = false
  state query = "typed"
  action toggle:
    on = !on
    query = ""
  view:
    button "Toggle" press=toggle -exact-press-haptic=({guard} ? "{cue}" : "none")
"#
        );
        let html = publish_one("conditional-press-cue", &source, false);
        assert_eq!(html.contains("navigator.vibrate"), cue != "none");
        assert_eq!(html.contains(" data-exact-press-haptic="), cue != "none");
    }
    for node in [
        r#"text "Hello" -exact-press-haptic="selection""#,
        r#"button "Quiet" -exact-press-haptic="none""#,
    ] {
        let html = publish_one(
            "quiet",
            &format!("component App:\n  view:\n    {node}\n"),
            false,
        );
        assert!(!html.contains("navigator.vibrate"));
        assert!(!html.contains("data-exact-press-haptic"));
    }
}

#[test]
fn select_native_element_and_options_publish() {
    for development in [false, true] {
        let html = publish(
            if development { "select-dev" } else { "select" },
            include_str!("fixtures/native-select.contract"),
            development,
        );
        assert!(html.contains("<select"));
        assert!(html.contains("<option"));
        assert!(!html.contains("type=\"select\""));
    }
}

#[test]
fn select_static_uses_selected_options_without_script() {
    let html = publish(
        "select-static",
        "component App\n  view\n    select value=\"b\" aria-label=\"Choice\" testId=\"choice\"\n      option \"Alpha\" value=\"a\"\n      option \"Beta\" value=\"b\"\n",
        false,
    );
    assert!(!html.contains("<script"));
    assert!(html.contains(" selected"));
}
#[test]
fn select_semantics_from_the_copied_runner() {
    use exact_kernel_style::PropId;
    use serde_json::json;
    let plan = contract::compile(include_str!("fixtures/native-select.contract")).unwrap();
    let mut runner = core_engine::TestRunner::boot(plan, (), Default::default(), "/").unwrap();
    let id = runner
        .kernel()
        .node_by_key(runner.kernel().find_first_by_test_id("choice").unwrap())
        .unwrap()
        .id;
    let mut expected = vec![];
    for event in [None, Some("a"), Some("c")] {
        if let Some(value) = event {
            runner
                .dispatch(id, core_engine::TestEvent::Change(value.into()))
                .unwrap();
        }
        let snapshot = runner.scene();
        let core_id = runner.core_node(id);
        let node = runner.kernel().node(id).unwrap();
        let value = node.props.str(PropId::Value).unwrap();
        let choices = runner.kernel().select_choices(id);
        expected.push(json!({"role":format!("{:?}",snapshot.role(core_id).unwrap()).to_lowercase(),"name":snapshot.name(core_id).unwrap(),"value":choices.iter().find(|c| c.value==value).unwrap().label,"model":value,"disabled":node.props.bool(PropId::Disabled).unwrap_or(false)}));
    }
    if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
        fs::create_dir_all(&dest).unwrap();
        fs::write(
            Path::new(&dest).join("select-runner.json"),
            serde_json::to_string(&expected).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn select_retained_workloads_publish() {
    for n in [8, 64] {
        let source = include_str!("fixtures/native-select.contract").replace("      text choice testId=\"accepted\"", &format!("      text choice testId=\"accepted\"\n      column\n        for i in range({n}) key=i\n          text \"Retained\" testId=\"retained\""));
        publish(&format!("select-{n}"), &source, true);
    }
}

#[test]
fn select_input_and_multiple_event_paths_publish() {
    let source = include_str!("fixtures/native-select.contract");
    for event in ["input", "multiple"] {
        let source = source.replace(
            "change=edit",
            if event == "input" {
                "input=edit"
            } else {
                "input=edit change=edit"
            },
        );
        for dev in [false, true] {
            publish(&format!("select-{event}-{dev}"), &source, dev);
        }
    }
}

#[test]
fn checkbox_native_and_controlled_event_paths_publish() {
    for event in ["input", "change", "multiple"] {
        for accepted in [false, true] {
            let source = include_str!("fixtures/native-checkbox.contract")
                .replace(
                    "input=keep",
                    match event {
                        "input" => "input=keep",
                        "change" => "change=keep",
                        _ => "input=keep change=keep",
                    },
                )
                .replace(
                    "checked = false\n  action toggle",
                    if accepted {
                        "checked = value\n  action toggle"
                    } else {
                        "checked = false\n  action toggle"
                    },
                );
            for dev in [false, true] {
                publish(&format!("checkbox-{event}-{accepted}-{dev}"), &source, dev);
            }
        }
    }
}

#[test]
fn checkbox_semantics_from_the_copied_runner() {
    use exact_kernel_style::PropId;
    use serde_json::json;
    for name in ["checkbox", "switch"] {
        for accepted in [false, true] {
            let source = include_str!("fixtures/native-checkbox.contract").replace(
                "checked = false\n  action toggle",
                if accepted {
                    "checked = value\n  action toggle"
                } else {
                    "checked = false\n  action toggle"
                },
            );
            let source = if name == "switch" {
                source.replace("type=\"checkbox\"", "type=\"checkbox\" role=\"switch\"")
            } else {
                source
            };
            let plan = contract::compile(&source).unwrap();
            let mut runner =
                core_engine::TestRunner::boot(plan, (), Default::default(), "/").unwrap();
            let id = runner
                .kernel()
                .node_by_key(runner.kernel().find_first_by_test_id("check").unwrap())
                .unwrap()
                .id;
            let mut expected = vec![];
            for event in [None, Some(true), Some(false)] {
                if let Some(value) = event {
                    runner
                        .dispatch(id, core_engine::TestEvent::Input(value.into()))
                        .unwrap();
                }
                let snap = runner.scene();
                let core_id = runner.core_node(id);
                expected.push(json!({"role":format!("{:?}",snap.role(core_id).unwrap()).to_lowercase(),"name":snap.name(core_id).unwrap(),"checked":runner.kernel().node(id).unwrap().props.bool(PropId::Checked).unwrap().to_string()}));
            }
            if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
                fs::create_dir_all(&dest).unwrap();
                fs::write(
                    Path::new(&dest).join(format!("{name}-runner-{accepted}.json")),
                    serde_json::to_string(&expected).unwrap(),
                )
                .unwrap();
            }
        }
    }
}
#[test]
fn checkbox_static_uses_the_native_checked_property() {
    let html = publish(
        "checkbox-static",
        "component App\n  view\n    input type=\"checkbox\" checked=true aria-label=\"Check\" testId=\"check\"\n",
        false,
    );
    assert!(html.contains("type=\"checkbox\""));
    assert!(!html.contains("<script"));
    assert!(html.contains(" checked"));
}
#[test]
fn checkbox_retained_workloads_publish() {
    for n in [8, 64] {
        let source=include_str!("fixtures/native-checkbox.contract").replace("      text `${checked}` testId=\"accepted\"",&format!("      text `${{checked}}` testId=\"accepted\"\n      column\n        for i in range({n}) key=i\n          text \"Retained\" testId=\"retained\""));
        publish(&format!("checkbox-{n}"), &source, true);
        publish(
            &format!("switch-{n}"),
            &source.replace("type=\"checkbox\"", "type=\"checkbox\" role=\"switch\""),
            true,
        );
        publish(
            &format!("checkbox-multiple-{n}"),
            &source.replace("input=keep", "input=keep change=keep"),
            true,
        );
    }
}

#[test]
fn switch_native_checked_paths_publish() {
    for accepted in [false, true] {
        let source = include_str!("fixtures/native-checkbox.contract")
            .replace("type=\"checkbox\"", "type=\"checkbox\" role=\"switch\"")
            .replace(
                "checked = false\n  action toggle",
                if accepted {
                    "checked = value\n  action toggle"
                } else {
                    "checked = false\n  action toggle"
                },
            );
        for event in ["input", "change", "multiple"] {
            let source = source.replace(
                "input=keep",
                match event {
                    "input" => "input=keep",
                    "change" => "change=keep",
                    _ => "input=keep change=keep",
                },
            );
            for dev in [false, true] {
                publish(&format!("switch-{event}-{accepted}-{dev}"), &source, dev);
            }
        }
    }
}

#[test]
fn switch_static_keeps_native_keyboard_and_semantics() {
    let html = publish(
        "switch-static",
        "component App\n  view\n    input type=\"checkbox\" role=\"switch\" checked=true aria-label=\"Check\" testId=\"check\"\n",
        false,
    );
    assert!(html.contains("type=\"checkbox\""));
    assert!(html.contains("role=\"switch\""));
    assert!(!html.contains("<script"));
}

#[test]
fn switch_adds_no_helper_bytes_to_checked_projection() {
    let source = include_str!("fixtures/native-checkbox.contract");
    let checkbox = publish("checkbox-shared", source, false);
    let switch = publish(
        "switch-shared",
        &source.replace("type=\"checkbox\"", "type=\"checkbox\" role=\"switch\""),
        false,
    );
    let helper = |html: &str| {
        html.split_once("<script>(()=>{")
            .unwrap()
            .1
            .split_once("const r=")
            .unwrap()
            .0
            .to_string()
    };
    assert_eq!(helper(&checkbox), helper(&switch));
    println!("SWITCH_ADDITIONAL_HELPER=0/0");
}

#[test]
fn range_native_values_and_event_paths_publish() {
    for event in ["input", "change", "multiple"] {
        let source = include_str!("fixtures/native-range.contract").replace(
            "input=edit",
            match event {
                "input" => "input=edit",
                "change" => "change=edit",
                _ => "input=edit change=edit",
            },
        );
        for dev in [false, true] {
            publish(&format!("range-{event}-{dev}"), &source, dev);
        }
    }
}

#[test]
fn range_semantics_from_the_copied_runner() {
    use exact_kernel_style::PropId;
    use serde_json::json;
    let plan = contract::compile(include_str!("fixtures/native-range.contract")).unwrap();
    let mut runner = core_engine::TestRunner::boot(plan, (), Default::default(), "/").unwrap();
    let id = runner
        .kernel()
        .node_by_key(runner.kernel().find_first_by_test_id("amount").unwrap())
        .unwrap()
        .id;
    let mut expected = vec![];
    for event in [
        None,
        Some("3"),
        Some("8"),
        Some("12"),
        Some("-1"),
        Some("2.25"),
    ] {
        if let Some(value) = event {
            runner
                .dispatch(id, core_engine::TestEvent::Input(value.into()))
                .unwrap();
        }
        let snap = runner.scene();
        let core_id = runner.core_node(id);
        let node = runner.kernel().node(id).unwrap();
        let range = exact_kernel_style::Range::of(node.props);
        expected.push(json!({"role":format!("{:?}",snap.role(core_id).unwrap()).to_lowercase(),"name":snap.name(core_id).unwrap(),"value":range.shown(node.props),"min":range.min,"max":range.max}));
        assert!(node.props.str(PropId::Value).is_some());
    }
    if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
        fs::create_dir_all(&dest).unwrap();
        fs::write(
            Path::new(&dest).join("range-runner.json"),
            serde_json::to_string(&expected).unwrap(),
        )
        .unwrap();
    }
}
#[test]
fn range_platform_defaults_and_sanitization_publish() {
    for (name, attrs) in [
        ("step", "value=2.25 min=0 max=10 step=0.5"),
        ("any", "value=3.25 min=0 max=10 step=\"any\""),
        ("default", ""),
        ("reversed", "value=100 min=10 max=0"),
        (
            "invalid",
            "value=\"bad\" min=\"bad\" max=\"bad\" step=\"bad\"",
        ),
    ] {
        publish(
            &format!("range-static-{name}"),
            &format!(
                "component App\n  view\n    input type=\"range\" {attrs} aria-label=\"Amount\" testId=\"amount\"\n"
            ),
            false,
        );
    }
    publish(
        "range-keyboard",
        &include_str!("fixtures/native-range.contract")
            .replace("amount = value == 8 ? 6 : 2", "amount = value"),
        true,
    );
}
#[test]
fn range_retained_workloads_publish() {
    for n in [8, 64] {
        let source=include_str!("fixtures/native-range.contract").replace("      text `${amount}` testId=\"accepted\"",&format!("      text `${{amount}}` testId=\"accepted\"\n      column\n        for i in range({n}) key=i\n          text \"Retained\" testId=\"retained\""));
        publish(&format!("range-{n}"), &source, true);
    }
}
#[test]
fn range_numeric_helper_is_selected_and_bounded() {
    let html = publish(
        "range-bytes",
        include_str!("fixtures/native-range.contract"),
        false,
    );
    let helper = include_str!("../src/range-number.js");
    assert_eq!(html.matches(helper).count(), 1);
    check_helper("native_range", helper.as_bytes());
}

#[test]
fn native_separator_publishes_without_script() {
    let html = publish(
        "elements",
        include_str!("fixtures/native-elements.contract"),
        false,
    );
    assert!(html.contains("<hr"));
    assert!(!html.contains("</hr>"));
    assert!(!html.contains("<script"));
}

#[test]
fn formatted_time_projects_epoch_and_format() {
    let html = publish(
        "time",
        r#"component App
  state epoch = 0
  action forward
    epoch = epoch == 0 ? 120000 : 253402300800000
  view
    column
      time datetime=epoch
        text "No date"
      text
        time datetime=epoch format="relative"
      time datetime=epoch format="countdown"
      time datetime=epoch format="timer"
      button "Next" press=forward
"#,
        false,
    );
    assert!(html.contains("data-exact-epoch=\"0\""));
    assert!(html.contains("data-exact-time=\"relative\""));
}

#[test]
fn native_separator_live_css_keeps_authored_values() {
    publish(
        "elements-live",
        "component App:\n  state thick = false\n  action toggle:\n    thick = !thick\n  view:\n    column:\n      hr border-top-width=(thick ? 3 : 1) testId=\"separator\"\n      input submit=toggle aria-label=\"Toggle\"\n",
        true,
    );
}

#[test]
fn readonly_native_editing_state_publishes() {
    for dev in [false, true] {
        publish(
            &format!("readonly-{dev}"),
            include_str!("fixtures/native-readonly.contract"),
            dev,
        );
    }
}

#[test]
fn readonly_retained_workloads_and_rebuilt_state_publish() {
    let source = include_str!("fixtures/native-readonly.contract");
    publish(
        "readonly-rebuilt",
        &source.replace("state locked = false", "state locked = true"),
        true,
    );
    for n in [8, 64] {
        publish(
            &format!("readonly-{n}"),
            &format!(
                "{source}      column\n        for i in range({n}) key=i\n          text \"Retained\" testId=\"retained\"\n"
            ),
            true,
        );
    }
    {
        let tag = "input";
        let html = publish(
            &format!("readonly-static-{tag}"),
            &format!("component App\n  view\n    {tag} readonly=true aria-label=\"Draft\"\n"),
            false,
        );
        assert!(html.contains(" readonly"));
        assert!(!html.contains("<script"));
    }
}
#[test]
fn desktop_menu_hint_preserves_the_ordinary_web_button() {
    let source = "component App\n  state count = 0\n  action edit\n    count = count + 1\n  view\n    button press=edit -exact-menu=\"file\" testId=\"ordinary\"\n      text `${count}` testId=\"count\"\n";
    let html = publish("menu-hint", source, false);
    let plain = publish(
        "menu-plain",
        &source.replace(" -exact-menu=\"file\"", ""),
        false,
    );
    assert_eq!(html, plain);
    assert!(!html.contains("menuPlacement"));
    assert!(!html.contains("data-menu"));
}
#[test]
fn every_native_control_requires_a_name() {
    for node in [
        "select\n      option \"Alpha\"",
        "textarea",
        "input type=\"checkbox\"",
        "input type=\"checkbox\" role=\"switch\"",
        "input type=\"range\"",
    ] {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("app.json"),
            include_str!("../../apps/hello/app.json"),
        )
        .unwrap();
        fs::write(
            temp.path().join("app.contract"),
            format!("component App\n  view\n    {node}\n"),
        )
        .unwrap();
        let result = build(&Build {
            app: temp.path().into(),
            out: temp.path().join("site"),
            development: false,
            fragment: None,
        });
        assert_ne!(result.exit_code, 0, "{node}");
        assert!(
            result
                .findings
                .iter()
                .any(|d| d.message.contains("name") || d.message.contains("label")),
            "{:?}",
            result.findings
        );
    }
}

#[test]
fn readonly_on_nontext_controls_refuses_instead_of_emitting_an_inert_attribute() {
    for kind in ["checkbox", "range", "radio"] {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("app.json"),
            include_str!("../../apps/hello/app.json"),
        )
        .unwrap();
        fs::write(temp.path().join("app.contract"),format!("component App\n  view\n    input type=\"{kind}\" readonly=true aria-label=\"Control\"\n")).unwrap();
        let result = build(&Build {
            app: temp.path().into(),
            out: temp.path().join("site"),
            development: false,
            fragment: None,
        });
        assert_ne!(result.exit_code, 0);
        assert!(
            result
                .findings
                .iter()
                .any(|d| d.message.contains("text input or textarea; use disabled")),
            "{:?}",
            result.findings
        );
    }
}

#[test]
fn select_option_projection_carries_implicit_values_and_disabled_state() {
    use exact_kernel_style::PropId;
    use serde_json::json;
    let source = "component App\n  view\n    select value=\"b\" autocomplete=\"off\" aria-label=\"Choices\"\n      option \" Alpha \"\n      option \"Beta\" value=\"b\" disabled=true\n      option \"Gamma\" value=\"g\"\n";
    let html = publish("select-options", source, false);
    assert!(!html.contains("<script"));
    let plan = contract::compile(source).unwrap();
    let runner = exact_core_engine::project_static_snapshot(&plan, &[]).unwrap();
    let id = runner.tree().roots()[0];
    let value = runner
        .tree()
        .node(id)
        .unwrap()
        .props
        .str(PropId::Value)
        .unwrap();
    let expected=runner.tree().select_choices(id).iter().map(|c|json!({"role":"option","name":c.label,"value":c.value,"disabled":c.disabled,"selected":c.value==value})).collect::<Vec<_>>();
    assert_eq!(expected.len(), 3);
    if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
        fs::write(
            Path::new(&dest).join("select-options-runner.json"),
            serde_json::to_string(&expected).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn unbuilt_native_control_kinds_keep_actionable_refusals() {
    for (kind, mechanism) in [
        ("radio", "controlled group selection"),
        ("file", "picker and file-record delivery"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("app.json"),
            include_str!("../../apps/hello/app.json"),
        )
        .unwrap();
        fs::write(
            temp.path().join("app.contract"),
            format!("component App\n  view\n    input type=\"{kind}\" aria-label=\"Control\"\n"),
        )
        .unwrap();
        let result = build(&Build {
            app: temp.path().into(),
            out: temp.path().join("site"),
            development: false,
            fragment: None,
        });
        assert_ne!(result.exit_code, 0);
        assert!(
            result
                .findings
                .iter()
                .any(|d| d.message.contains(mechanism) && d.message.contains("use ")),
            "{kind}: {:?}",
            result.findings
        );
    }
}
#[test]
fn compiler_form_boundaries_remain_explicit() {
    for (node, word) in [
        ("form", "form"),
        ("input type=\"reset\" aria-label=\"Reset\"", "reset"),
        (
            "form\n      button type=\"reset\"\n        text \"Reset\"",
            "form",
        ),
        ("label", "label"),
        (
            "select name=\"choice\" aria-label=\"Choice\"\n      option \"Alpha\"",
            "name",
        ),
        ("input required=true aria-label=\"Draft\"", "required"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("app.json"),
            include_str!("../../apps/hello/app.json"),
        )
        .unwrap();
        fs::write(
            temp.path().join("app.contract"),
            format!("component App\n  view\n    {node}\n"),
        )
        .unwrap();
        let out = temp.path().join("site");
        let result = build(&Build {
            app: temp.path().into(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_ne!(result.exit_code, 0, "{node}");
        assert!(
            result.findings.iter().any(|d| d.message.contains(word)),
            "{:?}",
            result.findings
        );
        assert!(!out.exists());
    }
}

#[test]
fn native_control_rebuilds_publish_the_accepted_state() {
    let accepted = include_str!("fixtures/native-checkbox.contract").replace(
        "checked = false\n  action toggle",
        "checked = value\n  action toggle",
    );
    for (name, source, from, to) in [
        (
            "select",
            include_str!("fixtures/native-select.contract").to_string(),
            r#"state choice = "b""#,
            r#"state choice = "a""#,
        ),
        (
            "checkbox",
            accepted.clone(),
            "state checked = false",
            "state checked = true",
        ),
        (
            "switch",
            accepted.replace("type=\"checkbox\"", "type=\"checkbox\" role=\"switch\""),
            "state checked = false",
            "state checked = true",
        ),
        (
            "range",
            include_str!("fixtures/native-range.contract").to_string(),
            "state amount = 2",
            "state amount = 6",
        ),
    ] {
        assert_eq!(source.matches(from).count(), 1);
        publish(
            &format!("{name}-rebuilt"),
            &source.replacen(from, to, 1),
            true,
        );
    }
}

#[test]
fn cold_route_select_retains_its_input_producer() {
    let source = "routes nav\n  home \"/\"\n    away \"/away\"\n  notfound render=build\ncomponent App\n  state draft = \"b\"\n  state count = 0\n  action edit(value: string)\n    draft = \"b\"\n  action wake\n    count = count + 1\n  view\n    column\n      select value=draft input=edit aria-label=\"Draft\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n      text draft testId=\"accepted\"\n      button press=wake testId=\"wake\"\n        text \"Wake\"\n      link href=\"/away\"\n        text \"Away\"\n";
    publish("cold-select", source, false);
}

#[test]
fn activation_boolean_observation_publishes() {
    publish(
        "checkbox-activation",
        "component App\n  state kept = false\n  state seen = false\n  action reject(v: bool)\n    kept = false\n  action observe(v: bool)\n    seen = v\n  view\n    column\n      input type=\"checkbox\" checked=kept input=reject change=observe aria-label=\"Check\"\n      text `${seen}` testId=\"seen\"\n",
        false,
    );
}

#[test]
fn duplicate_select_projects_the_runner_identity() {
    let source = "component App\n  view\n    select value=\"x\" aria-label=\"Choice\"\n      option \"First\" value=\"x\"\n      option \"Second\" value=\"x\"\n";
    let html = publish("select-duplicate", source, false);
    assert_eq!(html.matches(" selected").count(), 1);
}
#[test]
fn duplicate_live_select_publishes() {
    publish(
        "select-duplicate-live",
        "component App\n  state choice = \"x\"\n  action edit(v: string)\n    choice = v\n  view\n    select value=choice input=edit aria-label=\"Choice\"\n      option \"First\" value=\"x\"\n      option \"Second\" value=\"x\"\n",
        false,
    );
}

#[test]
fn option_leaf_updates_publish() {
    for (mode, option) in [
        ("text", "option label"),
        ("value", "option \"First\" value=label"),
    ] {
        let source = format!(
            "component App\n  state label = \"other\"\n  action update\n    label = \"b\"\n  view\n    column\n      for i in [0] key=i\n        select value=\"b\" aria-label=\"Choice\"\n          {option}\n          option \"Beta\" value=\"b\"\n      button press=update\n        text \"Update\"\n"
        );
        publish(&format!("select-leaf-{mode}"), &source, true);
        publish(
            &format!("select-leaf-{mode}-rebuilt"),
            &source.replace("label = \"other\"", "label = \"b\""),
            true,
        );
    }
}

#[test]
fn helper_selection_release_publications() {
    publish(
        "constant-select-button",
        "component App\n  state n = 0\n  action bump\n    n = n + 1\n  view\n    column\n      button press=bump\n        text \"Bump\"\n      text `${n}` testId=\"count\"\n      select value=\"b\" aria-label=\"Choice\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n",
        false,
    );
    publish(
        "checkbox-timer",
        "component App\n  state checked = true\n  action clear\n    checked = false\n  task once mount\n    after(500, clear)\n  view\n    column\n      input type=\"checkbox\" checked=checked aria-label=\"Check\"\n      text `${checked}` testId=\"accepted\"\n",
        false,
    );
}

#[test]
fn range_value_step_base_publications() {
    let source = "component App\n  state amount = 2\n  action update\n    amount = 4\n  view\n    column\n      input type=\"range\" value=amount step=3 testId=\"amount\" aria-label=\"Amount\"\n      button press=update testId=\"update\"\n        text \"Update\"\n";
    publish("range-value-base", source, false);
    publish(
        "range-value-base-rebuilt",
        &source.replace("amount = 2", "amount = 4"),
        false,
    );
    let compiled = contract::compile(source).unwrap();
    let mut runner = core_engine::TestRunner::boot(compiled, (), Default::default(), "/").unwrap();
    let mut expected = vec![];
    for update in [false, true] {
        if update {
            let button = runner.kernel().find_first_by_test_id("update").unwrap();
            let id = runner.kernel().node_by_key(button).unwrap().id;
            runner.dispatch(id, core_engine::TestEvent::Press).unwrap();
        }
        let key = runner.kernel().find_first_by_test_id("amount").unwrap();
        let node = runner.kernel().node_by_key(key).unwrap();
        expected.push(exact_kernel_style::Range::of(node.props).shown(node.props));
    }
    if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
        fs::write(
            Path::new(&dest).join("range-value-base-runner.json"),
            serde_json::to_string(&expected).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn lone_control_press_publications() {
    for tag in ["select"] {
        let children = if tag == "select" {
            "\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\""
        } else {
            ""
        };
        let source = format!(
            "component App\n  state value = \"b\"\n  state count = 0\n  action activate\n    count = count + 1\n  view\n    column\n      {tag} value=value press=activate aria-label=\"Control\"{children}\n      text `${{count}}` testId=\"count\"\n"
        );
        for dev in [false, true] {
            publish(&format!("press-{tag}-{dev}"), &source, dev);
        }
    }
}

fn unused_helper_failures(html: &str) -> Vec<&'static str> {
    [
        "function controlRepair",
        "function controlRun",
        "function controlAdopt",
        "function controlValue",
        "function controlNumber",
        "_controlComposition",
        "/*control.end*/",
    ]
    .into_iter()
    .filter(|marker| html.contains(marker))
    .collect()
}
#[test]
fn unused_helper_seed_is_refused() {
    let html = publish(
        "controls-absent",
        "component App\n  state n = 0\n  action bump\n    n = n + 1\n  view\n    column\n      button press=bump\n        text \"Bump\"\n      text `${n}` testId=\"count\"\n",
        false,
    );
    assert!(unused_helper_failures(&html).is_empty());
    let seeded = format!("{html}<script>function controlRepair(n){{return n}}</script>");
    assert!(!unused_helper_failures(&seeded).is_empty());
}

fn helper_growth(name: &str, helper: &[u8]) -> Vec<String> {
    use std::io::Write;
    let mut compressed = vec![];
    {
        let mut writer = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
        writer.write_all(helper).unwrap();
    }
    let limits: toml::Value = recorded::ratchets();
    [("raw", helper.len()), ("brotli", compressed.len())]
        .into_iter()
        .filter(|(key, size)| *size as i64 > limits[name][key].as_integer().unwrap())
        .map(|(key, size)| format!("{name}.{key}: {size}"))
        .collect()
}
fn check_helper(name: &str, helper: &[u8]) {
    use std::io::Write;
    assert!(!helper.is_empty(), "a selected helper must exist: {name}");
    let mut compressed = vec![];
    {
        let mut writer = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
        writer.write_all(helper).unwrap();
    }
    println!("{name}={}/{}", helper.len(), compressed.len());
    assert!(
        helper_growth(name, helper).is_empty(),
        "{:?}",
        helper_growth(name, helper)
    );
    let limits: toml::Value = recorded::ratchets();
    let raw = limits[name]["raw"].as_integer().unwrap() as usize;
    let mut oversized = helper.to_vec();
    oversized.extend(std::iter::repeat_n(b' ', raw + 1));
    assert!(
        helper_growth(name, &oversized)
            .iter()
            .any(|e| e.contains(".raw:")),
        "{name} must refuse added helper source"
    );
    let mut noisy = helper.to_vec();
    let mut state = 1u32;
    for _ in 0..16384 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        noisy.push(32 + (state % 90) as u8);
    }
    assert!(
        helper_growth(name, &noisy)
            .iter()
            .any(|e| e.contains(".brotli:")),
        "{name} must refuse compressed helper growth"
    );
}

#[test]
fn option_workloads_publish() {
    for n in [8, 64] {
        let options = (0..n)
            .map(|i| format!("        option \"{i}\" value=\"{i}\"\n"))
            .collect::<String>();
        let source = format!(
            "component App\n  state choice = \"0\"\n  action reject(v: string)\n    choice = \"0\"\n  view\n    column\n      select value=choice input=reject change=reject aria-label=\"Choice\"\n{options}      column\n        for i in range({n}) key=i\n          text \"Retained\" testId=\"retained\"\n"
        );
        publish(&format!("select-option-work-{n}"), &source, true);
    }
}

#[test]
fn constant_select_membership_publications() {
    publish(
        "select-mounted",
        "component App\n  state shown = false\n  action show\n    shown = true\n  view\n    column\n      if shown\n        select value=\"b\" aria-label=\"Choice\"\n          option \"Alpha\" value=\"a\"\n          option \"Beta\" value=\"b\"\n      button press=show\n        text \"Show\"\n",
        false,
    );
}

#[test]
fn constant_checked_reader_publishes() {
    publish(
        "checkbox-constant-reader",
        &include_str!("fixtures/native-checkbox.contract")
            .replace("checked=checked", "checked=false"),
        false,
    );
}

#[test]
fn timer_property_workloads_publish() {
    for n in [8, 64] {
        let source = format!(
            "component App\n  state checked = true\n  action clear\n    checked = false\n  task once mount\n    after(500, clear)\n  view\n    column\n      input type=\"checkbox\" checked=checked aria-label=\"Check\"\n      column\n        for i in range({n}) key=i\n          text \"Retained\" testId=\"retained\"\n"
        );
        publish(&format!("checkbox-timer-work-{n}"), &source, true);
    }
}

#[test]
fn range_activation_changes_its_bounds() {
    let html = publish(
        "range-changing-bounds",
        "component App\n  state lower = 0\n  state amount = 2\n  state seen = 0\n  action edit(v: number)\n    lower = 9\n    amount = 2\n  action observe(v: number)\n    seen = v\n  view\n    column\n      input type=\"range\" value=amount min=lower max=10 step=0.5 input=edit change=observe aria-label=\"Amount\"\n      text `${seen}` testId=\"seen\"\n",
        false,
    );
    assert_eq!(html.matches("const $num=").count(), 1);
}

#[test]
fn textarea_submit_remains_a_named_platform_refusal() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    fs::write(dir.path().join("app.contract"), "component App\n  state n = 0\n  action save\n    n = n\n  view\n    textarea value=\"Initial\" submit=save aria-label=\"Draft\"\n").unwrap();
    let result = build(&Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert!(
        result
            .findings
            .iter()
            .any(|d| d.message.contains("a `textarea` has no `submit`")),
        "{:?}",
        result.findings
    );
}
#[test]
fn native_control_publications_stay_under_their_byte_rows() {
    for (name, source) in [
        (
            "control_checkbox",
            include_str!("fixtures/native-checkbox.contract"),
        ),
        (
            "control_range",
            include_str!("fixtures/native-range.contract"),
        ),
        (
            "control_select",
            include_str!("fixtures/native-select.contract"),
        ),
        ("control_mixed", CONTROL_MIXED),
    ] {
        let html = publish(name, source, false);
        check_helper(name, recorded::inline_scripts(&html).as_bytes());
    }
}

const CONTROL_MIXED: &str = include_str!("fixtures/control-mixed-bytes.contract");

#[test]
fn one_checkbox_whole_script_stays_under_its_byte_row() {
    let source = include_str!("fixtures/one-checkbox.contract");
    let plan = contract::compile(source).unwrap();
    assert!(plan.fetches.is_empty() && plan.resources.is_empty() && plan.mutations.is_empty());
    assert!(plan.router.is_none() && plan.timers.is_empty());
    let html = publish("one-checkbox-bytes", source, false);
    let script = recorded::inline_scripts(&html);
    check_helper("native_checkbox_page", script.as_bytes());
}

#[test]
fn calendar_controls_publish_bound_values_and_labels() {
    let source = r#"component App:
  state day = "2024-02-29"
  state meal = "12:30"
  state confirmed = ""
  action editDate(value: string):
    day = value
  action editTime(value: string):
    meal = value
  action confirm(value: string):
    confirmed = value
  action reset:
    day = "2025-01-01"
    meal = "00:00"
  view:
    column:
      input type="date" aria-label="Day" min="2020-01-01" max="2030-12-31" value=day input=editDate
      input type="time" aria-label="Meal" min="00:00" max="23:59" value=meal input=editTime change=confirm
      button "Reset" press=reset
      text (day + " " + meal + " " + confirmed) testId="report"
"#;
    for (name, extra) in [
        ("menu", "select aria-label=\"Slot\" value=meal change=editTime:\n        option \"Noon\" value=\"12:30\"\n        option \"Midnight\" value=\"00:00\""),
        ("text", "input type=\"text\" aria-label=\"Label\" value=confirmed input=confirm"),
        ("local", "input type=\"datetime-local\" aria-label=\"Start\" value=confirmed input=confirm"),
    ] {
        let mixed = source.replace("      button", &format!("      {extra}\n      button"));
        publish(&format!("calendar-{name}"), &mixed, false);
    }
    let html = publish("calendar", source, false);
    for value in ["date", "time", "2024-02-29", "12:30", "2020-01-01", "23:59"] {
        assert!(html.contains(&format!("=\"{value}\"")), "missing {value}");
    }
}

#[test]
fn only_the_style_runner_can_observe_a_computed_outline() {
    let plan = contract::compile(
        r#"component App:
  state quiet = true
  action toggle:
    quiet = !quiet
  view:
    column:
      input aria-label="Title" testId="title" outline-style=(quiet ? "none" : none)
      button "Toggle" press=toggle testId="toggle"
"#,
    )
    .unwrap();
    let refusal = core_engine::from_plan(plan.clone(), 1).err().unwrap();
    assert!(refusal.contains("value.style.outline_style"), "{refusal}");
    let mut runner = core_engine::TestRunner::boot(plan, (), Default::default(), "/").unwrap();
    let node = |name| {
        let tree = runner.kernel();
        tree.node_by_key(tree.find_first_by_test_id(name).unwrap())
            .unwrap()
            .id
    };
    let title = node("title");
    let toggle = node("toggle");
    let outline = |tree: &exact_kernel_style::style_tree::StyleTree| {
        let style = tree.node(title).unwrap().style;
        style
            .mask
            .has(exact_kernel_style::StyleId::OutlineStyle)
            .then_some(style.outline_style)
    };
    assert_eq!(
        outline(runner.kernel()),
        Some(exact_kernel_style::OutlineStyle::None)
    );
    runner
        .dispatch(toggle, core_engine::TestEvent::Press)
        .unwrap();
    assert_eq!(outline(runner.kernel()), None);
}
