//! Kept rows against a cold build of the same state (LLP 1190 C9.2). Each schedule edits a
//! plan's state through the engine interface; after every edit the live engine's applied
//! scene, every side row included, equals a cold engine's booted at the edited state, as
//! does what the session retains (development builds), and a press that reads a retained
//! handler context then does the same on both. Every revision built from a delta's rows is
//! compared with the revision the whole projection's comparison builds for the same turn.
use super::*;
use crate::failure_tests::{Host, Op};
use exact_scene::{Side, Tables};
use std::collections::BTreeMap;

mod generated;

/// A scene as lines two engines of the same state agree on: nodes numbered in preorder,
/// with their generations and raw identities left out.
pub(crate) fn normal(t: &Tables) -> Vec<String> {
    let items: BTreeMap<u32, &exact_scene::Item> =
        t.items.iter().map(|i| (i.node.node, i)).collect();
    let mut ids = BTreeMap::new();
    let mut pending: Vec<u32> = t.roots.iter().rev().copied().collect();
    let mut order = vec![];
    while let Some(id) = pending.pop() {
        let next = ids.len() as u32 + 1;
        ids.insert(id, next);
        order.push(id);
        pending.extend(items[&id].children.iter().rev());
    }
    let id = |raw: u32| ids.get(&raw).copied().unwrap_or(u32::MAX);
    let mut lines = vec![format!(
        "roots {:?} items {}",
        t.roots.iter().map(|&r| id(r)).collect::<Vec<_>>(),
        t.items.len()
    )];
    for raw in order {
        let item = items[&raw];
        let mut n = item.node;
        (n.node, n.generation, n.children_offset) = (0, 0, 0);
        let geometry = [n.x, n.y, n.width, n.height].map(f32::to_bits);
        let children: Vec<u32> = item.children.iter().map(|&c| id(c)).collect();
        lines.push(format!("{} {n:?} {geometry:?} {children:?}", id(raw)));
    }
    struct Rows<'a>(&'a Tables, &'a dyn Fn(u32) -> u32, Vec<String>);
    impl exact_scene::Visit for Rows<'_> {
        fn side<R: Side>(&mut self) {
            for (key, (row, text)) in R::of(&self.0.sides) {
                let key = if R::BY_NODE {
                    u64::from((self.1)(*key as u32))
                } else {
                    *key
                };
                let mut row = *row;
                row.set_text((0, 0));
                let row = renumber(&format!("{row:?}"), self.1);
                self.2
                    .push(format!("{} {key} {row} {text:?}", R::TABLE.name()));
            }
        }
    }
    let mut sides = Rows(t, &id, vec![]);
    exact_scene::each_side(&mut sides);
    sides.2.sort();
    lines.extend(sides.2);
    lines
}

/// A row's node references in preorder ordinals.
fn renumber(debug: &str, id: &dyn Fn(u32) -> u32) -> String {
    let mut out = String::new();
    let mut rest = debug;
    'scan: while !rest.is_empty() {
        for field in ["node: ", "outlet: ", "header: ", "scroll: "] {
            if let Some(after) = rest.strip_prefix(field) {
                let digits = after.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 {
                    let raw: u32 = after[..digits].parse().unwrap();
                    let mapped = if raw == 0 { 0 } else { id(raw) };
                    out.push_str(field);
                    out.push_str(&mapped.to_string());
                    rest = &after[digits..];
                    continue 'scan;
                }
            }
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// One schedule: a plan whose state `step` the input `go` sets, and the steps it takes;
/// a step marked refused is one the engine must refuse, leaving the state it had.
pub(crate) struct Schedule {
    pub name: &'static str,
    pub source: Box<dyn Fn(&str) -> String>,
    pub steps: Vec<(&'static str, bool)>,
    /// The row a following press reads a retained handler context through.
    pub press: &'static str,
    /// The fewest revisions built from a delta's rows the schedule must compare: every
    /// accepted step's and press's, structural ones included.
    pub rows_only: usize,
    /// The steps whose first take the scene's change refuses after the revision's numbers
    /// and rows were staged; the retry publishes the step.
    #[cfg_attr(exact_native, allow(dead_code))]
    pub refused_takes: Vec<usize>,
}

/// Each shown node's carried columns, by the node's preorder ordinal: what no scene table
/// presents is compared here.
fn carried(host: &Host) -> Vec<String> {
    let t = host.scene.tables();
    let items: BTreeMap<u32, &exact_scene::Item> =
        t.items.iter().map(|i| (i.node.node, i)).collect();
    let mut pending: Vec<u32> = t.roots.iter().rev().copied().collect();
    let (mut lines, mut ordinal) = (vec![], 0);
    while let Some(id) = pending.pop() {
        ordinal += 1;
        let columns = host.engine.carried(id);
        if !columns.is_empty() {
            lines.push(format!("carried {ordinal} {columns:?}"));
        }
        pending.extend(items[&id].children.iter().rev());
    }
    lines
}

/// Everything a host and a later turn can see of an engine: its applied scene, what the
/// session retains, and the texts it answers.
pub(crate) fn seen(host: &mut Host) -> Vec<String> {
    let mut lines = normal(&host.scene.tables());
    lines.extend(carried(host));
    #[cfg(debug_assertions)]
    if let Some(session) = &host.engine.session {
        lines.extend(session.retained().lines().map(String::from));
    }
    lines.push(format!("url {}", host.engine.url()));
    lines
}

/// Whether the engine's shown snapshot, which input acceptance reads, holds what the host
/// applied: its node records, tree and navigation entries, and in a native catalogue, whose
/// producer holds the whole scene, every side row.
pub(crate) fn shown_agrees(host: &Host) -> Option<String> {
    let applied = host.scene.tables();
    #[cfg(exact_native)]
    let part = applied;
    #[cfg(not(exact_native))]
    let part = {
        let mut part = Tables {
            roots: applied.roots.clone(),
            items: applied.items.clone(),
            ..Tables::default()
        };
        part.sides.entries = applied.sides.entries.clone();
        part
    };
    let shown = host.engine.view.scene.snapshot().tables();
    first_difference(&normal(&shown), &normal(&part)).map(|d| format!("shown snapshot {d}"))
}

/// Take, apply and acknowledge until nothing is pending.
pub(crate) fn settle(host: &mut Host) -> Result<(), String> {
    for _ in 0..64 {
        let outcome = host.apply(&Op::Present);
        if outcome.starts_with("Ok(None)") {
            return Ok(());
        }
        if !outcome.starts_with("taken") || !outcome.ends_with("Some(Accepted)") {
            return Err(outcome);
        }
    }
    Err("publication never settles".into())
}

pub(crate) fn booted(plan: &Plan) -> Host {
    let mut host = Host::new(plan);
    assert_eq!(host.apply(&Op::Open("/")), "Ok(\"/\")");
    settle(&mut host).unwrap();
    host
}

/// The first line where two observations differ.
pub(crate) fn first_difference(live: &[String], cold: &[String]) -> Option<String> {
    let at = live.iter().zip(cold).position(|(l, c)| l != c);
    match at {
        Some(i) => Some(format!("line {i}: live {} | cold {}", live[i], cold[i])),
        None if live.len() != cold.len() => {
            Some(format!("{} live lines, {} cold", live.len(), cold.len()))
        }
        None => None,
    }
}

/// Run a schedule and return every difference it finds.
pub(crate) fn run(s: &Schedule) -> Vec<String> {
    run_seeded(s, Seed::None, true)
}

/// [`run`] with the live engine seeded, and with or without the comparison of revisions.
fn run_seeded(s: &Schedule, seed: Seed, compare: bool) -> Vec<String> {
    let (checked, mut failures) = run_inner(s, seed, compare);
    // A native catalogue builds every revision from the whole projection.
    if cfg!(not(exact_native)) && checked < s.rows_only {
        let at_least = s.rows_only;
        failures.push(format!(
            "{}\t{checked} revisions built from rows, at least {at_least}",
            s.name
        ));
    }
    failures
}

/// [`run_seeded`] with the comparison, and how many revisions built from rows it compared.
fn run_counted(s: &Schedule, seed: Seed) -> (usize, Vec<String>) {
    run_inner(s, seed, true)
}

fn run_inner(s: &Schedule, seed: Seed, compare: bool) -> (usize, Vec<String>) {
    let mut failures = vec![];
    let first = s.steps.first().map_or("0", |s| s.0);
    let plan = contract::compile(&(s.source)(first)).unwrap();
    let mut live = booted(&plan);
    live.engine.tests.check = Some((0, vec![]));
    live.engine.tests.seed = seed;
    #[cfg(debug_assertions)]
    if s.name != "routed" {
        let retained = live.engine.session.as_ref().unwrap().retained();
        assert!(
            retained.contains("\nrows "),
            "{}: the region is kept\n{retained}",
            s.name
        );
    }
    let mut state = first;
    for (step, &(value, refused)) in s.steps.iter().enumerate().skip(1) {
        let fail = |failures: &mut Vec<String>, what: String| {
            failures.push(format!("{}\tstep {step} ({value})\t{what}", s.name))
        };
        let outcome = live.apply(&Op::Type("go", value.into()));
        let accepted = outcome.contains("Accepted");
        if accepted == refused {
            fail(&mut failures, format!("verdict {outcome}"));
        }
        if !refused {
            state = value;
        }
        // A take that publishes without the scene's change (nothing pending, or a whole
        // projection) is applied as any other. A native catalogue's producer takes whole
        // tables and has no change to refuse.
        #[cfg(not(exact_native))]
        if s.refused_takes.contains(&step) {
            live.engine.view.scene.refuse = true;
            if let Ok(Some(r)) = live.engine.take_revision() {
                live.scene.apply(&r).unwrap();
                let h = r.header;
                let a = Acknowledgement::new(h.session, h.revision, h.generation);
                assert_eq!(live.engine.acknowledge(a), Verdict::Accepted);
            }
            live.engine.view.scene.refuse = false;
        }
        if let Err(e) = settle(&mut live) {
            fail(&mut failures, format!("publication {e}"));
        }
        for d in live.engine.tests.check.as_mut().unwrap().1.drain(..) {
            fail(&mut failures, d);
        }
        if let Some(d) = shown_agrees(&live) {
            fail(&mut failures, d);
        }
        // A press through a retained handler context, on both.
        let pressed = |h: &mut Host| {
            let found = h.engine.sync(Question::Find {
                test_id: s.press.into(),
            });
            let Ok(Answered::Node(Some(node))) = found else {
                return "absent".to_string();
            };
            let verdict = h.apply(&Op::PressNode(node));
            settle(h).map_or_else(|e| e, |_| verdict)
        };
        let cold_plan = contract::compile(&(s.source)(state)).unwrap();
        let mut cold = booted(&cold_plan);
        // A refused step keeps the press the last step made; the cold engine makes it too.
        if refused && step > 1 {
            pressed(&mut cold);
        }
        if let Some(d) = first_difference(&seen(&mut live), &seen(&mut cold)) {
            fail(&mut failures, format!("cold build {d}"));
        }
        let (a, b) = (pressed(&mut live), pressed(&mut cold));
        if a != b {
            fail(&mut failures, format!("press: live {a}, cold {b}"));
        }
        for d in live.engine.tests.check.as_mut().unwrap().1.drain(..) {
            fail(&mut failures, d);
        }
        if let Some(d) = shown_agrees(&live) {
            fail(&mut failures, d);
        }
        if let Some(d) = first_difference(&seen(&mut live), &seen(&mut cold)) {
            fail(&mut failures, format!("after the press {d}"));
        }
    }
    if !compare {
        failures.retain(|f| !f.contains("built from rows") && !f.contains("in place"));
    }
    (live.engine.tests.check.as_ref().unwrap().0, failures)
}

/// A list chosen by step: `lists[i]` while `step` is `i`.
fn chosen(lists: &[&[&str]]) -> String {
    let quoted = |l: &[&str]| {
        let items: Vec<String> = l.iter().map(|s| format!("\"{s}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let mut out = quoted(lists[lists.len() - 1]);
    for (i, l) in lists.iter().enumerate().rev().skip(1) {
        out = format!("(step == \"{i}\" ? {} : {out})", quoted(l));
    }
    out
}

const ROWS: [&[&str]; 8] = [
    &["a", "b", "c", "d", "e"],
    &["e", "a", "b", "c", "d"],
    &["e", "b", "c", "d", "a", "x"],
    &["b", "b", "c", "y", "a"],
    &["a", "b", "c", "b", "b"],
    &[],
    &["c", "a"],
    &["d", "c", "b", "a", "e", "f"],
];
const GROUPS: [&[&str]; 8] = [
    &["g1", "g2"],
    &["g2", "g3", "g1"],
    &[],
    &["g1"],
    &["g3", "g1"],
    &[],
    &["g2", "g1"],
    &["g1", "g2", "g3"],
];

/// The head every schedule's plan shares: the step, the press's result and the input.
fn head(initial: &str) -> String {
    format!(
        "component App\n  state step = \"{initial}\"\n  state picked = \"\"\n  action go(v: string)\n    step = v\n    picked = \"\"\n  action pick(v: string)\n    picked = v\n  view\n    column\n      text \"go\" input=go testId=\"go\"\n      text picked testId=\"picked\"\n"
    )
}

pub(crate) fn schedules() -> Vec<Schedule> {
    let walk = |steps: &[usize]| -> Vec<(&'static str, bool)> {
        const NAMES: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        steps.iter().map(|&i| (NAMES[i], false)).collect()
    };
    vec![
        Schedule {
            name: "rows",
            source: Box::new(|initial| {
                head(initial)
                    + &format!(
                        "      view\n        for item in {} key=item\n          button press=pick(item) testId=`row-${{item}}` aria-label=`${{item}} row`\n            text `${{item}}!`\n",
                        chosen(&ROWS)
                    )
            }),
            steps: walk(&[0, 1, 2, 3, 4, 5, 6, 0, 7, 3, 1, 4, 2, 6, 7, 0, 5, 4, 1]),
            press: "row-b",
            rows_only: 32,
            refused_takes: vec![],
        },
        // A parent and its nested list edited in one action: both set, both cleared.
        Schedule {
            name: "nested",
            source: Box::new(|initial| {
                head(initial)
                    + &format!(
                        "      view\n        for g in {} key=g\n          view\n            for item in {} key=item\n              button press=pick(`${{g}}:${{item}}`) testId=`row-${{g}}-${{item}}`\n                text `${{g}}:${{item}}`\n",
                        chosen(&GROUPS),
                        chosen(&ROWS)
                    )
            }),
            steps: walk(&[0, 1, 2, 3, 4, 5, 6, 7, 0, 5, 1, 2, 7, 3, 6, 4, 0]),
            press: "row-g1-b",
            rows_only: 23,
            refused_takes: vec![],
        },
        // An `if` and an `else` of equal width flipped inside a kept occurrence.
        Schedule {
            name: "branch",
            source: Box::new(|initial| {
                head(initial)
                    + "      view\n        for item in [\"a\", \"b\", \"c\"] key=item\n          if step == \"1\" || item == \"c\"\n            button press=pick(item) testId=`row-${item}`\n              text `${item} on`\n          else\n            button press=pick(item) testId=`row-${item}`\n              text `${item} off`\n"
            }),
            steps: walk(&[0, 1, 0, 2, 1, 1, 0]),
            press: "row-b",
            rows_only: 12,
            refused_takes: vec![],
        },
        // A field changed from +0 to -0 under a binding that divides by it.
        Schedule {
            name: "signed-zero",
            source: Box::new(|initial| {
                head(initial)
                    + "      view\n        for n in (step == \"1\" ? [0 * -1, 1] : [0, 1]) key=n\n          button press=pick(`${1 / n > 0}`) testId=`row-${n}`\n            text (1 / n > 0 ? \"plus\" : \"minus\")\n"
            }),
            steps: walk(&[0, 1, 0, 1]),
            press: "row-0",
            rows_only: 6,
            refused_takes: vec![],
        },
        // Traps inside nested rendering: an infinite key and one that is not a number
        // refuse the turn and leave the rows as they were.
        Schedule {
            name: "nested-refusal",
            source: Box::new(|initial| {
                head(initial)
                    + &format!(
                        "      view\n        for g in [\"g1\", \"g2\"] key=g\n          view\n            for n in (step == \"1\" ? [3, 1, 2] : step == \"2\" ? [2] : [1, 2, 3]) key=(step == \"8\" && n == 2 ? n / 0 : step == \"9\" && n == 3 ? 0 / 0 : n)\n              button press=pick(`${{g}}:${{n}}`) testId=`row-${{g}}-${{n}}`\n                text `${{g}}:${{n}}`\n",
                    )
            }),
            steps: vec![
                ("0", false),
                ("8", true),
                ("1", false),
                ("9", true),
                ("2", false),
                ("8", true),
                ("0", false),
            ],
            press: "row-g1-2",
            rows_only: 7,
            refused_takes: vec![],
        },
        // Two keyed rows moved, then both changed in one turn.
        Schedule {
            name: "moved-then-changed",
            source: Box::new(|initial| {
                let gone = "(step == \"2\" && (item == \"a\" || item == \"d\") || step == \"5\" && (item == \"e\" || item == \"d\"))";
                head(initial)
                    + &format!("      view width=80\n        for item in (step == \"0\" ? [\"a\", \"b\", \"c\", \"d\"] : step == \"3\" ? [\"b\", \"c\", \"d\"] : step == \"4\" || step == \"5\" ? [\"e\", \"b\", \"c\", \"d\"] : [\"d\", \"b\", \"c\", \"a\"]) key=item\n          view\n            button press=pick(item) testId=`row-${{item}}`\n              text item\n            text ({gone} ? \"\" : item)\n            text ({gone} ? \"\" : `${{item}}.`)\n")
            }),
            steps: walk(&[0, 1, 2, 1, 3, 4, 5, 4, 5, 0]),
            press: "row-a",
            rows_only: 13,
            refused_takes: vec![],
        },
        // Rows moved, then two of them widened in one turn, in a column that sizes each
        // row to its content: two changed records out of slot order.
        Schedule {
            name: "moved-and-widened",
            source: Box::new(|initial| {
                let wide = "(step == \"2\" && (item == \"a\" || item == \"d\"))";
                head(initial)
                    + &format!("      column align-items=\"start\"\n        for item in (step == \"0\" ? [\"a\", \"b\", \"c\", \"d\"] : [\"d\", \"b\", \"c\", \"a\"]) key=item\n          button press=pick(item) testId=`row-${{item}}`\n            text ({wide} ? `${{item}}${{item}}${{item}}` : item)\n")
            }),
            steps: walk(&[0, 1, 2, 1, 2, 0]),
            press: "row-a",
            rows_only: 10,
            refused_takes: vec![],
        },
        // A routed plan whose navigation key is bound to ordinary state under an outlet;
        // it has no region, since a region refuses a positioned outlet.
        Schedule {
            name: "routed",
            source: Box::new(|initial| {
                format!("routes nav\n  home \"/\"\ncomponent App\n  state step = \"{initial}\"\n  action go(v: string)\n    step = v\n  view\n    view navigationBack=\"back\"\n      view navigationKey=(step == \"1\" ? \"0\" : \"7\")\n        text \"go\" input=go testId=\"go\"\n        text step testId=\"row-a\"\n")
            }),
            steps: walk(&[0, 1, 2, 3, 2, 1, 0]),
            press: "row-a",
            rows_only: 2,
            refused_takes: vec![],
        },
        // A kept row whose text wraps to another line inside a scroll port: later rows'
        // frames and hit targets, the scroll maximum and the accessibility rows.
        Schedule {
            name: "wrap",
            source: Box::new(|initial| {
                head(initial)
                    + "      scroll height=60 width=80 testId=\"port\"\n        for item in [\"a\", \"b\", \"c\", \"d\"] key=item\n          button press=pick(item) testId=`row-${item}` aria-label=(step == \"1\" && item == \"b\" ? \"b, now a long label\" : item)\n            text (step == \"1\" && item == \"b\" ? \"b grows until it wraps\" : item)\n"
            }),
            steps: walk(&[0, 1, 0, 1, 2, 1]),
            press: "row-c",
            rows_only: 10,
            refused_takes: vec![],
        },
    ]
}

#[test]
fn kept_rows_equal_a_cold_build_on_everything_a_host_sees() {
    let mut failures = vec![];
    for s in schedules() {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&s))) {
            Ok(found) => failures.extend(found),
            Err(e) => failures.push(format!("{}\tpanicked: {}", s.name, panic_text(&e))),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

pub(crate) fn panic_text(e: &Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// A rows-only publication refused after its first rebuilt row, or a rows-only or
/// structural one refused by the scene's change, leaves everything a retry reads: the
/// retry's revision and every later frame equal a clean control's.
#[cfg(not(exact_native))]
#[test]
fn a_refused_rows_only_publication_retries_as_a_clean_control() {
    let schedule = schedules()
        .into_iter()
        .find(|s| s.name == "moved-then-changed")
        .unwrap();
    let mut failures = vec![];
    // Steps 1 to 2 update rows in place; 0 to 1 moves two rows.
    let seeds = [
        ("after the first row", "1", "2"),
        ("in the change", "1", "2"),
        ("in a structural change", "0", "1"),
    ];
    for (seed, from, to) in seeds {
        let plan = contract::compile(&(schedule.source)(from)).unwrap();
        let (mut control, mut seeded) = (booted(&plan), booted(&plan));
        for h in [&mut control, &mut seeded] {
            assert!(h.apply(&Op::Type("go", to.into())).contains("Accepted"));
        }
        match seed {
            "after the first row" => seeded.engine.view.sites.refuse_after_row = true,
            _ => seeded.engine.view.scene.refuse = true,
        }
        let refused = seeded.engine.take_revision();
        seeded.engine.view.sites.refuse_after_row = false;
        if refused.is_ok() {
            failures.push(format!(
                "{seed}: the seeded take was not refused: {refused:?}"
            ));
        }
        let bytes = |h: &mut Host| {
            let r = h.engine.take_revision();
            // Each construction issues its own document generation.
            let mut same = r.clone();
            if let Ok(Some(r)) = &mut same {
                r.header.generation = 0;
            }
            let text = serde_json::to_string(&same.ok()).unwrap();
            if let Ok(Some(r)) = r {
                h.scene.apply(&r).unwrap();
                let a =
                    Acknowledgement::new(r.header.session, r.header.revision, r.header.generation);
                assert_eq!(h.engine.acknowledge(a), Verdict::Accepted);
            }
            text
        };
        let (a, b) = (bytes(&mut control), bytes(&mut seeded));
        if a != b {
            failures.push(format!("{seed}: retry {b}\ncontrol {a}"));
        }
        for h in [&mut control, &mut seeded] {
            assert!(h.apply(&Op::Type("go", from.into())).contains("Accepted"));
            settle(h).unwrap();
        }
        if let Some(d) = first_difference(&seen(&mut seeded), &seen(&mut control)) {
            failures.push(format!("{seed}: after the next turn {d}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Each instrument refuses its seed: revision rows out of the comparison's order are
/// refused by the comparison of revisions, and a side row left out of the scene by the
/// comparison with a cold build alone.
#[cfg(not(exact_native))]
#[test]
fn the_instruments_refuse_their_seeds() {
    let schedule = schedules()
        .into_iter()
        .find(|s| s.name == "moved-then-changed")
        .unwrap();
    let unordered = run_seeded(&schedule, Seed::Unordered, true);
    assert!(
        unordered.iter().any(|f| f.contains("built from rows")),
        "{unordered:#?}"
    );
    let dropped = run_seeded(&schedule, Seed::DropRow, false);
    assert!(
        dropped.iter().any(|f| f.contains("cold build")),
        "{dropped:#?}"
    );
    // A structural revision built from the whole projection falls below the floor.
    let whole = run_seeded(&schedule, Seed::FullProjection, true);
    assert!(
        whole
            .iter()
            .any(|f| f.contains("revisions built from rows, at least")),
        "{whole:#?}"
    );
}

/// The real Notes plan, whose navigation root is an outlet and whose every visit's column
/// carries its key: each revision a press to the detail, a typed character, Back and a press
/// to another note build from the delta is the whole comparison's, byte for byte, and the
/// tables they update in place are the rebuild's. A press and Back create and remove the
/// detail's column and change the root's key and the entries.
#[cfg(not(exact_native))]
#[test]
fn notes_revisions_built_from_the_delta_equal_the_comparison() {
    let (checked, found) = notes_checked(Seed::None);
    assert!(found.is_empty(), "{found:#?}");
    assert!(checked >= 7, "{checked} revisions built from the delta");
    // Each press and Back published from the whole projection leaves only the replies'
    // and the typed character's revisions built from the delta.
    let (checked, _) = notes_checked(Seed::FullProjection);
    assert_eq!(
        checked, 0,
        "the seed publishes every revision from the projection"
    );
}

/// The revisions of Notes' press, type, Back, press and Back built from the delta and
/// compared, and each difference, on an engine with `seed`.
#[cfg(not(exact_native))]
fn notes_checked(seed: Seed) -> (usize, Vec<String>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/notes/app.contract");
    let plan = contract::compile_path(std::path::Path::new(path)).unwrap();
    let mut host = booted(&plan);
    host.engine.tests.check = Some((0, vec![]));
    host.engine.tests.seed = seed;
    let reply = |host: &mut Host, suffix: &str, body: &str| {
        let work = host.engine.take_work();
        let w = work.iter().find(|w| w.url.ends_with(suffix)).expect(suffix);
        let reply = Reply::Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        };
        assert_eq!(host.engine.deliver(&w.capability, reply), Verdict::Accepted);
        settle(host).unwrap();
    };
    let list = r#"[{"id":1,"title":"Note 1"},{"id":2,"title":"Note 2"},{"id":3,"title":"Note 3"}]"#;
    reply(&mut host, "/notes", list);
    let step = |host: &mut Host, op: Op| {
        assert!(host.apply(&op).contains("Accepted"), "{op:?}");
        settle(host).unwrap();
        assert_eq!(shown_agrees(host), None, "{op:?}");
    };
    step(&mut host, Op::Press("row-1"));
    reply(&mut host, "/notes/1", r#"{"id":1,"title":"Note 1"}"#);
    step(&mut host, Op::Type("title", "Note 1x".into()));
    step(&mut host, Op::Back);
    step(&mut host, Op::Press("row-2"));
    reply(&mut host, "/notes/2", r#"{"id":2,"title":"Note 2"}"#);
    step(&mut host, Op::Back);
    host.engine.tests.check.take().unwrap()
}

/// A grid holding a repeated row is admitted; a delivery of 4,097 rows needs 4,097
/// implicit rows, past the grid solver's 4,096 tracks. The delivery is refused, and its
/// turn keeps the solver's name for the author.
#[test]
fn a_delivery_a_solver_refuses_keeps_the_refusals_name() {
    let source = "type Row = {\n  id: number,\n}\n\nsource rows() -> Row[]:\n  url \"https://grid.example/rows\"\n\ncomponent Grid:\n  resource list = rows() as shape Row[] else empty()\n  view:\n    view display=\"grid\" width=101:\n      for r in list key=r.id:\n        view height=1\n";
    let plan = contract::compile(source).unwrap();
    let mut host = booted(&plan);
    let work = host.engine.take_work();
    let w = work.iter().find(|w| w.url.ends_with("/rows")).unwrap();
    let rows: Vec<String> = (1..=4097).map(|i| format!("{{\"id\":{i}}}")).collect();
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body: format!("[{}]", rows.join(",")).into_bytes(),
    };
    assert_eq!(
        host.engine.deliver(&w.capability, reply),
        Verdict::CommitRefused
    );
    let turn = host.engine.next_turn_index() - 1;
    assert_eq!(host.engine.refusal(turn), Some("layout.grid-track-limit"));
}

/// A pressed action that grows the same grid past 4,096 rows is refused, and its turn keeps
/// the solver's name, as a delivery's does.
#[test]
fn an_action_a_solver_refuses_keeps_the_refusals_name() {
    let source = "component Grid:\n  state rows = 1\n  action grow:\n    rows = 4097\n  view:\n    view:\n      button \"Grow\" press=grow testId=\"grow\"\n      view display=\"grid\" width=101:\n        for r in range(rows) key=r:\n          view height=1\n";
    let plan = contract::compile(source).unwrap();
    let mut host = booted(&plan);
    assert!(host.apply(&Op::Press("grow")).contains("CommitRefused"));
    let turn = host.engine.next_turn_index() - 1;
    assert_eq!(host.engine.refusal(turn), Some("layout.grid-track-limit"));
}

/// Opening a location through the root's `navigate` handler, onto a screen the solver
/// refuses, names the solver's refusal to the host, as opening it at launch does.
#[test]
fn an_open_a_solver_refuses_names_the_refusal() {
    let source = "routes nav:\n  home \"/\"\n  big \"/big\"\n\ncomponent Grid:\n  action receive(url: string):\n    nav = go(nav, url)\n  view:\n    main navigationKey=`${top(nav).id}` navigate=receive:\n      if top(nav).name == \"big\":\n        view display=\"grid\" width=101:\n          for r in range(4097) key=r:\n            view height=1\n";
    let plan = contract::compile(source).unwrap();
    let mut host = booted(&plan);
    let refusal = host.engine.open("/big").unwrap_err();
    assert_eq!(refusal.detail, "layout.grid-track-limit");
    let turn = host.engine.next_turn_index() - 1;
    assert_eq!(host.engine.refusal(turn), Some("layout.grid-track-limit"));
}

#[test]
fn compact_core_and_scene_match_cold_projection_across_open_edit_scroll_and_teardown() {
    let source = r##"
component ListApp
  state items = [1, 2, 3, 4, 5, 6, 7, 8]
  state selected = 0
  state shown = true
  action bump
    selected = selected + 1
  action reorder
    items = [8, 2, 9, 4, 5, 6, 7, 1, 10]
  action shrink
    items = [9, 4]
  action clear
    shown = false
  view
    column width="100%" height="100%" background-color="#ffffff"
      row padding=8 gap=6
        text `Selected: ${selected}` font-size=15 color="#111827" testId="header"
        button "Bump" press=bump testId="bump"
        button "Reorder" press=reorder testId="reorder"
        button "Shrink" press=shrink testId="shrink"
        button "Clear" press=clear testId="clear"
      if shown
        list height=200 overflow-y="auto" testId="list" width="100%"
          for i in items key=`k-${i}`
            row padding=6 gap=4 background-color="#f9fafb"
              text `Row ${i}` font-size=14 color="#111827"
              text `Sub ${i}` font-size=12 color="#6b7280"
"##;
    let plan = contract::compile(source).unwrap();
    let mut host = booted(&plan);
    assert_eq!(shown_agrees(&host), None, "initial open");

    #[cfg(debug_assertions)]
    crate::work_tests::in_place_equals_rebuild(&mut host.engine);
    for op in [
        Op::Press("bump"),
        Op::Press("bump"),
        Op::Press("reorder"),
        Op::Scroll("list"),
        Op::Press("shrink"),
        Op::Press("clear"),
    ] {
        assert!(host.apply(&op).contains("Accepted"), "{op:?}");
        settle(&mut host).unwrap();
        #[cfg(debug_assertions)]
        crate::work_tests::in_place_equals_rebuild(&mut host.engine);
        assert_eq!(shown_agrees(&host), None, "{op:?}");
    }
}

#[test]
fn seeded_rebuilt_rows_move_the_label_and_clear_only_the_scratch_node() {
    use exact_scene::{Label, PaintOrder, Sides};
    let label = String::from("renamed");
    let buffer = label.as_ptr();
    let mut now = Sides::default();
    now.labels.insert(7, (Label::default(), label));
    now.labels
        .insert(9, (Label::default(), String::from("other")));
    now.stacking
        .insert(7, (PaintOrder::new(7, 4, 0, 0), String::new()));
    let mut rows = Sides::default();
    let mut removed = Vec::new();
    let compared = crate::carried::diff_node_sides(
        7,
        true,
        &Sides::default(),
        &mut now,
        true,
        &mut rows,
        &mut removed,
    );
    assert_eq!(compared, 1);
    assert_eq!(rows.labels[&7].1, "renamed");
    assert_eq!(rows.labels[&7].1.as_ptr(), buffer);
    assert!(!now.labels.contains_key(&7));
    assert_eq!(now.labels[&9].1, "other");
    assert!(now.stacking.is_empty());
    assert!(rows.stacking.is_empty() && removed.is_empty());
}

#[test]
fn a_label_update_keeps_the_verified_rank() {
    use exact_scene::{Label, PaintOrder, Sides, Table};
    let mut held = Sides::default();
    held.stacking
        .insert(7, (PaintOrder::new(7, 4, 0, 0), String::new()));
    let mut fresh = Sides::default();
    fresh.labels.insert(7, (Label::default(), String::new()));
    for keep in [true, false] {
        let mut rows = Sides::default();
        let mut removed = Vec::new();
        let count = crate::carried::diff_node_sides(
            7,
            keep,
            &held,
            &mut fresh,
            false,
            &mut rows,
            &mut removed,
        );
        assert_eq!(rows.labels, fresh.labels);
        assert!(rows.stacking.is_empty());
        assert_eq!(removed.len(), usize::from(!keep));
        if !keep {
            assert_eq!(removed[0].table, Table::PaintOrder as u32);
        }
        assert_eq!(count, 1 + u64::from(!keep));
    }
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn hidden_bar_list_splices_compare_only_changed_rows() {
    let source = r#"routes nav
  home "/"
component App
  view
    main navigationKey=`${top(nav).id}`
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` navigationBar="none"
          header
            h2 "Inbox"
          list listStyle="none" testId="rows" virtualized=true estimated-item-height=36 width=320 height=180
            for i in range(200) key=i
              text `Message ${i}` height=36 testId=`item-${i}`
          column
            STATIC
"#;
    let mut counts = Vec::new();
    for size in [2, 140] {
        let s = source.replace(
            "STATIC",
            &vec!["text \"Still\""; size].join("\n            "),
        );
        let plan = contract::compile(&s).unwrap();
        let mut live = booted(&plan);
        let before = live.engine.table_work().unwrap();
        assert_eq!(live.apply(&Op::Scroll("rows")), "(Queued, Accepted)");
        settle(&mut live).unwrap();
        let after = live.engine.table_work().unwrap();
        counts.push((
            after.entries_compared - before.entries_compared,
            after.bytes_copied - before.bytes_copied,
            after.sites_projected - before.sites_projected,
        ));
        assert_eq!(shown_agrees(&live), None);
        crate::work_tests::in_place_equals_rebuild(&mut live.engine);
    }
    assert!(counts[0].0 > 0 && counts[0].2 > 0);
    assert_eq!(counts[0], counts[1]);
}

#[cfg(exact_native)]
#[test]
fn hidden_bar_list_recovery_and_later_disclosure_agree_with_a_walk() {
    let source = r#"routes nav
  home "/"
    detail "/detail"
component App
  state visible = false
  state offset = 0
  action reveal
    visible = true
  action open
    nav = push(nav, "/detail")
  action shift
    offset = offset + 1000
  view
    main navigationKey=`${top(nav).id}`
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` navigationBar=(visible ? "auto" : "none")
          header
            text entry.name role="heading" aria-level=1
          if entry.name == "home"
            button "Open" press=open testId="open"
            list listStyle="none" testId="rows" virtualized=true estimated-item-height=36 width=320 height=180
              for i in range(200) key=(offset+i)
                column height=36
                  text `Mail ${offset + i}`
          else
            button "Replace" press=shift testId="replace"
            button "Reveal" press=reveal testId="reveal"
"#;
    for refuse in [false, true] {
        let plan = contract::compile(source).unwrap();
        let mut live = booted(&plan);
        let mut full = booted(&plan);
        full.engine.tests.seed = Seed::FullProjection;
        for step in 0..7 {
            for h in [&mut live, &mut full] {
                let op = match step {
                    0 | 1 => {
                        let node = h.node("rows");
                        assert_eq!(
                            h.engine.post(Event::Scroll {
                                node,
                                motion: ScrollMotion::By(1080.),
                                position: None,
                            }),
                            Verdict::Queued
                        );
                        assert_eq!(h.engine.run(), Verdict::Accepted);
                        None
                    }
                    2 => Some(Op::Press("open")),
                    3 | 4 => Some(Op::Press("replace")),
                    5 => Some(Op::Press("reveal")),
                    _ => Some(Op::Back),
                };
                if let Some(op) = op {
                    assert_eq!(h.apply(&op), "(Queued, Accepted)", "step {step}");
                }
                if refuse && (step == 1 || step == 4) {
                    let header = h.engine.take_revision().unwrap().unwrap().header;
                    let ack =
                        Acknowledgement::new(header.session, header.revision, header.generation);
                    assert_eq!(h.engine.refuse(ack), Verdict::Accepted);
                }
                settle(h).unwrap();
                assert_eq!(shown_agrees(h), None);
                #[cfg(debug_assertions)]
                crate::work_tests::in_place_equals_rebuild(&mut h.engine);
            }
            assert_eq!(
                first_difference(&seen(&mut live), &seen(&mut full)),
                None,
                "step {step}"
            );
            let sides = live.scene.tables().sides;
            assert_eq!(
                sides.entries.len(),
                if (2..6).contains(&step) { 2 } else { 1 }
            );
            assert_eq!(sides.covered.is_empty(), step < 5, "step {step}");
        }
    }
}

#[cfg(exact_native)]
#[test]
fn hidden_bar_list_keeps_new_controls_selectors_and_menus() {
    // Replacing a direct child of the visit would rebuild the navigation row on every swap.
    let source = r#"routes nav
  home "/"
component App
  state name = "a"
  action swap
    name = (name == "a" ? "b" : "a")
  view
    main navigationKey=`${top(nav).id}` BACK
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` navigationBar="none" testId="visit" SCROLLER
          button "Swap" press=swap testId="swap"
          column
            for k in [name] key=k
              column
                link href="/" contextmenu=swap contextPopover="menu" testId="trigger"
                  text k
                NESTED testId="replacement"
                  text k
          column id="menu" popover="auto" role="menu" testId="menu"
            button popovertarget="actions"
              text "Actions"
            column id="actions" popover="auto" role="menu"
              button press=swap popovertarget="actions" popovertargetaction="hide"
                text "Replace"
"#;
    for (back, scroll, nested) in [
        ("", "", "column"),
        ("", "", "column navigationBack=\"exit\""),
        (
            "navigationBack=\"quit\"",
            "",
            "button id=\"quit\" press=swap",
        ),
        (
            "",
            "navigationScroll=\"list\"",
            "scroll id=\"list\" height=48",
        ),
    ] {
        let s = source
            .replace("BACK", back)
            .replace("SCROLLER", scroll)
            .replace("NESTED", nested);
        let plan = contract::compile(&s).unwrap();
        let mut live = booted(&plan);
        let mut full = booted(&plan);
        full.engine.tests.seed = Seed::FullProjection;
        for _ in 0..3 {
            for h in [&mut live, &mut full] {
                assert_eq!(h.apply(&Op::Press("swap")), "(Queued, Accepted)");
                settle(h).unwrap();
                assert_eq!(shown_agrees(h), None);
                #[cfg(debug_assertions)]
                crate::work_tests::in_place_equals_rebuild(&mut h.engine);
            }
            assert_eq!(
                first_difference(&seen(&mut live), &seen(&mut full)),
                None,
                "{nested}"
            );
            let sides = live.scene.tables().sides;
            assert_eq!(sides.context_menus.len(), 1);
            let menu = &sides.context_menus[&u64::from(live.node("trigger"))].0;
            assert_eq!(menu.target, live.node("menu"));
            assert_eq!(sides.chrome.len(), 2);
            let visit = &sides.chrome[&u64::from(live.node("visit"))].0;
            let replacement = live.node("replacement");
            assert_eq!(visit.back, if back.is_empty() { 0 } else { replacement });
            assert_eq!(
                visit.scroll,
                if scroll.is_empty() { 0 } else { replacement }
            );
        }
    }
}
