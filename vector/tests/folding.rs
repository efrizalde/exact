#[path = "../../contract/lower/tests/support/fold_cases.rs"]
mod fold_cases;
#[path = "support/oracle.rs"]
mod reference;
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform, Viewport};
use exact_kernel_style::style::metrics::{self, Column};

struct Text;
impl StyledPlatform for Text {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        let size = r.runs[0].style.font_size;
        Metrics { width: 40., height: size, baseline: size }
    }
}

fn host(column: Column) -> HostInputs {
    HostInputs { viewport: Viewport { width: 390., height: 844., font: 17. }, platform: Box::new(Text), column }
}

#[test]
fn a_state_change_selects_the_drawing_with_its_siblings_in_paint_order() {
    use exact_engine_api::{Answered, Event, Question, Verdict};
    use exact_vector::record::Geometry;

    let plan = contract::compile(
        r##"component App:
  state shown = true
  action toggle():
    shown = !shown
  view:
    column:
      svg width=30 height=30 viewBox="0 0 30 30":
        circle cx=15 cy=15 r=12 fill="#ffffff"
        if shown:
          circle cx=15 cy=15 r=10 fill="#ff0000"
        circle cx=15 cy=15 r=2
      button "Toggle" press=toggle testId="toggle"
"##,
    )
    .unwrap();
    let (drawings, refusals) = exact_vector::lower::lower_plan(&plan, None);
    assert!(refusals.is_empty(), "{refusals:?}");
    assert_eq!(drawings.len(), 2);
    let mut engine = CoreEngine::new(plan, 1, host(Column::Ios)).unwrap();
    engine.open("/").unwrap();
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: "toggle".into() }) else {
        panic!("missing button");
    };
    let shown = &[12., 10., 2.][..];
    for (step, expected) in [shown, &[12., 2.], shown].into_iter().enumerate() {
        if step > 0 {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        let (_, rows) = engine.image_and_vector_rows().unwrap();
        assert_eq!(rows.len(), 1 + expected.len(), "one SVG and its visible shapes");
        let drawing = drawings.iter().find(|d| d.site == rows[0].site).expect("mounted SVG has a drawing");
        let radii: Vec<_> = drawing
            .record
            .nodes
            .iter()
            .map(|node| match node.shape.as_ref().unwrap().geometry {
                Geometry::Ellipse { rx, .. } => rx,
                _ => panic!("expected a circle"),
            })
            .collect();
        assert_eq!(radii, expected);
    }
}

fn source(condition: &str, functions: &str, runtime: bool) -> String {
    // Two independent conditions keep the reference in the engine. The group adds no path.
    let sibling = if runtime { "      if argument\n        g\n" } else { "" };
    format!(
        "{functions}\ncomponent App\n  state argument = true\n  view\n    svg width=24 height=24 viewBox=\"0 0 24 24\"\n{sibling}      if {}\n        circle r=1\n      else\n        circle r=2\n",
        if runtime { format!("argument && ({condition})") } else { condition.to_string() }
    )
}
fn runtime(condition: &str, functions: &str) -> Result<(), String> {
    let plan = contract::compile(&source(condition, functions, true)).map_err(|e| e.to_string())?;
    let mut engine = CoreEngine::new(plan, 1, host(metrics::column()))?;
    engine.open("/").map(|_| ()).map_err(|e| {
        let verdict = engine.turns(0).last().map(|t| t.verdict);
        format!("{e:?} {verdict:?}")
    })
}
#[test]
fn folded_string_results_match_the_engines_size_boundary() {
    let functions = "fn double(x: string) -> string = x + x\nfn grow(x: string) -> string = x + x + \"x\"\nfn surround(x: string) -> string = `x${x}`\n";
    let nested = |name, count| (0..count).fold("\"x\"".to_owned(), |s, _| format!("{name}({s})"));
    let small = nested("double", 16);
    let almost = nested("grow", 25); // 2^26 - 1 UTF-8 bytes.
    let mut failures = Vec::new();
    for (label, condition, accepts) in [
        ("double^16", format!("{small} != \"\""), true),
        ("one byte under", format!("{almost} != \"\""), true),
        ("at the limit", format!("surround({almost}) != \"\""), true),
        ("one byte over", format!("{almost} + \"xx\" != \"\""), false),
        ("template one byte over", format!("surround({almost} + \"x\") != \"\""), false),
    ] {
        let folded = if accepts {
            let folded = agrees(&condition, functions);
            if !folded {
                runtime(&condition, functions).unwrap();
            }
            folded
        } else {
            let refusal = runtime(&condition, functions).unwrap_err();
            assert!(refusal.contains("CommitRefused"), "{refusal}");
            let plan = contract::compile(&source(&condition, functions, false)).unwrap();
            assert_eq!(plan.regions.len(), 1, "{label}");
            let baked = exact_vector::bake(&plan).unwrap_err();
            assert!(baked.contains("spent bytes"), "{baked}");
            false
        };
        eprintln!("{label}: folder folded={folded}, engine accepted={accepts}");
        if folded != accepts {
            failures.push(label);
        }
    }
    assert!(failures.is_empty(), "folder and engine disagree: {failures:?}");
}

#[test]
fn folder_declines_strings_past_its_bound_and_short_circuits_like_runtime() {
    let mut doubled = "\"a\"".to_string();
    for _ in 0..27 {
        doubled = format!("double({doubled})");
    }
    let huge = format!("{doubled} == \"\"");
    let functions = "fn double(x: string) -> string = x + x\n";
    let plan = contract::compile(&source(&huge, functions, false)).unwrap();
    assert!(!plan.regions.is_empty(), "a constant beyond the fold budget stays a region");
    assert!(exact_vector::bake(&plan).is_err());
    let refusal = runtime(&huge, functions).unwrap_err();
    assert!(refusal.contains("CommitRefused"), "{refusal}");
    eprintln!("double^27(\"a\") == \"\": folder declines; runtime refuses: {refusal}");
    for condition in [format!("false && ({huge})"), format!("true || ({huge})"), "false && (\"a\" < \"b\")".into()] {
        let plan = contract::compile(&source(&condition, functions, false)).unwrap();
        assert!(plan.regions.is_empty(), "{condition}");
        runtime(&condition, functions).unwrap();
        agrees(&condition, functions);
        eprintln!("{condition}: folder and engine agree");
    }
}

fn agrees(condition: &str, functions: &str) -> bool {
    let plan = contract::compile(&source(condition, functions, false)).unwrap();
    if !plan.regions.is_empty() {
        return false;
    }
    let (records, refused) = exact_vector::lower::lower_plan(&plan, None);
    assert!(refused.is_empty());
    let geometry = &records[0].record.nodes[0].shape.as_ref().unwrap().geometry;
    let exact_vector::record::Geometry::Ellipse { rx, .. } = geometry else { panic!("circle") };
    let expected = reference::oracle(&source(condition, functions, true));
    assert_eq!(*rx as f64, expected[0][0][0][1].as_f64().unwrap(), "{condition}");
    true
}

#[test]
fn generated_folded_conditions_equal_the_state_backed_engine() {
    let families = fold_cases::families();
    let start = std::time::Instant::now();
    let mut counts = Vec::new();
    for (family, floor, cases) in &families {
        let accepted =
            cases.iter().filter(|condition| agrees(condition, "fn double(x: number) -> number = x + x\n")).count();
        counts.push((family.as_str(), accepted, *floor));
        eprintln!("{family}: accepted {accepted} of {}, floor {floor}", cases.len());
    }
    let failures = missing_families(&counts);
    assert!(failures.is_empty(), "{failures:?}");
    let accepted: usize = counts.iter().map(|(_, accepted, _)| accepted).sum();
    assert_eq!((accepted, counts.len()), (486, 23));
    eprintln!(
        "differential accepted={accepted} families={} elapsed_ms={:.3}",
        counts.len(),
        start.elapsed().as_secs_f64() * 1000.
    );
}

#[test]
fn svg_fold_policy_preserves_keyframe_acceptance() {
    let mut doubled = "\"x\"".to_string();
    for _ in 0..15 {
        doubled = format!("double({doubled})");
    }
    let app = "component App\n  view\n    view animation=\"probe 1s\"\n";
    let bounded_string = contract::compile(&format!(
        "fn double(x: string) -> string = x + x\nfn opacityFor(x: string) -> number = x != \"\" ? 1 : 0\nkeyframes probe\n  to opacity=opacityFor({doubled})\n{app}"
    ));
    let eager_operand = contract::compile(&format!(
        "fn fade(b: bool) -> number = b ? 1 : 0\nkeyframes probe\n  to opacity=fade(true || 123)\n{app}"
    ));
    assert_eq!(
        (
            bounded_string.map(|plan| plan.str(plan.keyframes[0].css).to_owned()).map_err(|e| e.id),
            eager_operand.map(|_| ()).map_err(|e| e.id),
        ),
        (Ok("100%{opacity:1;}".into()), Err("lower-keyframes".into()))
    );
}

fn over_budget_conditions() -> Vec<(String, String, &'static str)> {
    let mut bytes = "\"x\"".to_owned();
    for _ in 0..27 {
        bytes = format!("double({bytes})");
    }
    let mut visits = "fn visit0(b: bool) -> bool = b\n".to_owned();
    let mut depth = "fn deep0() -> bool = true\n".to_owned();
    for n in 1..=16 {
        let previous = n - 1;
        if n <= 11 {
            visits += &format!("fn visit{n}(b: bool) -> bool = visit{previous}(b) == visit{previous}(!b)\n");
        }
        depth += &format!("fn deep{n}() -> bool = deep{previous}()\n");
    }
    vec![
        (format!("{bytes} != \"\""), "fn double(x: string) -> string = x + x\n".into(), "bytes"),
        ("visit11(true)".into(), visits, "visits"),
        ("deep16()".into(), depth, "depth"),
    ]
}

#[test]
fn declined_svg_conditions_keep_regions_and_name_the_spent_budget() {
    let mut failures = Vec::new();
    for (condition, functions, spent) in over_budget_conditions() {
        let app = source(&condition, &functions, false);
        let plan = contract::compile(&app).unwrap();
        let (records, refused) = exact_vector::lower::lower_plan(&plan, None);
        if plan.regions.len() != 1 || !records.is_empty() {
            failures.push(format!("{spent}: {} regions, {} baked records", plan.regions.len(), records.len()));
            continue;
        }
        let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
        let refusal = exact_vector::bake(&plan).unwrap_err();
        let line = app.lines().position(|line| line.trim_start().starts_with("if ")).unwrap() + 1;
        let expected = [
            "svg plan node 0".to_owned(),
            format!("condition at {line}:"),
            format!("spent {spent}"),
            format!(
                "4096 visits, 16 active function bodies, {} bytes per string result",
                exact_plan::strings::MAX_STRING
            ),
        ];
        if refused.len() != 1 || !expected.iter().all(|part| refusal.contains(part)) {
            failures.push(format!("{spent}: {refusal}"));
        }
        if spent == "bytes" {
            let refusal = runtime(&condition, &functions).unwrap_err();
            assert!(refusal.contains("CommitRefused"), "{refusal}");
        } else {
            let selected = reference::oracle(&app);
            assert_eq!(selected[0][0][0][1].as_f64(), Some(1.), "{spent}: {selected:?}");
        }
        eprintln!("{spent}: {refusal}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_declined_svg_condition_lowers_the_dead_arm() {
    let (condition, functions, _) =
        over_budget_conditions().into_iter().find(|(_, _, spent)| *spent == "visits").unwrap();
    let app = source(&condition, &functions, false);
    let bad = app.strip_suffix("circle r=2\n").unwrap().to_owned() + "line x1=\"2em\"\n";
    assert!(contract::compile(&app).is_ok());
    let error = contract::compile(&bad).expect_err("the kept else arm has an invalid SVG length");
    assert_eq!(error.id, "lower-svg-length", "{error}");
    assert!(error.message.contains("x1") && error.message.contains("em"), "{error}");
    eprintln!("kept else arm: {error}");
}

fn missing_families(counts: &[(&str, usize, usize)]) -> Vec<String> {
    counts
        .iter()
        .filter(|(_, accepted, floor)| accepted < floor)
        .map(|(name, accepted, floor)| format!("{name}: accepted {accepted}, floor {floor}"))
        .collect()
}

#[test]
fn operator_floor_refuses_the_missing_template_family() {
    let counts = [("other operators", 480, 480), ("numeric template", 0, 6)];
    let refused = missing_families(&counts);
    eprintln!("480 total with no numeric templates: {refused:?}");
    assert_eq!(refused, ["numeric template: accepted 0, floor 6"]);
}
