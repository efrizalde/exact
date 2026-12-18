//! Compiled-once component acceptance checks (LLP 1191 S4a, LLP 1207 D6):
//! 1. Minute-25 growth check (<= 64 B/use at 400 uses) + seeded inline-duplication refusal.
//! 2. `component_def_matches_inline_expansion`: every component-bearing file under `apps/`,
//!    `contract/corpus/`, and `semantics/corpus/components/`, and each reviewed program in
//!    `compiled_components/reviewed.rs`, is compiled on both paths independently: both refuse
//!    with one diagnostic id, or both accept and publish identical kernel trees, handlers and
//!    commands at boot and after every authored step (taps, typed text, reloads).
//! 3. Seeded frame-offset mutation fails the oracle parity check.
//! 4. `hello` encoded plan bytes are unchanged and `components` is linked only by use (P9).

#[path = "support/core_runner.rs"]
pub(crate) mod exact_runner;
use exact_kernel_style::{PropId, PropValue};
use exact_plan::{EventKind, Plan, FORMAT_DIGEST};
use exact_runner::{ControlValue, DataError, DataSource, Event, Runner, Value};
use exact_runner::{Kernel, ViewId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[path = "compiled_components/reviewed.rs"]
mod reviewed;
#[path = "compiled_components/svg_tint_and_selective.rs"]
mod svg_tint_and_selective;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn fixture_source(uses: usize) -> String {
    let variants = [
        "neutral", "info", "success", "warning", "danger", "accent", "muted",
    ];
    let mut s = String::from("component App\n  view\n    column\n");
    for i in 0..uses {
        let v = variants[i % variants.len()];
        let disabled = if i % 5 == 0 { "true" } else { "false" };
        s.push_str(&format!(
            "      Badge(variant=\"{v}\", label=\"Item\", disabled={disabled})\n"
        ));
    }
    s.push_str(
        r##"
component Badge
  props
    variant: string
    label: string
    disabled: bool
  derive bg = variant == "danger" ? "#dc2626" : variant == "warning" ? "#d97706" : variant == "success" ? "#16a34a" : variant == "info" ? "#2563eb" : variant == "accent" ? "#7c3aed" : variant == "muted" ? "#6b7280" : "#374151"
  derive fg = variant == "warning" ? "#111827" : "#ffffff"
  derive caption = disabled ? `${label} (off)` : label
  view
    row gap=6 padding="4px 8px" border-radius=6 background-color=bg
      text caption color=fg font-size=12 font-weight=600
      if disabled
        text "off" color=fg font-size=10
"##,
    );
    s
}

struct StubData;
impl DataSource for StubData {
    fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
        match source {
            "items" => Ok(Value::list(vec![
                Value::Record(vec![Value::str("a")].into()),
                Value::Record(vec![Value::str("b")].into()),
            ])),
            _ => Err(DataError::Unavailable(format!("stub:{source}"))),
        }
    }
}

/// One path's compile of a program: its plan, or its refusal's diagnostic id.
#[derive(Debug)]
enum Outcome {
    Accepted(Plan),
    Refused(&'static str),
}

/// Both paths' lowering of one checked program, each run on its own.
fn lower_both(
    checked: &contract_types::Checked<'_>,
    asset_root: Option<&Path>,
) -> Result<(Outcome, Outcome), String> {
    let analysis = contract_analyze::check(checked).map_err(|e| format!("{e:?}"))?;
    let outcome = |lowered: Result<Plan, contract_lower::LowerError>| match lowered {
        Ok(plan) => Outcome::Accepted(plan),
        Err(e) => Outcome::Refused(e.id),
    };
    Ok((
        outcome(contract_lower::lower(checked, &analysis, asset_root)),
        outcome(contract_lower::lower_inline(checked, &analysis, asset_root)),
    ))
}

/// `Err` when the front end refuses: before the paths part, so both refuse alike.
fn compile_both_path(path: &Path) -> Result<(Outcome, Outcome), String> {
    let (file, _) = contract::load_program(path).map_err(|e| format!("{e:?}"))?;
    let checked = contract_types::check(&file, contract_lower::is_module_tag)
        .map_err(|e| format!("{e:?}"))?;
    lower_both(&checked, path.parent())
}

fn compile_both_source(src: &str) -> Result<(Outcome, Outcome), String> {
    let file = contract_syntax::parse(src).map_err(|e| format!("{e:?}"))?;
    let checked = contract_types::check(&file, contract_lower::is_module_tag)
        .map_err(|e| format!("{e:?}"))?;
    lower_both(&checked, None)
}

/// Both plans of a program both paths accept.
fn accepted(src: &str) -> (Plan, Plan) {
    match compile_both_source(src).expect("front end accepts") {
        (Outcome::Accepted(a), Outcome::Accepted(b)) => (a, b),
        other => panic!("both paths must accept: {other:?}"),
    }
}

fn boot(plan: Plan) -> Result<Runner<StubData>, String> {
    Runner::boot(
        plan,
        StubData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .map_err(|e| format!("{e:?}"))
}

#[derive(Debug, PartialEq)]
struct NodeSnap {
    view: ViewId,
    kind: String,
    props: BTreeMap<String, String>,
    style: String,
    events: Vec<EventKind>,
    children: Vec<NodeSnap>,
}

fn snap_tree(runner: &Runner<StubData>) -> Vec<NodeSnap> {
    let handlers = runner.handlers();
    fn walk(
        runner: &Runner<StubData>,
        handlers: &exact_runner::SortedMap<ViewId, Vec<EventKind>>,
        view: ViewId,
    ) -> NodeSnap {
        let node = runner.kernel().node(view).expect("live view");
        let mut props = BTreeMap::new();
        for (id, val) in node.props.iter() {
            props.insert(format!("{id:?}"), format!("{val:?}"));
        }
        let mut events = handlers.get(&view).cloned().unwrap_or_default();
        events.sort_by_key(|e| *e as u8);
        let children = node
            .children()
            .iter()
            .map(|&child| walk(runner, handlers, child))
            .collect();
        NodeSnap {
            view,
            kind: format!("{:?}", node.node_type),
            props,
            style: format!("{:?}", node.style),
            events,
            children,
        }
    }
    runner
        .roots()
        .into_iter()
        .map(|r| walk(runner, &handlers, r))
        .collect()
}

fn pressable_views(runner: &Runner<StubData>) -> Vec<ViewId> {
    let handlers = runner.handlers();
    let mut out = Vec::new();
    fn walk(
        runner: &Runner<StubData>,
        handlers: &exact_runner::SortedMap<ViewId, Vec<EventKind>>,
        view: ViewId,
        out: &mut Vec<ViewId>,
    ) {
        if handlers
            .get(&view)
            .is_some_and(|ev| ev.contains(&EventKind::Press))
        {
            out.push(view);
        }
        if let Some(node) = runner.kernel().node(view) {
            for child in node.children() {
                walk(runner, handlers, child, out);
            }
        }
    }
    for root in runner.roots() {
        walk(runner, &handlers, root, &mut out);
    }
    out
}

fn find_by_test_id(runner: &Runner<StubData>, target: &str) -> Option<ViewId> {
    fn walk(runner: &Runner<StubData>, view: ViewId, target: &str) -> Option<ViewId> {
        let node = runner.kernel().node(view)?;
        if let Some(PropValue::Str(s)) = node.props.get(PropId::TestId) {
            if s.as_str() == target {
                return Some(view);
            }
        }
        for child in node.children() {
            if let Some(hit) = walk(runner, child, target) {
                return Some(hit);
            }
        }
        None
    }
    runner
        .roots()
        .into_iter()
        .find_map(|r| walk(runner, r, target))
}

/// Both runners publish the same tree and commands, or `at` names the difference.
fn same(a: &mut Runner<StubData>, b: &mut Runner<StubData>, at: &str) -> Result<(), String> {
    let (sa, sb) = (snap_tree(a), snap_tree(b));
    if sa != sb {
        return Err(format!(
            "{at}: tree mismatch\ncompiled: {sa:#?}\ninline: {sb:#?}"
        ));
    }
    if a.take_commands() != b.take_commands() {
        return Err(format!("{at}: commands mismatch"));
    }
    Ok(())
}

/// Boot both plans: `None` when both refuse alike.
fn boot_pair(
    at: &str,
    compiled: Plan,
    inline: Plan,
) -> Result<Option<(Runner<StubData>, Runner<StubData>)>, String> {
    match (boot(compiled), boot(inline)) {
        (Ok(mut a), Ok(mut b)) => same(&mut a, &mut b, at).map(|()| Some((a, b))),
        (Err(ea), Err(eb)) if ea == eb => Ok(None),
        (ra, rb) => Err(format!(
            "{at}: boot outcome mismatch: compiled={:?} inline={:?}",
            ra.err(),
            rb.err()
        )),
    }
}

/// A step that sets up the host or observes it: the driver runs both plans in one default
/// host, and compares what they publish after every step instead.
fn passive(step: &contract_syntax::Step) -> bool {
    let kind = step.kind();
    kind.starts_with("Expect")
        || matches!(
            kind,
            "Screenshot"
                | "Size"
                | "Epoch"
                | "TimeZone"
                | "At"
                | "Locale"
                | "Prefer"
                | "Seed"
                | "Fresh"
                | "BeforeData"
                | "Perf"
        )
}

fn view_of(
    a: &Runner<StubData>,
    b: &Runner<StubData>,
    id: &str,
    at: &str,
) -> Result<ViewId, String> {
    match (find_by_test_id(a, id), find_by_test_id(b, id)) {
        (Some(va), Some(vb)) if va == vb => Ok(va),
        (va, vb) => Err(format!("{at}: `{id}` is {va:?} compiled, {vb:?} inline")),
    }
}

/// Replay one authored test on both plans, comparing after every step; every step that
/// acts is replayed or refused by name. Returns the steps replayed.
fn replay(
    label: &str,
    test: &contract_syntax::TestDecl,
    compiled: &Plan,
    inline: &Plan,
) -> Result<usize, String> {
    use contract_syntax::{Step, TapForm};
    let at = format!("{label} `{}` boot", test.name);
    let Some((mut a, mut b)) = boot_pair(&at, compiled.clone(), inline.clone())? else {
        return Ok(0);
    };
    let mut replayed = 0;
    for (i, step) in test.steps.iter().enumerate() {
        let at = format!("{label} `{}` step {i} ({})", test.name, step.kind());
        match step {
            _ if passive(step) => continue,
            Step::Tap {
                target,
                form: TapForm::Press,
                modifiers,
                ..
            } if modifiers.is_empty() => {
                let view = view_of(&a, &b, target, &at)?;
                let (ra, rb) = (
                    a.dispatch(view, Event::Press),
                    b.dispatch(view, Event::Press),
                );
                if ra.is_ok() != rb.is_ok() {
                    return Err(format!("{at}: press ok {} != {}", ra.is_ok(), rb.is_ok()));
                }
            }
            Step::Type {
                target,
                text,
                append: false,
                ..
            } => {
                let view = view_of(&a, &b, target, &at)?;
                let events = a.handlers().get(&view).cloned().unwrap_or_default();
                for kind in [EventKind::Input, EventKind::Change] {
                    if !events.contains(&kind) {
                        continue;
                    }
                    let value = || ControlValue::Text(text.clone());
                    let event = |v| {
                        if kind == EventKind::Input {
                            Event::Input(v)
                        } else {
                            Event::Change(v)
                        }
                    };
                    let (ra, rb) = (
                        a.dispatch(view, event(value())),
                        b.dispatch(view, event(value())),
                    );
                    if ra.is_ok() != rb.is_ok() {
                        return Err(format!("{at}: typing ok {} != {}", ra.is_ok(), rb.is_ok()));
                    }
                }
            }
            Step::Reload { .. } => {
                let (ca, cb) = (a.carry(), b.carry());
                let reboot = |plan: &Plan, carried| {
                    Runner::boot_carrying(
                        plan.clone(),
                        StubData,
                        Kernel::with_monospace(),
                        carried,
                        Default::default(),
                        "/",
                    )
                    .map_err(|e| format!("{at}: reload: {e:?}"))
                };
                (a, b) = (reboot(compiled, &ca)?, reboot(inline, &cb)?);
            }
            _ => return Err(format!("{at}: the parity driver cannot replay this step")),
        }
        replayed += 1;
        same(&mut a, &mut b, &at)?;
    }
    Ok(replayed)
}

/// Press up to eight pressable views in tree order on both plans.
fn explore(label: &str, compiled: Plan, inline: Plan) -> Result<usize, String> {
    let Some((mut a, mut b)) = boot_pair(&format!("{label} boot"), compiled, inline)? else {
        return Ok(0);
    };
    for step in 0..8 {
        let at = format!("{label} step {step}");
        let (pa, pb) = (pressable_views(&a), pressable_views(&b));
        if pa != pb {
            return Err(format!("{at}: pressable views {pa:?} != {pb:?}"));
        }
        let Some(&view) = pa.get(step % pa.len().max(1)) else {
            return Ok(step);
        };
        let (ra, rb) = (
            a.dispatch(view, Event::Press),
            b.dispatch(view, Event::Press),
        );
        if ra.is_ok() != rb.is_ok() {
            return Err(format!(
                "{at} (view {view}): ok {} != {}",
                ra.is_ok(),
                rb.is_ok()
            ));
        }
        same(&mut a, &mut b, &at)?;
    }
    Ok(8)
}

/// The parity check for one program: one-sided outcomes fail; a compile with no component
/// tables must be the inline plan byte for byte; one with them replays every authored test
/// (or, with none, presses through the tree). Returns the steps replayed.
fn compare(
    label: &str,
    outcomes: (Outcome, Outcome),
    tests: &[contract_syntax::TestDecl],
) -> Result<usize, String> {
    let (compiled, inline) = match outcomes {
        (Outcome::Accepted(a), Outcome::Accepted(b)) => (a, b),
        (Outcome::Refused(a), Outcome::Refused(b)) if a == b => return Ok(0),
        (a, b) => {
            let said = |o: &Outcome| match o {
                Outcome::Accepted(_) => "accepted".to_string(),
                Outcome::Refused(id) => format!("refused `{id}`"),
            };
            return Err(format!(
                "{label}: one-sided outcome: compiled {}, inline {}",
                said(&a),
                said(&b)
            ));
        }
    };
    if compiled.component_defs.is_empty() {
        return match compiled.encode() == inline.encode() {
            true => Ok(0),
            false => Err(format!(
                "{label}: no component tables, yet not the inline plan"
            )),
        };
    }
    let bytes = compiled.encode();
    let decoded =
        Plan::decode(&bytes).map_err(|e| format!("{label}: wire decode failed: {e:?}"))?;
    if decoded.encode() != bytes {
        return Err(format!("{label}: wire round-trip not canonical"));
    }
    if tests.is_empty() {
        return explore(label, decoded, inline);
    }
    let mut replayed = 0;
    for test in tests {
        replayed += replay(label, test, &decoded, &inline)?;
    }
    Ok(replayed)
}

/// The authored tests of a program file: its own, then its `.test.contract` sibling's.
fn authored_tests(path: &Path) -> Vec<contract_syntax::TestDecl> {
    let parse = |p: &Path| {
        let text = std::fs::read_to_string(p).ok()?;
        contract_syntax::parse(&text).ok().map(|f| f.tests)
    };
    let mut tests = parse(path).unwrap_or_default();
    tests.extend(parse(&path.with_extension("test.contract")).unwrap_or_default());
    tests
}

fn collect_contract_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_contract_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "contract")
            && !p.to_string_lossy().ends_with(".test.contract")
        {
            out.push(p);
        }
    }
}

fn has_components(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let comps = text.lines().filter(|l| l.starts_with("component ")).count();
    let imports = text.lines().any(|l| l.starts_with("use "));
    comps > 1 || imports
}

const ARG_BYTES: usize = 8;
const USE_BYTES: usize = 24;

fn table_bytes(p: &Plan) -> Vec<(&'static str, usize)> {
    let mut rows = vec![
        ("strings", p.strings.iter().map(|s| 4 + s.len()).sum()),
        ("code", p.code.len()),
        ("data", p.data.len()),
        ("nodes", p.nodes.len() * 32),
        ("bindings", p.bindings.len() * 12),
        ("regions", p.regions.len() * 37),
        ("arms", p.arms.len() * 4),
        ("slots", p.slots.len() * 22),
        ("derives", p.derives.len() * 21),
        ("actions", p.actions.len() * 28),
        ("handlers", p.handlers.len() * 13),
        ("writes", p.writes.len() * 4),
        ("args", p.args.len() * ARG_BYTES),
        ("component_defs", p.component_defs.len() * 16),
        ("component_uses", p.component_uses.len() * USE_BYTES),
    ];
    rows.retain(|(_, b)| *b > 0);
    rows
}

#[test]
fn growth_400_uses_stays_under_64_bytes_per_use() {
    let p50 = contract::compile(&fixture_source(50)).expect("compile 50");
    let p400 = contract::compile(&fixture_source(400)).expect("compile 400");
    assert!(
        !p400.component_defs.is_empty(),
        "fixture must use component_defs"
    );
    let b50 = p50.encode().len();
    let b400 = p400.encode().len();
    let delta = b400.saturating_sub(b50);
    let per_use = delta as f64 / 350.0;
    eprintln!(
        "growth fixture (compiled): 50 uses = {b50} B, 400 uses = {b400} B, delta = {delta} B ({per_use:.2} B/use)"
    );
    eprintln!("  compiled 50 tables:  {:?}", table_bytes(&p50));
    eprintln!("  compiled 400 tables: {:?}", table_bytes(&p400));
    assert!(
        delta <= 350 * 64,
        "400-use growth exceeded 64 B/use: {b50} -> {b400} ({per_use:.2} B/use)"
    );
}

#[test]
fn seeded_inline_duplication_fails_growth_check() {
    // W1 seed: compiling the same fixture with inline expansion duplicates every use.
    let (_, i50) = accepted(&fixture_source(50));
    let (_, i400) = accepted(&fixture_source(400));
    assert!(i400.component_defs.is_empty());
    let b50 = i50.encode().len();
    let b400 = i400.encode().len();
    let delta = b400.saturating_sub(b50);
    eprintln!(
        "minute-25 inline baseline: 50 uses = {b50} B, 400 uses = {b400} B, delta = {delta} B ({:.2} B/use)",
        delta as f64 / 350.0
    );
    eprintln!("  inline 50 tables:  {:?}", table_bytes(&i50));
    eprintln!("  inline 400 tables: {:?}", table_bytes(&i400));
    assert!(
        delta > 350 * 64,
        "seeded inline duplication must fail the 64 B/use check (delta={delta})"
    );
}

#[test]
fn component_def_matches_inline_expansion() {
    let root = repo_root();
    let mut files = Vec::new();
    for dir in ["apps", "contract/corpus", "semantics/corpus/components"] {
        collect_contract_files(&root.join(dir), &mut files);
    }
    files.sort();
    let (mut accepted, mut refused, mut front, mut replayed) = (0usize, 0usize, 0usize, 0usize);
    let mut compiled_once = Vec::new();
    let mut failures = Vec::new();
    for path in files.iter().filter(|p| has_components(p)) {
        let rel = path.strip_prefix(&root).unwrap().display().to_string();
        let started = std::time::Instant::now();
        // The front end runs once for both paths: its refusal is both paths'.
        let Ok(outcomes) = compile_both_path(path) else {
            front += 1;
            continue;
        };
        match &outcomes {
            (Outcome::Accepted(c), _) if !c.component_defs.is_empty() => {
                compiled_once.push(rel.clone());
                accepted += 1;
            }
            (Outcome::Accepted(_), _) => accepted += 1,
            (Outcome::Refused(_), _) => refused += 1,
        }
        match compare(&rel, outcomes, &authored_tests(path)) {
            Ok(steps) => replayed += steps,
            Err(err) => failures.push(err),
        }
        eprintln!("  {rel}: {:.2?}", started.elapsed());
    }
    for (name, src) in reviewed::PROGRAMS {
        let outcomes =
            compile_both_source(src).unwrap_or_else(|e| panic!("{name}: front end: {e}"));
        if matches!(&outcomes.0, Outcome::Accepted(c) if !c.component_defs.is_empty()) {
            compiled_once.push(name.to_string());
        }
        let tests = contract_syntax::parse(src)
            .map(|f| f.tests)
            .unwrap_or_default();
        match compare(name, outcomes, &tests) {
            Ok(steps) => replayed += steps,
            Err(err) => failures.push(err),
        }
    }
    eprintln!(
        "component_def_matches_inline_expansion: {accepted} accepted ({} using component_defs: {compiled_once:?}), {refused} refused by lowering, {front} refused by the front end, {} reviewed programs, {replayed} authored steps replayed, {} failures",
        compiled_once.len(),
        reviewed::PROGRAMS.len(),
        failures.len()
    );
    assert!(
        accepted >= 20,
        "expected at least 20 accepted component-bearing files, got {accepted}"
    );
    assert!(
        compiled_once.len() >= 3 && replayed >= 6,
        "expected at least 3 inputs using component_defs and 6 replayed steps, got {compiled_once:?} and {replayed}"
    );
    // Typing in the root still reaches two compiled uses.
    assert!(
        compiled_once
            .iter()
            .any(|f| f == "display-uses-follow-typing"),
        "{compiled_once:?}"
    );
    if !failures.is_empty() {
        panic!("oracle mismatches:\n{}", failures.join("\n---\n"));
    }
}

#[test]
fn seeded_one_sided_refusal_fails_oracle_parity() {
    // W1 seed, in tree: what `scroll` in a compiled body gave before eligibility left it
    // out (a refusal the inline path does not make, LLP 1191 S4a). The check refuses it.
    let src = reviewed::PROGRAMS
        .iter()
        .find(|(n, _)| *n == "scroll-root-under-row")
        .unwrap()
        .1;
    let (_, inline) = accepted(src);
    let seeded = (
        Outcome::Refused("lower-scroll-unbounded"),
        Outcome::Accepted(inline),
    );
    let err = compare("seeded-scroll", seeded, &[]).expect_err("a one-sided refusal must fail");
    assert!(err.contains("one-sided outcome"), "{err}");
    // And the other side: a compiled acceptance the inline path refuses.
    let (compiled, _) = accepted(src);
    let seeded = (
        Outcome::Accepted(compiled),
        Outcome::Refused("lower-menu-remove"),
    );
    assert!(compare("seeded-menu", seeded, &[])
        .unwrap_err()
        .contains("one-sided outcome"));
}

#[test]
fn seeded_frame_offset_mutation_fails_oracle_parity() {
    // W1 seed: swap the first two value-prop args on a compiled component_uses row
    // so prop 0 reads prop 1's caller expression; parity against inline expansion must fail.
    let src = r#"component App
  view
    column
      Pair(a="alpha", b="beta")
      Pair(a="gamma", b="delta")

component Pair
  props
    a: string
    b: string
  view
    row
      text a
      text b
"#;
    let (mut compiled, inline) = accepted(src);
    assert_eq!(compiled.component_defs.len(), 1);
    assert_eq!(compiled.component_uses.len(), 2);
    let both = |c: &Plan, i: &Plan| (Outcome::Accepted(c.clone()), Outcome::Accepted(i.clone()));
    compare("unseeded", both(&compiled, &inline), &[]).expect("unseeded matches");
    let range = compiled.component_uses[0].args;
    assert_eq!(range.len, 2);
    compiled
        .args
        .swap(range.start as usize, range.start as usize + 1);
    let err = compare("seeded-frame-offset", both(&compiled, &inline), &[])
        .expect_err("seeded frame-offset mutation must fail oracle parity");
    assert!(err.contains("mismatch"), "{err}");
}

#[test]
fn child_requests_expand_inline_and_a_child_task_keeps_its_refusal() {
    let cases = [
        (
            "resource",
            "component App\n  view\n    column\n      Child()\n      Child()\ncomponent Child\n  resource r = fetch(\"https://example.com\") as shape string\n  view\n    text \"x\"\n",
        ),
        (
            "mutation",
            "component App\n  view\n    column\n      Child()\n      Child()\ncomponent Child\n  mutation m as shape string\n  view\n    text \"x\"\n",
        ),
        (
            "task",
            "component App\n  view\n    column\n      Child()\n      Child()\ncomponent Child\n  action tick\n    log(\"x\")\n  task t mount\n    every(1000, tick)\n  view\n    text \"x\"\n",
        ),
    ];
    // A child's own requests lift a row per use, so it expands inline; a
    // child's task stays refused (LLP 1172.013 E9).
    for (kind, src) in cases {
        if kind == "task" {
            let err = contract::compile(src).expect_err(kind);
            assert_eq!(err.id, "type-child-resource", "{kind}: {err}");
        } else {
            let plan = contract::compile(src).unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert!(plan.component_defs.is_empty(), "{kind} compiled once");
        }
    }
}

#[test]
fn hello_plan_bytes_are_unchanged_and_components_link_is_optional() {
    let root = repo_root();
    let (Outcome::Accepted(compiled), Outcome::Accepted(inline)) =
        compile_both_path(&root.join("apps/hello/app.contract")).expect("compile hello")
    else {
        panic!("hello compiles on both paths");
    };
    let c_bytes = compiled.encode();
    let i_bytes = inline.encode();
    assert_eq!(
        c_bytes, i_bytes,
        "hello encoded plan bytes must be identical"
    );
    assert_eq!(
        contract::compile_path(&root.join("apps/hello/app.contract"))
            .expect("compile_path hello")
            .encode()
            .len(),
        257,
        "hello compile_path Format-7 baseline bytes"
    );
    assert_eq!(&c_bytes[8..16], &FORMAT_DIGEST.to_le_bytes());
    assert!(compiled.component_defs.is_empty());
    let mut no_comp = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
    no_comp.property_mask &= !(exact_core_plan::DECODE_COMPONENTS | exact_core_plan::COMPONENTS);
    assert!(no_comp.admit(&compiled).unwrap().missing.is_empty());

    // A component-bearing plan requires the components link and is refused without it.
    let comp_plan = contract::compile(&fixture_source(2)).expect("compile Badge");
    assert!(!comp_plan.component_defs.is_empty());
    assert!(!no_comp.admit(&comp_plan).unwrap().missing.is_empty());

    // W1 Slice-B seed (`LLP 1243.002` §1 & D1, `LLP 1248` D4): a plan carrying
    // `component_def_frames` round-trips through Format-7 `Plan::decode`, fails closed
    // under `BASE_MASK`, and is validated for DAG acyclicity and slot/action ownership.
    let mut framed = comp_plan.clone();
    framed
        .component_def_frames
        .push(exact_plan::ComponentDefFramesRow {
            def: exact_plan::ComponentDefsId(0),
            slots: exact_plan::SlotsRange { start: 0, len: 0 },
            action_props: exact_plan::ActionsRange { start: 0, len: 0 },
        });
    assert!(framed.uses_frames_format());
    let framed_bytes = framed.encode();
    assert_eq!(&framed_bytes[8..16], &FORMAT_DIGEST.to_le_bytes());
    assert!(
        Plan::decode_admitted::<{ exact_plan::table_id::BASE_MASK }>(&framed_bytes).is_err(),
        "BASE_MASK decoder must refuse component_def_frames fail-closed"
    );
    let framed_decoded = Plan::decode(&framed_bytes).expect("Format-7 framed plan decodes");
    assert_eq!(framed_decoded.encode(), framed_bytes);
    // Cyclic component_uses wire data must be refused by Plan::validate (`LLP 1243.002` D1/D5).
    let mut cyclic = framed_decoded.clone();
    let def0_arm = cyclic.component_defs[0].arm;
    cyclic.component_uses[0].parent = None;
    cyclic.component_uses[0].arm = Some(def0_arm);
    assert!(
        cyclic.validate().is_err(),
        "cyclic component_uses under Format-7 must be refused by Plan::validate"
    );
}

#[test]
fn w10_linear_growth_and_top_in_tree_apps() {
    // Encoded fixture excluding the component_uses and args rows.
    const FIXED_BYTES: usize = 1611;

    // Equal (variant, label, disabled) triples share three argument rows (LLP 1248 D4).
    // Ten uses cover eight triples. By 50, all seven variants occur in both states.
    let mut previous = (0, 0, FIXED_BYTES);
    for (n, triples) in [(10, 8), (50, 14), (200, 14), (400, 14)] {
        let src = fixture_source(n);
        let (compiled, inline) = accepted(&src);
        let c_len = compiled.encode().len();
        let i_len = inline.encode().len();
        let (prev_n, prev_triples, prev_bytes) = previous;
        let limit =
            prev_bytes + (n - prev_n) * USE_BYTES + (triples - prev_triples) * 3 * ARG_BYTES;
        assert!(
            c_len <= limit,
            "W10 growth {prev_n}->{n}: {prev_bytes} -> {c_len} B exceeds {limit} B"
        );
        assert_eq!(compiled.component_defs.len(), 1);
        assert_eq!(compiled.component_uses.len(), n);
        assert_eq!(compiled.args.len(), triples * 3);
        eprintln!(
            "W10 n={n}: compiled={c_len} B (limit={limit} B, triples={triples}), inline={i_len} B"
        );
        previous = (n, triples, c_len);
    }
    let root = repo_root();
    let mut apps = Vec::new();
    for entry in std::fs::read_dir(root.join("apps")).unwrap() {
        let dir = entry.unwrap().path();
        let app = dir.join("app.contract");
        if !app.is_file() {
            continue;
        }
        let Ok(compiled) = contract::compile_path(&app) else {
            continue;
        };
        let Ok((inline, _)) = contract::compile_path_mapped_inline(&app, false) else {
            continue;
        };
        let total_uses = count_uses_in_tree(&app);
        apps.push((
            total_uses,
            dir.file_name().unwrap().to_string_lossy().into_owned(),
            inline.encode().len(),
            compiled.encode().len(),
            compiled.component_defs.len(),
            compiled.component_uses.len(),
        ));
    }
    apps.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (uses, name, i_b, c_b, defs, c_uses) in apps.iter().take(6) {
        eprintln!(
            "in-tree app {name}: authored_uses={uses}, inline={i_b} B, compiled={c_b} B (delta={} B, defs={defs}, compiled_uses={c_uses})",
            *c_b as isize - *i_b as isize
        );
    }
}

fn count_uses_in_tree(entry: &Path) -> usize {
    fn walk(dir: &Path, total: &mut usize) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir()
                && p.file_name()
                    .is_some_and(|n| n != "target" && n != "node_modules")
            {
                walk(&p, total);
            } else if p.extension().and_then(|s| s.to_str()) == Some("contract") {
                if let Ok(src) = std::fs::read_to_string(&p) {
                    if let Ok(file) = contract_syntax::parse(&src) {
                        for c in &file.components {
                            for n in contract_syntax::Node::walk(&c.view) {
                                if matches!(n, contract_syntax::Node::Use { .. }) {
                                    *total += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut total = 0;
    walk(entry.parent().unwrap(), &mut total);
    total
}

#[test]
fn turn_refusal_while_mounting_compiled_component_rolls_back_cleanly() {
    // The two compiled uses mount first; the inline sibling's state then refuses the turn.
    let src = r#"component App
  state show = false
  state d = 1
  action mount_ok
    d = 2
    show = true
  action mount_trap
    d = 0
    show = true
  view
    column
      button "ok" testId="ok" press=mount_ok
      button "trap" testId="trap" press=mount_trap
      if show
        column
          Child(label="a")
          Child(label="b")
          Trap(divisor=d)

component Child
  props
    label: string
  view
    text label

component Trap
  props
    divisor: number
  state n: number = 10 / divisor
  view
    text `${n}`
"#;
    let (compiled, inline) = accepted(src);
    assert_eq!(compiled.component_defs.len(), 1);
    assert_eq!(compiled.component_uses.len(), 2);
    let mut r_c = boot(compiled.redecode().unwrap()).unwrap();
    let mut r_i = boot(inline.redecode().unwrap()).unwrap();
    let before_c = snap_tree(&r_c);
    let before_i = snap_tree(&r_i);
    assert_eq!(before_c, before_i);
    let tap = |r: &mut Runner<StubData>, id: &str| {
        let view = find_by_test_id(r, id).unwrap();
        r.dispatch(view, Event::Press)
    };
    let (trap_c, trap_i) = (tap(&mut r_c, "trap"), tap(&mut r_i, "trap"));
    assert!(trap_c.is_err() && trap_i.is_err(), "{trap_c:?} {trap_i:?}");
    assert_eq!(
        snap_tree(&r_c),
        before_c,
        "compiled rollback preserved tree"
    );
    assert_eq!(snap_tree(&r_i), before_i, "inline rollback preserved tree");
    tap(&mut r_c, "ok").expect("compiled mount after refusal");
    tap(&mut r_i, "ok").expect("inline mount after refusal");
    assert_eq!(snap_tree(&r_c), snap_tree(&r_i));
}
