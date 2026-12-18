mod support;
use exact_painted::Read;
use exact_scene::*;
use support::*;

fn output(s: &Snapshot) -> Result<Read, String> {
    exact_painted::read(s).map(|mut out| {
        out.revision = 0;
        out
    })
}

fn fresh(t: Tables) -> Snapshot {
    let mut s = Snapshot::default();
    s.apply(&Producer::new(1, 1).unwrap().next(t).unwrap().unwrap())
        .unwrap();
    s
}

fn same(s: &Snapshot, t: Tables) -> Result<(), String> {
    let fresh = fresh(t);
    if exact_painted::read_accessibility(s) == exact_painted::read_accessibility(&fresh)
        && output(s) == output(&fresh)
    {
        Ok(())
    } else {
        Err("reader output differs from a whole snapshot".into())
    }
}

const PAINT: &str = "component Paint\n  state red = false\n  action change\n    red = !red\n  view\n    button appearance=\"none\" press=change testId=\"change\"\n      box width=30 height=20 background-color=(red ? \"#ff0000\" : \"#0000ff\")\n        text \"Change\"\n";

fn paint_change() -> (Snapshot, Revision, Tables) {
    let mut r = source(PAINT);
    let first = r.snapshot().clone();
    press(&mut r, "change");
    let change = r.last_revision.clone().unwrap();
    let tables = r.snapshot().tables();
    (first, change, tables)
}

#[test]
fn a_paint_only_change_changes_only_its_table() {
    let (mut s, r, t) = paint_change();
    assert_eq!(r.header.tables, 1 << Table::Paint as u32);
    assert_eq!(r.paints.len(), 1);
    assert!(r.nodes.is_empty() && r.removals.is_empty());
    s.apply(&r).unwrap();
    same(&s, t).unwrap();
}

#[test]
fn switching_patterns_leaves_paint_alone_and_retires_the_last_pattern() {
    let mut app = source(
        r##"component Borders:
  state line = "dashed"
  action change:
    line = (line == "dashed" ? "dotted" : (line == "dotted" ? "solid" : "dashed"))
  view:
    button aria-label="Change line" appearance="none" testId="change" press=change:
      view testId="sample" width=232 height=20 border-color="#112233" border-width=1 border-top-style=line border-right-style=(line == "dashed" ? "dotted" : "solid") border-bottom-style="solid" border-left-style="hidden"
"##,
    );
    let id = app.find("sample");
    let paint = |app: &Harness| app.snapshot().row::<Paint>(id).unwrap().0;
    let styles = |app: &Harness| {
        app.snapshot()
            .row::<BorderPattern>(id)
            .map(|(row, _)| row.styles.to_le_bytes())
    };
    let first = paint(&app);
    let dash = KernelBorderStyle::Dashed as u8;
    let dot = KernelBorderStyle::Dotted as u8;
    assert_eq!(
        [first.top, first.right, first.bottom, first.left],
        [1., 1., 1., 0.]
    );
    assert_eq!(styles(&app), Some([dash, dot, 0, 0]));
    for expected in [Some([dot, 0, 0, 0]), None, Some([dash, dot, 0, 0])] {
        press(&mut app, "change");
        let change = app.last_revision.as_ref().unwrap();
        assert_eq!(
            change.header.tables,
            Header::table_bit(Table::BorderPattern as u32)
        );
        assert!(change.raising().is_empty());
        assert_eq!(app.snapshot().tier(id, Host::Uikit), Some(Tier::View));
        assert_eq!(app.snapshot().tier(id, Host::Painted), Some(Tier::Layer));
        assert!(change.paints.is_empty());
        assert_eq!(paint(&app), first);
        assert_eq!(styles(&app), expected);
        if expected.is_some() {
            assert_eq!(change.border_patterns.len(), 1);
            assert_eq!(change.children.len(), change.header.roots as usize);
            let frame = std::mem::size_of::<Header>() + std::mem::size_of_val(&change.children[..]);
            assert_eq!(change.size(), frame + std::mem::size_of::<BorderPattern>());
        } else {
            assert_eq!(
                change.removals,
                [Removal::new(id.into(), Table::BorderPattern as u32)]
            );
        }
    }
}

#[test]
fn chart_pays_only_for_visible_patterned_lines() {
    let chart = r##"component Chart:
  state alternate = false
  action sample:
    alternate = !alternate
  view:
    button appearance="none" testId="sample" press=sample aria-label="New sample":
      column gap=6:
        for metric in ["CPU", "Memory", "Network"] key=metric:
          column width=240 border-radius=14 background-color="#f0f0f3" overflow="hidden":
            view position="relative" height=48 margin=4:
              view position="absolute" left=0 right=0 top="55%" height=0 border-top-style="dashed" border-top-width=1 border-top-color="#0588f0" opacity=0.45
              view position="absolute" width=7 height=7 left="40%" top="15%" border-radius=3.5 border-style="solid" border-width=1.5 border-color="#0588f0"
              view position="absolute" right=-2.5 top="30%" width=5 height=5 border-radius=2.5 background-color=(alternate ? "#8347b9" : "#0588f0")
            text metric
"##;
    let sizes = ["solid", "dashed"].map(|style| {
        let mut app = source(&chart.replace("dashed", style));
        let first = app.last_revision.as_ref().unwrap();
        assert_eq!(first.paints.len(), 12);
        assert_eq!(
            first.border_patterns.len(),
            if style == "dashed" { 3 } else { 0 }
        );
        let bytes = first.size();
        let marks = first.paints.iter().filter(|p| p.top == 1.).count();
        press(&mut app, "sample");
        let change = app.last_revision.as_ref().unwrap();
        assert!(change.border_patterns.is_empty());
        assert_eq!(marks, 3);
        assert_eq!(change.paints.len(), 3);
        (bytes, change.size())
    });
    let [(plain, update), (dashed, next)] = sizes;
    assert_eq!(dashed - plain, 3 * std::mem::size_of::<BorderPattern>());
    assert_eq!(next, update);
    println!("three charts with 12 paint rows, solid {plain} bytes, dashed {dashed} bytes, update {update} bytes");
}

#[test]
fn seeded_paint_row_dropped_on_a_change_is_refused() {
    let (s, mut r, t) = paint_change();
    let mut normal = s.clone();
    normal.apply(&r).unwrap();
    same(&normal, t.clone()).unwrap();
    r.paints.clear();
    let mut mutated = s;
    mutated.apply(&r).unwrap();
    assert!(same(&mutated, t).unwrap_err().contains("whole snapshot"));
}

#[test]
fn seeded_covered_entry_reported_reachable_is_refused() {
    let mut r = boot("apps/notes/app.contract");
    reply(&mut r, "list", "notes.json");
    press(&mut r, "row-2");
    reply(&mut r, "detail", "note-2.json");
    let s = r.snapshot();
    let mut accessibility = exact_painted::read_accessibility(s).unwrap();
    fn has_covered(s: &Snapshot, nodes: &[exact_painted::Accessible]) -> Result<(), String> {
        for a in nodes {
            if s.navigation_covered(a.node) && a.reachable {
                return Err("covered entry is reachable".into());
            }
            has_covered(s, &a.children)?;
        }
        Ok(())
    }
    has_covered(s, &accessibility).unwrap();
    fn seed(nodes: &mut [exact_painted::Accessible]) -> usize {
        let mut changed = 0;
        for n in nodes {
            if !n.reachable {
                n.reachable = true;
                changed += 1;
            }
            changed += seed(&mut n.children);
        }
        changed
    }
    assert!(seed(&mut accessibility) > 0);
    assert!(has_covered(s, &accessibility)
        .unwrap_err()
        .contains("covered"));
}

#[test]
fn seeded_unused_paint_row_grows_hello_and_is_refused() {
    let r = boot("apps/hello/app.contract");
    let mut revision = r.last_revision.clone().unwrap();
    let check = |r: &Revision| {
        if r.size() <= support::HELLO_BYTES {
            Ok(())
        } else {
            Err("hello snapshot grows")
        }
    };
    check(&revision).unwrap();
    assert!(
        revision.paints.is_empty() && revision.stacking.is_empty() && revision.colours.is_empty()
    );
    revision.paints.push(Paint::new(
        revision.nodes[0].node,
        0,
        0,
        0.,
        0,
        0,
        0.,
        0,
        0,
        0.,
        0,
        0,
        0.,
        0,
        0,
        0.,
        0.,
        0.,
        0.,
        0.,
        0.,
        0.,
        0.,
    ));
    assert_eq!(check(&revision), Err("hello snapshot grows"));
}

#[test]
fn generated_boundary_exposes_sparse_arrays() {
    let r = source(PAINT);
    let revision = r.last_revision.as_ref().unwrap();
    assert_eq!(revision.array(Array::Paints).1, 1);
    assert_eq!(revision.array(Array::Stacking).1, revision.stacking.len());
    assert_eq!(revision.array(Array::Colours).1, revision.colours.len());
    assert_eq!(
        revision.array(Array::Paints).0,
        revision.paints.as_ptr().cast()
    );
    assert!(C_HEADER.contains("int64_t rank;"));
    assert!(SWIFT.contains("var stacking: UnsafeBufferPointer<ExactScenePaintOrder>"));
    assert_eq!(
        std::mem::size_of::<Paint>(),
        if cfg!(exact_native) { 96 } else { 92 }
    );
    assert_eq!(std::mem::size_of::<BorderPattern>(), 8);
    assert_eq!(std::mem::size_of::<PaintOrder>(), 24);
    assert_eq!(std::mem::size_of::<TextColour>(), 12);
}

#[test]
fn paint_removal_and_text_colour_changes_use_the_same_keyed_rule() {
    let mut r = source("component Paint\n  state on = true\n  action change\n    on = !on\n  view\n    button appearance=\"none\" testId=\"change\" press=change\n      box width=30 height=20 background-color=(on ? \"#ff0000\" : \"#00000000\")\n        text \"Change\" color=(on ? \"#ff0000\" : \"#0000ff\")\n");
    let first = r.last_revision.clone().unwrap();
    let mut s = r.snapshot().clone();
    let painted = first.paints[0].node;
    assert_eq!(s.tier(painted, Host::Painted), Some(Tier::Layer));
    assert_eq!(s.tier(painted, Host::Uikit), Some(Tier::View));
    press(&mut r, "change");
    let change = r.last_revision.clone().unwrap();
    assert_eq!(
        change.header.tables,
        (1 << Table::Paint as u32) | (1 << Table::TextColour as u32)
    );
    assert_eq!(change.removals.len(), 1);
    assert_eq!(
        (change.removals[0].table, change.removals[0].key),
        (Table::Paint as u32, u64::from(painted))
    );
    assert_eq!(change.colours.len(), 1);
    s.apply(&change).unwrap();
    same(&s, r.snapshot().tables()).unwrap();
    assert_eq!(s.tier(painted, Host::Painted), Some(Tier::Nothing));
}

#[test]
fn missing_revision_and_clips_refuse_with_a_fix() {
    assert!(exact_painted::read(&Snapshot::default())
        .unwrap_err()
        .contains("apply a whole snapshot"));
    let r = boot("apps/hello/app.contract");
    let read = exact_painted::read(r.snapshot()).unwrap();
    read.require_clips().unwrap();
    assert_eq!(read.display_text(), read.clone().display_text());
}

#[test]
fn stacking_and_text_colour_each_change_only_their_own_table() {
    for (box_style, text_style, table) in [
        (
            "position=\"relative\" z-index=(on ? 2 : 1)",
            "",
            Table::PaintOrder,
        ),
        (
            "",
            "color=(on ? \"#ff0000\" : \"#0000ff\")",
            Table::TextColour,
        ),
    ] {
        let mut runner = source(&format!("component Side\n  state on = true\n  action change\n    on = !on\n  view\n    button appearance=\"none\" press=change testId=\"change\"\n      box width=30 height=20 {box_style}\n        text \"Change\" {text_style}\n"));
        let mut applied = runner.snapshot().clone();
        press(&mut runner, "change");
        let change = runner.last_revision.clone().unwrap();
        assert_eq!(change.header.tables, 1 << table as u32);
        assert!(change.nodes.is_empty() && change.removals.is_empty());
        applied.apply(&change).unwrap();
        same(&applied, runner.snapshot().tables()).unwrap();
    }
}

#[test]
fn every_notes_screen_is_drawable() {
    let mut r = boot("apps/notes/app.contract");
    let mut states = vec![r.snapshot().tables()];
    reply(&mut r, "list", "notes.json");
    states.push(r.snapshot().tables());
    press(&mut r, "row-2");
    states.push(r.snapshot().tables());
    reply(&mut r, "detail", "note-2.json");
    states.push(r.snapshot().tables());
    for tables in states {
        let s = fresh(tables);
        let read = exact_painted::read(&s).unwrap();
        for node in s.paint_order() {
            let categories = usize::from(read.covered.contains(&node))
                + usize::from(read.display.iter().any(|d| d.node == node))
                + usize::from(read.owned.iter().any(|&(n, _)| n == node));
            assert_eq!(
                categories, 1,
                "node {node} must be drawn, covered or control-owned"
            );
        }
        for &(_, owner) in &read.owned {
            assert!(read
                .display
                .iter()
                .any(|d| d.node == owner && d.drawn_by_role.is_some()));
        }
        for item in read.display.iter().filter(|d| d.text.is_some()) {
            let mut root = item.node;
            while let Some(parent) = s.parent(root) {
                root = parent;
            }
            let (rx, ry, rw, rh) = s.window_frame(root).unwrap();
            let (x, y, w, h) = item.rectangle;
            assert!(w > 0. && h > 0. && x >= rx && y >= ry && x + w <= rx + rw && y + h <= ry + rh);
        }
    }
}

#[test]
fn a_drawing_reader_refuses_the_role_but_the_accessibility_reader_can_read_it() {
    let app = source("component App\n  view\n    text \"Label\" color=\"CanvasText\"\n");
    let tables = app.snapshot().tables();
    let snapshot = fresh(tables.clone());
    let expected = "painted does not present platform colour role `CanvasText` for color (node 1)";
    let refusal = exact_painted::read(&snapshot).unwrap_err();
    assert!(refusal.contains(expected), "{refusal}");
    println!("{refusal}");
    assert_eq!(
        exact_painted::read_accessibility(&snapshot).unwrap().len(),
        1
    );
    let mut seeded = tables;
    seeded.sides.colour_roles.clear();
    assert!(exact_painted::read(&fresh(seeded)).is_ok());
}
