use super::*;
use exact_scene::{flag, Acknowledgement, Entry, Item, Kind, Node, Producer, Tables, Text};

fn node(id: u32, kind: Kind, children: Vec<u32>) -> Item {
    Item {
        node: Node {
            node: id,
            generation: 1,
            kind: kind as u32,
            flags: if kind == Kind::Pressable {
                flag::PRESSABLE | flag::FOCUSABLE
            } else {
                0
            },
            width: 160.,
            height: 40.,
            ..Node::default()
        },
        children,
    }
}
fn list() -> Tables {
    let mut t = Tables {
        roots: vec![100],
        items: vec![
            node(100, Kind::Box, vec![1, 3]),
            node(1, Kind::Pressable, vec![2]),
            node(2, Kind::Text, vec![]),
            node(3, Kind::Pressable, vec![4]),
            node(4, Kind::Text, vec![]),
        ],
        ..Tables::default()
    };
    for (id, text) in [(2, "First"), (4, "Second")] {
        t.sides.texts.insert(
            id,
            (
                Text {
                    node: id as u32,
                    ..Text::default()
                },
                text.into(),
            ),
        );
    }
    t
}
fn app(name: &str, states: Vec<Tables>) -> Value {
    let mut p = Producer::new(1, 1).unwrap();
    let revisions: Vec<_> = states
        .into_iter()
        .map(|t| {
            let r = p.next(t).unwrap().unwrap();
            p.acknowledge(&Acknowledgement::new(1, r.header.revision, 1))
                .unwrap();
            r
        })
        .collect();
    json!({"name": name, "revisions": revisions})
}
// Only the parent changes. Its origin moves across the rounding threshold
// of an otherwise untouched label under a viewless wrapper.
fn fractional_boxes() -> Value {
    let mut t = list();
    t.items[0].node.kind = Kind::Scroll as u32;
    t.items[0].node.flags = flag::SCROLLS;
    t.items[0].node.x = 0.125;
    t.items[0].node.y = 0.125;
    t.items[0].node.width = 160.25;
    t.items[0].node.height = 80.25;
    for i in [1, 3] {
        t.items[i].node.kind = Kind::Box as u32;
        t.items[i].node.flags = 0;
        t.items[i].node.x = 0.0625;
        t.items[i].node.y = if i == 1 { 0.0625 } else { 40.0625 };
        t.items[i + 1].node.x = 0.0625;
        t.items[i + 1].node.y = 0.0625;
        t.items[i + 1].node.width = 130.125;
        t.items[i + 1].node.height = 39.875;
    }
    let mut moved = t.clone();
    moved.items[0].node.x = 0.;
    moved.items[0].node.y = 0.;
    app("fractional-boxes", vec![t.clone(), moved, t])
}

fn programs() -> Vec<Value> {
    let base = list();
    let mut reordered = base.clone();
    reordered.items[0].children.reverse();
    let mut deleted = base.clone();
    deleted.items[0].children = vec![1];
    deleted
        .items
        .retain(|i| i.node.node != 3 && i.node.node != 4);
    deleted.sides.texts.remove(&4);
    let mut moved = base.clone();
    moved.items[0].node.x = 30.;
    moved.items[0].node.y = 20.;
    let mut plain = base.clone();
    plain.items[1].node.kind = Kind::Box as u32;
    plain.items[1].node.flags = 0;
    let mut label = base.clone();
    label.items[1].node.kind = Kind::Text as u32;
    label.items[1].node.flags = 0;
    let mut zero = base.clone();
    zero.roots = vec![0];
    zero.items[0].node.node = 0;
    zero.items[0].node.x = 24.;
    let mut outlet = base.clone();
    outlet.sides.entries.insert(
        1,
        (
            Entry {
                visit: 1,
                node: 1,
                outlet: 100,
                ..Entry::default()
            },
            "/".into(),
        ),
    );
    let mut covered = outlet.clone();
    covered.sides.entries.insert(
        2,
        (
            Entry {
                visit: 2,
                node: 0,
                outlet: 100,
                order: 1,
                ..Entry::default()
            },
            "/next".into(),
        ),
    );
    let mut no_outlet = outlet.clone();
    no_outlet.sides.entries.clear();
    let mut two = Tables {
        roots: vec![100, 200],
        items: vec![
            node(100, Kind::Box, vec![10]),
            node(10, Kind::Box, vec![]),
            node(200, Kind::Box, vec![20]),
            node(20, Kind::Box, vec![]),
        ],
        ..Tables::default()
    };
    for id in [100, 200] {
        let n = &mut two
            .items
            .iter_mut()
            .find(|i| i.node.node == id)
            .unwrap()
            .node;
        n.width = 180.;
        n.height = 650.;
        n.x = 0.;
    }
    for (visit, node, outlet) in [(1, 10, 100), (2, 0, 100), (3, 20, 200), (4, 0, 200)] {
        two.sides.entries.insert(
            visit,
            (
                Entry {
                    visit,
                    node,
                    outlet,
                    order: visit as u32,
                    ..Entry::default()
                },
                format!("/{visit}"),
            ),
        );
    }
    let mut pop = app("two-outlets-pop-in-one", vec![two]);
    // The outlets share a frame; the later root paints above, so its Back receives the press.
    pop["pop"] = json!(200);
    let mut mixed = plain.clone();
    mixed.items[0].children.reverse();
    mixed.items[3].children = vec![5];
    mixed.items.push(node(5, Kind::Box, vec![4]));
    let mut reading = app("layout-only-reading-order", vec![mixed]);
    reading["labels"] = json!(["Second", "First"]);
    let mut last = base.clone();
    last.roots = vec![u32::MAX];
    last.items[0].node.node = u32::MAX;
    last.items[0].node.x = 24.;
    let mut visible = base.clone();
    visible.items[3].node.y = 50.;
    let mut deletion = app("deletes-a-visible-row", vec![visible, deleted.clone()]);
    deletion["absent"] = json!("Second");
    let mut overlapping = app(
        "reorders-overlapping-siblings",
        vec![base.clone(), reordered],
    );
    overlapping["press"] = json!(1);
    let mut entry = base.clone();
    entry.items[0].node.x = 27.;
    entry.items[0].node.y = 19.;
    entry.sides.entries.insert(
        1,
        (
            Entry {
                visit: 1,
                node: 100,
                outlet: 100,
                ..Entry::default()
            },
            "/".into(),
        ),
    );
    // The smallest scene that aborted UIKit: one node that is its own entry's outlet.
    let mut own_outlet = Tables {
        roots: vec![100],
        items: vec![node(100, Kind::Box, vec![])],
        ..Tables::default()
    };
    own_outlet.sides.entries = entry.sides.entries.clone();
    let mut entry_scroll = entry.clone();
    entry_scroll.items[0].node.kind = Kind::Scroll as u32;
    entry_scroll.items[0].node.flags = flag::SCROLLS;
    let mut scroll = base.clone();
    scroll.items[0].node.kind = Kind::Scroll as u32;
    scroll.items[0].node.flags = flag::SCROLLS;
    scroll.items[3].node.y = 500.;
    let mut shrunk = deleted.clone();
    shrunk.items[0].node.kind = Kind::Scroll as u32;
    shrunk.items[0].node.flags = flag::SCROLLS;
    let mut up = scroll.clone();
    up.items[3].node.y = 45.;
    let mut accessible = base.clone();
    accessible.sides.roles.insert(
        100,
        (
            exact_scene::Authored {
                node: 100,
                role: exact_scene::Role::List as u32,
                ..Default::default()
            },
            String::new(),
        ),
    );
    accessible.sides.labels.insert(
        100,
        (
            exact_scene::Label {
                node: 100,
                ..Default::default()
            },
            "Authored list".into(),
        ),
    );
    let mut text = base.clone();
    text.sides.texts.get_mut(&2).unwrap().1 = "Changed".into();
    let mut labels = base.clone();
    labels.items[0].children = vec![2, 4];
    labels.items.retain(|i| [100, 2, 4].contains(&i.node.node));
    let mut changed = labels.clone();
    changed.sides.texts.get_mut(&2).unwrap().1 = "Changed".into();
    let mut empty = labels.clone();
    empty.sides.texts.get_mut(&2).unwrap().1.clear();
    let mut branch = base.clone();
    branch.roots.push(200);
    branch
        .items
        .extend([node(200, Kind::Box, vec![6]), node(6, Kind::Text, vec![])]);
    let mut moved_branch = branch.clone();
    moved_branch.items[0].node.x = 30.;
    let mut moved_view = base.clone();
    moved_view.items[1].node.x = 25.;
    let mut inserted = base.clone();
    inserted.items[0].children = vec![1, 5, 3];
    inserted.items.extend([
        node(5, Kind::Pressable, vec![6]),
        node(6, Kind::Text, vec![]),
    ]);
    inserted.sides.texts.insert(
        6,
        (
            Text {
                node: 6,
                ..Default::default()
            },
            "Inserted".into(),
        ),
    );
    let mut nested = base.clone();
    nested.items[0].children = vec![50, 60];
    nested.items.extend([
        node(50, Kind::Box, vec![1, 3]),
        node(60, Kind::Box, vec![5]),
        node(5, Kind::Text, vec![]),
    ]);
    nested.sides.texts.insert(
        5,
        (
            Text {
                node: 5,
                ..Default::default()
            },
            "Outside".into(),
        ),
    );
    let mut nested_reordered = nested.clone();
    nested_reordered
        .items
        .iter_mut()
        .find(|i| i.node.node == 50)
        .unwrap()
        .children
        .reverse();
    let mut nested_replaced = nested.clone();
    nested_replaced.items[1].node.kind = Kind::Text as u32;
    nested_replaced.items[1].node.flags = 0;
    vec![
        fractional_boxes(),
        app(
            "reorders-under-viewless-siblings",
            vec![nested.clone(), nested_reordered],
        ),
        app(
            "replaces-under-viewless-siblings",
            vec![nested, nested_replaced],
        ),
        app("stack-outlet-is-its-own-entry", vec![own_outlet]),
        app("offset-viewless-entry", vec![entry]),
        app("scroller-entry", vec![entry_scroll]),
        app("scroller-removes-last-rows", vec![scroll.clone(), shrunk]),
        app("scroller-moves-rows-up", vec![scroll, up]),
        app("accessible-viewless-box", vec![accessible]),
        app(
            "clears-and-restores-label",
            vec![labels.clone(), empty, labels.clone()],
        ),
        app("changes-one-label", vec![labels, changed]),
        app("changes-a-control-label", vec![base.clone(), text]),
        app("moves-one-branch", vec![branch, moved_branch]),
        app("moves-one-view", vec![base.clone(), moved_view]),
        app("inserts-middle-sibling", vec![base.clone(), inserted]),
        pop,
        reading,
        overlapping,
        deletion,
        app("moves-a-viewless-box", vec![base.clone(), moved]),
        app("pressable-becomes-nothing", vec![base.clone(), plain]),
        app("pressable-becomes-label", vec![base.clone(), label]),
        app("node-zero-is-a-parent", vec![zero]),
        app("last-wire-node-is-a-parent", vec![last]),
        app(
            "entry-inertness-recovers",
            vec![outlet.clone(), covered, outlet.clone()],
        ),
        app("outlet-appears", vec![no_outlet.clone(), outlet.clone()]),
        app("outlet-disappears", vec![outlet, no_outlet]),
    ]
}

#[test]
#[ignore = "checks the authored corner reference against the mounted pixels on a simulator"]
fn authored_corner_reference_refuses_a_forced_mask() -> Result<()> {
    crate::hourly::catalogue(true)?;
    let product = crate::notes_product()?;
    let fixture = schema::named("Paint.background_dark", "set", "authored-rounded-paint");
    let mut device = Simulator::create()?;
    products::install_cases(&mut device, &product, &[fixture])?;
    for (seed, must_refuse) in [("control", false), ("always-masks-paint", true)] {
        let (record, pid) = device.launch(
            &product,
            &format!("authored-corner-{seed}.json"),
            &[
                "--notes-suite",
                "--applier-fixtures",
                "--applier-seed",
                seed,
            ],
        )?;
        device.stop(pid)?;
        let row = &record["fixtures"][0];
        assert_eq!(row["name"], "authored-rounded-paint", "{record}");
        let failures = row["failures"].as_array().expect("no corner results");
        if must_refuse {
            assert!(
                failures.iter().any(|failure| failure["diagnostic"]
                    .as_str()
                    .is_some_and(|text| text.contains("native-pixel alpha differs"))),
                "forced mask escaped the authored corner reference: {failures:?}"
            );
        } else {
            assert!(failures.is_empty(), "{failures:?}");
        }
        eprintln!("authored corner {seed}: {failures:?}");
    }
    device.delete()
}

#[test]
#[ignore = "creates and deletes its own simulator"]
fn applier_fixtures() -> Result<()> {
    crate::hourly::catalogue(true)?;
    let product = crate::notes_product()?;
    let all = [programs(), products::comparison_programs()].concat();
    let mut device = Simulator::create()?;
    let mut failures = vec![];
    for (seed, fixture, message) in [
        ("", "", ""),
        (
            "accepts-covered-press",
            "noninput-box-true-0-false",
            "covered-press",
        ),
        (
            "delivers-refused-press",
            "noninput-box-true-0-false",
            "refused input delivered a receipt",
        ),
        (
            "covered-press-moves-url",
            "ack-held-one-update",
            "timing covered press changed the URL to /notes/1",
        ),
        (
            "drops-disabled-trait",
            "disabled-platform-trait",
            "disabled-trait",
        ),
        (
            "back-reads-last",
            "back-reads-before-outside",
            "bar Back reads after",
        ),
        (
            "forces-back-title",
            "back-follows-previous-title",
            "default Back",
        ),
        ("drops-slop", "slop-past-a-view-parent", "authored hit slop"),
        (
            "stops-scroll-at-view",
            "overflowing-label-can-scroll",
            "overflowing label cannot be scrolled to",
        ),
        (
            "moves-scroll-clip",
            "scroll-clip-stays-in-own-box",
            "scroller clip moves",
        ),
        (
            "ignores-removal",
            "deletes-a-visible-row",
            "fresh mount differs",
        ),
        (
            "skips-order",
            "reorders-overlapping-siblings",
            "fresh mount differs",
        ),
        (
            "skips-descendants",
            "moves-a-viewless-box",
            "fresh mount differs",
        ),
        ("keeps-outlet", "outlet-disappears", "fresh mount differs"),
        // The stack placed inside its own entry aborts the app (CALayerInvalid, a cycle in
        // its layer tree), so the refusal is the record the app never writes.
        (
            "stack-in-own-entry",
            "stack-outlet-is-its-own-entry",
            "wrote no fixtures-stack-in-own-entry-0.json",
        ),
        (
            "keeps-tier",
            "pressable-becomes-nothing",
            "fresh mount differs",
        ),
        (
            "keeps-raised-tier",
            "paint-row-requires-uikit-view",
            "fresh mount differs",
        ),
        (
            "keeps-class",
            "pressable-becomes-label",
            "fresh mount differs",
        ),
        (
            "mixes-outlets",
            "two-outlets-pop-in-one",
            "pop destination differs",
        ),
        (
            "skips-entry-geometry",
            "offset-viewless-entry",
            "window frame",
        ),
        ("skips-entry-view", "scroller-entry", "fresh mount differs"),
        (
            "keeps-scroll-extent",
            "scroller-removes-last-rows",
            "fresh mount differs",
        ),
        (
            "drops-viewless-accessibility",
            "accessible-viewless-box",
            "window accessibility",
        ),
        ("remounts-all", "changes-one-label", "exceeds record scope"),
        (
            "misses-entry-gates",
            "entry-inertness-recovers",
            "fresh mount differs",
        ),
        (
            "wrong-pop-outlet",
            "two-outlets-pop-in-one",
            "exactly one Back",
        ),
        (
            "render-hidden",
            "layout-only-reading-order",
            "reading order differs",
        ),
        ("back-hidden", "pushed-entry-back", "accessible Back"),
        ("back-inaccessible", "pushed-entry-back", "accessible Back"),
        ("back-unhittable", "pushed-entry-back", "not hittable"),
        (
            "render-font-name",
            "changes-one-label",
            "fresh mount differs",
        ),
        (
            "render-font-size",
            "changes-one-label",
            "fresh mount differs",
        ),
        (
            "render-font-weight",
            "changes-one-label",
            "fresh mount differs",
        ),
        (
            "skips-fixture-revision",
            "changes-one-label",
            "independently applied",
        ),
        (
            "drops-fixture-action",
            "changes-a-control-label",
            "receipt count",
        ),
        ("ignores-ink-row", "ink-pair-scheme-ink-only", "ink:"),
        (
            "accepts-removed-control",
            "generation-replaced",
            "removed or replaced",
        ),
        (
            "press-without-generation",
            "changes-a-control-label",
            "receipt count",
        ),
        ("drops-joined-tail", "joined-content-name", "joined names"),
        ("flattens-corners", "authored-rounded-paint", "paint:"),
        (
            "overlaps-opposite-border",
            "wide-box-top-border-colour",
            "paint:",
        ),
        (
            "hit-ignores-clip",
            "clip-hidden-control-takes-input",
            "clip-hit",
        ),
        ("render-ink", "changes-one-label", "fresh mount differs"),
        (
            "render-background",
            "changes-one-label",
            "fresh mount differs",
        ),
        ("render-alpha", "changes-one-label", "fresh mount differs"),
        ("render-opacity", "changes-one-label", "fresh mount differs"),
        ("render-hidden", "changes-one-label", "fresh mount differs"),
        ("render-clips", "changes-one-label", "fresh mount differs"),
        (
            "render-pixels",
            "changes-one-label",
            "settled content pixels differ",
        ),
    ] {
        let selected: Vec<_> = all
            .iter()
            .filter(|r| seed.is_empty() || r["name"] == fixture)
            .cloned()
            .collect();
        let started = Instant::now();
        let mut collected = vec![];
        let mut aborted = None;
        for (batch_index, batch) in selected.chunks(8).enumerate() {
            products::install_cases(&mut device, &product, batch)?;
            let launched = device.launch(
                &product,
                &format!("fixtures-{seed}-{batch_index}.json"),
                &[
                    "--notes-suite",
                    "--applier-fixtures",
                    "--applier-seed",
                    seed,
                ],
            );
            let (record, pid) = match launched {
                Err(error) if !seed.is_empty() => {
                    aborted = Some(error.to_string());
                    break;
                }
                launched => launched?,
            };
            pixel_evidence(&device, &product, &format!("fixtures-{seed}-{batch_index}"))?;
            device.stop(pid)?;
            collected.extend(
                record["fixtures"]
                    .as_array()
                    .ok_or_else(|| format!("fixture driver refused: {record}"))?
                    .iter()
                    .cloned(),
            );
        }
        let rows = &collected;
        if seed.is_empty() {
            eprintln!(
                "comparison product: {} cases in {:?}",
                rows.len(),
                started.elapsed()
            );
            failures.extend(products::qualify(&selected, rows));
        } else {
            let caught = aborted.as_deref().is_some_and(|e| e.contains(message))
                || rows.iter().any(|r| {
                    r["name"] == fixture
                        && r["failures"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|e| e["diagnostic"].as_str().unwrap().contains(message))
                });
            let table: toml::Value = toml::from_str(include_str!("../../../awaited.toml")).unwrap();
            if let Some(blocked) = table["blocked_seeds"]
                .get(seed)
                .and_then(toml::Value::as_str)
            {
                let prerequisite = rows.len() == 1
                    && rows[0]["failures"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e.to_string().contains(blocked));
                eprintln!(
                    "seed {seed}: awaited prerequisite {blocked}; its pop check is unqualified"
                );
                if !prerequisite || !caught {
                    failures.push(format!(
                        "seed {seed}: awaiting Back; the pop assertion remains unqualified"
                    ));
                }
                continue;
            }
            eprintln!(
                "seed {seed}: {}",
                if caught { "refused" } else { "escaped" }
            );
            if !caught {
                failures.push(format!("seed {seed} escaped {message}"));
            }
        }
    }
    assert_fixture_comparisons("applier_fixtures", &failures);
    Ok(())
}

fn assert_fixture_comparisons(test: &str, failures: &[String]) {
    if let Some(first) = failures.first() {
        for failure in &failures[1..] {
            eprintln!("{failure}");
        }
        panic!("{test}: actual {first}, expected the declared fixture result");
    }
}

#[path = "products.rs"]
pub(crate) mod products;

#[path = "schema.rs"]
mod schema;

#[path = "reader.rs"]
mod reader;

#[path = "rulings.rs"]
mod rulings;

#[path = "buttons.rs"]
mod buttons;

#[path = "fields.rs"]
mod fields;
