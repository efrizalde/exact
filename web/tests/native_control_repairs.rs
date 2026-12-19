use exact_static_web::{build, Build};
use std::{fs, path::Path};

fn publish(name: &str, source: &str) {
    for development in [false, true] {
        publication(name, source, development);
    }
}

fn publication(name: &str, source: &str, development: bool) -> String {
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
    let mode = if development {
        "development"
    } else {
        "release"
    };
    write_fixture(&format!("{name}-{mode}.html"), &html);
    if name.starts_with("retire-") && !development {
        if let Some(dest) = std::env::var_os("EXACT_CONTROL_REPAIRS") {
            let chunks = Path::new(&dest).join(format!("{name}-{mode}/regions"));
            fs::create_dir_all(&chunks).unwrap();
            for file in fs::read_dir(out.join("regions")).unwrap() {
                let file = file.unwrap();
                fs::copy(file.path(), chunks.join(file.file_name())).unwrap();
            }
        }
    }
    html
}

fn write_fixture(name: &str, body: &str) {
    if let Some(dest) = std::env::var_os("EXACT_CONTROL_REPAIRS") {
        fs::create_dir_all(&dest).unwrap();
        fs::write(Path::new(&dest).join(name), body).unwrap();
    }
}
#[test]
fn press_reader_publications() {
    for kind in ["checkbox", "switch"] {
        for reader in ["input", "change"] {
            let role = if kind == "switch" {
                " role=\"switch\""
            } else {
                ""
            };
            publish(&format!("press-{kind}-{reader}"), &format!("component App\n  state on = false\n  state count = 0\n  action setOn(v: bool)\n    on = v\n  action bump\n    count = count + 1\n  view\n    column\n      input type=\"checkbox\"{role} checked=on {reader}=setOn press=bump aria-label=\"Check\"\n      text `${{on}}` testId=\"accepted\"\n      text `${{count}}` testId=\"count\"\n"));
        }
    }
}
#[test]
fn cancel_publications() {
    for kind in ["range", "select"] {
        let (state, handler, node) = if kind == "range" {
            ("state value = 2", "action edit(v: number)\n    value = v > 6 ? 6 : v", "input type=\"range\" value=value min=0 max=10 step=0.5 input=edit aria-label=\"Control\"")
        } else {
            ("state value = \"b\"", "action edit(v: string)\n    value = \"a\"", "select value=value input=edit aria-label=\"Control\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\"")
        };
        publish(&format!("cancel-{kind}"), &format!("component App\n  {state}\n  {handler}\n  view\n    column\n      {node}\n      text `${{value}}` testId=\"accepted\"\n"));
        for n in [8, 64] {
            let siblings =
                "      input type=\"checkbox\" checked=true aria-label=\"Constant\"\n".repeat(n);
            publish(&format!("cancel-{kind}-{n}"), &format!("component App\n  {state}\n  {handler}\n  view\n    column\n      {node}\n      text `${{value}}` testId=\"accepted\"\n{siblings}"));
        }
    }
}

#[test]
fn late_change_publications() {
    for (kind, state, ty, node) in [
        ("range", "2", "number", "input type=\"range\" value=value min=0 max=10 change=edit aria-label=\"Amount\""),
        ("select", "\"b\"", "string", "select value=value change=edit aria-label=\"Choice\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\""),
    ] {
        for n in [8, 64] {
            let siblings = "      input type=\"checkbox\" checked=true aria-label=\"Retained\"\n".repeat(n);
            publish(
                &format!("late-change-{kind}-{n}"),
                &format!("component App\n  state value = {state}\n  state edits = 0\n  action edit(v: {ty})\n    value = v\n    edits = edits + 1\n  view\n    column\n      {node}\n      text `${{value}}` testId=\"accepted\"\n      text `${{edits}}` testId=\"edits\"\n{siblings}"),
            );
        }
    }
}
#[test]
fn refused_text_publication() {
    let source = "component App\n  state draft = \"Initial\"\n  state divisor = 0\n  state number = 1\n  state on = false\n  action edit(v: string)\n    draft = v\n    number = 1 / divisor\n  action toggle(v: bool)\n    on = v\n  view\n    column\n      input value=draft input=edit aria-label=\"Draft\"\n      input type=\"checkbox\" checked=on input=toggle aria-label=\"Check\"\n      text draft testId=\"accepted\"\n";
    publish("refused-text", source);
    publish(
        "refused-text-no-reader",
        &source.replace(" checked=on input=toggle", " checked=on"),
    );
    for n in [8, 64] {
        let siblings =
            "      input type=\"checkbox\" checked=true aria-label=\"Constant\"\n".repeat(n);
        publish(&format!("refused-text-{n}"), &format!("{source}{siblings}"));
    }
}
#[test]
fn rebuilt_constant_select_publications() {
    for choice in ["b", "missing"] {
        let source = format!("component App\n  state key = 0\n  action rebuild\n    key = key + 1\n  view\n    column\n      for i in [0,1] key=(i + key * 2)\n        select value=\"{choice}\" aria-label=\"Choice\"\n          option \"Alpha\" value=\"a\"\n          option \"Beta\" value=\"b\"\n      button press=rebuild\n        text \"Rebuild\"\n");
        publish(&format!("constant-{choice}"), &source);
    }
}
const DECIMAL_RANGE: &str = "component App\n  state amount = 0.84\n  action edit(v: number)\n    amount = v\n  view\n    column\n      input type=\"range\" value=amount min=0 max=1 step=0.01 input=edit aria-label=\"Amount\"\n      text `${amount}` testId=\"accepted\"\n";

#[test]
fn default_step_and_any_publications() {
    let source = "component App\n  state amount = 2.5\n  action edit(v: number)\n    amount = v\n  view\n    column\n      input type=\"range\" value=amount min=0.25 input=edit aria-label=\"Amount\"\n      text `${amount}` testId=\"accepted\"\n";
    publish("range-default-step", source);
    publish(
        "range-default-step-rebuilt",
        &source.replace("amount = 2.5", "amount = 3.25"),
    );
    publish(
        "range-any",
        &DECIMAL_RANGE.replace("min=0 max=1 step=0.01", "min=-1 max=1 step=\"any\""),
    );
}
#[test]
fn flat_control_publications() {
    for n in [0, 8, 64] {
        let siblings = "      input type=\"checkbox\" checked=true aria-label=\"Constant\" testId=\"retained\"\n".repeat(n);
        publish(&format!("flat-{n}"), &format!("component App\n  state on = false\n  action reject(v: bool)\n    on = false\n  view\n    column\n      input type=\"checkbox\" checked=on input=reject aria-label=\"Check\"\n{siblings}"));
        let accepted = format!("component App\n  state on = false\n  action accept(v: bool)\n    on = v\n  view\n    column\n      input type=\"checkbox\" checked=on input=accept aria-label=\"Check\"\n{siblings}");
        publish(&format!("flat-accepted-{n}"), &accepted);
        publish(
            &format!("flat-rebuilt-{n}"),
            &accepted.replace("state on = false", "state on = true"),
        );
    }
    publish(
        "one-checkbox",
        include_str!("fixtures/one-checkbox.contract"),
    );
}

#[test]
fn range_sanitization_reference() {
    use exact_kernel_style::Range;
    let default = Range {
        min: 0.25,
        max: 100.0,
        step: Some(1.0),
    };
    let decimal = Range {
        min: -1.0,
        max: 1.0,
        step: Some(0.01),
    };
    let any = Range {
        step: None,
        ..decimal
    };
    let expected = serde_json::json!({
        "default": [default.sanitize(2.5), default.sanitize(3.25)],
        "decimal": decimal.sanitize(0.8500000000000001),
        "any": [any.sanitize(1.0), any.sanitize(-3.25), any.sanitize(0.123456789123)]
    });
    write_fixture("range-oracle.json", &expected.to_string());
}

#[test]
fn deferred_activation_publications() {
    let source = "component App\n  state on = false\n  state locked = false\n  action edit(v: bool)\n    on = v\n  action lock\n    locked = true\n  view\n    column\n      input type=\"checkbox\" checked=on disabled=locked input=edit press=lock aria-label=\"Check\"\n      text `${on}` testId=\"accepted\"\n";
    publish("deferred-disabled", source);
    publish(
        "deferred-disabled-rebuilt",
        &source.replace("state locked = false", "state locked = true"),
    );
    for n in [8, 64] {
        let siblings="      input type=\"checkbox\" checked=true aria-label=\"Constant\" testId=\"retained\"\n".repeat(n);
        publish(
            &format!("deferred-disabled-{n}"),
            &format!("{source}{siblings}"),
        );
    }
    let source = "component App\n  state choice = \"a\"\n  action edit(v: string)\n    choice = v\n  action choose\n    choice = \"b\"\n  view\n    column\n      select value=choice input=edit press=choose aria-label=\"Choice\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n      text choice testId=\"accepted\"\n";
    publish("deferred-select", source);
    publish(
        "deferred-select-rebuilt",
        &source.replace("state choice = \"a\"", "state choice = \"b\""),
    );
    for n in [8, 64] {
        let siblings="      input type=\"checkbox\" checked=true aria-label=\"Constant\" testId=\"retained\"\n".repeat(n);
        publish(
            &format!("deferred-select-{n}"),
            &format!("{source}{siblings}"),
        );
    }
}
#[test]
fn blocked_activation_publications() {
    for (kind, initial, accepted, ty, node, options) in [
        (
            "checkbox",
            "false",
            "false",
            "bool",
            "input type=\"checkbox\" checked=value",
            "",
        ),
        (
            "range",
            "2",
            "3",
            "number",
            "input type=\"range\" value=value min=0 max=10",
            "",
        ),
        (
            "select",
            "\"a\"",
            "\"b\"",
            "string",
            "select value=value",
            "option \"Alpha\" value=\"a\"\noption \"Beta\" value=\"b\"\n",
        ),
    ] {
        for block in ["disabled", "inert", "ancestor", "removed"] {
            let (branch, property) = match block {
                "disabled" => ("      column", " disabled=locked"),
                "inert" => ("      column", " inert=locked"),
                "ancestor" => ("      column inert=locked", ""),
                "removed" => ("      if !locked", ""),
                _ => unreachable!(),
            };
            let options = options
                .lines()
                .map(|s| format!("          {s}\n"))
                .collect::<String>();
            publish(
                &format!("blocked-{kind}-{block}"),
                &format!(
                    "component App\n  state value = {initial}\n  state locked = false\n  state edits = 0\n  action edit(v: {ty})\n    value = v\n    edits = edits + 1\n  action lock\n    value = {accepted}\n    edits = 0\n    locked = true\n  view\n    column\n{branch}\n        {node}{property} change=edit press=lock aria-label=\"Control\"\n{options}      text `${{value}}` testId=\"accepted\"\n      text `${{locked}}` testId=\"locked\"\n      text `${{edits}}` testId=\"edits\"\n"
                ),
            );
        }
    }
}
#[test]
fn dirty_control_publications() {
    for n in [0, 8, 64] {
        let siblings = "      input type=\"checkbox\" checked=true aria-label=\"Constant\" testId=\"retained\"\n".repeat(n);
        let source = format!("component App\n  state on = true\n  state count = 0\n  action bump\n    count = count + 1\n  action toggle\n    on = !on\n  view\n    column\n      input type=\"checkbox\" checked=on aria-label=\"Check\"\n      button press=bump testId=\"bump\"\n        text \"Count\"\n      button press=toggle testId=\"toggle\"\n        text \"Toggle\"\n      text `${{count}}` testId=\"count\"\n{siblings}");
        publish(&format!("dirty-{n}"), &source);
        publish(
            &format!("dirty-rebuilt-{n}"),
            &source.replace("count = 0", "count = 1"),
        );
        let refused = source
            .replace(
                "state count = 0",
                "state count = 0\n  state divisor = 0\n  state number = 1",
            )
            .replace(
                "count = count + 1",
                "count = count + 1\n    number = 1 / divisor",
            );
        let refused = refused.replace(
            "  view\n",
            "  action settle\n    count = count + 1\n  view\n",
        ) + "      button press=settle testId=\"settle\"\n        text \"Settle\"\n";
        publish(&format!("dirty-refused-{n}"), &refused);
    }
}
#[test]
fn range_endpoint_publications() {
    use exact_kernel_style::Range;
    let cases = [
        (0.0000000001, 2.0, 1.0, 1.0),
        (-2.0, -0.0000000001, 1.0, -1.0),
        (0.0000000001, 0.0000000004, 0.0000000001, 0.0000000002),
    ];
    let mut oracle = vec![];
    for (i, (min, max, step, value)) in cases.into_iter().enumerate() {
        let range = Range {
            min,
            max,
            step: Some(step),
        };
        oracle.push([range.sanitize(min), range.sanitize(max)]);
        let source = format!("component App\n  state amount = {value:.12}\n  action edit(v: number)\n    amount = v\n  view\n    column\n      input type=\"range\" value=amount min={min:.12} max={max:.12} step={step:.12} input=edit aria-label=\"Amount\"\n      text `${{amount}}` testId=\"accepted\"\n");
        publish(&format!("endpoint-{i}"), &source);
        publish(
            &format!("endpoint-rebuilt-{i}"),
            &source.replace(
                &format!("amount = {value:.12}"),
                &format!("amount = {:.12}", range.sanitize(max)),
            ),
        );
        if i == 0 {
            for n in [8, 64] {
                let siblings = "      input type=\"checkbox\" checked=true aria-label=\"Constant\" testId=\"retained\"\n".repeat(n);
                publish(&format!("endpoint-{i}-{n}"), &format!("{source}{siblings}"));
            }
        }
    }
    write_fixture(
        "endpoint-oracle.json",
        &serde_json::to_string(&oracle).unwrap(),
    );
}

#[test]
fn numeric_reader_oracle() {
    use exact_kernel_style::Range;
    let mut rows = vec![];
    for (min, max, step) in [
        (0.0000000001, 2.0, Some(1.0)),
        (-2.0, -0.0000000001, Some(1.0)),
        (0.0000000001, 0.0000000004, Some(0.0000000001)),
        (0.0, 2.7, Some(1.0)),
        (0.85, 1.0, Some(0.01)),
        (-1.0, 1.0, None),
        (-1.0, 1.0, Some(0.0000000001)),
    ] {
        let range = Range { min, max, step };
        for value in [
            min - 10.0,
            min,
            min + 0.0000000005,
            (min + max) / 2.0,
            max - 0.0000000005,
            max,
            max + 10.0,
        ] {
            rows.push(serde_json::json!([
                value,
                step.map_or("any".to_owned(), |v| v.to_string()),
                min.to_string(),
                max.to_string(),
                range.sanitize(value)
            ]));
        }
    }
    assert_eq!(rows.len(), 49);
    let rows = serde_json::to_string(&rows).unwrap();
    write_fixture("numeric-oracle.json", &rows);
    let disagreements = |helper: &str| {
        let code = format!(
            "{helper}\nconsole.log(JSON.stringify(({rows}).flatMap(([value,step,min,max,expected],i)=>{{const actual=controlNumber(value,step,min,max);return actual===expected?[]:[[i,actual,expected]]}})))"
        );
        let output = std::process::Command::new("bun")
            .args(["-e", &code])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout).unwrap()
    };
    let pages = [false, true].map(|development| {
        (
            development,
            publication("range-decimal", DECIMAL_RANGE, development),
        )
    });
    for (development, html) in pages {
        let (_, helper) = html.split_once("function controlNumber(").unwrap();
        let (helper, _) = helper.split_once("function controlRead(n){").unwrap();
        let helper = format!("function controlNumber({helper}");
        let wrong = disagreements(&helper);
        assert!(wrong.is_empty(), "range oracle mismatch: {wrong:?}");

        let anchor = "clamped=Math.min(hi,Math.max(lo,Number(value)))";
        assert_eq!(helper.matches(anchor).count(), 1);
        let seeded = disagreements(&helper.replace(anchor, "clamped=Number(value)"));
        assert!(
            seeded.contains(&serde_json::json!([35, -11, -1])),
            "{seeded:?}"
        );
        println!("RANGE_ORACLE development={development}: 49 match, clamp seed rejected at row 35");
    }
}

#[test]
fn copied_list_counter_publications() {
    let list = r#"component App
  state count = 0
  state on = true
  action bump
    count = count + 1
  action toggle
    on = !on
  view
    column
      input type="checkbox" checked=on aria-label="Live"
      button press=toggle
        text "Toggle"
      button press=bump testId="bump"
        text "Count"
      list listStyle="none" virtualized=false
        text `${count}` testId="count"
        input type="checkbox" checked=true aria-label="Constant"
"#;
    publish("list-counter", list);
    publish(
        "list-counter-rebuilt",
        &list.replace("count = 0", "count = 1"),
    );
    publish(
        "list-counter-styled",
        &list
            .replace("virtualized=false", "virtualized=true height=64 estimated-item-height=32")
            .replace(
                "        text `${count}` testId=\"count\"\n        input type=\"checkbox\" checked=true aria-label=\"Constant\"",
                "        for i in [0] key=i\n          text `${count}` testId=\"count\"",
            ),
    );
}

#[test]
fn select_after_escape_publications() {
    let rebuilt = r#"component App
  state value = "c"
  state edits = 1
  action edit(v: string)
    value = v
    edits = edits + 1
  view
    column
      select value=value change=edit aria-label="Choice"
        option "Alpha" value="a"
        option "Beta" value="b"
        option "Gamma" value="c"
      text `${value}` testId="accepted"
      text `${edits}` testId="edits"
"#;
    publish("select-after-escape-rebuilt", rebuilt);
    publish(
        "select-after-escape-paired",
        &rebuilt
            .replace("state value = \"c\"", "state value = \"b\"")
            .replace("state edits = 1", "state edits = 0")
            .replace(
                "  action edit",
                "  action observe(v: string)\n    value = v\n  action edit",
            )
            .replace(" change=edit", " input=observe change=edit"),
    );
}

#[test]
fn range_grammar_publications() {
    use exact_kernel_style::{PropId, PropList, PropValue, Range};
    let hex = DECIMAL_RANGE
        .replace("amount = 0.84", "amount = 2")
        .replace("min=0 max=1 step=0.01", "min=0 max=32 step=\"0x10\"");
    publish("range-hex", &hex);
    publish(
        "range-hex-rebuilt",
        &hex.replace("amount = 2", "amount = 3"),
    );

    let mut cases = vec![];
    for spelling in [
        "0x10",
        "2e+1",
        "+2",
        ".5",
        "2.",
        " 2 ",
        "",
        "Infinity",
        "NaN",
        "\u{85}2",
        "\u{feff}2",
    ] {
        for prop in [PropId::Min, PropId::Max, PropId::Step] {
            let mut props = PropList::default();
            props.set(prop, PropValue::Str(spelling.into()));
            let value = if prop == PropId::Min { 0.3 } else { 27.3 };
            let (mut min, mut max, mut step) = ("0", "100", "1");
            match prop {
                PropId::Min => min = spelling,
                PropId::Max => max = spelling,
                PropId::Step => step = spelling,
                _ => unreachable!(),
            }
            cases.push(serde_json::json!([
                spelling,
                value,
                step,
                min,
                max,
                Range::of(&props).sanitize(value)
            ]));
        }
    }
    write_fixture(
        "range-grammar.json",
        &serde_json::to_string(&cases).unwrap(),
    );
}

#[test]
fn dirty_region_publications() {
    let routed = r#"routes nav:
  home "/" render=build
  next "/next" render=request
  notfound render=build
component App:
  state on = true
  state shown = true
  action toggle:
    on = !on
  action toggleShown:
    shown = !shown
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      if shown:
        input type="checkbox" checked=on aria-label="Unread"
      if top(nav).name == "home":
        button press=toggle:
          text "Toggle model"
      else:
        button press=toggleShown testId="mount":
          text "Toggle control"
      link href=path("next") testId="next":
        text "Next"
"#;
    publish("retire-dynamic", routed);
    let scalar = routed
        .replace("  action toggle:\n", "  state count = 0\n  action bump:\n    count = count + 1\n  action toggle:\n")
        .replace("        button press=toggle:\n          text \"Toggle model\"", "        button press=bump testId=\"bump\":\n          text \"Count\"\n        text `${count}` testId=\"count\"")
        .replace("      else:\n", "      else:\n        button press=toggle:\n          text \"Toggle model\"\n");
    publish("retire-scalar", &scalar);
}
