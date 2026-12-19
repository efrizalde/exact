use std::fmt::Write;
use std::path::Path;

const SECTION_ROWS: [usize; 3] = [1, 2, 9];
const KEYED_ROWS: [&str; 2] = ["first", "last"];

fn matrix_shape() -> Vec<[usize; 4]> {
    let mut sections = Vec::new();
    for header in 0..=1 {
        for footer in 0..=1 {
            for rows in SECTION_ROWS {
                sections.push([header, footer, rows.div_ceil(3), rows]);
            }
        }
    }
    sections.push([0, 0, 0, KEYED_ROWS.len()]);
    sections
}

fn source(style: &str, cardless: bool) -> String {
    let entries = serde_json::to_string(&KEYED_ROWS).unwrap();
    let mut source = format!(
        "component App:\n  derive entries = {entries}\n  state presses = 0\n  action record:\n    presses = presses + 1\n  view:\n    column:\n      scroll height=420:\n",
    );
    writeln!(
        source,
        "        list testId=\"grouped\" listStyle=\"{style}\":"
    )
    .unwrap();
    let surface = if cardless {
        " background-color=\"transparent\""
    } else {
        ""
    };
    for header in [false, true] {
        for footer in [false, true] {
            for count in SECTION_ROWS {
                writeln!(source, "          section{surface}:").unwrap();
                if header {
                    source.push_str("            header:\n              text \"Header\"\n");
                }
                for index in 0..count {
                    let tag = ["button press=record", "link href=\"#end\"", "row"][index % 3];
                    writeln!(source, "            {tag} testId=\"row-{index}\":\n              text \"Row {index}\"").unwrap();
                }
                if footer {
                    source.push_str("            footer:\n              text \"Footer\"\n");
                }
            }
        }
    }
    writeln!(source, "          section{surface}:").unwrap();
    source.push_str(
        "            for entry in entries key=entry:\n              row testId=`entry-${entry}`:\n                text entry\n",
    );
    source
}

fn edges(hidden: usize) -> String {
    let mut source = String::from(
        r#"component App:
  view:
    list listStyle="inset-grouped" testId="grouped":
      section margin-top=7 margin-bottom=9:
        row testId="before" padding-left=23 border-bottom-color="tomato":
          text "Before"
"#,
    );
    for i in 0..hidden {
        writeln!(source, "        row display=\"none\" testId=\"hide-{i}\":").unwrap();
        source.push_str("          text \"Hidden\"\n");
    }
    source.push_str(
        r#"        row testId="top" border-top-style="none" padding-left=23 border-bottom-color="tomato":
          text "Authored top"
        row testId="bottom" border-bottom-style="none":
          text "Authored bottom"
        row testId="last":
          text "[data-exact-grouped-row]"
"#,
    );
    source
}

#[test]
fn grouped_list_refuses_an_unexpressed_next_shown_edge() {
    let temp = tempfile::tempdir().unwrap();
    let app = app(temp.path());
    for development in [false, true] {
        let out = temp.path().join(format!("refused-{development}"));
        let result = publish(&app, &out, &edges(3), development);
        assert_eq!(result.exit_code, 1, "{:?}", result.findings);
        assert_eq!(result.findings.len(), 1, "{:?}", result.findings);
        assert!(result.findings[0]
            .message
            .contains("groupedListNextShownEdge"));
        assert!(result.findings[0].range.is_some());
        assert!(!out.exists());
    }
}

fn publish(app: &Path, out: &Path, source: &str, development: bool) -> exact_op::Envelope {
    std::fs::write(app.join("app.contract"), source).unwrap();
    exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    })
}

fn app(path: &Path) -> std::path::PathBuf {
    let app = path.join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    app
}

#[test]
fn grouped_list_publishes_generated_shapes() {
    let temp = tempfile::tempdir().unwrap();
    let app = app(temp.path());
    let mut failures = Vec::new();
    let mut published = 0;
    for development in [false, true] {
        for style in ["inset-grouped", "grouped", "plain"] {
            for cardless in [false, true] {
                let case = format!("{style}-{cardless}-{development}");
                let out = temp.path().join(&case);
                let result = publish(&app, &out, &source(style, cardless), development);
                if result.exit_code == 0 && out.join("index.html").is_file() {
                    published += 1;
                } else {
                    let distinct = result
                        .findings
                        .iter()
                        .map(|d| d.message.as_str())
                        .collect::<std::collections::BTreeSet<_>>();
                    failures.push(format!("{case}: exit {}, {distinct:?}", result.exit_code));
                }
            }
        }
    }
    assert_eq!(published, 12, "{}", failures.join("\n"));
}

#[test]
#[ignore = "publishes both modes for the Chromium grouped-list check"]
fn grouped_list_browser_products() {
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_GROUPED_OUT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let app = app(temp.path());
    let endpoint = std::env::var("EXACT_GROUPED_SOURCE").unwrap();
    let mut results = std::collections::BTreeMap::new();
    for development in [false, true] {
        let mut emit = |case: String, source: String| {
            let shape = ["inset-grouped-", "grouped-", "plain-"]
                .iter()
                .any(|prefix| case.starts_with(prefix))
                .then(matrix_shape);
            let product = out.join(&case);
            let result = publish(&app, &product, &source, development);
            if result.exit_code != 0 {
                assert!(
                    !product.exists(),
                    "refused publication left files for {case}"
                );
            }
            results.insert(
                case,
                serde_json::json!({
                    "status": result.exit_code,
                    "shape": shape,
                    "findings": result.findings,
                    "result": result.result,
                }),
            );
        };
        for style in ["inset-grouped", "grouped", "plain"] {
            for cardless in [false, true] {
                emit(
                    format!("{style}-{cardless}-{development}"),
                    source(style, cardless),
                );
            }
        }
        emit(
            format!("fixed-inset-{development}"),
            r#"component App:
  view:
    row width=669 height=600:
      list listStyle="inset-grouped" cardInset=8 flex=1 min-width=1 margin-left=16 margin-right=16:
        section:
          header:
            text "Amount"
          row:
            text "One serving"
          row:
            text "Two servings"
          footer padding-left=7:
            text "Per person"
      column flex=1 min-width=1
"#
            .into(),
        );
        emit(
            format!("symbols-{development}"),
            r#"component App:
  state presses = 0
  action record:
    presses = presses + 1
  view:
    list listStyle="inset-grouped" testId="grouped":
      section:
        button press=record testId="symbol-action":
          image "symbol:add"
          text "First" testId="symbol-title"
        button press=record gap=20 testId="spaced-action":
          image "symbol:add"
          text "Spaced" testId="spaced-title"
        row testId="sized":
          image "symbol:add" width=12 height=12
          text "Sized"
        row testId="last":
          text "Last"
"#
            .into(),
        );
        emit(
            format!("bound-gap-{development}"),
            with_resource(
                &endpoint,
                r#"component App:
  state wide = true
  action change:
    wide = false
  view:
    column:
      button press=change:
        text "Change gap"
      list listStyle="inset-grouped":
        section:
          row gap=(wide ? 20 : 8) testId="bound-action":
            image "symbol:add"
            text "Bound title" testId="bound-title"
          row:
            text "Last"
"#,
            ),
        );
        let design = app.join("app.forma");
        std::fs::write(
            &design,
            "forma gaps\n\naxes\n  density = compact | roomy\n\ntheme\n  space = 8px\n    when density=roomy: 20px\n",
        )
        .unwrap();
        emit(
            format!("themed-gap-{development}"),
            r#"component App:
  view:
    list listStyle="inset-grouped" -exact-mode="density=roomy":
      section:
        row gap="space":
          image "symbol:add"
          text "Themed title"
        row:
          text "Last"
"#
            .into(),
        );
        std::fs::remove_file(design).unwrap();
        emit(format!("review-paint-{development}"), REVIEW_PAINT.into());
        emit(
            format!("replaced-{development}"),
            REVIEW_PAINT.replace("        section:\n", "        section:\n          image \"/line-fixture.svg\" width=200 height=52 testId=\"replaced\"\n"),
        );
        for state in ["live", "shown", "hidden"] {
            emit(
                format!("conditional-{state}-{development}"),
                with_resource(&endpoint, &conditional(state)),
            );
        }
        emit(
            format!("metric-{development}"),
            with_resource(&endpoint, METRIC),
        );
        emit(
            format!("routes-{development}"),
            format!(
                "routes nav:\n  home \"/\" render=build:\n    detail \"/detail\" render=build\n{}",
                with_resource(&endpoint, LIVE_ARM)
            ),
        );
        for hidden in 0..=3 {
            emit(format!("edges-{hidden}-{development}"), edges(hidden));
        }
        for grouped in [false, true] {
            let style = if grouped { "inset-grouped" } else { "none" };
            emit(
                format!("one-{grouped}-{development}"),
                format!(
                    r#"component App:
  view:
    list listStyle="{style}":
      section:
        row:
          text "First"
        row:
          text "Last"
"#
                ),
            );
        }
        for size in [8, 64] {
            emit(
                format!("running-{size}-{development}"),
                live_source(&endpoint, true, None),
            );
            for (step, ids) in live_states(size).iter().enumerate() {
                emit(
                    format!("live-{size}-{step}-{development}"),
                    live_source(&endpoint, true, Some(ids)),
                );
            }
            emit(
                format!("control-{size}-{development}"),
                live_source(&endpoint, false, None),
            );
            let mut hidden = live_states(size).remove(0);
            *hidden.last_mut().unwrap() *= -1;
            emit(
                format!("hidden-{size}-{development}"),
                live_source(&endpoint, true, Some(&hidden)),
            );
            let all_hidden = live_states(size)[0]
                .iter()
                .map(|id| -*id)
                .collect::<Vec<_>>();
            emit(
                format!("all-hidden-{size}-{development}"),
                live_source(&endpoint, true, Some(&all_hidden)),
            );
        }
    }
    std::fs::write(
        out.join("findings.json"),
        serde_json::to_vec(&results).unwrap(),
    )
    .unwrap();
}

fn live_source(endpoint: &str, grouped: bool, cold: Option<&[i32]>) -> String {
    let (list, card) = if grouped {
        (
            "list listStyle=\"inset-grouped\" testId=\"grouped\"",
            "section",
        )
    } else {
        ("column", "column")
    };
    let mut source = String::from("type Entry = {\n  id: number,\n  hidden: bool,\n}\n");
    if let Some(ids) = cold {
        let rows = ids
            .iter()
            .map(|id| format!("Entry(id={}, hidden={})", id.abs(), *id < 0))
            .collect::<Vec<_>>()
            .join(", ");
        let rows = if ids.is_empty() {
            "[Entry(id=1, hidden=false)].filter(entry => entry.id == 0)".into()
        } else {
            format!("[{rows}]")
        };
        writeln!(
            source,
            "\ncomponent App:\n  derive feed = {rows}\n  view:\n    column:"
        )
        .unwrap();
    } else {
        write!(
            source,
            r#"
source entries() -> Entry[]:
  url "{endpoint}"

component App:
  resource feed = entries() as shape Entry[] else empty()
  action refreshRows:
    refresh feed
  view:
    column:
      button press=refreshRows testId="refresh":
        text "Refresh"
      text `${{pending(feed)}}` testId="pending"
      text `${{failed(feed)}}` testId="failed"
"#
        )
        .unwrap();
    }
    format!(
        r#"{source}      {list}:
        {card} testId="card-host":
          for entry in feed key=entry.id:
            row testId=`entry-${{entry.id}}` role="listitem" aria-label=`Item ${{entry.id}}` display=(entry.hidden ? "none" : "flex"):
              text `Entry ${{entry.id}}`
"#
    )
}

fn live_states(size: i32) -> Vec<Vec<i32>> {
    let base = (1..=size).collect::<Vec<_>>();
    let mut head = base.clone();
    head.insert(0, size + 1);
    let mut middle = head.clone();
    middle.insert(size as usize / 2, size + 2);
    let mut end = middle.clone();
    end.push(size + 3);
    vec![
        base,
        head,
        middle,
        end.clone(),
        end[..end.len() - 1].to_vec(),
        vec![],
    ]
}

#[test]
fn grouped_list_refuses_row_visibility_lowered_to_pointer_media() {
    let temp = tempfile::tempdir().unwrap();
    let app = app(temp.path());
    for development in [false, true] {
        for (name, variable) in [
            ("display", "        row display=(viewport.pointer == \"coarse\" ? \"none\" : \"flex\"):\n          text \"Last\"\n"),
            ("branch", "        if viewport.pointer != \"coarse\":\n          row:\n            text \"Last\"\n"),
        ] {
            let source = format!(
                r#"type Window = {{ pointer: string }}
component App:
  resource viewport = exactViewport() as shape Window
  view:
    list listStyle="inset-grouped":
      section:
        row:
          text "First"
{variable}"#
            );
            let out = temp.path().join(format!("{name}-{development}"));
            let result = publish(&app, &out, &source, development);
            assert_eq!(result.exit_code, 1, "{name}: {:?}", result.findings);
            assert_eq!(result.findings.len(), 1, "{name}: {:?}", result.findings);
            assert!(result.findings[0].message.contains("groupedListMediaVisibility"));
            assert!(result.findings[0].range.is_some());
            assert!(!out.exists());
        }
    }
}

const METRIC: &str = r#"component App:
  state key = "-exact-grouped-row-inset"
  action toggle:
    key = "enabled"
  view:
    column:
      button press=toggle testId="toggle":
        text "Enable"
      list listStyle="inset-grouped":
        section:
          button press=toggle disabled=(key == "-exact-grouped-row-inset") testId="subject":
            text "Subject"
          button press=toggle disabled=true testId="disabled":
            text "Disabled"
          button press=toggle testId="enabled":
            text "Enabled"
"#;

const LIVE_ARM: &str = r#"component App:
  state shown = false
  action reveal:
    shown = true
  view:
    column:
      text "Home"
      if top(nav).name == "detail":
        button press=reveal testId="reveal":
          text "Reveal"
        if shown:
          list listStyle="inset-grouped":
            section:
              row testId="first":
                text "First"
              row testId="last":
                text "Last"
"#;

const REVIEW_PAINT: &str = r#"component App:
  view:
    column position="relative" testId="containing":
      list listStyle="inset-grouped" width=634 testId="grouped":
        section:
          row width=200 height=52 position="relative" padding-left="10%" padding-bottom=7 testId="percentage":
            text "Percentage"
          row width=200 height=52 direction="rtl" padding-right="10%" testId="right-to-left":
            text "Right to left"
          row testId="static-row":
            text "Positioned child" position="absolute" top=4 left=5 testId="positioned"
          row testId="tail":
            text "Last"
"#;

fn conditional(state: &str) -> String {
    let (value, action) = match state {
        "live" => (
            "state shown = true",
            "
  action toggle:
    shown = shown == false",
        ),
        "shown" => ("state shown = true", ""),
        "hidden" => ("state shown = false", ""),
        _ => unreachable!(),
    };
    let press = if state == "live" { " press=toggle" } else { "" };
    format!(
        r#"component App:
  {value}{action}
  state presses = 0
  action record:
    presses = presses + 1
  view:
    column:
      button{press} testId="toggle":
        text "Toggle"
      list listStyle="inset-grouped" testId="grouped":
        section:
          button press=record testId="conditional":
            if shown:
              image "symbol:add" testId="conditional-symbol"
            text "Title" testId="conditional-title"
          row testId="last":
            text "Last"
"#
    )
}

#[test]
fn list_free_release_route_keeps_its_bytes_and_development_can_open_detail() {
    let temp = tempfile::tempdir().unwrap();
    let app = app(temp.path());
    let source = |list| {
        let (route, detail) = if list {
            (
                "    detail \"/detail\" render=build\n",
                "      if top(nav).name == \"detail\":\n        list listStyle=\"inset-grouped\":\n          section:\n            row:\n              text \"First\"\n            row:\n              text \"Last\"\n",
            )
        } else {
            ("", "")
        };
        let home = if list {
            "  home \"/\" render=build:\n"
        } else {
            "  home \"/\" render=build\n"
        };
        format!(
            "routes nav:\n{home}{route}component App:\n  view:\n    main:\n      text \"Home\"\n{detail}"
        )
    };
    for development in [false, true] {
        let control = temp.path().join(format!("home-{development}"));
        let two = temp.path().join(format!("two-{development}"));
        for (out, list) in [(&control, false), (&two, true)] {
            let result = publish(&app, out, &source(list), development);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        }
        let detail = std::fs::read_to_string(two.join("detail/index.html")).unwrap();
        assert!(
            detail.contains("--exact-separator"),
            "detail omitted the grouped sheet"
        );
        let files = |dir: &Path| {
            std::fs::read_dir(dir)
                .unwrap()
                .map(Result::unwrap)
                .filter(|file| {
                    file.file_type().unwrap().is_file()
                        && !matches!(
                            file.file_name().to_str(),
                            Some("routes.json" | "provenance.json")
                        )
                })
                .map(|file| (file.file_name(), std::fs::read(file.path()).unwrap()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let control = files(&control);
        let two = files(&two);
        assert!(
            control.keys().eq(two.keys()),
            "list-free home has different files in development={development}"
        );
        for (file, one) in control {
            let two = &two[&file];
            if development && file == "index.html" {
                // The development surface can render detail in this document.
                let one = std::str::from_utf8(&one).unwrap();
                let two = std::str::from_utf8(two).unwrap();
                for home in [one, two] {
                    assert_eq!(home.matches("r.sessionHost=").count(), 1);
                }
                assert!(!one.contains("--exact-separator"));
                assert!(two.contains("--exact-separator"));
            } else {
                assert!(
                    one == *two,
                    "list-free home {file:?} differs by bytes in development={development} ({} vs {})",
                    one.len(),
                    two.len()
                );
            }
        }
    }
}

#[test]
fn visible_display_choices_publish_inside_a_card() {
    let temp = tempfile::tempdir().unwrap();
    let app = app(temp.path());
    for development in [false, true] {
        for pointer in [true, false] {
            let (declaration, condition) = if pointer {
                ("type Window = {\n  pointer: string,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Window", "viewport.pointer == \"coarse\"")
            } else {
                (
                    "component App:\n  state block = 0\n  action toggle:\n    block = 1",
                    "block == 1",
                )
            };
            let trigger = if pointer {
                ""
            } else {
                "      button press=toggle:\n        text \"Toggle\"\n"
            };
            let mut source = format!("{declaration}\n  view:\n    column:\n{trigger}      list listStyle=\"inset-grouped\":\n        section:\n          row:\n            text \"First\"\n");
            for _ in 0..3 {
                writeln!(source, "          row display=({condition} ? \"block\" : \"flex\"):\n            text \"Visible\"").unwrap();
            }
            source
                .push_str("          row border-top-style=\"solid\":\n            text \"Last\"\n");
            if !pointer {
                source = with_resource("http://127.0.0.1:8080/rows", &source);
            }
            let out = temp.path().join(format!("visible-{development}-{pointer}"));
            let result = publish(&app, &out, &source, development);
            assert_eq!(
                result.exit_code, 0,
                "always-visible rows (pointer={pointer}): {:?}",
                result.findings
            );
        }
    }
}

fn with_resource(endpoint: &str, source: &str) -> String {
    let body = source.strip_prefix("component App:\n").unwrap();
    let (declarations, view) = body.split_once("  view:\n    column:\n").unwrap();
    format!(
        r#"type GroupedEntry = {{ id: number, hidden: bool }}
source entries() -> GroupedEntry[]:
  url "{endpoint}/empty"
component App:
  resource feed = entries() as shape GroupedEntry[] else empty()
{declarations}  view:
    column:
      text `${{pending(feed)}}`
{view}"#
    )
}
