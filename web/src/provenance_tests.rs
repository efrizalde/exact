//! A declaration's range runs from its first token through its last, its children included,
//! on one line or several; the development table and the compiler's map say the same.
use super::*;
use crate::{build, regressions_tests::fixture};

#[test]
fn nested_inputs_use_their_publication_names() {
    let nested = Path::new("assets").join("one.svg");
    assert_eq!(key(&nested), "assets/one.svg");
    assert_eq!(key(Path::new("app.contract")), "app.contract");
    #[cfg(unix)]
    assert_ne!(key(Path::new(r"assets\one.svg")), key(&nested));
}

/// A one-line declaration, one over three lines, and one nested with a child of its own.
const SOURCE: &str = "component App\n  view\n    column testId=\"outer\"\n      text \"one\"\n      text \"three\"\n        testId=\"three\"\n        aria-label=\"Three lines\"\n      column\n        text \"inner\"\n";

/// Each element's path, and the source text its declaration covers.
const DECLARED: [(&str, &str); 5] = [
    ("/#0", "column testId=\"outer\"\n      text \"one\"\n      text \"three\"\n        testId=\"three\"\n        aria-label=\"Three lines\"\n      column\n        text \"inner\""),
    ("/#0/0", "text \"one\""),
    ("/#0/1", "text \"three\"\n        testId=\"three\"\n        aria-label=\"Three lines\""),
    ("/#0/2", "column\n        text \"inner\""),
    ("/#0/2/0", "text \"inner\""),
];

/// Every element whose place does not cover exactly its declaration, by path.
fn wrong(table: &Provenance) -> Vec<String> {
    let mut out = vec![];
    for (path, text) in DECLARED {
        let Some(at) = table.elements.get(path) else {
            out.push(format!("{path}: no place"));
            continue;
        };
        let covered = SOURCE.get(at.start..at.end).unwrap_or_default();
        if covered != text {
            out.push(format!("{path}: covers {covered:?}"));
        }
    }
    out
}

#[test]
fn source_paths_in_a_site_use_slashes_on_every_host() {
    let app = Path::new("apps").join("shop");
    let file = app.join("views").join("cart.contract");
    assert_eq!(display(&file, &app).unwrap(), "shop/views/cart.contract");
}

fn built() -> Provenance {
    let (_temp, request) = fixture(SOURCE);
    let result = build(&request);
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
    let bytes = std::fs::read(request.out.join("provenance.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
#[ignore = "hourly: a declaration covers its last token on one line and several"]
fn a_declaration_covers_its_last_token_on_one_line_and_several() {
    assert_eq!(wrong(&built()), Vec::<String>::new());
}

/// Seed: a range one token short, ending before the last attribute.
#[test]
fn seeded_a_range_one_token_short_is_refused() {
    let mut table = built();
    let at = table.elements.get_mut("/#0/1").unwrap();
    at.end = SOURCE.find("aria-label").unwrap() + "aria-label=".len();
    assert_eq!(wrong(&table).len(), 1, "{:?}", wrong(&table));
}

/// Seed: a multiline range that ends on its first line.
#[test]
fn seeded_a_multiline_range_ending_on_its_first_line_is_refused() {
    let mut table = built();
    let at = table.elements.get_mut("/#0/1").unwrap();
    at.end = SOURCE.find("text \"three\"").unwrap() + "text \"three\"".len();
    assert_eq!(wrong(&table).len(), 1, "{:?}", wrong(&table));
}

fn release_omission_law(records: usize) -> Result<(), &'static str> {
    if records == 0 {
        Ok(())
    } else {
        Err("release lowering collected omission records")
    }
}

#[test]
fn release_lowering_collects_zero_omission_records() {
    let mut failures = vec![];
    for count in [8, 64, 512] {
        let mut source = String::from("component App\n  view\n    column\n");
        for _ in 0..count {
            source.push_str("      text \"Child\" color=\"control.accent\"\n");
        }
        let (_temp, mut request) = fixture(&source);
        std::fs::write(
            request.app.join("app.forma"),
            include_str!("../../apps/forma-starter/app.forma"),
        )
        .unwrap();
        for (development, seed) in [(false, false), (true, false), (false, true)] {
            request.development = development;
            let mut census = crate::census::Census::default();
            census.seed_release_omissions = seed;
            let start = std::time::Instant::now();
            crate::prepare_recorded(&request, &mut census).unwrap_or_else(|findings| {
                panic!("{count} omitted rows, development={development}, seed={seed}: {findings:?}")
            });
            let records = census.omitted_records;
            eprintln!("omitted rows={count} development={development} seed={seed} records={records} elapsed={:?}",start.elapsed());
            if seed {
                assert_eq!(records, count);
                assert_eq!(
                    release_omission_law(records),
                    Err("release lowering collected omission records")
                );
            } else if development {
                assert_eq!(
                    records, count,
                    "all offered omission records reached lowering"
                );
            } else if let Err(reason) = release_omission_law(records) {
                failures.push(format!("{count} omitted rows: {reason} ({records})"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn token_edits_keep_the_publications_omission_selection() {
    for (before, changed, same_selection) in [
        ("#123456", "accent", "#765432"),
        ("accent", "#123456", "accent"),
    ] {
        let (_temp, request) = fixture(
            "component App\n  view\n    column\n      text \"Child\" color=\"control.accent\"\n",
        );
        let design = format!(
            "forma test\n\ndials\n  accent: color = inherit\n\ntheme\n  unused = accent\n  control.accent = {before}\n"
        );
        let path = request.app.join("app.forma");
        std::fs::write(&path, &design).unwrap();
        let host = crate::Design::read(&request.app).unwrap();
        let refusal = host
            .prepare_token_edit("control.accent", changed)
            .err()
            .expect("the token edit must refuse");
        assert!(
            refusal.contains("changes omitted style readers"),
            "{refusal}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), design);
        host.prepare_token_edit("control.accent", same_selection)
            .unwrap();
    }
}

#[test]
fn indexed_positions_match_diagnostic_ranges_at_every_byte() {
    for text in ["", "\n", "a\r\n🐦é\n\nlast", "a\r\n🐦é\n\nlast\n"] {
        let lines = Lines::new(text);
        let offset = |line: u32, col: u32| {
            text.split_inclusive('\n')
                .take(line.saturating_sub(1) as usize)
                .map(str::len)
                .sum::<usize>()
                + col.saturating_sub(1) as usize
        };
        for line in 0..=6 {
            for col in 0..=text.len() as u32 + 1 {
                for (end_line, end_col) in [(line, col + 1), (line + 1, 2), (1, 1)] {
                    assert_eq!(
                        lines.range("source", [line, col, end_line, end_col]),
                        Range::in_text(
                            "source",
                            text,
                            offset(line, col),
                            offset(end_line, end_col)
                        ),
                        "{text:?} {line}:{col}..{end_line}:{end_col}"
                    );
                }
            }
        }
    }
}

#[test]
fn mapped_style_choices_stay_with_their_node_in_both_profiles() {
    use contract_lower::CaptureSites;
    let (_dir, app) = fixture(
        "component App\n  state busy = true\n  view\n    column\n      button \"Pick\" appearance=\"none\" disabled=busy\n        :disabled\n          opacity=0.5\n      text \"Child\"\n",
    );
    for capture in [
        CaptureSites::Publication { omissions: true },
        CaptureSites::Selection,
    ] {
        let (plan, map) =
            contract::SourceMap::compile_path_capturing(&app.app.join("app.contract"), capture)
                .unwrap();
        let (sites, choices) = sites(
            &crate::plan::Plan::new(&plan),
            &map.unwrap(),
            &app.app,
            matches!(capture, CaptureSites::Selection),
        )
        .unwrap();
        assert!(sites[0].get("selections").is_none());
        assert!(sites[1]["selections"]["opacity"]["candidates"].is_array());
        assert!(sites[2].get("selections").is_none());
        assert_eq!(choices.rows.len(), 1);
        assert!(choices.rows[&1].contains_key("opacity"));
    }
}

#[test]
fn disabled_style_selection_reads_the_current_app_source() {
    let (_temp, request) = fixture(
        r##"component App:
  resource book = lookup() as shape string
  state chosen = ""
  action choose:
    chosen = book
  view:
    column:
      button "Choose" appearance="none" press=choose disabled=!current(book):
        :disabled:
          background-color="#999999"
      text chosen
"##,
    );
    std::fs::write(
        request.app.join("app.json"),
        r#"{"app":{"id":"dev.exact.test","name":"Test"},"modules":["app-sources"]}"#,
    )
    .unwrap();
    let module = request.app.join("modules/web");
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(
        module.join("index.mjs"),
        "export function implementation() { return { lookup: async () => 'Book' }; }",
    )
    .unwrap();
    let result = build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("data-selection"));
    assert!(html.contains(r#"reads:["book"]"#));
}

#[test]
fn consulted_inputs_skip_absent_watches_and_refuse_outside_app() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let app = root.join("apps/demo");
    let outside = root.join("outside.txt");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("app.contract"), "component App\n").unwrap();
    std::fs::write(&outside, "secret").unwrap();

    let app_file = app.join("app.contract");
    assert_eq!(
        consulted_input(&app, &app_file).unwrap(),
        Some(Path::new("app.contract"))
    );
    let absent_manifest = app.join("node_modules/tiny/package.json");
    assert_eq!(consulted_input(&app, &absent_manifest).unwrap(), None);
    let absent_design = app.join("node_modules/ui/ui.forma");
    assert_eq!(consulted_input(&app, &absent_design).unwrap(), None);

    let err = consulted_input(&app, &outside).unwrap_err();
    assert!(err.message.contains("outside the app directory"), "{err:?}");
    let absent_outside = root.join("node_modules/tiny/package.json");
    let err = consulted_input(&app, &absent_outside).unwrap_err();
    assert!(err.message.contains("outside the app directory"), "{err:?}");
}
