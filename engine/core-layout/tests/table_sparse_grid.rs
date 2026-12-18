//! Regression tests for sparse HTML table grid formation and track capping
//! in `exact-core-layout` (LLP 1241).
#![forbid(unsafe_code)]

use exact_core::{
    layout_seam::{Constraints, LayoutKind, Rect},
    style_ir::*,
    CoreSession, SlotId,
};
use exact_core_layout::driver_grid_without_inline;

fn rule(property: StylePropId, value: StyleValue) -> StyleRule {
    StyleRule {
        selector: Selector::default(),
        specificity: 1,
        order: 0,
        property,
        operand: StyleOperand::Value(value),
    }
}

fn site(rules: &[StyleRule]) -> StyleSite {
    StyleSite::new(StyleIr::compile(rules).unwrap())
}

fn fixed_box(w: i32, h: i32) -> StyleSite {
    site(&[
        rule(StylePropId::WIDTH, StyleValue::Length(w * 64)),
        rule(StylePropId::HEIGHT, StyleValue::Length(h * 64)),
    ])
}

#[test]
fn a_table_keeps_its_height_when_a_wide_cell_breaks_the_ratio() {
    for (property, height) in [(StylePropId::HEIGHT, 40), (StylePropId::MIN_HEIGHT, 58)] {
        let mut session = CoreSession::new(1);
        session.set_layout_factory(Some(driver_grid_without_inline));
        let table = session
            .turn(|t| {
                let parent = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(120 * 64, 120 * 64),
                    StyleSite::default(),
                )?;
                let mut mount = |parent, kind, style| {
                    t.layout_node("", Some(parent), kind, Constraints::default(), style)
                };
                let ratio = StyleValue::Ratio([2.0_f32.to_bits(), 1.0_f32.to_bits()]);
                let table = mount(
                    parent,
                    LayoutKind::Table,
                    site(&[
                        rule(property, StyleValue::Length(40 * 64)),
                        rule(StylePropId::ASPECT_RATIO, ratio),
                    ]),
                )?;
                let row = mount(table, LayoutKind::TableRow, StyleSite::default())?;
                let cell = mount(row, LayoutKind::TableCell, StyleSite::default())?;
                mount(cell, LayoutKind::Container, fixed_box(110, 10))?;
                Ok(table)
            })
            .unwrap();
        let rect = session.reader().get(table).unwrap().layout.unwrap().rect;
        assert_eq!([rect.width, rect.height], [116 * 64, height * 64]);
    }
}

/// Overlapping downward spans with distinct expiries preserve exact HTML §4.9.12.1
/// placement:
/// - row 0: td0 (col 0, rowspan 1), td1 (col 1, rowspan 3)
/// - row 1: td2 (colspan 2, rowspan 2 -> col 0..2, overlaps col 1), td3 (col 2)
/// - row 2: td4 (skips col 0..2 -> col 2)
/// - row 3: td5 (all downward spans expired -> col 0)
#[test]
fn overlapping_downward_spans_place_cells_per_html_algorithm() {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(driver_grid_without_inline));
    let (td0, td1, td2, td3, td4, td5): (SlotId, SlotId, SlotId, SlotId, SlotId, SlotId) = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(400 * 64, 400 * 64),
                StyleSite::default(),
            )?;
            let table = t.layout_node(
                "",
                Some(root),
                LayoutKind::Table,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let tbody = t.layout_node(
                "",
                Some(table),
                LayoutKind::TableBody,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let add_cell = |t: &mut exact_core::Turn<'_>,
                            row: SlotId,
                            colspan: Option<u32>,
                            rowspan: Option<u32>|
             -> Result<SlotId, exact_core::CoreFault> {
                let td = t.layout_node(
                    "",
                    Some(row),
                    LayoutKind::TableCell,
                    Constraints::default(),
                    StyleSite::default(),
                )?;
                if let Some(c) = colspan {
                    t.set_table_span(td, false, Some(c))?;
                }
                if let Some(r) = rowspan {
                    t.set_table_span(td, true, Some(r))?;
                }
                let _box = t.layout_node(
                    "",
                    Some(td),
                    LayoutKind::Container,
                    Constraints::default(),
                    fixed_box(10, 10),
                )?;
                Ok(td)
            };

            let r0 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td0 = add_cell(t, r0, None, None)?;
            let td1 = add_cell(t, r0, None, Some(3))?;

            let r1 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td2 = add_cell(t, r1, Some(2), Some(2))?;
            let td3 = add_cell(t, r1, None, None)?;

            let r2 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td4 = add_cell(t, r2, None, None)?;

            let r3 = t.layout_node(
                "",
                Some(tbody),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
            let td5 = add_cell(t, r3, None, None)?;

            Ok((td0, td1, td2, td3, td4, td5))
        })
        .unwrap();

    let rect = |id: SlotId| -> Rect { s.reader().get(id).unwrap().layout.unwrap().rect };
    let (p0, p1, p2, p3, p4, p5) = (
        rect(td0),
        rect(td1),
        rect(td2),
        rect(td3),
        rect(td4),
        rect(td5),
    );
    // Column 0 x == td0.x == td2.x == td5.x; column 1 x == td1.x > col 0;
    // column 2 x == td3.x == td4.x > col 1.
    assert_eq!(p0.x, p2.x, "td2 starts in col 0");
    assert_eq!(p0.x, p5.x, "td5 returns to col 0 after spans expire");
    assert!(p1.x > p0.x, "td1 is in col 1");
    assert_eq!(p3.x, p4.x, "td3 and td4 are both in col 2");
    assert!(p3.x > p1.x, "col 2 is right of col 1");
}

/// Sparse span tracking handles high `colspan` + `rowspan=0` across many rows
/// without O(rows × Σcolspan) dense matrix allocation and stays bounded under
/// the grid track limit.
#[test]
fn high_colspan_rowspan_table_forms_sparsely_and_stays_bounded() {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(driver_grid_without_inline));
    let start = std::time::Instant::now();
    // 200 cells × colspan=1000 with rowspan=0 across 200 rows would allocate
    // 200 × 200,000 = 40,000,000 bools (~40 MB) in a dense `Vec<Vec<bool>>`
    // and 200,000 GridTrackSize entries (~5+ MB) when uncapped.
    let result = s.turn(|t| {
        let root = t.layout_node(
            "",
            None,
            LayoutKind::Container,
            Constraints::new(400 * 64, 400 * 64),
            StyleSite::default(),
        )?;
        let table = t.layout_node(
            "",
            Some(root),
            LayoutKind::Table,
            Constraints::default(),
            StyleSite::default(),
        )?;
        let r0 = t.layout_node(
            "",
            Some(table),
            LayoutKind::TableRow,
            Constraints::default(),
            StyleSite::default(),
        )?;
        for _ in 0..200 {
            let td = t.layout_node(
                "",
                Some(r0),
                LayoutKind::TableCell,
                Constraints::default(),
                StyleSite::default(),
            )?;
            t.set_table_span(td, false, Some(1000))?;
            t.set_table_span(td, true, Some(0))?;
        }
        for _ in 0..200 {
            t.layout_node(
                "",
                Some(table),
                LayoutKind::TableRow,
                Constraints::default(),
                StyleSite::default(),
            )?;
        }
        Ok(table)
    });
    let elapsed = start.elapsed();
    // Note: core grid caps tracks at `MAX_GRID_TRACKS` (4096) and refuses
    // layouts exceeding that limit cleanly, or succeeds once capped; either way
    // `form_grid` must complete rapidly without allocating O(rows × total_colspan).
    assert!(
        elapsed.as_secs() < 5,
        "table formation took too long: {elapsed:?}"
    );
    // Once columns and placements are capped cleanly to MAX_GRID_TRACKS, this
    // turn completes without a GridTrackLimit refusal!
    let table = result.expect("capped table should lay out without GridTrackLimit refusal");
    let layout = s.reader().get(table).unwrap().layout.unwrap();
    assert!(layout.rect.width >= 0 && layout.rect.height >= 0);
}

/// Only the direct children of a removed table become roots. Its row groups
/// regain their ordinary children and take part even when they have no rows.
#[test]
fn table_removal_leaves_the_same_forest_as_a_fresh_mount() {
    let forest = |in_table: bool| {
        let mut s = CoreSession::new(1);
        s.set_layout_factory(Some(driver_grid_without_inline));
        let (table, parts) = s
            .turn(|t| {
                let mut mount = |parent, kind, style| {
                    t.layout_node("", parent, kind, Constraints::default(), style)
                };
                let table = in_table
                    .then(|| mount(None, LayoutKind::Table, StyleSite::default()))
                    .transpose()?;
                let body = mount(table, LayoutKind::TableBody, StyleSite::default())?;
                let row = mount(Some(body), LayoutKind::TableRow, StyleSite::default())?;
                let cell = mount(Some(row), LayoutKind::TableCell, fixed_box(25, 30))?;
                let foot = mount(table, LayoutKind::TableFoot, fixed_box(20, 10))?;
                Ok((table, [body, row, cell, foot]))
            })
            .unwrap();
        if let Some(table) = table {
            s.turn(|t| t.remove(table)).unwrap();
        }
        parts.map(|slot| {
            let layout = s.reader().get(slot).unwrap().layout.unwrap();
            let parent = layout
                .parent
                .map(|p| parts.iter().position(|&s| s == p).unwrap());
            (parent, layout.rect)
        })
    };
    assert_eq!(forest(true), forest(false));
}
