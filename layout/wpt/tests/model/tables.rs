use super::{css_whitespace, flex, grid, inline, parity, Build, Child, Document, Resolved, Units};
use exact_layout::*;
use std::collections::BTreeMap;

pub(super) fn validate_positioned(doc: &Document<'_>, styles: &[Resolved]) -> Result<(), String> {
    // Overflow alignment can move a positioned table past its insets.
    // Its border-box sizes are independent of that final translation.
    if styles
        .iter()
        .any(|s| s.display == Display::Table && s.positioned)
        && (!doc.actions.is_empty()
            || !crate::compare::only_local_geometry(doc, |_| true, |_| false))
    {
        return Err("positioned table".into());
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct TableStyle {
    pub(super) spacing: [f32; 2],
    pub(super) baseline: bool,
    pub(super) minimum: bool,
    bottom_caption: bool,
}

impl TableStyle {
    pub(super) fn reading(&self, display: Display, rules: &BTreeMap<String, String>) -> String {
        let mut css = String::new();
        if display == Display::Table || rules.contains_key("border-spacing") {
            let [across, down] = self.spacing;
            css.push_str(&format!("border-spacing:{across}px {down}px;"));
        }
        if self.baseline {
            css.push_str("vertical-align:baseline;");
        }
        if let Some(side) = rules.get("caption-side") {
            css.push_str(&format!("caption-side:{side};"));
        }
        css
    }
}

pub(super) fn resolve(
    name: &str,
    default: Display,
    display: Display,
    rules: &BTreeMap<String, String>,
    units: Units,
    parent: Option<&Resolved>,
) -> Result<TableStyle, String> {
    if matches!(
        default,
        Display::Table | Display::TableRow | Display::TableCell
    ) && display != default
    {
        return Err("table display".into());
    }
    let align = rules.get("vertical-align").map(String::as_str);
    let baseline = match name {
        "tr" => align == Some("baseline") && rules.len() == 1,
        "td" => match align {
            None => parent.is_some_and(|p| p.table.baseline),
            Some("baseline") => true,
            _ => return Err("table cell".into()),
        },
        _ => false,
    };
    if name == "td" && rules.keys().any(|key| !cell_property(key)) {
        return Err("table cell".into());
    }
    let minimum =
        name == "td" && (rules.contains_key("min-width") || rules.contains_key("min-height"));
    if name == "caption" {
        if !parent.is_some_and(|p| p.display == Display::Table)
            || rules.keys().any(|key| {
                !key.starts_with("margin-")
                    && !matches!(
                        key.as_str(),
                        "caption-side"
                            | "width"
                            | "height"
                            | "background"
                            | "background-color"
                            | "color"
                    )
            })
        {
            return Err("table caption".into());
        }
    } else if rules.contains_key("caption-side") {
        return Err("caption-side context".into());
    }
    let bottom_caption = rules
        .get("caption-side")
        .is_some_and(|value| value == "bottom");
    let spacing = match rules.get("border-spacing") {
        Some(value) => units.border_spacing(value)?,
        None if name == "table" => [2.; 2],
        None => parent.map_or([0.; 2], |p| p.table.spacing),
    };
    Ok(TableStyle {
        spacing,
        baseline,
        minimum,
        bottom_caption,
    })
}

fn cell_property(key: &str) -> bool {
    key.starts_with("padding-")
        || key.starts_with("border-")
        || key.starts_with("font-")
        || matches!(
            key,
            "line-height"
                | "vertical-align"
                | "min-width"
                | "min-height"
                | "white-space"
                | "text-align"
                | "color"
                | "background"
                | "background-color"
        )
}

// The line strut around fixed inline blocks affects row height. Only
// horizontal flow without an axis transfer can size the columns independently.
pub(super) fn independent_widths(doc: &Document<'_>, computed: &[parity::Computed]) -> bool {
    crate::compare::only_table_widths(doc)
        && computed.iter().all(|node| {
            let s = &node.style;
            s.float == FloatSide::None
                && !s.writing.mode.is_vertical()
                && s.aspect_ratio.is_none()
                && matches!(s.position, Position::Static | Position::Relative)
                && match s.display {
                    Display::Block
                    | Display::None
                    | Display::Table
                    | Display::TableRow
                    | Display::TableCell => true,
                    Display::InlineBlock => {
                        matches!(s.size, [LengthValue::Px(_), LengthValue::Px(_)])
                    }
                    Display::Flex => matches!(
                        s.flex_direction,
                        FlexDirection::Row | FlexDirection::RowReverse
                    ),
                    _ => false,
                }
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellLines {
    Ordinary,
    Fixed,
    Atomic,
}

impl Build<'_, '_, '_> {
    pub(super) fn table(&mut self, index: usize, key: NodeKey) -> Result<(), String> {
        let mut style = self.computed[index].style.clone();
        let element = &self.doc.elements[index];
        let empty_grid_item = element.children.is_empty()
            && element.parent.is_some_and(|p| {
                grid(self.styles[p].display) && !self.styles[p].writing.mode.is_vertical()
            });
        let lines = if self.atomic_tables.contains(&index) {
            CellLines::Atomic
        } else if !self.fixed_lines.is_empty()
            && self
                .table_text_block(index)
                .is_some_and(|block| self.fixed_lines.contains_key(&block))
        {
            CellLines::Fixed
        } else {
            CellLines::Ordinary
        };
        if self.leaves[index].is_some() {
            return Err("table layout".into());
        }
        if self.styles[index].positioned {
            if style.position != Position::Absolute
                || element.name == "table"
                || style.aspect_ratio.is_some()
                || style.size != [LengthValue::Auto; 2]
                || !style.inset.iter().all(|v| matches!(v, LengthValue::Px(_)))
            {
                return Err("positioned table".into());
            }
        } else if self.before_boxes[index].is_some()
            || (style.writing.mode.is_vertical()
                && !empty_grid_item
                && lines == CellLines::Ordinary)
        {
            return Err("table layout".into());
        }
        if style.aspect_ratio.is_some() {
            let flex_item = element.parent.is_some_and(|p| flex(self.styles[p].display));
            let edges = style.border != LayoutSides::default()
                || style.padding.iter().any(|v| !v.is_zero_px());
            if flex_item
                || (edges
                    && (style.size[0] == LengthValue::Auto
                        || style.ratio_box_sizing() == BoxSizing::ContentBox))
            {
                return Err("table ratio".into());
            }
        }
        // Margins can overlap an earlier float while the table border cannot.
        if self.first_float.is_some_and(|i| i < index)
            && (!style.margin[1].is_zero_px() || !style.margin[3].is_zero_px())
        {
            return Err("table margin beside float".into());
        }
        // Only the table structure defines its internal grid.
        style.grid = GridStyle::default();
        style.grid_container = GridContainerStyle::default();
        style.align_items = AlignItems::Normal;
        style.align_content = AlignContent::Normal;
        style.justify_content = JustifyContent::Normal;
        style.gap = [LengthValue::Px(0.); 2];
        let columns = if element.name == "table" {
            self.native_rows(index, key, lines)?
        } else {
            self.anonymous_cell(index, key, style.writing)?
        };
        if columns > 0 {
            style.grid.columns = vec![GridTrackSize::Auto; columns];
            style.gap = self.styles[index].table.spacing.map(LengthValue::Px);
        } else if style.aspect_ratio.is_some()
            && style.size[0] == LengthValue::Auto
            && self.styles[index].table.spacing != [0.; 2]
        {
            // The browser discounts outer spacing from a transferred
            // intrinsic width even though there are no columns.
            return Err("table ratio".into());
        }
        self.tree.set_style(key, style);
        Ok(())
    }

    fn anonymous_cell(
        &mut self,
        index: usize,
        key: NodeKey,
        writing: Writing,
    ) -> Result<usize, String> {
        // Consecutive non-table children share one anonymous row and cell
        // (CSS Tables 3 §2.2.1). Floats interact inside that cell.
        let make_cell = |tree: &mut SimpleTree| {
            tree.insert(
                Some(key),
                BoxStyle {
                    display: Display::Block,
                    writing,
                    ..Default::default()
                },
            )
        };
        let mut cell = self.before_boxes[index].is_some().then(|| {
            let cell = make_cell(self.tree);
            self.insert_before_box(index, cell);
            cell
        });
        for child in &self.doc.elements[index].children {
            match child {
                Child::Text(text) if css_whitespace(text) => (),
                Child::Element(id) if self.styles[*id].hidden => {
                    self.node(*id, Some(key), false)?
                }
                Child::Element(id)
                    if !inline(self.styles[*id].display) && !self.styles[*id].positioned =>
                {
                    let parent = cell.get_or_insert_with(|| make_cell(self.tree));
                    self.node(*id, Some(*parent), false)?;
                }
                _ => return Err("table children".into()),
            }
        }
        Ok(usize::from(cell.is_some()))
    }

    fn parts(&self, index: usize, tags: &[&str]) -> Result<Vec<usize>, String> {
        let mut parts = Vec::new();
        for child in &self.doc.elements[index].children {
            match child {
                Child::Text(text) if css_whitespace(text) => (),
                Child::Element(id)
                    if tags.contains(&self.doc.elements[*id].name.as_str())
                        && self.before_boxes[*id].is_none() =>
                {
                    parts.push(*id)
                }
                _ => return Err("table structure".into()),
            }
        }
        if parts.len() > exact_layout_grid::MAX_GRID_TRACKS {
            return Err("table track limit".into());
        }
        Ok(parts)
    }

    pub(super) fn table_text_block(&self, index: usize) -> Option<usize> {
        let single = |node, name| {
            let [child] = self.parts(node, &[name]).ok()?[..] else {
                return None;
            };
            Some(child)
        };
        let group = single(index, "tbody")?;
        let row = single(group, "tr")?;
        let cell = single(row, "td")?;
        let block = single(cell, "div")?;
        (self.styles[cell].table.baseline
            && self.styles[block].unstyled
            && self.styles[block].writing == self.styles[index].writing)
            .then_some(block)
    }

    fn row_box(&mut self, table: NodeKey, id: usize, row: i32, span: usize) -> Result<(), String> {
        if (!self.styles[id].unstyled && !self.styles[id].table.baseline) || span == 0 {
            return Err("table row".into());
        }
        let mut style = self.computed[id].style.clone();
        style.grid_item.placement = full_row(row, span);
        self.nodes[id] = self.tree.insert(Some(table), style);
        Ok(())
    }

    fn caption(&mut self, table: NodeKey, id: usize, line: i32) -> Result<(), String> {
        let mut style = self.computed[id].style.clone();
        if style.size[0] != LengthValue::Auto
            || !style.size[1].is_nonneg_finite_px()
            || !style
                .margin
                .into_iter()
                .all(LengthValue::is_nonneg_finite_px)
            || self.doc.elements[id]
                .children
                .iter()
                .any(|c| matches!(c, Child::Element(_)))
        {
            return Err("table caption".into());
        }
        self.node(id, Some(table), true)?;
        style.grid_item.placement = full_row(line, 1);
        self.tree.set_style(self.nodes[id], style);
        Ok(())
    }

    fn cell_style(&self, cell: usize, lines: CellLines) -> Result<BoxStyle, String> {
        let mut style = self.computed[cell].style.clone();
        let attrs = &self.styles[cell].table;
        if !style
            .padding
            .into_iter()
            .all(LengthValue::is_nonneg_finite_px)
            || (attrs.minimum && lines != CellLines::Atomic)
            || (attrs.baseline && lines == CellLines::Ordinary)
        {
            return Err("table cell".into());
        }
        if lines == CellLines::Atomic {
            let valid_content = if attrs.baseline {
                self.baseline_atoms(cell)
            } else {
                self.computed[cell].text.white_space == WhiteSpace::Normal
                    && self.doc.elements[cell]
                        .children
                        .iter()
                        .all(|c| matches!(c, Child::Text(t) if css_whitespace(t)))
            };
            if !valid_content
                || style
                    .min_size
                    .iter()
                    .any(|v| *v != LengthValue::Auto && !v.is_nonneg_finite_px())
            {
                return Err("table cell".into());
            }
            // A cell's minimum block size does not raise the row height.
            style.min_size[1] = LengthValue::Auto;
        }
        if attrs.baseline {
            style.align_self = AlignSelf::Baseline;
        } else {
            style.align_content = AlignContent::Center;
        }
        Ok(style)
    }

    fn native_rows(
        &mut self,
        index: usize,
        table: NodeKey,
        lines: CellLines,
    ) -> Result<usize, String> {
        // Rows and groups cover the same tracks as their cells. Their DOM
        // nodes remain available to selectors and the geometry checker.
        let mut groups = Vec::new();
        let mut bottom = Vec::new();
        let mut columns = 0;
        let mut line = 1;
        for part in self.parts(index, &["caption", "tbody"])? {
            if self.doc.elements[part].name == "tbody" {
                groups.push(part);
            } else if lines != CellLines::Atomic {
                return Err("table caption".into());
            } else if self.styles[part].table.bottom_caption {
                bottom.push(part);
            } else {
                self.caption(table, part, line)?;
                line += 1;
            }
        }
        for group in groups {
            let rows = self.parts(group, &["tr"])?;
            if line as usize - 1 + rows.len() + bottom.len() > exact_layout_grid::MAX_GRID_TRACKS {
                return Err("table track limit".into());
            }
            self.row_box(table, group, line, rows.len())?;
            for row in rows {
                let cells = self.parts(row, &["td"])?;
                if cells.is_empty() || (columns != 0 && cells.len() != columns) {
                    return Err("table columns".into());
                }
                columns = cells.len();
                self.row_box(table, row, line, 1)?;
                for (column, cell) in cells.into_iter().enumerate() {
                    let mut style = self.cell_style(cell, lines)?;
                    self.node(cell, Some(table), false)?;
                    style.grid_item.placement = [
                        [GridLine::Line(column as i32 + 1), GridLine::Span(1)],
                        [GridLine::Line(line), GridLine::Span(1)],
                    ];
                    self.tree.set_style(self.nodes[cell], style);
                }
                line += 1;
            }
        }
        if columns == 0 && (line > 1 || !bottom.is_empty()) {
            return Err("table caption".into());
        }
        for id in bottom {
            self.caption(table, id, line)?;
            line += 1;
        }
        Ok(columns)
    }
}

fn full_row(row: i32, span: usize) -> [[GridLine; 2]; 2] {
    [
        [GridLine::Line(1), GridLine::Line(-1)],
        [GridLine::Line(row), GridLine::Span(span as u32)],
    ]
}
