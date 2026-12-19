//! Every expression operation and standard function against the runner. The
//! cases come from the table (`expr.rs`): each lowered row has fixture
//! expressions over the rows of `apps/web-fixture/expr/rows.json`, whose
//! operands carry the edges the runner defines (empty lists and strings,
//! negative zero, negative and fractional indices, text that does not parse,
//! astral characters, results that are not finite). The fixture is generated
//! here and checked in as `apps/web-fixture/expr/app.contract`. Day labels use
//! the same rows on a separate page so their bytes are measured independently.
//! Bun and Chrome run the published scripts and compare the displayed texts
//! with the hostless engine's. `web/tests/expr-browser.test.mjs` records the
//! original page's hash and texts in `web/tests/expr-chrome.json`.

use super::expr::{function, opcode, Disposition};
use exact_engine_api::{
    Answered, Engine, Measurement, Metrics, Question, Reply, StyledPlatform, Viewport,
};
use exact_kernel_style::PropId;
use exact_plan::{BindingKind, Opcode, Stdlib};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[path = "expr_day_tests.rs"]
pub(crate) mod days;

#[test]
fn an_unclosed_condition_cannot_release_a_refresh() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, ResourcesId};

    let source = include_str!("../../apps/web-fixture/requests/resource.contract")
        .replace("  view:", "  action again:\n    retry answer\n  view:");
    let mut builder = PlanBuilder::from_plan(contract::compile(&source).unwrap());
    let mut body = Asm::new();
    let done = body.label();
    let resource = ResourcesId(0);
    body.failed_resource(resource)
        .jump_if_false(done)
        .refresh(resource)
        .place(done);
    let code = builder.code(body);
    let mut plan = builder.finish().unwrap();
    plan.actions[0].body = code;
    assert_eq!(
        super::expr::expr(&crate::plan::Plan::new(&plan), code).unwrap_err(),
        "unclosed resource branch"
    );
}

#[test]
fn lexical_concat_checks_at_most_one_pass_over_the_operands() {
    use super::expr::{Helper, Helpers};
    let helper = Helpers::default()
        .with(Helper::CheckedConcat)
        .definitions(false, false)
        .unwrap();
    let script = r#"
const check = (validate, size) => {
    const item = 'é'.repeat(size);
    const original = String.prototype.codePointAt;
    let visits = 0;
    const start = performance.now();
    String.prototype.codePointAt = function(...args) {
        visits++;
        return original.apply(this, args);
    };
    try {
        if (validate(item, item, 4 * size) !== item + item) throw Error('a value at the limit was changed');
    } finally {
        String.prototype.codePointAt = original;
    }
    console.log(`concat size=${size} visits=${visits} elapsed_ms=${performance.now() - start}`);
    if (visits > 2 * size) throw Error(`concat work ${visits} exceeds ${2 * size}`);
    if (visits === 0) throw Error('the UTF-8 path was not exercised');
};
for (const size of [32, 256]) check($concat, size);
let refusal;
try {
    check((...args) => { $concat(...args); return $concat(...args); }, 256);
} catch (error) {
    refusal = error.message;
}
if (refusal !== 'concat work 1024 exceeds 512') throw Error(`wrong seed verdict: ${refusal}`);
console.log(`seed refused: ${refusal}`);
if ($concat('🙂', 'é', 6) !== '🙂é') throw Error('UTF-8 boundary');
let overflow;
try { $concat('🙂', 'é', 5); } catch (error) { overflow = error.message; }
if (overflow !== 'StringTooLong') throw Error(`wrong overflow verdict: ${overflow}`);
"#;
    let status = std::process::Command::new("bun")
        .args(["-e", &format!("{helper}{script}")])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn interpolated_lengths_check_each_reachable_string_once() {
    fn examined(parts: usize, shared: bool, equal: bool) -> Vec<String> {
        use std::fmt::Write;
        let mut source = "component Lengths\n  state flag = false\n".to_owned();
        let mut action = "  action toggle\n    flag = !flag\n".to_owned();
        let mut text = "calc(10px".to_owned();
        for i in 0..parts {
            let flag = if shared {
                "flag".into()
            } else {
                let flag = format!("flag{i}");
                writeln!(source, "  state {flag} = false").unwrap();
                writeln!(action, "    {flag} = !{flag}").unwrap();
                flag
            };
            let no = if equal { 1 } else { 0 };
            writeln!(
                source,
                "  derive part{i} = {flag} ? \" + 1px\" : \" + {no}px\""
            )
            .unwrap();
            write!(text, "${{part{i}}}").unwrap();
        }
        writeln!(
            source,
            "{action}  view\n    column\n      box width=`{text})`\n      button press=toggle\n        text \"Toggle\""
        )
        .unwrap();
        let compiled = contract::compile(&source).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        let code = plan
            .bindings
            .iter()
            .find(|b| {
                b.kind == BindingKind::Style && b.id == exact_kernel_style::StyleId::Width as u16
            })
            .unwrap()
            .expr;
        let mut scope = super::expr::Scope::default();
        scope.string_choices = true;
        let mut values = Vec::new();
        super::expr::finite(&plan, code, &scope, &mut |value| {
            let text = value.as_str().unwrap();
            values.push(text.to_owned());
            Ok(super::resource::quote(text))
        })
        .unwrap();
        values
    }

    let within = |values: &[String], alternatives| {
        assert_eq!(values.len(), alternatives, "length alternatives examined");
        assert_eq!(
            values
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            alternatives
        );
    };
    for parts in [1, 8] {
        let started = std::time::Instant::now();
        let shared = examined(parts, true, false);
        let elapsed = started.elapsed();
        within(&shared, 2);
        within(&examined(parts, true, true), 1);
        eprintln!(
            "INTERPOLATION shared parts={parts} examined={} elapsed_us={}",
            shared.len(),
            elapsed.as_micros()
        );
    }
    let started = std::time::Instant::now();
    let separate = examined(8, false, false);
    let elapsed = started.elapsed();
    assert_eq!(separate.len(), 256);
    assert!(std::panic::catch_unwind(|| within(&separate, 2)).is_err());
    eprintln!(
        "INTERPOLATION seed examined={} bound=2 elapsed_us={}",
        separate.len(),
        elapsed.as_micros()
    );
}

#[test]
fn interpolated_lengths_work_with_derive_cache_enabled() {
    // LLP 1243.001 D2: `Opcode::Concat` under `string_choices` must unfold
    // lazy derives so `calc(10px${part0})` keeps working when `derive_cache` is on.
    let source = "\
component Lengths
  state flag = false
  derive part0 = flag ? \" + 1px\" : \" + 0px\"
  derive part1 = flag ? \" + 2px\" : \" + 0px\"
  action toggle
    flag = !flag
  view
    column
      box width=`calc(10px${part0}${part1})`
      button press=toggle
        text \"Toggle\"
";
    let compiled = contract::compile(source).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let code = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Style && b.id == exact_kernel_style::StyleId::Width as u16)
        .unwrap()
        .expr;
    let mut scope = super::expr::Scope::default();
    scope.string_choices = true;
    let mut values = Vec::new();
    let (js, _) = super::expr::finite(&plan, code, &scope, &mut |value| {
        let text = value.as_str().unwrap();
        values.push(text.to_owned());
        Ok(super::resource::quote(text))
    })
    .unwrap();
    assert_eq!(
        values.len(),
        2,
        "expected 2 reachable width alternatives, got {values:?}"
    );
    assert!(js.contains("calc(10px + 1px + 2px)"), "{js}");
    assert!(js.contains("calc(10px + 0px + 0px)"), "{js}");
}

#[test]
fn finite_condition_derives_stay_compact_and_refuse_eager_inlining_seed() {
    // LLP 1243.001 D2 W1: mirrors `apps/shop/product.contract:102-113` where a deep
    // derive DAG feeds a branch condition of a finite style attribute.
    let mut source =
        String::from("component ShopStyle\n  state sel = \"a\"\n  state flag = true\n");
    source.push_str("  derive d0 = flag ? sel + \"x\" : sel + \"y\"\n");
    for i in 1..=6 {
        source.push_str(&format!(
            "  derive d{i} = (d{p} == \"ax\" ? d{p} : d{p} + \"z\")\n",
            p = i - 1
        ));
    }
    source.push_str(
        "  action flip\n    flag = !flag\n  view\n    column\n      let active = d6 == \"ax\"\n      box background-color=active ? \"#111111\" : \"#ffffff\"\n      button press=flip\n        text \"Flip\"\n",
    );
    let compiled = contract::compile(&source).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let code = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == BindingKind::Style
                && b.id == exact_kernel_style::StyleId::BackgroundColor as u16
        })
        .unwrap()
        .expr;
    let scope = super::expr::Scope::default();
    let (clean_js, _) = super::expr::finite(&plan, code, &scope, &mut |v| {
        Ok(super::resource::quote(v.as_str().unwrap()))
    })
    .unwrap();
    assert!(
        clean_js.len() < 512,
        "lazy condition derive must stay compact (< 512 B), got {} B: {clean_js}",
        clean_js.len()
    );
    assert!(
        clean_js.contains("d7(") || clean_js.contains("d6("),
        "expected cached derive call in condition JS: {clean_js}"
    );
    // W1 seed: restoring eager inlining blows past the 4,096 B cap.
    plan.facts.inline_finite_conditions_seed.set(true);
    let (seeded_js, _) = super::expr::finite(&plan, code, &scope, &mut |v| {
        Ok(super::resource::quote(v.as_str().unwrap()))
    })
    .unwrap();
    assert!(
        seeded_js.len() >= 4096,
        "seeded eager-inlining mutant must explode past 4,096 B, got {} B",
        seeded_js.len()
    );
}

#[test]
fn id_text_constant_keeps_eager_derive_unfolding() {
    // LLP 1243.001 D2 W1: `expr::id_text()` must NOT set `lazy_conditions`, so a
    // derive-backed literal `id` still proves `IdText::Constant`.
    let source = "\
component App
  derive modalId = \"cart-alert\"
  view
    dialog id=modalId
      text \"Alert\"
";
    let compiled = contract::compile(source).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let code = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Prop && b.id == exact_kernel_style::PropId::Id as u16)
        .unwrap()
        .expr;
    let scope = super::expr::Scope::default();
    assert!(
        matches!(
            super::expr::id_text(&plan, code, &scope),
            Some(crate::projection::props::idref::IdText::Constant(ref s)) if s == "cart-alert"
        ),
        "derive-backed modal id must prove IdText::Constant"
    );
}

/// The row a case exercises.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Of {
    Op(Opcode),
    Fn(Stdlib),
}
use Of::{Fn as F, Op as O};

impl Of {
    pub fn name(self) -> String {
        match self {
            O(op) => format!("{op:?}"),
            F(f) => f.name().to_string(),
        }
    }
    fn disposition(self) -> Disposition {
        match self {
            O(op) => opcode(op),
            F(f) => function(f),
        }
    }
}

/// How a case's value is presented as text, in Contract.
#[derive(Clone, Copy)]
enum Ty {
    /// A number or bool, through `toString()`.
    N,
    /// A string, as it is.
    S,
    /// An option of a number.
    On,
    /// An option of a string.
    #[expect(dead_code)]
    Os,
    /// An option of a tag, by its name.
    Ot,
    /// A list of numbers or strings, joined.
    L,
    /// A list of tags, by their names.
    Lt,
    /// A list of lists of numbers.
    #[expect(dead_code)]
    Ll,
}

impl Ty {
    fn present(self, e: &str) -> String {
        match self {
            Ty::N => format!("({e}).toString()"),
            Ty::S => e.to_string(),
            Ty::On => {
                format!("(match {e} {{ case some(x) => x.toString(), case none => \"none\" }})")
            }
            Ty::Os => format!("(match {e} {{ case some(x) => x, case none => \"none\" }})"),
            Ty::Ot => format!("(match {e} {{ case some(x) => x.name, case none => \"none\" }})"),
            Ty::L => format!("({e}).join(\"|\")"),
            Ty::Lt => format!("({e}).map(x => x.name).join(\"|\")"),
            Ty::Ll => format!("({e}).map(x => x.join(\"+\")).join(\"|\")"),
        }
    }
}

/// Every case, over a row `r` of the fixture's list. A row can appear in
/// several cases; each case is evaluated on every data row.
#[rustfmt::skip]
const CASES: &[(Of, Ty, &str)] = &[
    (O(Opcode::Number), Ty::N, "1.5"),
    (O(Opcode::Number), Ty::N, "-0"),
    (O(Opcode::Bool), Ty::N, "true"),
    (O(Opcode::Str), Ty::S, "\"a\\\"b</script>\""),
    (O(Opcode::Some), Ty::On, "(r.n > 0 ? some(r.n) : none)"),
    (O(Opcode::LoadSlot), Ty::N, "k + r.m"),
    (O(Opcode::LoadDerive), Ty::N, "count"),
    (O(Opcode::LoadResource), Ty::N, "rows.length"),
    (O(Opcode::PendingResource), Ty::N, "pending(rows)"),
    (O(Opcode::FailedResource), Ty::N, "failed(rows)"),
    (O(Opcode::FailureResource), Ty::S, "(match failure(rows) { case some(f) => f.code, case none => \"none\" })"),
    (O(Opcode::LoadItem), Ty::S, "r.s"),
    (O(Opcode::Field), Ty::S, "r.t"),
    (O(Opcode::List), Ty::L, "[r.n, 1, r.m]"),
    (O(Opcode::Record), Ty::S, "Tag(name=r.t, n=r.n).name"),
    (O(Opcode::Add), Ty::N, "r.n + r.m"),
    (O(Opcode::Sub), Ty::N, "r.n - r.m"),
    (O(Opcode::Mul), Ty::N, "r.n * r.m"),
    (O(Opcode::Div), Ty::N, "r.n / r.m"),
    (O(Opcode::Rem), Ty::N, "r.n % r.m"),
    (O(Opcode::Neg), Ty::N, "-r.n"),
    (O(Opcode::Eq), Ty::N, "r.n == r.m"),
    (O(Opcode::Eq), Ty::N, "r.s == r.t"),
    (O(Opcode::Eq), Ty::N, "r.ns == [3, 1, 2]"),
    (O(Opcode::Eq), Ty::N, "r.tags == r.tags"),
    (O(Opcode::Ne), Ty::N, "r.n != -r.n"),
    (O(Opcode::Lt), Ty::N, "r.n < r.m"),
    (O(Opcode::Lt), Ty::N, "r.s < r.t"),
    (O(Opcode::Le), Ty::N, "r.n <= r.m"),
    (O(Opcode::Gt), Ty::N, "r.n > r.m"),
    (O(Opcode::Gt), Ty::N, "r.s > r.t"),
    (O(Opcode::Ge), Ty::N, "r.n >= -r.n"),
    (O(Opcode::Not), Ty::N, "!(r.n > 0)"),
    (O(Opcode::Concat), Ty::S, "r.s + r.t"),
    (O(Opcode::JumpIfFalse), Ty::S, "(r.n > 0 ? \"pos\" : r.n < 0 ? \"neg\" : \"zero\")"),
    (O(Opcode::JumpIfFalse), Ty::N, "r.n > 0 && r.m > 0 || r.s == \"\""),
    (O(Opcode::JumpIfNone), Ty::S, "(match first(r.ss) { case some(x) => x + r.id, case none => r.id })"),
    (O(Opcode::Map), Ty::L, "r.ns.map((x, i) => x * i)"),
    (O(Opcode::Filter), Ty::L, "r.ns.filter(x => x > 0)"),
    (O(Opcode::Filter), Ty::Lt, "r.tags.filter(t => t.n > r.n)"),
    (F(Stdlib::Length), Ty::N, "r.s.length"),
    (F(Stdlib::Length), Ty::N, "r.ns.length"),
    (F(Stdlib::IsEmpty), Ty::N, "r.s.isEmpty()"),
    (F(Stdlib::IsEmpty), Ty::N, "r.ns.isEmpty()"),
    (F(Stdlib::ToString), Ty::S, "r.n.toString() + r.m.toString() + (r.n / r.m).toString()"),
    (F(Stdlib::Floor), Ty::N, "floor(r.m)"),
    (F(Stdlib::Ceil), Ty::N, "ceil(r.m)"),
    (F(Stdlib::Round), Ty::N, "round(r.m)"),
    (F(Stdlib::Round), Ty::N, "round(r.n)"),
    (F(Stdlib::Max), Ty::N, "max(r.n, r.m)"),
    (F(Stdlib::Min), Ty::N, "min(r.n, r.m)"),
    (F(Stdlib::Sin), Ty::N, "sin(r.m)"),
    (F(Stdlib::Cos), Ty::N, "cos(r.n)"),
    (F(Stdlib::Includes), Ty::N, "r.s.includes(r.t)"),
    (F(Stdlib::Includes), Ty::N, "r.ns.includes(r.n)"),
    (F(Stdlib::Includes), Ty::N, "r.ss.includes(\"y\")"),
    (F(Stdlib::IndexOf), Ty::N, "r.s.indexOf(\"a\")"),
    (F(Stdlib::IndexOf), Ty::N, "r.ns.indexOf(r.n)"),
    (F(Stdlib::StartsWith), Ty::N, "r.s.startsWith(r.t)"),
    (F(Stdlib::EndsWith), Ty::N, "r.t.endsWith(\"\")"),
    (F(Stdlib::Trim), Ty::S, "r.s.trim()"),
    (F(Stdlib::ToLowerCase), Ty::S, "r.t.toLowerCase()"),
    (F(Stdlib::ToUpperCase), Ty::S, "r.t.toUpperCase()"),
    (F(Stdlib::EncodeURIComponent), Ty::S, "encodeURIComponent(r.s + r.t)"),
    (F(Stdlib::Join), Ty::S, "r.ns.join(\", \")"),
    (F(Stdlib::Concat), Ty::L, "r.ns.concat([1, -0])"),
    (F(Stdlib::Flat), Ty::L, "r.nns.flat()"),
    (F(Stdlib::Sum), Ty::N, "sum(r.ns)"),
    (F(Stdlib::First), Ty::On, "first(r.ns)"),
    (F(Stdlib::First), Ty::Ot, "first(r.tags)"),
    (F(Stdlib::At), Ty::On, "r.ns.at(-1)"),
    (F(Stdlib::At), Ty::On, "r.ns.at(1.7)"),
    (F(Stdlib::ReplaceAll), Ty::S, "r.s.replaceAll(\"a\", \"[$&]\")"),
    (F(Stdlib::ReplaceAll), Ty::S, "r.s.replaceAll(\"\", \"-\")"),
    (F(Stdlib::Split), Ty::L, "r.s.split(\"\")"),
    (F(Stdlib::Split), Ty::L, "r.t.split(\" \")"),
    (F(Stdlib::Slice), Ty::S, "r.s.slice(1, -1)"),
    (F(Stdlib::Slice), Ty::S, "r.s.slice(0, 1)"),
    (F(Stdlib::Slice), Ty::S, "r.t.slice(-2)"),
    (F(Stdlib::Slice), Ty::L, "r.ns.slice(-2, 2.9)"),
    (F(Stdlib::ParseNumber), Ty::On, "parseNumber(r.s)"),
    (F(Stdlib::ParseNumber), Ty::On, "parseNumber(r.t)"),
    (F(Stdlib::ParseNumber), Ty::On, "parseNumber(\"12.50\")"),
    (F(Stdlib::ToFixed), Ty::S, "r.n.toFixed(2)"),
    (F(Stdlib::ToFixed), Ty::S, "r.m.toFixed(1)"),
    (F(Stdlib::ToFixed), Ty::S, "(r.n / r.m).toFixed(0)"),
    (F(Stdlib::Range), Ty::L, "range(r.ns.length)"),
    (F(Stdlib::SortBy), Ty::Lt, "sortBy(r.tags, t => t.n, \"desc\")"),
    (F(Stdlib::SortBy), Ty::L, "sortBy(r.ss, s => s)"),
    (F(Stdlib::FormatTime), Ty::S, "formatTime(r.n, 60, \"short\")"),
    (F(Stdlib::FormatTime), Ty::S, "formatTime(r.m * 3600000 + r.n * 60000, r.n, \"2-digit\")"),
    (F(Stdlib::FormatTime), Ty::S, "formatTime(-r.m * 86400000 - 1, -r.n * 100, \"short\")"),
    (F(Stdlib::FormatDecimal), Ty::S, "formatDecimal(r.m, 2)"),
    (O(Opcode::CurrentResource), Ty::N, "current(rows)"),
    // Nested: a filter inside a map inside a list item, the first of a filter,
    // and a price parsed and formatted.
    (O(Opcode::Map), Ty::L, "r.tags.map(t => r.ns.filter(x => x > t.n).map(x => (x + t.n).toString()).join(\"+\"))"),
    (F(Stdlib::First), Ty::Ot, "first(r.tags.filter(t => t.n > 0 && t.name != r.id))"),
    (F(Stdlib::ToFixed), Ty::S, "(match parseNumber(r.s) { case some(p) => (p * 1.1).toFixed(2), case none => \"-\" })"),
    (F(Stdlib::EscapeHtml), Ty::S, r#"escapeHtml(`${r.s} & <峰> "Lake" 'Bay' &amp;`)"#),
];

/// The view each data row repeats, beside its cases: an inner list's item
/// reading the outer item, an index, a match's bound value with a list inside
/// its arm, and a conditional arm, nested.
const NESTING: &str = r#"        for t in r.tags key=t.name:
          text `${t.name}:${r.id}:${t.n > r.n}` testId=`inner-${r.id}-${t.name}`
          for x, i in r.ns key=i:
            text `${x + t.n}@${i}/${r.ss.length}` testId=`deep-${r.id}-${t.name}-${i}`
        for x, i in r.ns key=i:
          text `${i}:${x}` testId=`index-${r.id}-${i}`
        match first(r.tags.filter(t => t.n > 0)):
          some(t):
            text t.name testId=`bound-${r.id}`
            for y, j in r.ss key=j:
              text `${t.name}${y}${r.id}${j}` testId=`bound-${r.id}-${j}`
          none:
            text "none" testId=`bound-${r.id}`
        if r.n > 0:
          text r.id testId=`when-${r.id}`
"#;

pub(crate) fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("apps/hello/app.json").is_file())
        .unwrap()
}
fn fixture_dir() -> std::path::PathBuf {
    repository().join("apps/web-fixture/expr")
}
fn rows() -> Value {
    serde_json::from_slice(&std::fs::read(fixture_dir().join("rows.json")).unwrap()).unwrap()
}

/// The cases the fixture holds: those of lowered rows, in table order.
pub(crate) fn lowered() -> Vec<(usize, Of, String)> {
    CASES
        .iter()
        .enumerate()
        .filter(|(_, (of, ..))| matches!(of.disposition(), Disposition::Lowered(_)))
        .map(|(i, (of, ty, e))| (i, *of, ty.present(e)))
        .collect()
}

fn row_fixture() -> String {
    String::from(
        "// Generated by web/src/expr_tests.rs from the expression table; do not edit.\n\
         type Tag = {\n  name: string,\n  n: number,\n}\n\n\
         type Row = {\n  id: string,\n  n: number,\n  m: number,\n  s: string,\n  t: string,\n  ns: number[],\n  ss: string[],\n  tags: Tag[],\n  nns: number[][],\n}\n\n\
         source load() -> Row[]:\n  url \"https://expr.example/rows\"\n\n\
         component App:\n  state k = 2\n  resource rows = load() as shape Row[] else empty()\n  derive count = rows.length\n  view:\n    column:\n      for r in rows key=r.id:\n",
    )
}

/// The fixture's source, generated from the table.
pub(crate) fn source() -> String {
    let mut s = row_fixture();
    for (i, _, e) in lowered() {
        s.push_str(&format!("        text {e} testId=`c{i}-${{r.id}}`\n"));
    }
    s.push_str(NESTING);
    s
}

/// Every test id the page must present, with the data it is read over.
fn ids() -> Vec<String> {
    let mut ids = vec![];
    for r in rows().as_array().unwrap() {
        let id = r["id"].as_str().unwrap();
        ids.extend(lowered().iter().map(|(i, ..)| format!("c{i}-{id}")));
        let tags = r["tags"].as_array().unwrap();
        let ns = r["ns"].as_array().unwrap().len();
        for t in tags {
            let name = t["name"].as_str().unwrap();
            ids.push(format!("inner-{id}-{name}"));
            ids.extend((0..ns).map(|i| format!("deep-{id}-{name}-{i}")));
        }
        ids.extend((0..ns).map(|i| format!("index-{id}-{i}")));
        ids.push(format!("bound-{id}"));
        if tags.iter().any(|t| t["n"].as_f64().unwrap() > 0.) {
            let ss = r["ss"].as_array().unwrap().len();
            ids.extend((0..ss).map(|j| format!("bound-{id}-{j}")));
        }
        if r["n"].as_f64().unwrap() > 0. {
            ids.push(format!("when-{id}"));
        }
    }
    ids
}

/// The row a test id's text attributes to.
fn owner(id: &str) -> String {
    match id
        .strip_prefix('c')
        .and_then(|c| c.split('-').next()?.parse::<usize>().ok())
    {
        Some(i) => CASES[i].0.name(),
        None => format!("nesting ({})", id.split('-').next().unwrap()),
    }
}

/// The page built from `source`, or the build's first refusal.
pub(crate) fn build(source: &str) -> Result<String, String> {
    let temp = std::env::temp_dir().join(format!(
        "exact-expr-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::copy(fixture_dir().join("app.json"), temp.join("app.json")).unwrap();
    std::fs::write(temp.join("app.contract"), source).unwrap();
    let out = temp.join("site");
    let result = crate::build_unmeasured(&crate::Build {
        app: temp.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    let page = std::fs::read_to_string(out.join("index.html"));
    let _ = std::fs::remove_dir_all(&temp);
    if result.exit_code != 0 {
        return Err(result
            .findings
            .iter()
            .map(|f| f.message.clone())
            .collect::<Vec<_>>()
            .join("; "));
    }
    Ok(page.unwrap())
}

struct Mono;
impl StyledPlatform for Mono {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        let len: usize = r.runs.iter().map(|run| run.text.len()).sum();
        let size = r.runs[0].style.font_size;
        Metrics {
            width: len as f32 * size / 2.,
            height: size,
            baseline: size * 0.8,
        }
    }
}

/// What the hostless engine presents for each id, once the rows are delivered.
pub(crate) fn engine(source: &str, ids: &[String]) -> BTreeMap<String, String> {
    use exact_core_engine::{CoreEngine, HostInputs};
    let plan = contract::compile(source).unwrap();
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 17.,
            },
            platform: Box::new(Mono),
            column: exact_kernel_style::style::metrics::column(),
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let body = serde_json::to_vec(&rows()).unwrap();
    for work in engine.take_work() {
        assert!(work.url.ends_with("/rows"), "{}", work.url);
        engine.deliver(
            &work.capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: body.clone(),
            },
        );
    }
    let mut texts = BTreeMap::new();
    for id in ids {
        let text = match engine.sync(Question::Find {
            test_id: id.clone(),
        }) {
            Ok(Answered::Node(Some(node))) => match engine.sync(Question::Text { node }) {
                Ok(Answered::Texts(t)) => t.join(""),
                other => format!("unread: {other:?}"),
            },
            _ => "missing".into(),
        };
        texts.insert(id.clone(), text);
    }
    texts
}

/// What each page's own script presents for each id, all run in one Bun
/// process over a small DOM.
pub(crate) fn pages(pages: &[String], ids: &[String]) -> Vec<BTreeMap<String, String>> {
    use std::io::Write;
    let mut child = std::process::Command::new("bun")
        .arg(repository().join("web/tests/expr-page.mjs"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("bun runs the page");
    let input = json!({"pages": pages, "rows": serde_json::to_string(&rows()).unwrap()});
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.to_string().as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let found: Vec<BTreeMap<String, String>> = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("the page run: {}", String::from_utf8_lossy(&out.stdout)));
    found
        .into_iter()
        .map(|found| {
            let mut texts: BTreeMap<_, _> = ids
                .iter()
                .map(|id| {
                    (
                        id.clone(),
                        found.get(id).cloned().unwrap_or("missing".into()),
                    )
                })
                .collect();
            let extra = found.into_iter().filter(|(id, _)| !ids.contains(id));
            texts.extend(extra.map(|(id, t)| (id, format!("unexpected: {t}"))));
            texts
        })
        .collect()
}

/// Each difference between two presentations, by row.
fn differences(
    expected: &BTreeMap<String, String>,
    actual: &BTreeMap<String, String>,
    by: &str,
) -> Vec<String> {
    let mut out = vec![];
    for (id, a) in actual {
        let e = expected.get(id).map(String::as_str).unwrap_or("missing");
        if a != e {
            out.push(format!(
                "{}: {id}: {by} shows {a:?}, the runner {e:?}",
                owner(id)
            ));
        }
    }
    out
}

fn recorded() -> Value {
    std::fs::read(repository().join("web/tests/expr-chrome.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(json!({}))
}

/// The page's script, by which the browser's record is keyed.
pub(crate) fn script_hash(html: &str) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(html.as_bytes()))
}

#[test]
fn the_fixture_is_generated_from_the_table() {
    let path = fixture_dir().join("app.contract");
    if std::env::var("EXACT_EXPR_WRITE").is_ok() {
        std::fs::write(&path, source()).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(path).unwrap_or_default(),
        source(),
        "regenerate with EXACT_EXPR_WRITE=1"
    );
}

fn reached(source: &str) -> Vec<exact_plan::bytecode::Instruction> {
    let plan = contract::compile(source).unwrap_or_else(|e| panic!("the fixture compiles: {e:?}"));
    let plan = crate::plan::Plan::new(&plan);
    crate::active::walk(
        &plan,
        plan.bindings
            .iter()
            .map(|b| b.expr)
            .chain(plan.regions.iter().flat_map(|r| [r.subject, r.key]))
            .collect(),
    )
}

#[test]
#[ignore = "hourly: every lowered row presents what the runner presents"]
fn every_lowered_row_presents_what_the_runner_presents() {
    let source = source();
    let mut failures = vec![];
    let mut instructions = reached(&source);
    instructions.extend(reached(&days::source()));
    instructions.extend(reached(days::TIMESTAMP_BUTTON));
    instructions.extend(reached(crate::regressions_tests::DECIMAL_COUNTER));
    let ops: Vec<_> = Opcode::ALL
        .iter()
        .map(|o| O(*o))
        .chain(Stdlib::ALL.iter().map(|f| F(*f)))
        .collect();
    for of in &ops {
        let used = instructions.iter().any(|i| match of {
            O(op) => i.op == *op,
            F(f) => i.op == Opcode::Call && Stdlib::from_wire(i.args[0] as u8) == Some(*f),
        });
        match of.disposition() {
            Disposition::Lowered(_) if !used => {
                failures.push(format!("{}: lowered, and no case reaches it", of.name()))
            }
            Disposition::Refused(why) | Disposition::Elsewhere(why) if why.trim().is_empty() => {
                failures.push(format!("{}: refused, and no reason", of.name()))
            }
            _ => {}
        }
    }
    let ids = ids();
    let expected = engine(&source, &ids);
    let html = match build(&source) {
        Ok(html) => html,
        Err(why) => {
            // Each case alone, so one run names every refusal.
            for (i, of, e) in lowered() {
                let one = source
                    .lines()
                    .filter(|l| !l.contains("testId=`c") || l.contains(&format!("testId=`c{i}-")))
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Err(why) = build(&format!("{one}\n")) {
                    failures.push(format!("{}: c{i} `{e}` refused: {why}", of.name()));
                }
            }
            panic!("the fixture is refused ({why}):\n{}", failures.join("\n"));
        }
    };
    let shown = pages(std::slice::from_ref(&html), &ids).remove(0);
    failures.extend(differences(&expected, &shown, "the page"));
    let record = recorded();
    if record["script"] != script_hash(&html).as_str() {
        failures.push("the page differs from the one the browser compared: run EXACT_EXPR_RECORD=1 bun test web/tests/expr-browser.test.mjs".into());
    } else {
        let chrome: BTreeMap<String, String> =
            serde_json::from_value(record["texts"].clone()).unwrap();
        failures.extend(differences(&expected, &chrome, "Chrome"));
    }
    failures.extend(
        unused(&html)
            .iter()
            .map(|h| format!("{h}: emitted and never called")),
    );
    failures.extend(bytes("expr", &html));
    let refused = ops
        .iter()
        .filter(|o| !matches!(o.disposition(), Disposition::Lowered(_)))
        .count();
    println!("expressions: {} rows, {} lowered, {refused} compared elsewhere or refused; {} cases on {} ids; {} differ",
        ops.len(), ops.len() - refused, lowered().len(), ids.len(), failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The seeds: each mutates the built page as a wrong lowering would, and the
/// comparison must refuse it at the ids it names (a case's expression, or a
/// nesting id's prefix). The browser comparison runs the same seeds.
pub(crate) const SEEDS: &[(&str, &str, &str, &str)] = &[
    (
        "an inner item that reads the outer item's binding",
        "inner-",
        "text:((((v1[0]+\":\")",
        "text:((((v[0]+\":\")",
    ),
    (
        "a quoted attribute that leaves apostrophes unescaped",
        r#"escapeHtml(`${r.s} & <峰> "Lake" 'Bay' &amp;`)"#,
        "'&#39;'",
        r#""'""#,
    ),
    (
        "a function that rounds where the runner truncates",
        "r.ns.at(1.7)",
        ".at(1.7)",
        ".at(Math.round(1.7))",
    ),
    (
        "a filter that keeps what it should drop",
        "r.ns.filter(x => x > 0)",
        "filter((a0,a1)=>(a0>0))",
        "filter((a0,a1)=>(a0>=0))",
    ),
];

/// The ids a seed is refused at.
fn seeded(at: &str) -> String {
    match CASES.iter().position(|(.., e)| *e == at) {
        Some(i) => format!("c{i}-"),
        None => at.into(),
    }
}

#[test]
#[ignore = "hourly: seeded wrong lowerings and an unused helper are refused"]
fn seeded_wrong_lowerings_and_an_unused_helper_are_refused() {
    let (source, ids) = (source(), ids());
    let html = build(&source).unwrap();
    let expected = engine(&source, &ids);
    for (seed, _, from, _) in SEEDS {
        assert!(html.contains(from), "{seed}: the page prints `{from}`");
    }
    let mutated: Vec<_> = SEEDS
        .iter()
        .map(|(_, _, from, to)| html.replacen(from, to, 1))
        .collect();
    for ((seed, at, ..), shown) in SEEDS.iter().zip(pages(&mutated, &ids)) {
        let found = differences(&expected, &shown, "the page");
        let refused = found
            .iter()
            .any(|d| d.contains(&format!(": {}", seeded(at))));
        assert!(refused, "{seed}: refused; found {found:?}");
    }
    // Every helper emitted into a page that calls none.
    let every: String = helper_rows().iter().map(|(_, s)| *s).collect();
    let page = format!("<script>(()=>{{{every}}})()</script>");
    assert_eq!(
        unused(&page).len(),
        helper_rows().len(),
        "a helper a page does not call is refused"
    );
}

fn helper_rows() -> [(&'static str, &'static str); 12] {
    use super::expr::Helper::*;
    [
        ("equal", Equal),
        ("$slice", Slice),
        ("$num", Number),
        ("$parsed", Parsed),
        ("$fixed", Fixed),
        ("$decimal", Decimal),
        ("$range", Range),
        ("$time", Time),
        ("$date", Date),
        ("$day", Day),
        ("$sort", Sort),
        ("$escapeHtml", EscapeHtml),
    ]
    .map(|(name, helper)| (name, helper.source()))
}

/// The helpers a page defines and never calls outside their definitions.
fn unused(html: &str) -> Vec<&'static str> {
    let helpers = helper_rows();
    let bare = helpers
        .iter()
        .fold(html.to_owned(), |h, (_, s)| h.replace(s, ""));
    let mut read = helpers
        .iter()
        .filter(|(name, _)| bare.contains(&format!("{name}(")))
        .map(|(name, _)| *name)
        .collect::<std::collections::BTreeSet<_>>();
    loop {
        let before = read.len();
        for (name, source) in &helpers {
            if read.contains(name) {
                for (child, _) in &helpers {
                    if source.contains(&format!("{child}(")) {
                        read.insert(child);
                    }
                }
            }
        }
        if read.len() == before {
            break;
        }
    }
    helpers
        .iter()
        .filter(|(name, source)| html.contains(*source) && !read.contains(name))
        .map(|(name, _)| *name)
        .collect()
}
#[test]
fn helper_uses_include_reachable_helper_dependencies_only() {
    let helpers = helper_rows();
    let page = helpers
        .iter()
        .filter(|(name, _)| ["$num", "$parsed"].contains(name))
        .map(|(_, s)| *s)
        .collect::<String>();
    assert!(unused(&format!("{page}$parsed([],0)")).is_empty());
    assert_eq!(unused(&page), vec!["$num", "$parsed"]);
}

/// Writes the page, the ids, the engine's texts and the seeds for the browser
/// comparison to `$EXACT_EXPR_CASES`.
#[test]
#[ignore = "run by web/tests/expr-browser.test.mjs"]
fn expr_cases_for_the_browser() {
    let source = source();
    let ids = ids();
    let html = build(&source).unwrap();
    let seeds: Vec<_> = SEEDS
        .iter()
        .map(|(seed, at, from, to)| json!({"seed": seed, "id": seeded(at), "from": from, "to": to}))
        .collect();
    let days = days::source();
    let day_ids = days::ids();
    let out = json!({
        "html": html, "script": script_hash(&html), "rows": serde_json::to_string(&rows()).unwrap(),
        "ids": ids, "engine": engine(&source, &ids), "seeds": seeds,
        "days": {"html": build(&days).unwrap(), "ids": day_ids, "engine": engine(&days, &day_ids)},
    });
    std::fs::write(std::env::var("EXACT_EXPR_CASES").unwrap(), out.to_string()).unwrap();
}

/// The fixture page's bytes against its row in `web/ratchets/`: growth
/// fails, so a lowering or helper that grows every page that reaches it is seen.
fn bytes(fixture: &str, html: &str) -> Vec<String> {
    use std::io::Write;
    let script: String = html
        .split("<script>")
        .skip(1)
        .map(|s| format!("<script>{}</script>", s.split("</script>").next().unwrap()))
        .collect();
    let brotli = |bytes: &[u8]| {
        let mut out = vec![];
        brotli::CompressorWriter::new(&mut out, 4096, 11, 22)
            .write_all(bytes)
            .unwrap();
        out.len()
    };
    let ratchets: toml::Value = crate::recorded::ratchets();
    let mut failures = vec![];
    for (key, count) in [
        ("raw", html.len()),
        ("brotli", brotli(html.as_bytes())),
        ("script", script.len()),
        ("script_brotli", brotli(script.as_bytes())),
    ] {
        println!("{fixture}.{key} = {count}");
        if count as i64 > ratchets[fixture][key].as_integer().unwrap_or(0) {
            failures.push(format!(
                "{fixture}.{key} = {count}: growth needs a recorded exception in web/ratchets/"
            ));
        }
    }
    failures
}

#[test]
fn page_failure_text_requires_a_scalar_field() {
    use exact_plan::{
        asm::{Arg, Asm},
        builder::PlanBuilder,
    };

    let plan = contract::compile(
        r#"component App:
  resource rows = read(c) pages c: string next p => some(p) limit 2 as shape string
  view:
    text rows.length.toString()
"#,
    )
    .unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    for op in [Opcode::FailureResource, Opcode::FailureMoreResource] {
        // Drop the field read that the compiler requires before converting a failure to text.
        let [record, code] = [false, true].map(|project| {
            let mut body = Asm::new();
            body.op(op, &[Arg::Idx(0)]).simple(Opcode::Unwrap);
            if project {
                body.field(0);
            }
            body.call(Stdlib::ToString);
            builder.code(body)
        });
        let plan = crate::plan::Plan::new(builder.plan());
        assert_eq!(
            crate::expr::expr(&plan, record).unwrap_err(),
            "resource text needs a scalar projection",
            "{op:?}"
        );
        crate::expr::expr(&plan, code).unwrap();
    }
}

#[test]
fn seeded_first_guard_collector_loses_the_later_guard() {
    let mut p = contract::compile(
        r#"source rows() -> number:
  url "https://audit.example/rows"
component App:
  state rowsForSeed = [1]
  resource values = rows() as shape number else empty()
  view:
    text (performanceNow().toString() + values.toString())
"#,
    )
    .unwrap();
    // A mismatched plan offers a list where the checked expression expects a number.
    p.resources[0].ty = p.slots[0].ty;
    let code = p
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .unwrap()
        .expr;
    let wanted = "resource text needs a scalar projection";
    let current = crate::expr::collect(
        &crate::plan::Plan::new(&p),
        code,
        &crate::expr::Scope::default(),
    )
    .1;
    assert!(current.iter().any(|e| e == wanted), "{current:?}");
    let first = crate::expr::lower(
        &crate::plan::Plan::new(&p),
        code,
        &crate::expr::Scope::default(),
    )
    .unwrap_err();
    assert!(
        !first.contains(wanted),
        "the first-guard seed must miss the later rule"
    );
    println!("first-guard collector seed refused: {first}; missing {wanted}");
}

#[test]
fn zero_argument_refusal_never_panics() {
    let p =
        contract::compile("component App\n  view\n    text performanceNow().toString()\n").unwrap();
    let code = p
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        .unwrap()
        .expr;
    assert_eq!(
        crate::expr::lower(
            &crate::plan::Plan::new(&p),
            code,
            &crate::expr::Scope::default()
        )
        .unwrap_err(),
        "resource standard function:PerformanceNow"
    );
}

#[test]
fn negative_literals_under_sub_and_neg_are_parenthesized() {
    use exact_plan::{asm::Asm, builder::PlanBuilder};

    let mut builder = PlanBuilder::new(0, 1);
    let mut sub_neg = Asm::new();
    sub_neg.number(5.0).number(-1.0).op(Opcode::Sub, &[]);
    let sub_neg = builder.code(sub_neg);
    let mut neg_neg_zero = Asm::new();
    neg_neg_zero.number(-0.0).op(Opcode::Neg, &[]);
    let neg_neg_zero = builder.code(neg_neg_zero);
    let plan = builder.finish().unwrap();
    let plan = crate::plan::Plan::new(&plan);

    assert_eq!(
        crate::expr::lower(&plan, sub_neg, &Default::default()).unwrap(),
        "(5-(-1))"
    );
    assert_eq!(
        crate::expr::lower(&plan, neg_neg_zero, &Default::default()).unwrap(),
        "(-(-0))"
    );
    assert_eq!(
        crate::lowering::lower(&plan, sub_neg).unwrap().value.js(),
        "(5-(-1))"
    );
    assert_eq!(
        crate::lowering::lower(&plan, neg_neg_zero)
            .unwrap()
            .value
            .js(),
        "(-(-0))"
    );
}

#[test]
fn only_state_access_needs_the_page_slot_numbers() {
    let compiled = contract::compile(
        r#"component Counter
  state count = 0
  action add
    count = count + 1
  view
    column
      text "Counter"
      button press=add
        text `${count}`
"#,
    )
    .unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let mut texts = plan
        .bindings
        .iter()
        .filter(|binding| binding.kind == BindingKind::Prop && binding.id == PropId::Text as u16);
    let label = texts.next().unwrap().expr;
    let value = texts.next().unwrap().expr;
    assert_eq!(crate::expr::expr(&plan, label).unwrap(), r#""Counter""#);
    assert!(plan.facts.slots.get().is_none());
    assert!(crate::expr::expr(&plan, value).unwrap().contains("s0"));
    assert_eq!(plan.facts.slots.get().unwrap(), &[0]);
}

#[test]
fn slot_numbers_follow_shared_initializers_and_skip_unread_state() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, TypeKind};
    let mut builder = PlanBuilder::new(0, 1);
    let number = builder.primitive(TypeKind::Number);
    let zero = builder.constant(&exact_plan::Value::Number(0.0));
    let seed = builder.slot("seed", number, zero);
    builder.slot("unused", number, zero);
    let read = |slot| {
        let mut asm = Asm::new();
        asm.load_slot(slot);
        asm
    };
    let initial = builder.code(read(seed));
    let left = builder.slot("left", number, initial);
    let right = builder.slot("right", number, initial);
    let mut total = read(left);
    total.load_slot(right).simple(Opcode::Add);
    let body = builder.code(total);
    builder.derive("total", number, body);
    let compiled = builder.finish().unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    assert_eq!(crate::active::reached(&plan), [seed.0, left.0, right.0]);
}

#[test]
fn transfer_html_checks_utf8_expansion_before_replacing() {
    let helper = super::expr::Helper::EscapeHtml.source();
    let script = r#"
if ($escapeHtml("峰&😀") !== "峰&amp;😀") throw Error("exact bound");
if ($escapeHtml('""') !== '&quot;&quot;') throw Error("fast path");
for (const s of ["峰&😀!", "'''", '&&<']) {
    let reason;
    try { $escapeHtml(s); } catch (error) { reason = error.message; }
    if (reason !== 'StringTooLong') throw Error("expected byte limit");
}
"#;
    let result = std::process::Command::new("bun")
        .args(["-e", &format!("const $htmlLimit=12;{helper}{script}")])
        .status()
        .unwrap();
    assert!(result.success());
}

#[test]
fn short_circuit_reads_do_not_own_their_arguments_initializer() {
    let plan = contract::compile(
        r#"fn visible(a: bool, b: bool) -> bool = a || !(a || b)
component App:
  state count = 1
  state blocked = false
  derive shown = visible(count > 0, blocked)
  view:
    text (shown ? "Yes" : "No")
"#,
    )
    .unwrap();
    let js = super::expr::expr(&crate::plan::Plan::new(&plan), plan.derives[0].body).unwrap();
    assert_eq!(js.matches("l0)=>").count(), 1, "{js}");
    assert!(!js.contains("const l0"), "{js}");
}

#[test]
fn seeded_number_fallback_reads_the_successful_parse_once() {
    use super::expr::{conditional, Helper};

    let dashboard = include_str!("../tests/workloads/dashboard.contract");
    let page = build(dashboard).unwrap();
    assert_eq!(page.matches("$num(s0)").count(), 1);
    assert!(page.contains("($num(s0)??(-1))"));
    let expr = conditional("($num(read())!==null)", "$num(read())", "fallback()");
    let probe = format!(
        r#"{}
for (const [input, expected] of [['-0', -0], ['0', 0], ['2e2', 200], ['bad', -1]]) {{
    let reads = 0, misses = 0;
    function read() {{ reads++; return input; }}
    function fallback() {{ misses++; return -1; }}
    const result = {expr};
    if (!Object.is(result, expected) || reads !== 1 || misses !== Number(expected === -1))
        throw Error(input);
}}"#,
        Helper::Number.source()
    );
    assert!(std::process::Command::new("bun")
        .args(["-e", &probe])
        .status()
        .unwrap()
        .success());
    for (test, yes) in [
        ("($num(a)!==null)", "$num(b)"),
        ("($num(a)!==null)", "($num(a)+1)"),
        ("(a!==null)", "a"),
    ] {
        assert_eq!(conditional(test, yes, "f()"), format!("({test}?{yes}:f())"));
    }
}

fn fixed_range_keys(page: &str, size: usize, direct: bool) {
    assert_eq!(!page.contains("each("), direct, "row count {size}");
    assert_eq!(page.contains(&format!("$range({size},")), direct);
    assert_eq!(page.contains(&format!("$range({size})")), !direct);
}

#[test]
fn seeded_fixed_text_ranges_skip_generic_key_enumeration() {
    for size in [8, 64] {
        let source = include_str!("../tests/workloads/dashboard.contract")
            .replace("range(8)", &format!("range({size})"));
        for (contract, direct) in [
            (source.clone(), true),
            (source.replace("key=i", "key=i + 1"), false),
        ] {
            let page = build(&contract).unwrap();
            fixed_range_keys(&page, size, direct);
            assert_eq!(page.contains("range:0"), direct);
        }
    }
}

#[test]
fn seeded_fixed_buttons_share_only_a_root_press_on_the_rendered_page() {
    let source = include_str!("../tests/workloads/routes.contract").replace(
        "button press=open testId=\"open\"\n        text \"Open\"",
        "scroll height=120\n        for i in range(64) key=i\n          button press=open testId=`open-${i}`\n            text `Open ${i}`",
    );
    let page = build(&source).unwrap();
    fixed_range_keys(&page, 64, true);
    assert!(page.contains(r#"'[[0,"'+v+':0"]]'"#));
    assert!(page.contains("press:j"));
    assert!(page.contains("function _boot("));
    for fixture in [
        source.replace("key=i\n          button", "key=i % 2\n          button"),
        source.replace("range(64)", "range(count)"),
        source.replace("press=open", "focus=open"),
        source.replace("Open ${i}`", "Open ${i}`\n            text \"Other\""),
        source
            .replace("action open", "action open(row: number)")
            .replace("let next = count + 1", "let next = row + 1")
            .replace("press=open", "press=open(i)"),
    ] {
        let page = build(&fixture).unwrap();
        assert!(page.contains("function each("), "{fixture}");
        assert!(!page.contains("press:j"), "{fixture}");
    }
    let compiled = contract::compile(&source).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let mut census = crate::census::Census::default();
    census.shared_buttons.insert(4);
    let opts = crate::Build {
        app: ".".into(),
        out: "out".into(),
        development: false,
        fragment: None,
    };
    let mut files = BTreeMap::new();
    for (name, count, id) in [("short", 47, 4), ("long", 48, 4), ("other", 64, 40)] {
        let html = format!(
            r#"<html><body>{}<script>(()=>{{const r=document.currentScript.parentElement;let coldPatch=false;const label="press:j";coldPatch=true;}})();</script></body></html>"#,
            format!(r#"<button data-k="n{id}"></button>"#).repeat(count),
        );
        files.insert(name.to_owned(), html.into_bytes());
    }
    let pages = files.keys().cloned().collect();
    crate::tx_lazy::maybe_wrap_documents(&plan, &opts, &census, &pages, &mut files);
    for (name, bytes) in files {
        let page = String::from_utf8(bytes).unwrap();
        assert_eq!(page.contains("function _boot("), name == "long");
    }
    let short = build(&source.replace("range(64)", "range(2)")).unwrap();
    assert!(!short.contains("function _boot("));
}

#[test]
fn seeded_mapped_range_builds_only_the_result() {
    let source = include_str!("../tests/workloads/sheet.contract");
    let page = build(source).unwrap();
    let helper = page
        .split_once("const $range=")
        .unwrap()
        .1
        .split_once("};")
        .unwrap()
        .0;
    let rows = page
        .split_once("((p0)=>{")
        .unwrap()
        .1
        .split_once("})(10)")
        .unwrap()
        .0;
    let script = r#"
let extra = 0;
function counted(n, f) {
    if (!f) extra++;
    return $range(n, f);
}
function check(make, n) {
    extra = 0;
    const rows = make(n);
    if (rows.length !== n) throw Error('length');
    for (let r = 0; r < n; r++) {
        const [cells] = rows[r];
        if (cells.length !== 100) throw Error('columns');
        for (let c = 0; c < 100; c++) if (cells[c] !== r * 100 + c) throw Error('value');
    }
    if (extra) throw Error('intermediate ranges ' + extra);
}
function refuses(run, message) {
    try { run(); } catch (e) { if (e.message === message) return; throw e; }
    throw Error('accepted ' + message);
}
for (const n of [8, 64]) {
    refuses(() => check(size => counted(size).map(r =>
        [counted(100).map(c => r * 100 + c)]), n), 'intermediate ranges ' + (1 + n));
    check(sheet, n);
}
check(sheet, 0);
if ($range(3).join() !== '0,1,2') throw Error('plain range');
let visits = [];
function visit(v, i) {
    if (i !== v) throw Error('index');
    visits.push(i);
    if (i === 3) throw Error('stop');
}
for (const n of [-1, .5, NaN, Infinity]) refuses(() => $range(n, visit), 'RangeCount');
refuses(() => $range(8, visit), 'stop');
if (visits.join() !== '0,1,2,3') throw Error('order');
"#;
    let rows = rows.replace("$range(", "counted(");
    let limit = exact_plan::bytecode::MAX_LIST_STEPS;
    let probe = format!(
        r#"
const $rangeLimit={limit},$range={helper}}};
function sheet(p0) {{
    let s0;
    const write=(id,v)=>{{if(id!==0)throw Error('slot');s0=v;}},finite=v=>v;
    {rows}
    return s0;
}}
{script}"#
    );
    let status = std::process::Command::new("bun")
        .args(["-e", &probe])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn seeded_mapped_range_keeps_limits_and_intervening_filters() {
    use super::expr::{Helper, Helpers};
    let limited = Helpers::default()
        .with(Helper::Range)
        .with(Helper::RangeLimit);
    let mapped = Helpers::default().with_mapped_range();
    let probe = r#"
function check(build) {
    let visits = 0;
    try {
        build($rangeLimit + 1, () => ++visits);
    } catch (e) {
        if (e.message === 'IterationLimit' && visits === 0) return true;
        throw e;
    }
    return false;
}
if (!check($range)) throw Error('lost iteration limit');
if (check((n, f) => [f(0, 0)])) throw Error('accepted a skipped check');
if ($range(3, (v, i) => v + i).join() !== '0,2,4') throw Error('lost map');
"#;
    for helpers in [limited.union(mapped), mapped.union(limited)] {
        let source = helpers.definitions(false, false).unwrap();
        assert!(std::process::Command::new("bun")
            .args(["-e", &format!("{source}{probe}")])
            .status()
            .unwrap()
            .success());
    }
    let sheet = include_str!("../tests/workloads/sheet.contract");
    let filtered =
        build(&sheet.replace("range(size).map", "range(size).filter(x => x > 1).map")).unwrap();
    assert!(filtered.contains("$range(p0)"));
    assert!(filtered.contains(".filter("));
    assert!(!filtered.contains("$range(p0,"));
    assert!(filtered.contains(").map("));
}

#[test]
fn seeded_nested_text_uses_the_enclosing_rows_cache() {
    let source = include_str!("../tests/workloads/sheet.contract");
    let caches = |source: &str| {
        let page = build(source).unwrap();
        assert!(page.contains("kept('n10',"));
        assert!(page.contains("key:'n11'+k"));
        page.contains("kept('n11',")
    };
    assert!(!caches(source), "each scalar cell has a separate cache");
    for changed in [
        source.replace("${cell}` testId", "${cell + amount}` testId"),
        source.replace("cell-${cell}", "cell-${cell}-${i}"),
    ] {
        assert_ne!(changed, source);
        assert!(caches(&changed), "a read outside the cell lost its cache");
    }
}
