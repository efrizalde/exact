use exact_static_web::{build, Build};
use std::{fs, path::Path};
fn publish(name: &str, source: &str) -> Vec<String> {
    let mut pages = vec![];
    for development in [false, true] {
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
            html.contains("aria-label=\"Control\""),
            "{name} publishes its named control"
        );
        pages.push(html);
        if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
            let dest = Path::new(&dest).join(format!(
                "{name}-{}",
                if development {
                    "development"
                } else {
                    "release"
                }
            ));
            fs::create_dir_all(&dest).unwrap();
            fn copy(from: &Path, to: &Path) {
                fs::create_dir_all(to).unwrap();
                for entry in fs::read_dir(from).unwrap() {
                    let p = entry.unwrap().path();
                    let target = to.join(p.file_name().unwrap());
                    if p.is_dir() {
                        copy(&p, &target)
                    } else {
                        fs::copy(p, target).unwrap();
                    }
                }
            }
            copy(&out, &dest);
        }
    }
    pages
}
#[test]
fn early_text_input_publication() {
    publish("early-text", "component App\n  state draft = \"Initial\"\n  action edit(v: string)\n    draft = v\n  view\n    column\n      input value=draft input=edit aria-label=\"Control\"\n      text draft testId=\"accepted\"\n");
}
#[test]
fn scalar_typing_publications() {
    let source = "component App\n  state draft = \"Initial\"\n  action edit(v: string)\n    draft = v\n  view\n    column\n      input value=draft input=edit aria-label=\"Control\" testId=\"typed\"\n      text draft testId=\"accepted\"\n";
    for (count, extra) in [
        ("single", ""),
        (
            "shared",
            "      input value=draft input=edit aria-label=\"Second\"\n",
        ),
    ] {
        for (sibling, control) in [
            ("alone", ""),
            (
                "sibling",
                "      button press=clear\n        text \"Clear\"\n",
            ),
        ] {
            let action = "  action clear\n    draft = \"Initial\"\n";
            let source = if control.is_empty() {
                source.to_owned()
            } else {
                source.replacen("  view\n", &format!("{action}  view\n"), 1)
            };
            let pages = publish(
                &format!("typing-{count}-{sibling}"),
                &format!("{source}{extra}{control}"),
            );
            assert!(pages[0].contains("function controlEditor(n){"));
            // One editor alone is plain; a second control on its slot or a press that
            // assigns it puts the page outside admission, which keeps the ordinary editor.
            let editor = if count == "single" && sibling == "alone" {
                "n.oninput=e=>{if(n.composing&&!e.isComposing)return finish(e);"
            } else {
                "n.onbeforeinput=()=>{n._ending=false;};"
            };
            assert!(pages[0].contains(editor), "typing-{count}-{sibling}");
        }
    }
}
#[test]
fn text_writer_typing_publications() {
    let app =
        "component App\n  state draft = \"Initial\"\n  action edit(v: string)\n    draft = v\n";
    let view = "  view\n    column\n";
    let field = "input value=draft input=edit aria-label=\"Control\" testId=\"typed\"";
    let value = "      text draft testId=\"accepted\"\n";
    let fixtures = [
        (
            "transactional-row",
            format!(
                "{app}  action later\n    draft = \"Later\"\n  task once mount\n    after(60000,later)\n{view}      {field}\n{value}"
            ),
            "function controlEditor(n){",
        ),
        (
            "editor-helper",
            format!(
                "{app}  action observe(v: string)\n    draft = v\n{view}      {field} change=observe\n{value}"
            ),
            "function controlOffer(",
        ),
        (
            "routed-input-only",
            format!(
                "routes nav\n  tab home \"/\"\n  tab away \"/away\"\n  notfound\n{app}{view}      {field}\n{value}      link href=\"/away\"\n        text \"Away\"\n"
            ),
            "function controlEditor(n){",
        ),
        (
            "resource-form",
            format!(
                "type Choice = {{ name: string }}\nsource choices() -> Choice[]:\n  url \"https://controls.example/typing-choices\"\n  method \"GET\"\n{app}  resource options = choices() as shape Choice[] else empty()\n  action save:\n    draft = \"Saved\"\n{view}      {field} submit=save\n{value}      text `${{options.length}}` testId=\"choices\"\n"
            ),
            "n._submitRun=row.press",
        ),
        (
            "list-row-editor",
            format!(
                "{app}  state rows = [0]\n  action add\n    rows = [0, 1]\n{view}      list virtualized=false listStyle=\"none\"\n        for row in rows key=row\n          column\n            {field}\n      button press=add\n        text \"Add\"\n{value}"
            ),
            "function each(",
        ),
    ];
    for (name, source, release_writer) in fixtures {
        let pages = publish(&format!("typing-{name}"), &source);
        assert!(
            pages[0].contains(release_writer),
            "{name}: {release_writer}"
        );
    }
}
#[test]
fn authored_text_can_contain_a_control_hook() {
    publish(
        "authored-hook-text",
        r#"component App
  state draft = "node._press=row.press;"
  state enabled = false
  action edit(v: string)
    draft = v
  action toggle(v: bool)
    enabled = v
  view
    column
      input value=draft input=edit aria-label="Control" testId="typed"
      input type="checkbox" checked=enabled input=toggle aria-label="Toggle"
      text draft testId="accepted"
"#,
    );
}
#[test]
fn observation_and_repair_publications() {
    let source = "component App\n  state choice = \"b\"\n  state seen = \"none\"\n  action edit(v: string)\n    choice = \"a\"\n  action observe(v: string)\n    seen = v\n  view\n    column\n      select value=choice input=edit change=observe aria-label=\"Control\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\"\n      text choice testId=\"accepted\"\n      text seen testId=\"seen\"\n";
    publish("observation", source);
    publish(
        "observation-reverse",
        &source.replace("input=edit change=observe", "change=observe input=edit"),
    );
}
#[test]
fn refused_input_publication() {
    publish("refused-input", "component App\n  state amount = 2\n  state divisor = 0\n  action edit(v: number)\n    amount = v / divisor\n  view\n    column\n      input type=\"range\" value=amount min=0 max=10 step=1 input=edit aria-label=\"Control\"\n      text `${amount}` testId=\"accepted\"\n");
}
#[test]
fn observation_lifetime_publications() {
    let source = "component App:\n  state choice = \"b\"\n  state enabled = true\n  state shown = true\n  state seen = \"none\"\n  action edit(v: string):\n    choice = \"a\"\n    enabled = false\n  action observe(v: string):\n    seen = v\n  view:\n    column:\n      if shown:\n        select value=choice input=edit change=observe disabled=(!enabled) aria-label=\"Control\":\n          option \"Alpha\" value=\"a\"\n          option \"Beta\" value=\"b\"\n          option \"Gamma\" value=\"c\"\n      text seen testId=\"seen\"\n";
    publish("observation-disabled", source);
    publish(
        "observation-removed",
        &source.replace("enabled = false", "shown = false"),
    );
    publish(
        "observation-lifetime",
        &source.replace("    enabled = false\n", ""),
    );
}
#[test]
fn normalization_is_not_an_edit() {
    publish("load-normalization", "component App\n  state amount = 2\n  state count = 0\n  action edit(v: number)\n    count = count + 1\n    amount = v\n  view\n    column\n      input type=\"range\" min=0 step=3 value=amount input=edit aria-label=\"Control\"\n      text `${count}` testId=\"count\"\n");
}
#[test]
fn textarea_bakes_its_value_as_native_text() {
    let pages = publish(
        "static-textarea",
        "component App\n  view\n    textarea value=\"Draft\" aria-label=\"Control\"\n",
    );
    assert!(!pages[0].contains("<script"));
    for html in pages {
        let (_, textarea) = html.split_once("<textarea").expect("native textarea");
        let (attributes, content) = textarea.split_once('>').unwrap();
        assert!(!attributes.contains("value="));
        assert!(content.starts_with("Draft</textarea>"));
    }
}
#[test]
fn missing_choice_sequences_publish() {
    let source = "component App\n  state choice = \"b\"\n  state choices = [\"a\",\"b\"]\n  action missing\n    choice = \"missing\"\n  action choose\n    choice = \"a\"\n  action remove\n    choices = [\"a\"]\n  view\n    column\n      select value=choice aria-label=\"Control\"\n        for v in choices key=v\n          option v value=v\n      text choice testId=\"accepted\"\n      button press=missing testId=\"missing\"\n        text \"Missing\"\n      button press=choose testId=\"match\"\n        text \"Match\"\n      button press=remove testId=\"remove\"\n        text \"Remove\"\n";
    publish("choice-sequence", source);
    publish(
        "choice-missing",
        &source.replace("state choice = \"b\"", "state choice = \"missing\""),
    );
    publish(
        "choice-matched",
        &source.replace("state choice = \"b\"", "state choice = \"a\""),
    );
    publish(
        "choice-removed",
        &source.replace("state choices = [\"a\",\"b\"]", "state choices = [\"a\"]"),
    );
    let missing = publish("choice-static-missing", "component App\n  view\n    select value=\"missing\" aria-label=\"Control\"\n      option \"Alpha\" value=\"a\"\n      option \"Beta\" value=\"b\"\n");
    assert!(missing
        .iter()
        .all(|page| page.contains("hidden disabled selected>")));
    publish("choice-empty", "component App\n  state choice = \"\"\n  action edit(v: string)\n    choice = v\n  view\n    select value=choice input=edit aria-label=\"Control\"\n      option \"Empty\" value=\"\" disabled=true\n      option \"Other\" value=\"other\"\n");
}
#[test]
fn resource_options_follow_region_ownership() {
    let source="type Choice = {\n  id: string,\n  value: string,\n}\nsource load() -> Choice[]:\n  url \"https://controls.example/options\"\ncomponent App:\n  resource choices = load() as shape Choice[] else empty()\n  state shown = true\n  action reload:\n    refresh choices\n  action toggle:\n    shown = !shown\n  view:\n    column:\n      select value=\"b\" aria-label=\"Control\":\n        for c in choices key=c.id:\n          option c.value value=c.value\n      button press=reload testId=\"reload\":\n        text \"Reload\"\n      button press=toggle testId=\"toggle\":\n        text \"Toggle\"\n";
    publish("options-resource", source);
    publish("options-conditional",&source.replace("        for c in choices key=c.id:\n          option c.value value=c.value", "        if shown:\n          for c in choices key=c.id:\n            option c.value value=c.value"));
}
#[test]
fn range_step_base_agrees_with_the_runner() {
    let source="component App\n  state amount = 2\n  action update\n    amount = 4\n  view\n    column\n      input type=\"range\" value=amount step=3 aria-label=\"Control\"\n      button press=update\n        text \"Update\"\n";
    publish("range-base", source);
    publish(
        "range-base-rebuilt",
        &source.replace("amount = 2", "amount = 4"),
    );
    let props = exact_kernel_style::PropList::new();
    let range = exact_kernel_style::Range {
        step: Some(3.0),
        ..exact_kernel_style::Range::of(&props)
    };
    assert_eq!([range.sanitize(2.0), range.sanitize(4.0)], [3.0, 3.0]);
    if let Some(dest) = std::env::var_os("EXACT_NATIVE_CONTROLS") {
        fs::write(
            Path::new(&dest).join("range-base.json"),
            serde_json::to_vec(&[range.sanitize(2.0), range.sanitize(4.0)]).unwrap(),
        )
        .unwrap();
    }
}
#[test]
fn press_is_a_click_on_native_controls() {
    for (kind, widget) in [
        ("checkbox", "input type=\"checkbox\""),
        (
            "switch",
            "input type=\"checkbox\" role=\"switch\" checked=false",
        ),
        ("range", "input type=\"range\" value=2 min=0 max=10 step=1"),
        ("select", "select value=\"b\""),
    ] {
        let options = if kind == "select" {
            "\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\""
        } else {
            ""
        };
        publish(&format!("click-{kind}"),&format!("component App\n  state count = 0\n  action bump\n    count = count + 1\n  view\n    column\n      {widget} press=bump aria-label=\"Control\"{options}\n      text `${{count}}` testId=\"count\"\n"));
    }
}
#[test]
fn helper_selection_is_per_live_control() {
    for widget in [
        "input type=\"checkbox\" checked=false",
        "input type=\"range\" value=2",
        "select value=\"b\"\n        option \"B\" value=\"b\"",
    ] {
        let source=format!("component App\n  state count = 0\n  action bump\n    count = count + 1\n  view\n    column\n      {widget} aria-label=\"Control\"\n      button press=bump\n        text `${{count}}`\n");
        // A select's attributes precede its option body.
        let source = source.replace(
            "select value=\"b\"\n        option \"B\" value=\"b\" aria-label=\"Control\"",
            "select value=\"b\" aria-label=\"Control\"\n        option \"B\" value=\"b\"",
        );
        for html in publish("constant-helper", &source) {
            assert!(!html.contains("function control"));
        }
    }
    let source="component App\n  state checked = false\n  action edit(v: bool)\n    checked = v\n  view\n    column\n      input type=\"checkbox\" checked=checked input=edit aria-label=\"Control\"\n      select value=\"b\" aria-label=\"Choice\"\n        option \"B\" value=\"b\"\n";
    for html in publish("mixed-helper", source) {
        assert!(!html.contains("function controlSelect"));
        assert!(html.contains("function controlPublish("));
    }
    let source="component App\n  state checked = true\n  action clear\n    checked = false\n  task once mount\n    after(100,clear)\n  view\n    input type=\"checkbox\" checked=checked aria-label=\"Control\"\n";
    for html in publish("property-helper", source) {
        assert!(html.contains("function controlPublish("));
        assert!(!html.contains("function controlRun"));
    }
}
#[test]
fn property_only_helper_bytes_are_reported() {
    let source="component App\n  state checked = true\n  action clear\n    checked = false\n  task once mount\n    after(100,clear)\n  view\n    input type=\"checkbox\" checked=checked aria-label=\"Control\"\n";
    let pages = publish("property-bytes", source);
    let html = &pages[0];
    let helper = html
        .split_once("<script>(()=>{")
        .unwrap()
        .1
        .split_once("const r=")
        .unwrap()
        .0;
    assert!(helper.contains("function controlRepair"));
    assert!(!helper.contains("function controlRun"));
    let mut compressed = vec![];
    {
        use std::io::Write;
        let mut writer = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
        writer.write_all(helper.as_bytes()).unwrap();
    }
    println!("PROPERTY_ONLY={}/{}", helper.len(), compressed.len());
}
fn numbered_choices(count: usize) -> String {
    (0..count)
        .map(|i| {
            let label = if i + 1 == count {
                "Target".to_owned()
            } else {
                i.to_string()
            };
            format!("        option \"{label}\" value=\"{i}\"\n")
        })
        .collect()
}

#[test]
fn counted_native_workloads_publish() {
    for controls in [8, 64] {
        let retained=format!("      column\n        for i in range({controls}) key=i\n          input type=\"checkbox\" checked=true aria-label=\"Retained\" testId=\"retained\"\n");
        let check=format!("component App\n  state checked = false\n  action reject(v: bool)\n    checked = false\n  view\n    column\n      input type=\"checkbox\" checked=checked input=reject aria-label=\"Control\"\n{retained}");
        publish(&format!("work-check-{controls}"), &check);
        let range=format!("component App\n  state amount = 2\n  action edit(v: number)\n    amount = v > 6 ? 6 : v\n  view\n    column\n      input type=\"range\" value=amount min=0 max=10 step=0.5 input=edit aria-label=\"Control\"\n{retained}");
        publish(&format!("work-range-{controls}"), &range);
        let timer=format!("component App\n  state checked = true\n  action clear\n    checked = false\n  task once mount\n    after(500,clear)\n  view\n    column\n      input type=\"checkbox\" checked=checked aria-label=\"Control\"\n{retained}");
        publish(&format!("work-timer-{controls}"), &timer);
        for options in [8, 512] {
            let choices = numbered_choices(options);
            let source=format!("component App\n  state choice = \"0\"\n  state seen = \"none\"\n  action edit(v: string)\n    choice = \"1\"\n  action observe(v: string)\n    seen = v\n  view\n    column\n      select value=choice input=edit change=observe aria-label=\"Control\"\n{choices}      text seen testId=\"seen\"\n{retained}");
            publish(&format!("work-select-{controls}-{options}"), &source);
        }
    }
}
#[test]
fn timer_after_cancel_and_change_only_reading_publish() {
    let source="component App\n  state amount = 2\n  state seen = 0\n  action write\n    amount = 4\n  action edit(v: number)\n    amount = v > 6 ? 6 : v\n  action observe(v: number)\n    seen = v\n  task once mount\n    after(500,write)\n  view\n    column\n      input type=\"range\" value=amount min=0 max=10 step=0.5 input=edit aria-label=\"Control\"\n      text `${amount}` testId=\"accepted\"\n      text `${seen}` testId=\"seen\"\n";
    publish("cancel-range", source);
    publish(
        "change-only-range",
        &source.replace("input=edit", "change=observe"),
    );
    publish("cancel-select","component App\n  state choice = \"b\"\n  action write\n    choice = \"c\"\n  action edit(v: string)\n    choice = \"b\"\n  task once mount\n    after(500,write)\n  view\n    column\n      select value=choice input=edit aria-label=\"Control\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\"\n      text choice testId=\"accepted\"\n");
}
#[test]
fn removal_drops_the_kept_observation() {
    publish(
        "observation-retire",
        "component App\n  state shown = true\n  state choice = \"b\"\n  action edit(v: string)\n    choice = \"a\"\n  action hide\n    shown = false\n  view\n    column\n      if shown\n        column\n          select value=choice input=edit change=edit aria-label=\"Control\"\n            option \"Alpha\" value=\"a\"\n            option \"Beta\" value=\"b\"\n            option \"Gamma\" value=\"c\"\n      button press=hide\n        text \"Hide\"\n",
    );
}
#[test]
fn a_covered_route_closes_its_control_reader() {
    publish("observation-covered", "routes nav\n  tab home \"/\"\n  tab away \"/away\"\n  notfound\ncomponent App\n  state choice = \"b\"\n  state seen = \"none\"\n  action edit(v: string)\n    choice = \"a\"\n    nav = select(nav,\"away\")\n  action observe(v: string)\n    seen = v\n  view\n    main navigationKey=`${top(nav).id}`\n      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${e.id}`\n            if e.name == \"home\"\n              select value=choice input=edit change=observe aria-label=\"Control\"\n                option \"Alpha\" value=\"a\"\n                option \"Beta\" value=\"b\"\n                option \"Gamma\" value=\"c\"\n            if e.name == \"away\"\n              text \"Away\"\n      text seen testId=\"seen\"\n");
}
#[test]
fn event_repairs_keep_native_normalization_and_the_blank() {
    for controls in [8, 64] {
        let retained=format!("      column\n        for i in range({controls}) key=i\n          input type=\"checkbox\" checked=true aria-label=\"Retained\" testId=\"retained\"\n");
        publish(&format!("work-normalized-{controls}"),&format!("component App\n  state amount = 2\n  action reject(v: number)\n    amount = 2\n  view\n    column\n      input type=\"range\" value=amount step=3 min=0 max=12 input=reject aria-label=\"Control\"\n{retained}"));
        let choices = numbered_choices(512);
        publish(&format!("work-select-missing-{controls}"),&format!("component App\n  state choice = \"0\"\n  action reject(v: string)\n    choice = \"missing\"\n  view\n    column\n      select value=choice input=reject aria-label=\"Control\"\n{choices}{retained}"));
    }
}
#[test]
fn restoration_repairs_the_model_without_readers() {
    publish("restore-model","component App\n  state checked = true\n  state choice = \"b\"\n  action clear\n    checked = false\n    choice = \"a\"\n  view\n    column\n      input type=\"checkbox\" checked=checked aria-label=\"Control\"\n      select value=choice aria-label=\"Choice\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\"\n      button press=clear\n        text \"Clear\"\n      text `${checked}:${choice}` testId=\"accepted\"\n");
}
#[test]
fn constant_siblings_keep_their_native_choice() {
    publish("constant-sibling", "component App\n  state choice = \"a\"\n  action reject(v: string)\n    choice = \"a\"\n  view\n    column\n      select value=choice input=reject aria-label=\"Control\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n      select value=\"b\" aria-label=\"Fixed\" testId=\"fixed\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n");
}
#[test]
fn existing_text_input_keeps_its_event_semantics() {
    publish("text-sibling","component App\n  state draft = \"Initial\"\n  state seen = \"none\"\n  state choice = \"b\"\n  action edit(v: string)\n    draft = v.trim()\n  action observe(v: string)\n    seen = v\n  action choose(v: string)\n    choice = v\n  view\n    column\n      input value=draft input=edit change=observe aria-label=\"Control\"\n      select value=choice input=choose aria-label=\"Choice\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n      text seen testId=\"seen\"\n");
}
#[test]
fn unvalued_select_uses_the_runner_default() {
    let source="component App\n  state locked = true\n  state first = false\n  state seen = \"none\"\n  action observe(v: string)\n    seen = v\n  action enable\n    locked = false\n  action disableFirst\n    first = true\n  view\n    column\n      select disabled=locked change=observe aria-label=\"Control\"\n        option \"Alpha\" value=\"a\" disabled=first\n        option \"Beta\" value=\"b\"\n      button press=enable testId=\"enable\"\n        text \"Enable\"\n      button press=disableFirst testId=\"disable-first\"\n        text \"Disable first\"\n";
    publish("select-default", source);
}
