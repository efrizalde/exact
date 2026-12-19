use super::*;

#[test]
fn seeded_control_hooks_require_each_anchor_exactly_once() {
    let plan = contract::compile(
        &include_str!("../tests/fixtures/native-checkbox.contract")
            .replace("input=keep", "input=keep change=keep"),
    )
    .unwrap();
    let plan = Plan::new(&plan);
    let mut hooks = Hooks::for_plan(&plan, &plan, false, false);
    // A `for` holds the checkbox, so a removal retires it.
    assert!(hooks.removable);
    let rows = hooks.rows("dropPins(node);", false);
    assert!(rows
        .remove()
        .contains("controlDrop(node);dropPins(node);node.remove();"));
    hooks.removable = false;
    let rows = hooks.rows("dropPins(node);", false);
    assert!(rows.remove().contains("dropPins(node);node.remove();"));
    assert!(!rows.remove().contains("controlDrop("));
    for template in ["before", "/*control.visit*//*control.visit*/"] {
        assert!(parts(template, &[("visit", "")]).is_err());
    }
}

/// A page's markup and the control needs its publication receipt lists.
/// The manifest is the test's own.
fn published(state: &str, actions: &str, view: &str) -> (String, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = serde_json::json!({
        "name": "Control writer",
        "app": {"id": "dev.exact.fixture.control-writer", "name": "Control writer"},
    });
    std::fs::write(dir.path().join("app.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("app.contract"),
        format!("component App\n{state}{actions}  view\n    column\n{view}"),
    )
    .unwrap();
    let result = crate::build_unmeasured(&crate::Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let needs = result.result["control_needs"]["index.html"]["union"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .map(|p| p.as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let html = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap();
    (html, needs)
}

/// The control writer is linked by a control that writes and by nothing else
/// (LLP 1172.011.000 §7). Each seed adds the one fact that makes a control
/// write, and the same check then finds the writer.
#[test]
fn seeded_writer_is_linked_only_by_a_control_that_writes() {
    let writer = |html: &str| {
        ["function controlPublish(", "function controlRepair("]
            .map(|name| html.matches(name).count())
    };
    let count = "  state count = 0\n";
    let bump = "  action bump\n    count = count + 1\n";
    let shown = "      text `${count}` testId=\"shown\"\n";
    // A field whose only handler receives no value is the platform's alone.
    let (unread, _) = published(
        count,
        bump,
        &format!("      input blur=bump aria-label=\"Field\"\n{shown}"),
    );
    assert_eq!(writer(&unread), [0, 0], "{unread}");
    // A bound field on a page where no turn runs keeps its markup.
    let draft = "  state draft = \"kept\"\n";
    let (quiet, needs) = published(draft, "", "      input value=draft aria-label=\"Field\"\n");
    assert_eq!(writer(&quiet), [0, 0], "{quiet}");
    assert!(!quiet.contains("<script") && !quiet.contains(" readonly"));
    // Its receipt agrees with its markup on readonly.
    assert!(!needs.iter().any(|p| p == "readonly"), "{needs:?}");
    // A window rebuilds its rows, so an unread bound field in one stays readonly.
    let (windowed, needs) = published(
        draft,
        "",
        "      list virtualized=true estimated-item-height=40 listStyle=\"none\" display=\"block\" height=120 overflow-y=\"auto\"\n        for item in [1] key=item\n          row height=40\n            input value=draft aria-label=\"Field\"\n",
    );
    assert_eq!(writer(&windowed), [0, 0], "{windowed}");
    assert!(windowed.contains(" readonly"), "{windowed}");
    assert!(needs.iter().any(|p| p == "readonly"), "{needs:?}");
    // Seed: a reader receives the field's edits.
    let edit = "  action edit(value: string)\n    draft = value\n";
    let (read, _) = published(
        draft,
        edit,
        "      input input=edit aria-label=\"Field\"\n      text draft\n",
    );
    assert_eq!(writer(&read), [1, 1], "{read}");
    // Seed: a turn can change the bound value.
    let clear = "  action clear\n    draft = \"\"\n";
    let button = "      button press=clear\n        text \"Clear\"\n";
    let (turned, needs) = published(
        draft,
        clear,
        &format!("      input value=draft aria-label=\"Field\"\n{button}"),
    );
    assert_eq!(writer(&turned), [1, 1], "{turned}");
    assert!(turned.contains(" readonly"));
    assert!(needs.iter().any(|p| p == "readonly"), "{needs:?}");
}

#[test]
fn single_line_writer_follows_managed_controls() {
    let actions = "  state draft = \"\"\n  action edit(v: string)\n    draft = v\n";
    for (fields, single, direct) in [
        ("input value=draft input=edit", true, true),
        // A text field read only by `change` is outside admission: the reference writer.
        ("input value=draft change=edit", false, false),
        ("input value=draft input=edit\n      textarea", true, true),
        (
            "input value=draft input=edit\n      textarea value=draft input=edit",
            false,
            false,
        ),
        (
            "input value=draft input=edit\n      input type=\"checkbox\" checked=(draft == \"\")",
            false,
            false,
        ),
    ] {
        let fields = fields
            .lines()
            .map(|line| format!(r#"{line} aria-label="Field""#))
            .collect::<Vec<_>>()
            .join("\n");
        let source = format!("component App\n{actions}  view\n    column\n      {fields}\n");
        let plan = contract::compile(&source).unwrap();
        let plan = Plan::new(&plan);
        let hooks = Hooks::for_plan(&plan, &plan, false, false);
        assert_eq!(hooks.single_line(), single, "{fields}");
        assert_eq!(
            hooks.activation().unwrap().contains("function textSync("),
            direct,
            "{fields}"
        );
    }
}

/// A writer's parts only one fact a page's fields declare can reach, by the fact that selects
/// it (LLP 1172.011.000 §7), as a text field's writer prints it. A part another fact or another
/// carrier respells lists each spelling.
type Gated = [(&'static str, &'static [&'static [&'static str]])];

/// The reference writer's parts, which a page outside admission takes.
const REFERENCE: &Gated = &[
    (
        "removable",
        &[
            &["controlDrop(node);"],
            &["controlDrop(child);"],
            &["function controlDrop("],
            &["if(n._retired)return 'Dropped';"],
            &["if(!n.isConnected||!r.contains(n))return 'Dropped';"],
            &[
                "if(r.contains(n))controlRepair(n);",
                "if(r.contains(n)&&!(n._offer&&!run))controlRepair(n);",
            ],
            &["compositionstart',()=>{if(n._retired||!r.contains(n))return;"],
            &["if(n._retired||!r.contains(n)){n.composing=false;"],
            &["if(!n._hold||n._retired||!r.contains(n))return;"],
        ],
    ),
    ("disabled", &[&[":disabled"]]),
    ("inert", &[&["[inert],[inert] *"]]),
    ("change", &[&["if(e.type==='change')n._owed=false;"]]),
    (
        "unread_row",
        &[
            &["if(!n._input&&!n._change){if("],
            &["if(n._input||n._change){"],
            &["continue;}controlRepair(n);}"],
        ],
    ),
    (
        "many",
        &[
            &["const active=document.activeElement,pending=[];let last;"],
            &["if(n===active)last=item;else pending.push(item);"],
            &["if(last)pending.push(last);"],
        ],
    ),
];

/// The admitted writer's carriers (LLP 1172.011.000 §9), by what each respells.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Carrier {
    /// Single-line fields read at `input`, found by query: saves's page.
    Line,
    /// The same writer where the page's one field is addressed by its node.
    Node,
    /// A multi-line field: the shared carrier, which holds a focused draft.
    Multi,
    /// A single-line field read at `input` and at `change`: the shared carrier, which settles
    /// an offer. Its door carries every node's press and is whole, as is the door of a writer
    /// that also delivers to a discrete control; such a writer spells the rest as `Multi` does.
    Offer,
    /// The offer carrier where the change reader's field binds no value. No admitted plan has
    /// one (a read field that binds nothing is outside admission), so the hooks are set by hand.
    Unbound,
}
use Carrier::{Line, Multi, Node, Offer, Unbound};

/// One rendering of a carrier: whether a press is recorded beside its edits, so the recorder
/// samples and the drain delivers, and whether its history return is the startup snapshot.
#[derive(Clone, Copy, Debug)]
struct Render {
    carrier: Carrier,
    press: bool,
    startup: bool,
}

fn line(r: Render) -> bool {
    matches!(r.carrier, Line | Node)
}

fn shared(r: Render) -> bool {
    !line(r)
}

/// The startup snapshot, which the shared carrier also links as its only history return.
fn snapshot(r: Render) -> bool {
    shared(r) || r.startup
}

/// One site a fact gates: the facts that select it, its text, and the renderings that carry it.
type Site = (&'static [&'static str], &'static str, fn(Render) -> bool);

const REMOVABLE: &[&str] = &["removable"];
const DISABLED: &[&str] = &["disabled"];
const INERT: &[&str] = &["inert"];
const CLOSED: &[&str] = &["disabled", "inert"];
const UNREAD: &[&str] = &["unread_row"];
const MANY: &[&str] = &["many"];

/// Every site of the admitted writer, its recorder and its drain that a fact gates, once for
/// each spelling a carrier gives it. A site two facts select is listed under both.
#[rustfmt::skip]
const ADMITTED: &[Site] = &[
    // Retirement, and the guards that ask whether a field has left the page.
    (REMOVABLE, "controlDrop(node);", |_| true),
    (REMOVABLE, "controlDrop(child);", |_| true),
    (REMOVABLE, "function controlDrop(", |_| true),
    (REMOVABLE, "if(n._retired||!r.isConnected||!r.contains(n))return 'Dropped';", line),
    (REMOVABLE, "if(n._retired)return 'Dropped';if(!n.isConnected||!r.contains(n))return 'Dropped';", |r| r.carrier == Multi),
    (REMOVABLE, "finally{if(!n._retired)controlRepair(n);}", line),
    (REMOVABLE, "if(r.contains(n))controlRepair(n);", |r| r.carrier == Multi),
    (REMOVABLE, "n._hold=false;if(!n._retired)controlRepair(n);}", line),
    (REMOVABLE, "if(!n.composing||n._retired)return;", line),
    (REMOVABLE, "compositionstart',()=>{if(n._retired||!r.contains(n))return;", |r| matches!(r.carrier, Multi | Unbound)),
    (REMOVABLE, "if(n._retired||!r.contains(n)){n.composing=false;", |r| matches!(r.carrier, Multi | Unbound)),
    (REMOVABLE, "compositionstart',()=>{if(!controlLive(n))return;", |r| r.carrier == Offer),
    (REMOVABLE, "if(!controlLive(n)){n.composing=false;", |r| r.carrier == Offer),
    (REMOVABLE, "function controlLive(n){", |r| r.carrier == Offer),
    (REMOVABLE, "function controlRelease(n){if(!n._hold||n._retired||!r.contains(n))return;", |r| r.carrier == Multi),
    (REMOVABLE, "function controlRelease(n){if(n._hold&&controlLive(n)){", |r| r.carrier == Offer),
    (REMOVABLE, "function controlRelease(n){if(n._hold&&!n._retired&&r.contains(n)){", |r| r.carrier == Unbound),
    (REMOVABLE, "if(n._offer&&!n._retired&&r.contains(n))controlEnd(n);", |r| matches!(r.carrier, Offer | Unbound)),
    // The closed door, adoption's closed test, and the sample's.
    (DISABLED, "if(n.matches(':disabled'))return controlRepair(n),'Dropped';", |r| line(r) || r.carrier == Multi),
    (DISABLED, ",disabled=n.matches(':disabled');", |r| r.carrier == Line),
    (DISABLED, "const disabled=n.matches(':disabled'),cold=", shared),
    (DISABLED, "if(!n.matches(':disabled'))readers.set(", |r| r.carrier == Node && r.press),
    (INERT, "if(n.matches('[inert],[inert] *'))return controlRepair(n),'Dropped';", |r| line(r) || r.carrier == Multi),
    (INERT, ",disabled=n.matches('[inert],[inert] *');", |r| r.carrier == Line),
    (INERT, "const disabled=n.matches('[inert],[inert] *'),cold=", shared),
    (INERT, "if(!n.matches('[inert],[inert] *'))readers.set(", |r| r.carrier == Node && r.press),
    (CLOSED, "p.value===n.defaultValue||disabled;", |r| r.carrier != Node),
    (CLOSED, "if(!disabled)readers.set(", |r| r.carrier != Node && r.press),
    // The tests that a control has a reader: the door, adoption, the sample, the returns.
    (UNREAD, "if(!run)return 'Dropped';", line),
    (UNREAD, "if(!n._input)controlRepair(n);else ", |r| r.carrier == Line),
    (UNREAD, "const cold=!read||", |r| r.carrier == Line),
    (UNREAD, "if(read)readers.set(", |r| line(r) && r.press),
    (UNREAD, ",reader=n._input||n._change;", shared),
    (UNREAD, "held=!cold&&reader&&", shared),
    (UNREAD, "if(cold||!reader){", shared),
    (UNREAD, "if(reader)readers.set(", |r| shared(r) && r.press),
    (UNREAD, "if(n._input||n._change){", snapshot),
    (UNREAD, "continue;}controlRepair(n);}", snapshot),
    // The focused field last: the recorder's sample, the drain, activation, each history return.
    (MANY, "const active=document.activeElement;let last;", |r| r.press),
    (MANY, "if(n===active)last=n;else edit(n);", |r| r.press),
    (MANY, "if(last)edit(last);", |r| r.press),
    (MANY, "[...staged].sort(([a],[b])=>(a===focus)-(b===focus))", |r| r.press),
    (MANY, "items.sort(([a],[b])=>!!a._hold-!!b._hold)", |r| r.carrier != Node && !r.press),
    (MANY, "const active=document.activeElement,rows=[];", |r| r.carrier == Line),
    (MANY, "rows.push([n,p]);", |r| r.carrier == Line),
    (MANY, "rows.sort(([a],[b])=>(a===active)-(b===active))", |r| r.carrier == Line),
    (MANY, "const active=document.activeElement,pending=[];let last;", snapshot),
    (MANY, "if(n===active)last=item;else pending.push(item);", snapshot),
    (MANY, "if(last)pending.push(last);", snapshot),
];

/// The table's sites a script links, in any carrier's spelling.
fn linked(script: &str) -> Vec<&'static str> {
    let sites = ADMITTED.iter().filter(|site| script.contains(site.1));
    sites.map(|site| site.1).collect()
}

/// The sites a fact forced true selects in one rendering.
fn selects(fact: &str, render: Render) -> Vec<&'static str> {
    let sites = ADMITTED.iter();
    let sites = sites.filter(|(facts, _, on)| facts.contains(&fact) && on(render));
    sites.map(|site| site.1).collect()
}

/// Whether a script links a part in any of its spellings.
fn links(script: &str, part: &[&str]) -> bool {
    part.iter().any(|spelling| script.contains(spelling))
}

/// The facts some of whose parts a script links.
fn gated(table: &Gated, script: &str) -> Vec<&'static str> {
    table
        .iter()
        .filter(|(_, parts)| parts.iter().any(|part| links(script, part)))
        .map(|(fact, _)| *fact)
        .collect()
}

/// A fact's parts a script does not link, by their first spelling.
fn missing(table: &Gated, fact: &str, script: &str) -> Vec<&'static str> {
    let (_, parts) = table.iter().find(|(name, _)| *name == fact).unwrap();
    parts
        .iter()
        .filter(|part| !links(script, part))
        .map(|part| part[0])
        .collect()
}

fn fixture(name: &str) -> (String, exact_plan::Plan) {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../apps/web-fixture")
        .join(name);
    let dir = tempfile::tempdir().unwrap();
    let result = crate::build_unmeasured(&crate::Build {
        app: app.clone(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap();
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    (html, contract::compile(&source).unwrap())
}

/// What a page outside admission links for its controls under `hooks`: the reference writer,
/// its history return and its rows.
fn writer(hooks: &Hooks) -> String {
    let rows = hooks.rows("", false);
    [
        hooks.activation().unwrap(),
        hooks.bootstrap(true, false).unwrap(),
        rows.listeners.clone(),
        rows.remove(),
        rows.drop_child().to_owned(),
    ]
    .concat()
}

/// The hooks of an admitted page in one rendering, as its publication sets them.
fn admitted(plan: &Plan, render: Render) -> Hooks {
    let mut hooks = Hooks::for_plan(plan, plan, false, false);
    assert!(!hooks.ordinary, "the page is admitted");
    (hooks.presses, hooks.cold_ime) = (render.press, true);
    let carrier = match render.carrier {
        Node => {
            hooks.text_node = Some(0);
            Line
        }
        Unbound => {
            hooks.bound_change = false;
            Offer
        }
        carrier => carrier,
    };
    let read = match (hooks.input_text(), hooks.single_line()) {
        (true, _) => Line,
        (false, true) => Offer,
        (false, false) => Multi,
    };
    assert_eq!(
        read, carrier,
        "the plan takes the carrier it is rendered as"
    );
    hooks
}

/// What an admitted page of `plan` links for its controls in one rendering: the recorder and
/// the drain, the writer, its history return and its rows, which all take the same facts.
fn admitted_writer(plan: &Plan, hooks: &Hooks, render: Render) -> String {
    let rows = hooks.rows("", false);
    let mut recorder = String::new();
    let mut cold = ColdControls::default();
    (cold.press, cold.reader) = (render.press, true);
    cold.cut(plan, hooks);
    cold_doors(&mut recorder, cold, &[], true, false);
    [
        recorder,
        cold.activation(),
        hooks.activation().unwrap(),
        hooks.bootstrap(render.startup, false).unwrap(),
        rows.listeners.clone(),
        rows.remove(),
        rows.drop_child().to_owned(),
    ]
    .concat()
}

const SEEDS: [(&str, fn(&mut Hooks)); 6] = [
    ("removable", |hooks| hooks.removable = true),
    ("disabled", |hooks| hooks.disabled = true),
    ("inert", |hooks| hooks.inert = true),
    ("change", |hooks| hooks.change = true),
    ("unread_row", |hooks| hooks.unread_row = true),
    ("many", |hooks| hooks.many = true),
];

/// With no fact forced the reference writer links none of the table's parts. Each seed forces
/// one of the table's facts true, and the same check finds every one of that fact's parts, and
/// no other fact's, in the writer the hooks then render.
fn seeded(table: &Gated, hooks: impl Fn() -> Hooks) {
    assert_eq!(gated(table, &writer(&hooks())), Vec::<&str>::new());
    for (fact, force) in SEEDS {
        let mut hooks = hooks();
        force(&mut hooks);
        let script = writer(&hooks);
        assert_eq!(
            missing(table, fact, &script),
            Vec::<&str>::new(),
            "{fact} forced true"
        );
        assert_eq!(
            gated(table, &script),
            [fact],
            "{fact} forced true links no other fact's part"
        );
    }
}

/// One carrier of the admitted writer, in each rendering. With no fact forced it links no site
/// of the table. Each fact forced true links every site the table gives it in that rendering
/// and no other. Then the seeds, in the unsafe direction: each of those sites' text is taken out
/// of the emitted writer in turn, and the same check no longer finds it. Returns the count of
/// seeds, each refused.
fn seeded_carrier(plan: &Plan, carrier: Carrier) -> usize {
    let mut refused = 0;
    for (press, startup) in [(true, true), (true, false), (false, true), (false, false)] {
        // The one node's history return is never the startup snapshot.
        if carrier == Node && startup {
            continue;
        }
        let render = Render {
            carrier,
            press,
            startup,
        };
        let plain = admitted_writer(plan, &admitted(plan, render), render);
        assert_eq!(linked(&plain), Vec::<&str>::new(), "{render:?}");
        for (fact, force) in SEEDS {
            let selected = selects(fact, render);
            if selected.is_empty() {
                continue;
            }
            let mut hooks = admitted(plan, render);
            force(&mut hooks);
            let script = admitted_writer(plan, &hooks, render);
            assert_eq!(linked(&script), selected, "{fact} forced true, {render:?}");
            for site in &selected {
                let cut = script.replace(site, "");
                let rest: Vec<_> = selected.iter().filter(|s| *s != site).copied().collect();
                assert_eq!(linked(&cut), rest, "{fact} without {site:?}, {render:?}");
                assert_ne!(
                    linked(&cut),
                    selected,
                    "{fact} without {site:?}, {render:?}"
                );
                refused += 1;
            }
        }
    }
    refused
}

/// saves has one field, never removed, disabled or made inert, and read by `input`. Its page
/// links none of the gated parts. Each seed forces one fact true on saves's own plan, and the
/// same check finds every one of that fact's parts, and no other fact's, in the writer the
/// hooks then render: saves's own, which is the admitted writer (LLP 1172.011.000 §9) in each
/// rendering of its carrier, and the reference writer a page outside admission takes.
#[test]
fn seeded_saves_links_no_part_its_field_cannot_reach() {
    let (html, compiled) = fixture("saves");
    assert_eq!(linked(&html), Vec::<&str>::new());
    assert_eq!(gated(REFERENCE, &html), Vec::<&str>::new());
    let plan = Plan::new(&compiled);
    // The seeds in the unsafe direction, each refused: a site taken out of each rendering.
    assert_eq!([Line, Node].map(|c| seeded_carrier(&plan, c)), [102, 27]);
    let reference = || {
        let mut hooks = Hooks::for_plan(&plan, &plan, false, false);
        hooks.ordinary = true;
        hooks
    };
    seeded(REFERENCE, reference);
    // With `change` also true, the finally-repair keeps an awaited offer: its second spelling.
    let mut hooks = reference();
    (hooks.removable, hooks.change) = (true, true);
    let script = writer(&hooks);
    assert!(script.contains("if(r.contains(n)&&!(n._offer&&!run))controlRepair(n);"));
    assert_eq!(missing(REFERENCE, "removable", &script), Vec::<&str>::new());
    assert_eq!(gated(REFERENCE, &script), ["removable", "change"]);
}

/// The admitted writer's shared carrier, whose sites the same facts select: a multi-line field,
/// and a single-line field read at `input` and at `change`. Each page links none of them, and
/// each seed links its fact's and no other's.
#[test]
fn seeded_shared_carrier_links_no_part_its_field_cannot_reach() {
    let state = "  state draft = \"A\"\n  state sent = \"\"\n";
    let actions = "  action edit(v: string)\n    draft = v\n  action send\n    sent = draft\n";
    let send = "      button press=send\n        text \"Send\"\n      text sent\n";
    let mut refused = vec![];
    for (field, carriers) in [
        ("textarea value=draft input=edit", &[Multi][..]),
        (
            "input value=draft input=edit change=edit",
            &[Offer, Unbound],
        ),
    ] {
        let view = format!("      {field} aria-label=\"Draft\"\n{send}");
        let (html, _) = published(state, actions, &view);
        assert!(html.contains("function controlAdopt("), "{html}");
        assert_eq!(linked(&html), Vec::<&str>::new());
        let source = format!("component App\n{state}{actions}  view\n    column\n{view}");
        let compiled = contract::compile(&source).unwrap();
        let plan = Plan::new(&compiled);
        refused.extend(carriers.iter().map(|c| seeded_carrier(&plan, *c)));
    }
    // The seeds in the unsafe direction, each refused, by carrier.
    assert_eq!(refused, [104, 96, 92]);
}

/// The selector of the recorder's text sample in a page's markup.
fn sampled(html: &str) -> &str {
    let (_, rest) = html
        .split_once("const sample=except=>{")
        .expect("the page has an ordered recorder");
    let (_, rest) = rest.split_once("r.querySelectorAll('").unwrap();
    rest.split_once("')").unwrap().0
}

/// The recorder's text sample names a checkbox or a range to exclude, and a multi-line field to
/// include, exactly where the plan has such an element (LLP 1172.011.000 §9). A recorder built
/// without the cut samples every kind of field in order, and only a routed one hands its sample
/// to activation.
#[test]
fn recorder_samples_the_kinds_of_field_its_plan_has() {
    let state =
        "  state draft = \"A\"\n  state note = \"B\"\n  state on = false\n  state level = 5\n  state pick = \"a\"\n  state sent = \"\"\n";
    let actions = "  action edit(v: string)\n    draft = v\n  action write(v: string)\n    note = v\n  action flip(v: bool)\n    on = v\n  action slide(v: number)\n    level = v\n  action choose(v: string)\n    pick = v\n  action send\n    sent = draft\n";
    let send = "      button press=send\n        text \"Send\"\n      text sent\n";
    let line = "      input value=draft input=edit aria-label=\"Draft\"\n";
    let area = "      textarea value=note input=write aria-label=\"Note\"\n";
    let checkbox = "      input type=\"checkbox\" checked=on input=flip aria-label=\"On\"\n";
    let range =
        "      input type=\"range\" value=level min=0 max=9 input=slide aria-label=\"Level\"\n";
    let select = "      select value=pick input=choose aria-label=\"Pick\"\n        option \"A\" value=\"a\"\n        option \"B\" value=\"b\"\n";
    const NOT_TEXT: &str = "input:not([type=checkbox],[type=range])";
    for (fields, selector) in [
        (vec![line], "input".to_owned()),
        (vec![line, select], "input".to_owned()),
        (vec![area], "input,textarea".to_owned()),
        (vec![line, area], "input,textarea".to_owned()),
        (vec![line, checkbox], NOT_TEXT.to_owned()),
        (vec![line, range], NOT_TEXT.to_owned()),
        (vec![area, checkbox], format!("{NOT_TEXT},textarea")),
        (
            vec![line, area, range, select],
            format!("{NOT_TEXT},textarea"),
        ),
    ] {
        let view = format!("{}{send}", fields.concat());
        let (html, _) = published(state, actions, &view);
        let source = format!("component App\n{state}{actions}  view\n    column\n{view}");
        let plan = contract::compile(&source).unwrap();
        assert!(!admission::outside(&Plan::new(&plan)), "{view}");
        assert_eq!(sampled(&html), selector, "{view}");
        assert!(!html.contains("r._sample?.()"), "no router, no handoff");
    }
    // The default is the uncut recorder: every term, and the focused field last.
    let mut cold = ColdControls::default();
    (cold.press, cold.reader) = (true, true);
    let mut uncut = String::new();
    cold_doors(&mut uncut, cold, &[], true, false);
    assert_eq!(sampled(&uncut), format!("{NOT_TEXT},textarea"));
    assert!(
        uncut.contains("if(n===active)last=n;else edit(n);"),
        "{uncut}"
    );
    let handoff = "r._sample?.();let acts=new Map();";
    assert!(!cold.activation().contains(handoff));
    cold.routed = true;
    assert!(cold.activation().contains(handoff));
}

/// The binding graph is selected by a control only the row patcher writes, or by a component's
/// local state that can unmount, not by a text field alone. clock's only control is a read text field, and its page links no row builder; a page
/// with a checkbox does. Seed: selecting by every control that writes selects the graph for clock.
#[test]
fn seeded_text_field_alone_links_no_binding_graph() {
    let builders = |html: &str| {
        [
            "function region(",
            "function kept(",
            "function shapeSameInputs(",
        ]
        .map(|builder| html.contains(builder))
    };
    let (clock, compiled) = fixture("clock");
    assert_eq!(builders(&clock), [false; 3]);
    let (checkbox, _) = published(
        "  state on = false\n",
        "  action flip\n    on = !on\n",
        "      input type=\"checkbox\" checked=on aria-label=\"On\"\n      button press=flip\n        text \"Flip\"\n",
    );
    // A shape's records link the input comparison; this page has none.
    assert_eq!(builders(&checkbox), [true, true, false], "{checkbox}");
    let plan = Plan::new(&compiled);
    assert!(!crate::bindings::selection(&plan).1);
    assert!(crate::bindings::selection_by(&plan, crate::projection::nodes::controlled).1);
    // A component's local state under an `if` lives in its instance, which the graph keeps and
    // retires with the arm. Seed: selecting by a discrete control alone leaves it to the session.
    let editor = contract::compile(&page(
        "",
        "      if shown\n        Editor()\n",
        "component Editor\n  state draft = \"A\"\n  action edit(v: string)\n    draft = v\n  view\n    input value=draft input=edit aria-label=\"Draft\"\n",
    ))
    .unwrap();
    let editor = Plan::new(&editor);
    assert!(crate::bindings::selection(&editor).1);
    assert!(!crate::bindings::selection_by(&editor, crate::projection::nodes::discrete_control).1);
}

const NOTE_SOURCES: &str = "type Note = {\n  id: string,\n  title: string,\n}\n\nsource rename(title: string) -> Note:\n  url \"https://feed.example/notes\"\n  method \"PATCH\"\n  body json\n\nsource load() -> Note:\n  url \"https://feed.example/note\"\n\n";
const FIELD: &str = "input value=draft input=edit aria-label=\"Draft\"";

/// A page of one component around `view`, with a toggle and a lock to condition on, and, on a
/// page with no routes, a mutation and a resource. A routed release lowers inputs only on a page
/// with no mutation.
fn page(routes: &str, view: &str, components: &str) -> String {
    let (sources, requests, send) = if routes.is_empty() {
        (
            NOTE_SOURCES,
            "  mutation saved as shape Note\n  resource note = load() as shape Note else empty()\n",
            "  action send\n    send saved = rename(draft)\n",
        )
    } else {
        ("", "", "")
    };
    format!(
        "{routes}{sources}component App\n  state draft = \"A\"\n  state shown = true\n  state locked = false\n{requests}  derive open = draft != \"x\"\n  action edit(v: string)\n    draft = v\n  action toggle\n    shown = !shown\n    locked = !locked\n{send}  view\n    column\n      button press=toggle\n        text \"Toggle\"\n{view}{components}"
    )
}

/// The five facts, read from `Hooks::for_plan` over the plan the emitter writes rows from: a
/// routed release lowers its inputs (`routes::lowered_inputs`), any other page writes the
/// authored plan.
fn facts(source: &str, fragment: bool, development: bool) -> [bool; 5] {
    let compiled = contract::compile_inline(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    let mut plan = Plan::new(&compiled);
    plan.facts.development = development;
    let hooks = if plan.router.is_some() {
        let mut rows = plan.selection();
        rows.facts.route_inputs = crate::routes::lowered_inputs(&plan, development);
        Hooks::for_plan(&plan, &rows, false, fragment)
    } else {
        Hooks::for_plan(&plan, &plan, false, fragment)
    };
    assert!(hooks.selected, "{source}");
    [
        hooks.removable,
        hooks.many,
        hooks.disabled,
        hooks.inert,
        hooks.unread_row,
    ]
}

/// Each fact is read from the page's structure and is false only where the structure makes its
/// parts unreachable: what a region's condition reads is never asked.
#[test]
fn structural_facts_read_each_page_shape() {
    let under = |head: &str| format!("      {head}\n        {FIELD}\n");
    let editor = "component Editor\n  state draft = \"A\"\n  action edit(v: string)\n    draft = v\n  view\n    input value=draft input=edit aria-label=\"Draft\"\n";
    let window = format!("      list virtualized=true estimated-item-height=40 listStyle=\"none\" display=\"block\" height=120 overflow-y=\"auto\"\n        for item in [1] key=item\n          row height=40\n            {FIELD}\n");
    let tabs = "routes nav\n  tab home \"/\"\n  tab other \"/other\"\n\n";
    let select = "      select value=draft input=edit aria-label=\"Choice\"\n        option \"A\" value=\"A\"\n        option \"B\" value=\"B\"\n";
    let unread = "      input value=draft readonly=false aria-label=\"Unread\"\n";
    let one = format!("      {FIELD}\n");
    // [removable, many, disabled, inert, unread_row]
    #[rustfmt::skip]
    let shapes: Vec<(&str, String, bool, bool, [bool; 5])> = vec![
        ("one unconditional field", page("", &one, ""), false, false, [false, false, false, false, false]),
        ("the same field in a fragment", page("", &one, ""), true, false, [true, true, true, true, false]),
        ("if over state", page("", &under("if shown"), ""), false, false, [true, true, false, false, false]),
        ("if over a derive", page("", &under("if open"), ""), false, false, [true, true, false, false, false]),
        ("match over a mutation's slot", page("", &format!("      match saved\n        case none\n          {FIELD}\n        case some(n)\n          text n.title\n"), ""), false, false, [true, true, false, false, false]),
        ("if not pending(mutation)", page("", &under("if !pending(saved)"), ""), false, false, [true, true, false, false, false]),
        ("if failed(mutation)", page("", &under("if failed(saved)"), ""), false, false, [true, true, false, false, false]),
        ("if pending(resource with no arguments)", page("", &under("if pending(note)"), ""), false, false, [true, true, false, false, false]),
        ("for over an unchanging list", page("", &format!("      for i in [1, 2] key=i\n        {FIELD}\n"), ""), false, false, [true, true, false, false, false]),
        ("a list window", page("", &window, ""), false, false, [true, true, false, false, false]),
        ("two unconditional fields", page("", &format!("{one}{one}"), ""), false, false, [false, true, false, false, false]),
        ("a component once, unconditionally", page("", "      Editor()\n", editor), false, false, [false, false, false, false, false]),
        ("a component at two sites", page("", "      Editor()\n      Editor()\n", editor), false, false, [false, true, false, false, false]),
        ("a component under if", page("", "      if shown\n        Editor()\n", editor), false, false, [true, true, false, false, false]),
        ("a disabled property", page("", &format!("      {FIELD} disabled=locked\n"), ""), false, false, [false, false, true, false, false]),
        ("an inert property", page("", &format!("      column inert=locked\n        {FIELD}\n"), ""), false, false, [false, false, false, true, false]),
        ("an unread editable field", page("", unread, ""), false, false, [false, false, false, false, true]),
        ("a routed text field, release", page(tabs, &one, ""), false, false, [true, true, false, true, false]),
        // One routed select is admitted (LLP 1172.011.000 §9) and keeps its reader. Beside a
        // second control on its slot the page is outside admission, and release lowers both.
        ("a routed select, release", page(tabs, select, ""), false, false, [true, true, false, true, false]),
        ("two routed selects on one slot, release", page(tabs, &format!("{select}{select}"), ""), false, false, [true, true, false, true, true]),
        ("a routed select, development", page(tabs, select, ""), false, true, [true, true, false, true, false]),
    ];
    let mut wrong = vec![];
    for (name, source, fragment, development, expected) in &shapes {
        let read = facts(source, *fragment, *development);
        if read != *expected {
            wrong.push(format!("{name}: expected {expected:?}, read {read:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Whether this test's own walk finds a node held by a conditional construct: a router, a region
/// arm among its ancestors, or a list window.
fn held(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    let mut at = (node.parent, node.arm);
    loop {
        match at {
            (_, Some(_)) => return true,
            (Some(id), None) => {
                let parent = plan.node(id);
                at = (parent.parent, parent.arm);
            }
            (None, None) => break,
        }
    }
    plan.router.is_some() || crate::list_window::contains_node(plan, node)
}

/// A page's judgement: none when it links no control writer; whether it links retirement; an
/// error when it does not while this test's walk finds a managed control a conditional construct
/// holds.
fn retired(plan: &Plan, html: &str) -> Option<Result<bool, ()>> {
    if !html.contains("function controlRepair(") {
        return None;
    }
    if html.contains("function controlDrop(") {
        return Some(Ok(true));
    }
    let conditional = plan.view_nodes().any(|(site, node)| {
        crate::regions::included(plan, node.parent, node.arm)
            && row_kind(plan, site, &node) != 0
            && held(plan, &node)
    });
    Some(if conditional { Err(()) } else { Ok(false) })
}

/// The judgement refuses a page whose field an `if` holds once its retirement is taken out, as a
/// writer that read the fact from what the condition reads would print it.
#[test]
fn seeded_judgement_refuses_a_held_field_without_retirement() {
    let state = "  state draft = \"A\"\n  state shown = true\n";
    let actions = "  action edit(v: string)\n    draft = v\n  action hide\n    shown = false\n";
    let view = format!(
        "      if shown\n        {FIELD}\n      button press=hide\n        text \"Hide\"\n"
    );
    let (html, _) = published(state, actions, &view);
    let compiled = contract::compile(&format!(
        "component App\n{state}{actions}  view\n    column\n{view}"
    ))
    .unwrap();
    let plan = Plan::new(&compiled);
    assert_eq!(retired(&plan, &html), Some(Ok(true)));
    let seeded = html.replace("function controlDrop(", "function controlKept(");
    assert_eq!(retired(&plan, &seeded), Some(Err(())));
}

/// What only activation's adoption links in the reference writer: the list of the controls the
/// first turn adopts, its delivery, the release of a focused draft and the hold it tests.
const ADOPTION: [&str; 4] = ["controlEarly", "controlActivate", "controlRelease", "_hold"];

/// The names of `ADOPTION` a script links.
fn adopts(script: &str) -> Vec<&'static str> {
    let linked = ADOPTION.iter().filter(|name| script.contains(**name));
    linked.copied().collect()
}

/// A page outside admission links activation's adoption exactly where its cold document mounts
/// a managed control (LLP 1172.011.000 §9): a control mounted later is mounted fresh, and
/// adoption takes only what the first turn finds in the markup. The repeated field puts each
/// page outside admission. One document mounts the fields; its twin holds them under a
/// condition false at the start; a third mounts only a checkbox beside the held fields, which
/// adoption still takes; a fourth holds fields read at `change` as well, whose writer tests the
/// hold only where activation can set it. Seeds of the publisher, each refused by what the
/// page's script links: the fact forced the other way on each page's own hooks, so a mounting
/// page mounts none and a holding page mounts one; then an unknown document and one that
/// mounts a read control, which keep adoption. An admitted page keeps reading its own fact.
#[test]
fn seeded_reference_writer_adopts_only_what_its_cold_document_mounts() {
    let state = "  state draft = \"A\"\n  state shown = false\n  state on = false\n";
    let actions = "  action edit(v: string)\n    draft = v\n  action show\n    shown = true\n  action flip(v: bool)\n    on = v\n";
    let show = "      button press=show\n        text \"Show\"\n";
    let fields = |indent: &str| format!("{indent}for i in [1, 2] key=i\n{indent}  {FIELD}\n");
    let held = format!("      if shown\n{}", fields("        "));
    let checkbox = "      input type=\"checkbox\" checked=on input=flip aria-label=\"On\"\n";
    let plan = |view: &str| {
        let source = format!("component App\n{state}{actions}  view\n    column\n{view}");
        contract::compile(&source).unwrap()
    };
    let linked = |plan: &Plan, ordinary: bool, known: bool, mounted: bool, mounted_reader: bool| {
        let mut hooks = Hooks::for_plan(plan, plan, false, false);
        assert!(hooks.ordinary, "the page is outside admission");
        hooks.ordinary = ordinary;
        let mut cold = ColdControls::default();
        (cold.mounted, cold.mounted_reader) = (mounted, mounted_reader);
        hooks.fresh_only(known, cold);
        let script = writer(&hooks) + &hooks.rows("", false).record;
        (hooks.activates_early(), adopts(&script))
    };
    let both = held.replace("input=edit", "input=edit change=edit");
    let mut refused = 0;
    for (name, view, mounts) in [
        ("mounted", format!("{}{show}", fields("      ")), true),
        ("held", format!("{held}{show}"), false),
        ("beside a checkbox", format!("{checkbox}{held}{show}"), true),
        ("held, read at change", format!("{both}{show}"), false),
    ] {
        let (html, _) = published(state, actions, &view);
        let compiled = plan(&view);
        let plan = Plan::new(&compiled);
        assert!(admission::outside(&plan), "{name}");
        assert!(html.contains("function controlRun("), "{name}: {html}");
        assert_eq!(html.contains("<input data-k"), mounts, "{name}: {html}");
        let expected = if mounts { ADOPTION.to_vec() } else { vec![] };
        assert_eq!(adopts(&html), expected, "{name}");
        // The page's own fact gives the script the page was published with; forced the
        // other way it gives the other script, which the line above refuses.
        assert_eq!(
            linked(&plan, true, true, mounts, false),
            (mounts, expected.clone()),
            "{name}"
        );
        let seeded = linked(&plan, true, true, !mounts, false);
        assert_ne!(seeded.1, expected, "{name}");
        assert_eq!(seeded.0, !mounts, "{name}");
        refused += 1;
    }
    assert!(both.contains("change=edit"));
    let compiled = plan(&format!("{held}{show}"));
    let plan = Plan::new(&compiled);
    for (known, mounted, mounted_reader) in [(false, false, false), (true, true, true)] {
        let seeded = linked(&plan, true, known, mounted, mounted_reader);
        assert_eq!(seeded, (true, ADOPTION.to_vec()), "{known} {mounted}");
        refused += 1;
    }
    // An admitted page adopts a text field that is read, and no other control.
    assert!(!linked(&plan, false, true, true, false).0);
    assert!(linked(&plan, false, true, true, true).0);
    assert_eq!(refused, 6);
}

/// Over every app under `apps/` that publishes, a page that links the control writer but not its
/// retirement has no managed control a conditional construct holds, by this test's own walk of
/// the plan. The walk counts the pages it judged and fails under a floor.
#[test]
#[ignore = "hourly: every app's control retirement (publishes each app with a writer)"]
fn every_page_without_retirement_holds_its_controls_unconditionally() {
    let apps = std::fs::canonicalize(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps")).unwrap();
    let mut manifests = vec![];
    let mut dirs = vec![apps];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() && path.file_name().is_some_and(|n| n != "node_modules") {
                dirs.push(path);
            } else if path.file_name().is_some_and(|n| n == "app.json")
                && dir.join("app.contract").exists()
            {
                manifests.push(dir.clone());
            }
        }
    }
    manifests.sort();
    let (mut published, mut judged, mut kept, mut wrong) = (0, 0, 0, vec![]);
    let out = tempfile::tempdir().unwrap();
    for app in &manifests {
        let mut census = crate::census::Census::default();
        let Ok(checked) = crate::compile_publication(&app.join("app.contract"), &mut census) else {
            continue;
        };
        let plan = Plan::new(&checked.0);
        if !crate::projection::nodes::controlled(&plan) {
            continue;
        }
        let options = crate::Build {
            app: app.clone(),
            out: out.path().join("site"),
            development: false,
            fragment: None,
        };
        let Ok(site) = crate::prepare_checked(&options, &mut census, Some(&checked)) else {
            continue;
        };
        published += 1;
        for (name, bytes) in &site.files {
            if !name.ends_with(".html") {
                continue;
            }
            let html = std::str::from_utf8(bytes).unwrap();
            let verdict = retired(&plan, html).or_else(|| {
                // A split document can link its writer through the shared continuation.
                let regions = site.regions.as_ref()?;
                regions["entries"].get(name)?;
                let path = regions["continuation"].as_str()?.trim_start_matches('/');
                retired(&plan, std::str::from_utf8(&site.files[path]).unwrap())
            });
            match verdict {
                None => continue,
                Some(Ok(retires)) => kept += usize::from(retires),
                Some(Err(())) => wrong.push(format!("{} {name}", app.display())),
            }
            judged += 1;
        }
    }
    eprintln!("apps {} with a writer published {published}, pages judged {judged}, with retirement {kept}", manifests.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        published >= 15 && judged >= 40 && kept >= 30,
        "{published} {judged} {kept}"
    );
}

/// Bound single-line `<input>` controls link `writeTextarea` with a selectable-type guard so
/// controlled updates preserve the caret without throwing on `email`/`number`/`date` (LLP 1245).
#[test]
fn single_line_controlled_input_links_caret_preserving_writer() {
    let state = "  state draft = \"abcdef\"\n";
    let actions =
        "  action edit(v: string)\n    draft = v\n  action rewrite\n    draft = \"abcXYZdef\"\n";
    let view = "      input value=draft input=edit aria-label=\"Draft\"\n      button press=rewrite\n        text \"Rewrite\"\n";
    let (html, _) = published(state, actions, view);
    assert!(
        html.contains("function writeTextarea(") && html.contains("writeTextarea(n,n.model);"),
        "controlled single-line <input> must use writeTextarea: {html}"
    );
    assert!(
        html.contains("/^(text|search|url|tel|password)$/.test(n.type)"),
        "writeTextarea must guard selection APIs to selectable input types"
    );
}

#[test]
fn routed_range_input_does_not_emit_click_event_metadata() {
    let source = r#"routes nav:
  home "/":
    detail "/detail"

component App:
  state level = 50
  action setLevel(v: number):
    level = v
  action go:
    nav = push(nav, path("detail"))
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}`:
          if entry.name == "home":
            input type="range" min=0 max=100 value=level input=setLevel aria-label="Level" testId="level-slider"
            button press=go:
              text `${level}`
          if entry.name == "detail":
            button id="back" press=goBack:
              text "Back"
"#;
    let out = tempfile::tempdir().unwrap();
    let app = out.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"dev.exact.routed-range","name":"Routed Range"}}"#,
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let result = crate::build_unmeasured(&crate::Build {
        app: app.clone(),
        out: out.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.path().join("site/index.html")).unwrap();
    assert!(!html.contains("node.selectionEnd"), "a range has no caret");
    let slider = html
        .find("level-slider\",value:")
        .expect("routed range vnode must be emitted");
    let slice = &html[slider..html.len().min(slider + 300)];
    assert!(
        !slice.contains(r#"event:["click","Listener"]"#),
        "routed range input must not emit click event metadata: {slice}"
    );
}
