use super::*;
use exact_scene::*;

pub struct Operation {
    pub field: &'static str,
    pub action: &'static str,
    pub apply: Box<dyn Fn(&mut Tables)>,
}
fn add(
    ops: &mut Vec<Operation>,
    field: &'static str,
    action: &'static str,
    apply: impl Fn(&mut Tables) + 'static,
) {
    ops.push(Operation {
        field,
        action,
        apply: Box::new(apply),
    });
}
macro_rules! initial_row {
    (Heading,$id:expr) => {
        Heading {
            node: $id,
            level: 1,
            size: 24.,
            weight: 400,
        }
    };
    (Paint,$id:expr) => {
        Paint {
            node: $id,
            background_light: 0x334455ff,
            background_dark: 0x445566ff,
            top: 1.,
            right: 1.,
            bottom: 1.,
            left: 1.,
            top_light: 0xff0000ff,
            top_dark: 0x00ff00ff,
            right_light: 0xff0000ff,
            right_dark: 0x00ff00ff,
            bottom_light: 0xff0000ff,
            bottom_dark: 0x00ff00ff,
            left_light: 0xff0000ff,
            left_dark: 0x00ff00ff,
            top_left_x: 2.,
            top_left_y: 2.,
            top_right_x: 2.,
            top_right_y: 2.,
            bottom_left_x: 2.,
            bottom_left_y: 2.,
            bottom_right_x: 2.,
            bottom_right_y: 2.,
        }
    };
    ($ty:ident,$id:expr) => {
        $ty {
            node: $id,
            ..Default::default()
        }
    };
}
// Exhaustive patterns make a new record field a compile error, even before the schema audit.
macro_rules! rows {
    ($ops:ident, $ty:ident, $table:ident $(+ $companion:ident)?, $id:expr, {$($field:ident: $value:expr),* $(,)?}, {$($wire:ident: $reason:expr),* $(,)?}) => {{
        let $ty { node: _, $($field: _,)* $($wire: _,)* } = $ty::default();
        let remove = |sides: &mut Sides, key: u64| {
            sides.$table.remove(&key);
            $(sides.$companion.remove(&key);)?
        };
        $(for action in ["set", "change", "remove"] {
            add(&mut $ops, concat!(stringify!($ty), ".", stringify!($field)), action, move |t| {
                let key = $id as u64;
                if action == "remove" { remove(&mut t.sides, key); }
                else {
                    let row = t.sides.$table.entry(key).or_insert((initial_row!($ty,$id), String::new()));
                    row.0.$field = if action == "set" { $value } else { $value + $value };
                }
            });
        })*
        $(let _ = (stringify!($wire), $reason);)*
    }};
}
fn item(t: &mut Tables, id: u32) -> &mut Item {
    t.items.iter_mut().find(|i| i.node.node == id).unwrap()
}
pub fn base() -> Tables {
    let mut t = list();
    t.items[0].node.width = 300.;
    t.items[0].node.height = 600.;
    t.items[1].node.x = 20.;
    t.items[1].node.y = 20.;
    t.items[3].node.x = 60.;
    t.items[3].node.y = 30.;
    t.items.extend([
        node(50, Kind::Scroll, vec![70]),
        node(60, Kind::Scroll, vec![3]),
        node(70, Kind::Box, vec![1]),
    ]);
    t.items[0].children = vec![50, 60];
    for id in [50, 60] {
        let n = &mut item(&mut t, id).node;
        n.flags = flag::SCROLLS;
        n.height = 100.;
    }
    item(&mut t, 50).node.y = 70.;
    item(&mut t, 60).node.y = 220.;
    item(&mut t, 60).node.x = 100.;
    item(&mut t, 1).node.y = 220.;
    item(&mut t, 3).node.y = 240.;

    t
}
pub fn operations() -> Vec<Operation> {
    let mut ops = vec![];
    let Node {
        node: _,
        generation: _,
        kind: _,
        flags: _,
        x: _,
        y: _,
        width: _,
        height: _,
        children_offset: _,
        children_count: _,
    } = Node::default();
    let Sides {
        texts: _,
        labels: _,
        roles: _,
        fonts: _,
        slops: _,
        entries: _,
        sites: _,
        paints: _,
        border_patterns: _,
        stacking: _,
        colours: _,
        clips: _,
        scroll_extents: _,
        headings: _,
        typography: _,
        colour_roles: _,
        row_templates: _,
        runtime_vectors: _,
        vector_hit_targets: _,
    } = Sides::default();
    let Item {
        node: _,
        children: _,
    } = Item::default();
    let Tables {
        roots: _,
        items: _,
        sides: _,
    } = Tables::default();
    macro_rules! node_field {
        ($field:ident,$value:expr) => {
            for action in ["set", "change", "remove"] {
                add(
                    &mut ops,
                    concat!("Node.", stringify!($field)),
                    action,
                    move |t| {
                        item(t, 1).node.$field = if action == "remove" {
                            0.
                        } else if action == "set" {
                            $value
                        } else {
                            $value * 2.
                        };
                    },
                );
            }
        };
    }
    node_field!(x, 24.);
    node_field!(y, 36.);
    node_field!(width, 100.);
    node_field!(height, 55.);
    add(&mut ops, "Node.generation", "replace", |t| {
        item(t, 1).node.generation += 1
    });
    for (kind, flags, name) in [
        (Kind::Box, 0, "box"),
        (Kind::Text, 0, "text"),
        (Kind::Pressable, flag::PRESSABLE, "pressable"),
        (Kind::Button, flag::PRESSABLE, "button"),
        (Kind::Field, flag::EDITABLE, "field"),
        (Kind::Scroll, flag::SCROLLS, "scroll"),
    ] {
        add(&mut ops, "Node.kind", name, move |t| {
            item(t, 1).node.kind = kind as u32;
            item(t, 1).node.flags = flags;
        });
    }
    for (name, bit) in [
        ("pressable", flag::PRESSABLE),
        ("editable", flag::EDITABLE),
        ("focusable", flag::FOCUSABLE),
        ("scrolls", flag::SCROLLS),
        ("disabled", flag::DISABLED),
    ] {
        for action in ["set", "change", "remove"] {
            let field = match name {
                "pressable" => "Node.flags.pressable",
                "editable" => "Node.flags.editable",
                "focusable" => "Node.flags.focusable",
                "scrolls" => "Node.flags.scrolls",
                _ => "Node.flags.disabled",
            };
            add(&mut ops, field, action, move |t| {
                let n = &mut item(t, 1).node;
                if action == "remove" {
                    n.flags &= !bit;
                } else if action == "set" {
                    n.flags |= bit;
                } else {
                    n.flags ^= bit;
                }
            });
        }
    }
    rows!(ops, Font, fonts, 2, {size:17.}, {});
    rows!(ops, TextStyle, typography, 2, {weight:400,alignment:1}, {own_weight:"see scene table"});
    rows!(ops, Authored, roles, 1, {role:1, state:1, value:250000}, {});
    rows!(ops, Site, sites, 2, {site:1}, {});
    rows!(ops, Slop, slops, 1, {top:12.,right:12.,bottom:12.,left:12.}, {});
    rows!(ops, TextColour, colours, 2, {light:0x112233ffu32,dark:0x334455ffu32}, {});
    rows!(ops, ClipRect, clips, 50, {x:5.,y:5.,width:70.,height:30.}, {});
    rows!(ops, ScrollExtent, scroll_extents, 50, {width:100.,height:140.,keyboard_dismissal:1,report_axis:1}, {});
    rows!(ops, PaintOrder, stacking, 1, {rank:1i64,isolated:1,policy:1}, {});
    rows!(ops, Paint, paints + border_patterns, 1, {
        background_light:0x11223344u32,background_dark:0x22334455u32,
        top:2.,top_light:0x11223344u32,top_dark:0x22334455u32,
        right:2.,right_light:0x11223344u32,right_dark:0x22334455u32,
        bottom:2.,bottom_light:0x11223344u32,bottom_dark:0x22334455u32,
        left:2.,left_light:0x11223344u32,left_dark:0x22334455u32,
        top_left_x:4.,top_left_y:4.,top_right_x:4.,top_right_y:4.,
        bottom_right_x:4.,bottom_right_y:4.,bottom_left_x:4.,bottom_left_y:4.
    }, {});
    let BorderPattern { node: _, styles: _ } = BorderPattern::default();
    for action in ["set", "change", "remove"] {
        add(&mut ops, "BorderPattern.styles", action, move |t| {
            t.sides
                .paints
                .entry(1)
                .or_insert_with(|| (initial_row!(Paint, 1), String::new()));
            if action == "remove" {
                t.sides.border_patterns.remove(&1);
            } else {
                let style = if action == "set" {
                    KernelBorderStyle::Dashed
                } else {
                    KernelBorderStyle::Dotted
                };
                t.sides
                    .border_patterns
                    .insert(1, (BorderPattern::new(1, style as u32), String::new()));
            }
        });
    }
    let Text {
        node: _,
        text_offset: _,
        text_count: _,
    } = Text::default();
    let Label {
        node: _,
        label_offset: _,
        label_count: _,
    } = Label::default();
    for action in ["set", "change", "remove"] {
        add(&mut ops, "Text.text", action, move |t| {
            if action == "remove" {
                t.sides.texts.remove(&2);
            } else {
                t.sides.texts.insert(
                    2,
                    (
                        Text {
                            node: 2,
                            ..Default::default()
                        },
                        if action == "set" {
                            "Authored"
                        } else {
                            "Changed"
                        }
                        .into(),
                    ),
                );
            }
        });
        add(&mut ops, "Label.label", action, move |t| {
            if action == "remove" {
                t.sides.labels.remove(&1);
            } else {
                t.sides.labels.insert(
                    1,
                    (
                        Label {
                            node: 1,
                            ..Default::default()
                        },
                        if action == "set" { "Label" } else { "Renamed" }.into(),
                    ),
                );
            }
        });
    }
    add(&mut ops, "Paint.node", "move", |t| {
        let mut row = t.sides.paints.remove(&1).unwrap();
        row.0.node = 50;
        t.sides.paints.insert(50, row);
        t.sides.border_patterns.remove(&50);
        if let Some(mut pattern) = t.sides.border_patterns.remove(&1) {
            pattern.0.node = 50;
            t.sides.border_patterns.insert(50, pattern);
        }
    });
    let Entry {
        visit: _,
        node: _,
        outlet: _,
        order: _,
        presentation: _,
        url_offset: _,
        url_count: _,
        route: _,
        modal_group: _,
        column: _,
    } = Entry::default();
    for action in [
        "push", "pop", "replace", "same-url", "pending", "realise", "inherit", "outlet", "order",
    ] {
        add(&mut ops, "Entry", action, move |t| {
            t.sides.entries.clear();
            t.sides.entries.insert(
                1,
                (
                    Entry {
                        visit: 1,
                        node: 1,
                        outlet: 100,
                        ..Default::default()
                    },
                    "/same#section".into(),
                ),
            );
            if action != "pop" {
                t.sides.entries.insert(
                    2,
                    (
                        Entry {
                            visit: 2,
                            node: if ["pending", "inherit"].contains(&action) {
                                0
                            } else {
                                3
                            },
                            outlet: if ["pending", "inherit"].contains(&action) {
                                0
                            } else {
                                100
                            },
                            order: 1,
                            ..Default::default()
                        },
                        if action == "same-url" {
                            "/same#section"
                        } else {
                            "/next"
                        }
                        .into(),
                    ),
                );
            }
            if action == "outlet" {
                t.sides.entries.get_mut(&2).unwrap().0.outlet = 60;
            }
            if action == "order" {
                t.sides.entries.get_mut(&1).unwrap().0.order = 2;
            }
            if action == "replace" {
                t.sides.entries.get_mut(&1).unwrap().1 = "/replaced".into();
            }
        });
    }
    for action in [
        "insert",
        "remove",
        "reorder",
        "reparent",
        "root",
        "scrollers",
        "whole",
    ] {
        add(&mut ops, "structure", action, move |t| match action {
            "insert" => {
                if !t.items.iter().any(|i| i.node.node == 8) {
                    t.items.push(node(8, Kind::Text, vec![]));
                    item(t, 1).children.push(8);
                    t.sides.texts.insert(
                        8,
                        (
                            Text {
                                node: 8,
                                ..Default::default()
                            },
                            "Inserted".into(),
                        ),
                    );
                }
            }
            "remove" => {
                for i in &mut t.items {
                    i.children.retain(|id| *id != 8);
                }
                t.items.retain(|i| i.node.node != 8);
                t.sides.texts.remove(&8);
            }
            "reorder" => item(t, 100).children.reverse(),
            _ => {
                let moved = if action == "root" { 1 } else { 70 };
                let parent = if item(t, 50).children.contains(&moved) {
                    60
                } else {
                    50
                };
                for i in &mut t.items {
                    i.children.retain(|id| *id != moved);
                }
                t.roots.retain(|id| *id != moved);
                if action == "root" {
                    t.roots.push(moved);
                } else {
                    item(t, parent).children.push(moved);
                }
                if action == "scrollers" {
                    for id in [50, 60] {
                        item(t, id).node.kind = Kind::Scroll as u32;
                        item(t, id).node.flags = flag::SCROLLS;
                    }
                }
            }
        });
    }
    for action in [
        "body",
        "scheme",
        "direction",
        "viewport",
        "offset",
        "shrink",
    ] {
        add(&mut ops, "environment", action, |_| {});
    }
    rows!(ops, Heading, headings, 2, {level:1,size:24.,weight:400}, {});
    ops
}

pub fn case(ops: &[Operation], sequence: &[usize]) -> Value {
    case_with_coverage(ops, sequence, |_| {})
}

fn case_with_coverage(
    ops: &[Operation],
    sequence: &[usize],
    mut covered: impl FnMut(usize),
) -> Value {
    let mut t = base();
    if sequence
        .iter()
        .any(|&i| ops[i].field == "structure" && ops[i].action == "reparent")
    {
        for id in [50, 60] {
            item(&mut t, id).node.kind = Kind::Box as u32;
            item(&mut t, id).node.flags = 0;
        }
    }
    let mut p = Producer::new(1, 1).unwrap();
    let mut revisions = vec![];
    let publish = |p: &mut Producer, t: &Tables| {
        let r = p.next(t.clone()).unwrap();
        if let Some(r) = &r {
            p.acknowledge(&Acknowledgement::new(1, r.header.revision, 1))
                .unwrap();
        }
        r
    };
    revisions.push(serde_json::to_value(publish(&mut p, &t).unwrap()).unwrap());
    for &index in sequence {
        let op = &ops[index];
        if op.field.contains('.') && !op.field.starts_with("Node.") {
            let prepare = if op.action == "set" { "remove" } else { "set" };
            if let Some(prep) = ops
                .iter()
                .find(|candidate| candidate.field == op.field && candidate.action == prepare)
            {
                (prep.apply)(&mut t);
                if let Some(r) = publish(&mut p, &t) {
                    revisions.push(serde_json::to_value(r).unwrap());
                }
            }
        }
        if op.field == "structure" && op.action == "remove" {
            (ops.iter()
                .find(|o| o.field == "structure" && o.action == "insert")
                .unwrap()
                .apply)(&mut t);
            if let Some(r) = publish(&mut p, &t) {
                revisions.push(serde_json::to_value(r).unwrap());
            }
        }
        if op.field.starts_with("Node.flags.") && op.action != "change" {
            let action = if op.action == "set" { "remove" } else { "set" };
            (ops.iter()
                .find(|o| o.field == op.field && o.action == action)
                .unwrap()
                .apply)(&mut t);
            if let Some(r) = publish(&mut p, &t) {
                revisions.push(serde_json::to_value(r).unwrap());
            }
        }
        if op.field == "Paint.node" {
            t.sides
                .paints
                .insert(1, (initial_row!(Paint, 1), String::new()));
            if let Some(r) = publish(&mut p, &t) {
                revisions.push(serde_json::to_value(r).unwrap());
            }
        }
        if op.field == "Entry" {
            (ops.iter()
                .find(|o| {
                    o.field == "Entry"
                        && o.action
                            == if op.action == "realise" {
                                "pending"
                            } else if op.action == "push" {
                                "pop"
                            } else {
                                "push"
                            }
                })
                .unwrap()
                .apply)(&mut t);
            if let Some(r) = publish(&mut p, &t) {
                revisions.push(serde_json::to_value(r).unwrap());
            }
        }
        (op.apply)(&mut t);
        if op.field == "environment" && op.action == "shrink" {
            item(&mut t, 1).node.y = 10.;
            item(&mut t, 3).node.y = 10.;
        }
        if op.field == "structure" && op.action == "whole" {
            p.refused();
        }
        if op.field == "environment" && op.action != "shrink" {
            let step = match op.action {
                "body" => json!({"environment":{"contentSize":"UICTContentSizeCategoryXXL"}}),
                "scheme" => json!({"environment":{"scheme":"dark"}}),
                "direction" => json!({"environment":{"direction":"rtl"}}),
                "viewport" => json!({"environment":{"width":280,"height":500}}),
                _ => json!({"scroll":true}),
            };
            revisions.push(step);
            covered(index);
        } else if let Some(r) = publish(&mut p, &t) {
            revisions.push(serde_json::to_value(r).unwrap());
            covered(index);
        }
    }
    json!({"name":format!("schema-{}",sequence.iter().map(usize::to_string).collect::<Vec<_>>().join("-")),"revisions":revisions})
}
#[test]
fn patterned_paint_moves_and_retires_with_its_style() {
    let ops = operations();
    let find = |field, action| {
        ops.iter()
            .position(|op| op.field == field && op.action == action)
            .unwrap()
    };
    let dashed = find("BorderPattern.styles", "set");
    for (next, moved) in [
        (find("Paint.background_light", "remove"), false),
        (find("Paint.node", "move"), true),
    ] {
        let mut scene = Snapshot::default();
        for step in case(&ops, &[dashed, next])["revisions"].as_array().unwrap() {
            scene
                .apply(&serde_json::from_value(step.clone()).unwrap())
                .unwrap();
        }
        assert!(scene.row::<Paint>(1).is_none());
        assert!(scene.row::<BorderPattern>(1).is_none());
        assert_eq!(scene.row::<Paint>(50).is_some(), moved);
        assert_eq!(scene.row::<BorderPattern>(50).is_some(), moved);
    }
}

#[test]
fn schema_operations_cover_single_records() {
    let ops = operations();
    compare_schema_sequences(&ops, (0..ops.len()).map(|first| vec![first]));
}

#[test]
fn schema_operations_cover_records_and_every_ordered_pair() {
    let ops = operations();
    let n = ops.len();
    let sequences = (0..n).flat_map(|first| {
        (0..n)
            .map(move |second| vec![first, second])
            .chain(std::iter::once(vec![first]))
    });
    compare_schema_sequences(&ops, sequences);
}

fn compare_schema_sequences(ops: &[Operation], sequences: impl IntoIterator<Item = Vec<usize>>) {
    let started = Instant::now();
    let mut count = 0;
    let mut failures = vec![];
    let mut counts = vec![0usize; ops.len()];
    for seq in sequences {
        let c = case_with_coverage(ops, &seq, |index| counts[index] += 1);
        let mut held = Snapshot::default();
        let reader = super::reader::Reader::new();
        let mut domain = std::collections::BTreeSet::new();
        for step in c["revisions"].as_array().unwrap() {
            if step.get("header").is_some() {
                domain.extend(held.all_reading_order());
                let revision: Revision = serde_json::from_value(step.clone()).unwrap();
                held.apply(&revision).unwrap();
                domain.extend(held.all_reading_order());
                let accepted = unsafe {
                    exact_apple_session::exact_snapshot_apply(
                        reader.0,
                        (&revision as *const Revision).cast(),
                    )
                };
                if !accepted {
                    failures.push(format!("{:?}: Apple reader refuses a valid revision", seq));
                }
                failures.extend(
                    super::reader::compare(reader.0, &held, &domain)
                        .into_iter()
                        .map(|e| format!("{:?}: {e}", seq)),
                );
            }
        }
        count += 1;
    }
    for (op, count) in ops.iter().zip(counts) {
        assert!(
            count > 0,
            "{} {} has no generated revision",
            op.field,
            op.action
        );
        eprintln!("{}\t{}\t{count} generated revisions", op.field, op.action);
    }
    eprintln!(
        "{} operations, {count} hostless Apple-reader sequences in {:?}",
        ops.len(),
        started.elapsed()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_published_field_has_operations_or_a_named_reason() {
    let mut schema: Value =
        serde_json::from_str(include_str!("../../../../scene/tables/scene.json")).unwrap();
    // Optional image records have their own comparison. Sparse colour rows are hostless.
    for section in ["tables", "kinds"] {
        schema[section]
            .as_array_mut()
            .unwrap()
            .retain(|row| row.get("feature").is_none() && row["sparse_extension"] != true);
    }
    let ops = operations();
    let mut fields = 0;
    let mut reasons = 0;

    for table in schema["tables"].as_array().unwrap() {
        let name = table["name"].as_str().unwrap();
        for field in table["fields"].as_array().unwrap() {
            fields += 1;
            let metadata_reason = field.get(3).and_then(Value::as_str);
            let field = field[0].as_str().unwrap();
            let key = format!("{name}.{field}");
            let selected: Vec<_> = ops
                .iter()
                .filter(|op| {
                    op.field == key
                        || (name == "Node"
                            && field == "flags"
                            && op.field.starts_with("Node.flags."))
                        || (name == "Node"
                            && ["node", "children"].contains(&field)
                            && op.field == "structure")
                        || (name == "Entry" && field != "presentation" && op.field == "Entry")
                })
                .map(|op| op.action)
                .collect();
            if selected.is_empty() {
                let reason = if let Some(reason) = metadata_reason {
                    reason
                } else if field == "node" {
                    "side-row key: retained node identity; insertion and replacement exercise its lifetime"
                } else if name == "Entry" && field == "presentation" {
                    "only Push is admitted; Sheet needs its own platform adapter"
                } else {
                    panic!("unoperated field {key}")
                };
                reasons += 1;
                eprintln!("{key}\t{reason}\t0 direct revisions");
            } else {
                eprintln!(
                    "{key}\t{}\t{} sequence occurrences",
                    selected.join(","),
                    selected.len() * (1 + 2 * ops.len())
                );
            }
        }
    }
    // Each kind UIKit presents has an operation; each it does not is refused by name before
    // the applier reads it, so no new row is silently dropped. The same for authored roles. A
    // feature's rows are the feature's scene's, which tests/images checks.
    let core = |r: &&Value| r["feature"].is_null();
    for kind in schema["kinds"].as_array().unwrap().iter().filter(core) {
        let kind_name = kind["name"].as_str().unwrap();
        let k = Kind::named(kind_name).unwrap();
        let operated = ops
            .iter()
            .any(|op| op.field == "Node.kind" && op.action.eq_ignore_ascii_case(kind_name));
        let refused = refused_by_uikit(k, None);
        match (k.presented(Host::Uikit), operated, refused) {
            (true, true, None) => {}
            (false, _, Some(why)) if why.contains(&format!("does not present {} (", k.name())) => {
                eprintln!("Node.kind {kind_name}\trefused: {why}")
            }
            other => panic!("kind {kind_name}: presented, operated, refused = {other:?}; add an operation for a presented kind, or refuse it by name"),
        }
    }
    for role in schema["roles"].as_array().unwrap().iter().filter(core) {
        let r = Role::named(role["name"].as_str().unwrap()).unwrap();
        match (
            r.presented(Host::Uikit),
            refused_by_uikit(Kind::Box, Some(r)),
        ) {
            (true, None) => {}
            (false, Some(why)) if why.contains(&format!("does not present {} (", r.name())) => {}
            other => panic!("role {}: presented, refused = {other:?}", role["name"]),
        }
    }
    for (position, name) in schema["flags"].as_array().unwrap().iter().enumerate() {
        let name = name.as_str().unwrap();
        let field = format!("Node.flags.{name}");
        let actions: Vec<_> = ops
            .iter()
            .filter(|op| op.field == field)
            .map(|op| op.action)
            .collect();
        if actions.is_empty() {
            check_flag_revisions(name, 1u32.checked_shl(position as u32).unwrap());
        } else {
            assert_eq!(actions, ["set", "change", "remove"], "{field}");
        }
    }
    eprintln!(
        "field table: {fields} fields, {} operations, {reasons} named reasons",
        ops.len()
    );
}

fn check_flag_revisions(name: &str, bit: u32) {
    let mut t = base();
    let kind = if name.starts_with("field") {
        Kind::Field
    } else {
        Kind::Box
    };
    item(&mut t, 1).node.kind = kind as u32;
    let initial = kind.flags();
    let reader = super::reader::Reader::new();
    let mut producer = Producer::new(1, 1).unwrap();
    for flags in [initial, initial | bit, initial] {
        item(&mut t, 1).node.flags = flags;
        let revision = producer
            .next(t.clone())
            .unwrap()
            .expect("each flag transition publishes");
        let ack = Acknowledgement::new(1, revision.header.revision, 1);
        unsafe {
            assert!(
                exact_apple_session::exact_snapshot_apply(
                    reader.0,
                    (&revision as *const Revision).cast()
                ),
                "{name}"
            );
            let held = exact_apple_session::exact_snapshot_node(reader.0, 1)
                .as_ref()
                .unwrap();
            assert_eq!(held.flags, flags, "{name}");
        }
        producer.acknowledge(&ack).unwrap();
    }
}

/// Why UIKit refuses a revision of one node of `kind`, with `role` authored, if it does.
fn refused_by_uikit(kind: Kind, role: Option<Role>) -> Option<String> {
    let mut t = Tables {
        roots: vec![1],
        ..Default::default()
    };
    let node = Node {
        node: 1,
        generation: 1,
        kind: kind as u32,
        ..Default::default()
    };
    t.items.push(Item {
        node,
        children: vec![],
    });
    if let Some(role) = role.filter(|&r| r != kind.role()) {
        t.sides
            .roles
            .insert(1, (Authored::new(1, role as u32, 0, 0), String::new()));
    }
    let revision = Producer::new(1, 1).unwrap().walked(t).unwrap().unwrap();
    revision.presentable(Host::Uikit).err()
}

pub fn simulator_cases() -> Vec<Value> {
    let ops = operations();
    let mut cases: Vec<_> = (0..ops.len()).map(|i| case(&ops, &[i])).collect();
    let paint = ops.iter().position(|op| op.field == "Paint.node").unwrap();
    let clip = ops
        .iter()
        .position(|op| op.field == "ClipRect.x" && op.action == "set")
        .unwrap();
    cases.push(case(&ops, &[paint, clip]));
    let mut seed = 0x1177010u64;
    for depth in [2, 3] {
        for _ in 0..12 {
            let seq: Vec<_> = (0..depth)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    (seed as usize) % ops.len()
                })
                .collect();
            cases.push(case(&ops, &seq));
        }
    }
    let owned: Vec<_> = cases
        .iter()
        .cloned()
        .map(|mut c| {
            c["name"] = json!(format!("{}-owned", c["name"].as_str().unwrap()));
            c["personScroll"] = json!(true);
            c
        })
        .collect();
    cases.extend(owned);
    cases
}
#[test]
#[ignore = "creates and deletes its own simulator; all singles and a fixed pair/triple sample"]
fn applier_schema_comparison() -> Result<()> {
    crate::hourly::catalogue(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let started = Instant::now();
    let cases = [
        simulator_cases(),
        super::programs(),
        super::products::comparison_programs(),
    ]
    .concat();
    let mut rows = vec![];
    let seed = std::env::var("EXACT_APPLIER_SCHEMA_SEED").ok();
    let mut arguments = vec!["--notes-suite", "--applier-fixtures"];
    if let Some(seed) = seed.as_deref() {
        arguments.extend(["--applier-seed", seed]);
    }
    eprintln!(
        "schema simulator: {} cases, seed 0x1177010, full depth-three product {}",
        cases.len(),
        operations().len().pow(3)
    );
    for (index, batch) in cases.chunks(8).enumerate() {
        super::products::install_cases(&mut device, &product, batch)?;
        let (record, pid) = device.launch(&product, &format!("schema-{index}.json"), &arguments)?;
        device.stop(pid)?;
        rows.extend(
            record["fixtures"]
                .as_array()
                .ok_or("schema comparison returned no cases")?
                .iter()
                .cloned(),
        );
        eprintln!(
            "schema: {}/{} in {:?}",
            rows.len(),
            cases.len(),
            started.elapsed()
        );
        if started.elapsed().as_secs() > 600 {
            return Err(
                "schema sample exceeds 600 s; reduce only the seeded higher-depth sample".into(),
            );
        }
    }
    let failures = super::products::qualify(&cases, &rows);
    fs::write(
        root().join("target/schema-comparison.json"),
        serde_json::to_vec_pretty(&rows).unwrap(),
    )
    .unwrap();
    super::assert_fixture_comparisons("applier_schema_comparison", &failures);
    Ok(())
}

#[test]
#[ignore = "checks rounded-border mutations on an owned simulator"]
fn applier_schema_refuses_rounded_border_mutations() -> Result<()> {
    crate::hourly::catalogue(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let name = "uneven-rounded-border";
    let fixture = named("Paint.top", "set", name);
    super::products::install_cases(&mut device, &product, &[fixture])?;
    let mut failures = Vec::new();
    let seeds = [
        ("narrows-rounded-border", "top border side of inner edge"),
        ("widens-rounded-border", "top fill side of inner edge"),
        (
            "changes-rounded-border-radius",
            "top_left: native-pixel alpha differs",
        ),
        ("drops-rounded-border", "native-pixel alpha differs"),
    ];
    for appearance in ["dark", "light"] {
        exact_apple_tool::simulator::simctl(&["ui", &device.id, "appearance", appearance])?;
        for (seed, diagnostic) in seeds {
            let (record, pid) = device.launch(
                &product,
                &format!("{appearance}-{seed}.json"),
                &[
                    "--notes-suite",
                    "--applier-fixtures",
                    "--applier-seed",
                    seed,
                ],
            )?;
            device.stop(pid)?;
            let row = &record["fixtures"][0];
            let observations = &row["failures"];
            let caught = row["name"] == name
                && observations.as_array().is_some_and(|observations| {
                    observations.iter().any(|observation| {
                        observation["observation"] == "paint"
                            && observation["step"] == 2
                            && observation["diagnostic"]
                                .as_str()
                                .is_some_and(|text| text.contains(diagnostic))
                    })
                });
            eprintln!("{appearance} {seed}: {row}");
            if !caught {
                failures.push(format!(
                    "{appearance} {seed}: expected paint refusal containing {diagnostic}"
                ));
            }
        }
    }
    super::assert_fixture_comparisons("applier_schema_refuses_rounded_border_mutations", &failures);
    Ok(())
}

#[test]
#[ignore = "checks rounded-corner mutations with zero-width border sides on an owned simulator"]
fn applier_schema_refuses_zero_border_rounded_corner_mutations() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "exact3-paint-checks-probe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("Scene.h"), exact_scene::C_HEADER).map_err(|e| e.to_string())?;
    fs::write(dir.join("SceneReader.swift"), exact_scene::SWIFT).map_err(|e| e.to_string())?;

    let probe_swift = r#"import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl

func isSceneScrollSurface(_ view: UIView) -> Bool { false }
func hasGestureBridge(_ view: UIView) -> Bool { false }

extension SceneBox {
    func refreshScopedPaint(after _: UITraitCollection?) {}
}

func exact_snapshot_observe(
    _ raw: UnsafeMutableRawPointer?,
    _ offsets: UnsafePointer<UInt8>?,
    _ offsetsLen: Int,
    _ out: UnsafeMutablePointer<UInt8>?,
    _ outLen: Int
) -> Int { 0 }

func windowAccessibility(_ host: SessionView) -> [[String: Any]] { [] }
func windowElements(_ host: SessionView, root: UIView) -> [NSObject] { [] }
func buttonChecks(_ host: SessionView, _ expected: Snapshot, _ id: UInt32) -> [String] { [] }
func colour(_ color: UIColor?, in view: UIView) -> [CGFloat] { [] }

final class Snapshot {
    var raw: UnsafeMutableRawPointer?
    var header = ExactSceneHeader()
    var nodes: [ExactSceneNode] = []
    var entries: [ExactSceneEntry] = []
    var paints: [UInt32: ExactScenePaint] = [:]
    func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
        table == .paint ? (paints[id] as? T) : nil
    }
    func node(_ id: UInt32) -> ExactSceneNode? { nil }
    func node(_ id: Int64) -> ExactSceneNode? { nil }
    func parent(_ id: UInt32) -> Int64 { -1 }
    func parent(_ id: Int64) -> Int64 { -1 }
    func children(_ id: UInt32) -> [UInt32] { [] }
    func text(_ id: UInt32) -> String { "" }
    func font(_ id: UInt32) -> Float? { nil }
    func inert(_ id: UInt32) -> Bool { false }
}

final class SessionView: UIView {
    var snapshot: Snapshot?
    var views: [UInt32: UIView] = [:]
    var layers: [UInt32: CALayer] = [:]
    var contentRect: CGRect { bounds }
    var paintCache: [ObjectIdentifier: LayerPaint] = [:]
    var inkCache: [UInt64: UIColor] = [:]
    var paintOrderNodes = Set<UInt32>()
    func takePooledLayer() -> CALayer? { nil }
    func poolRemovedLayer(_ layer: CALayer) { layer.removeFromSuperlayer() }
    func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
    func placeLayer(_ layer: CALayer, below: CALayer, in parent: CALayer) {
        parent.insertSublayer(layer, below: below)
    }
    var navigation: [UInt32: UINavigationController] = [:]
    var pressSink: ((ExactSceneTarget) -> Void)?
    var textSink: ((ExactSceneTarget) -> Void)?
    var seed: String?
    func seeded(_ name: String) -> Bool { seed == name }
    func placement(_ id: UInt32) -> (UIView, CGRect)? { nil }
}

private func paintRow(_ p: ExactScenePaint) -> [String: Any] {
    [
        "background_light": NSNumber(value: p.background_light),
        "background_dark": NSNumber(value: p.background_dark),
        "top": NSNumber(value: p.top),
        "right": NSNumber(value: p.right),
        "bottom": NSNumber(value: p.bottom),
        "left": NSNumber(value: p.left),
        "top_light": NSNumber(value: p.top_light),
        "top_dark": NSNumber(value: p.top_dark),
        "right_light": NSNumber(value: p.right_light),
        "right_dark": NSNumber(value: p.right_dark),
        "bottom_light": NSNumber(value: p.bottom_light),
        "bottom_dark": NSNumber(value: p.bottom_dark),
        "left_light": NSNumber(value: p.left_light),
        "left_dark": NSNumber(value: p.left_dark),
        "top_left_x": NSNumber(value: p.top_left_x),
        "top_left_y": NSNumber(value: p.top_left_y),
        "top_right_x": NSNumber(value: p.top_right_x),
        "top_right_y": NSNumber(value: p.top_right_y),
        "bottom_right_x": NSNumber(value: p.bottom_right_x),
        "bottom_right_y": NSNumber(value: p.bottom_right_y),
        "bottom_left_x": NSNumber(value: p.bottom_left_x),
        "bottom_left_y": NSNumber(value: p.bottom_left_y),
    ]
}

private func runChecks(_ controller: UIViewController) -> [String] {
    var failures: [String] = []
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
    let view = UIView(frame: CGRect(x: 20, y: 20, width: 100, height: 60))
    host.addSubview(view)
    controller.view.addSubview(host)
    let snap = Snapshot()
    host.snapshot = snap
    host.views[1] = view

    var borderless = ExactScenePaint()
    borderless.node = 1
    borderless.background_light = 0x334455ff
    borderless.background_dark = 0x445566ff
    borderless.top_left_x = 10; borderless.top_left_y = 10
    borderless.top_right_x = 10; borderless.top_right_y = 10
    borderless.bottom_right_x = 10; borderless.bottom_right_y = 10
    borderless.bottom_left_x = 10; borderless.bottom_left_y = 10

    var singleSided = borderless
    singleSided.top = 2
    singleSided.top_light = 0xff0000ff
    singleSided.top_dark = 0x00ff00ff

    var translucentActive = borderless
    translucentActive.top = 2
    translucentActive.top_light = 0xff000080
    translucentActive.top_dark = 0x00ff0080

    let styles: [(String, UIUserInterfaceStyle)] = [("light", .light), ("dark", .dark)]
    for (appearance, uiStyle) in styles {
        host.overrideUserInterfaceStyle = uiStyle
        host.layoutIfNeeded()
        for (name, p) in [("borderless-rounded-box", borderless), ("single-sided-rounded-box", singleSided)] {
            snap.paints[1] = p
            let row = paintRow(p)
            for seed in ["", "flattens-corners", "changes-rounded-border-radius"] {
                let backdrop = CALayer()
                backdrop.frame = view.bounds
                backdrop.contentsScale = host.window?.screen.scale ?? UIScreen.main.scale
                host.layers[1] = backdrop
                host.seed = seed == "flattens-corners" ? seed : nil
                host.paint(p, view.bounds.size, on: backdrop)
                host.seed = seed.isEmpty ? nil : seed
                let result = paintChecks(host, view, row, 1)
                if seed.isEmpty {
                    if !result.isEmpty {
                        failures.append("\(appearance) control \(name): unexpected \(result)")
                    }
                } else {
                    let caught = result.contains { $0.contains("native-pixel alpha differs") }
                    if !caught {
                        failures.append("\(appearance) \(seed) \(name): expected corner mismatch, got \(result)")
                    }
                }
            }
        }
        // An active border side that is semi-transparent still skips corner alpha verification.
        snap.paints[1] = translucentActive
        let backdrop = CALayer()
        backdrop.frame = view.bounds
        backdrop.contentsScale = host.window?.screen.scale ?? UIScreen.main.scale
        host.layers[1] = backdrop
        host.seed = "flattens-corners"
        host.paint(translucentActive, view.bounds.size, on: backdrop)
        let result = paintChecks(host, view, paintRow(translucentActive), 1)
        if result.contains(where: { $0.contains("native-pixel alpha differs") }) {
            failures.append("\(appearance) translucent-active: corner check should skip semi-transparent active border: \(result)")
        }
    }
    return failures
}

@main final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ app: UIApplication, configurationForConnecting s: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let cfg = UISceneConfiguration(name: "Exact", sessionRole: s.role)
        cfg.delegateClass = SceneDelegate.self
        return cfg
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let ws = scene as? UIWindowScene else { return }
        let vc = UIViewController()
        vc.view.backgroundColor = .systemBackground
        let w = UIWindow(windowScene: ws)
        w.rootViewController = vc
        self.window = w
        w.makeKeyAndVisible()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
            let failures = runChecks(vc)
            let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
            try! data.write(to: docs.appendingPathComponent("result.json"), options: .atomic)
        }
    }
}
"#;
    fs::write(dir.join("ProbeApp.swift"), probe_swift).map_err(|e| e.to_string())?;

    let sdk = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let triple = "arm64-apple-ios16.0-simulator";
    let bundle = dir.join("PaintCheckProbe.app");
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
    let id = "org.exact.paint-check-probe";
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>PaintCheckProbe</string>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleName</key><string>PaintCheckProbe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>16.0</string><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict>
  <key>UIApplicationSupportsMultipleScenes</key><false/>
  <key>UISceneConfigurations</key><dict>
    <key>UIWindowSceneSessionRoleApplication</key><array><dict>
      <key>UISceneConfigurationName</key><string>Exact</string>
      <key>UISceneClassName</key><string>UIWindowScene</string>
      <key>UISceneDelegateClassName</key><string>Probe.SceneDelegate</string>
    </dict></array>
  </dict>
</dict>
</dict></plist>"#
    );
    fs::write(bundle.join("Info.plist"), plist).map_err(|e| e.to_string())?;
    let executable = bundle.join("PaintCheckProbe");
    let args = vec![
        "swiftc".into(),
        "-sdk".into(),
        sdk,
        "-target".into(),
        triple.into(),
        "-swift-version".into(),
        "5".into(),
        "-module-name".into(),
        "Probe".into(),
        "-D".into(),
        "BOX_PAINT".into(),
        "-import-objc-header".into(),
        dir.join("Scene.h").display().to_string(),
        dir.join("SceneReader.swift").display().to_string(),
        build::seed_patches::stage_file(
            &root().join("apple/swift/Style.swift"),
            &dir.join("seeded_swift"),
            build::seed_patches::SeedSelection::Only("flattens-corners"),
        )?
        .display()
        .to_string(),
        root()
            .join("apple/tests/swift/SceneChecks.swift")
            .display()
            .to_string(),
        dir.join("ProbeApp.swift").display().to_string(),
        "-o".into(),
        executable.display().to_string(),
    ];
    exact_apple_tool::run_swift(&args, &dir)?;
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &[
            "--force".into(),
            "--sign".into(),
            "-".into(),
            bundle.display().to_string(),
        ],
    )?;

    let product = Product {
        bundle: bundle.clone(),
        executable,
        identifier: id.into(),
        executable_bytes: 0,
        bundle_bytes: 0,
        ledger: Default::default(),
    };
    let mut device = Simulator::named(&format!("paint-check-probe-{}", std::process::id()))?;
    let outcome = (|| -> Result<()> {
        device.install(&product)?;
        let _ = fs::remove_file(device.documents(&product)?.join("result.json"));
        let pid = device.start(&product, &[])?;
        let record = device.tree(&product, "result.json", pid);
        device.stop(pid)?;
        let record = record?;
        let failures = record["failures"].as_array().ok_or("missing failures")?;
        assert!(
            failures.is_empty(),
            "zero-border paintChecks probe failed: {failures:?}"
        );
        Ok(())
    })();
    let deleted = device.delete();
    let _ = fs::remove_dir_all(&dir);
    outcome?;
    deleted
}

#[test]
#[ignore = "creates and deletes its own simulator for acknowledgement schedules"]
fn applier_timing_comparison() -> Result<()> {
    build::prebuild(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let cases: Vec<_> = super::products::comparison_programs()
        .into_iter()
        .filter(|c| c.get("timing").is_some())
        .collect();
    super::products::install_cases(&mut device, &product, &cases)?;
    let (record, pid) = device.launch(
        &product,
        "timing.json",
        &["--notes-suite", "--applier-fixtures"],
    )?;
    device.stop(pid)?;
    let failures = super::products::qualify(
        &cases,
        record["fixtures"]
            .as_array()
            .ok_or("timing returned no cases")?,
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
#[ignore = "compares UIKit input receipts after a person scrolls the schema fixtures"]
fn applier_schema_owned_scroll_reports_the_visible_target() -> Result<()> {
    build::prebuild(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let cases: Vec<_> = simulator_cases()
        .into_iter()
        .filter(|c| c["name"] == "schema-17-owned")
        .collect();
    assert_eq!(cases.len(), 1);
    super::products::install_cases(&mut device, &product, &cases)?;
    let (record, pid) = device.launch(
        &product,
        "projection-probe.json",
        &["--notes-suite", "--applier-fixtures"],
    )?;
    pixel_evidence(&device, &product, "projection-probe")?;
    device.stop(pid)?;
    let rows = record["fixtures"]
        .as_array()
        .ok_or("projection probe returned no cases")?;
    for row in rows {
        eprintln!("{}: {}", row["name"], row["failures"]);
    }
    let failures = super::products::qualify(&cases, rows);
    super::assert_fixture_comparisons(
        "applier_schema_owned_scroll_reports_the_visible_target",
        &failures,
    );
    for (seed, receipt) in [
        ("field-receipt-needs-session", "[]"),
        ("field-target-generation-zero", "[\"1/2/0\"]"),
    ] {
        let (seeded, pid) = device.launch(
            &product,
            &format!("{seed}.json"),
            &[
                "--notes-suite",
                "--applier-fixtures",
                "--applier-seed",
                seed,
            ],
        )?;
        device.stop(pid)?;
        let rows = seeded["fixtures"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{seeded}");
        assert_eq!(rows[0]["name"], "schema-17-owned", "{seeded}");
        assert_eq!(
            rows[0]["failures"],
            json!([{
                "diagnostic": format!("press: receipt count or node/revision/generation differs from scene hit. UITextField, applied 2, expected 1/2/1, received {receipt}"),
                "observation": "press",
                "step": 2,
            }]),
            "{seed} did not produce its own receipt mismatch: {seeded}"
        );
        eprintln!("{seed} refused: {}", rows[0]["failures"]);
    }
    Ok(())
}

pub fn named(field: &str, action: &str, name: &str) -> Value {
    let ops = operations();
    let index = ops
        .iter()
        .position(|op| op.field == field && op.action == action)
        .unwrap();
    let mut value = case(&ops, &[index]);
    value["name"] = json!(name);
    value
}
pub const CLIP_READER_CASE: &str = "scene-clip-hit-reader";
#[test]
fn scene_clip_rows_bound_descendant_hits() {
    let mut t = base();
    t.sides.clips.insert(
        50,
        (
            ClipRect {
                node: 50,
                x: 5.,
                y: 5.,
                width: 70.,
                height: 30.,
            },
            String::new(),
        ),
    );
    let revision = Producer::new(1, 1).unwrap().next(t).unwrap().unwrap();
    let mut scene = Snapshot::default();
    scene.apply(&revision).unwrap();
    let actual = scene.hit(25., 135., &|id| {
        if id == 50 {
            (0., 160.)
        } else {
            (0., 0.)
        }
    });
    let errors = if actual.is_none() {
        vec![]
    } else {
        vec![
            json!({"step":1,"observation":"reader","diagnostic":format!("clip-hit: point (25,135) outside ClipRect resolves {actual:?}")}),
        ]
    };
    let failures = super::products::qualify(
        &[json!({"name":CLIP_READER_CASE})],
        &[json!({"name":CLIP_READER_CASE,"failures":errors})],
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
