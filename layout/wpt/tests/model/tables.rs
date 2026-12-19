use super::{css_whitespace, flex, grid, inline, parity, Build, Child, Document, Resolved};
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

pub(super) fn validate_display(
    name: &str,
    default: Display,
    display: Display,
    rules: &BTreeMap<String, String>,
) -> Result<(), String> {
    if matches!(
        default,
        Display::Table | Display::TableRow | Display::TableCell
    ) && display != default
    {
        return Err("table display".into());
    }
    if name == "td" && rules.keys().any(|key| !cell_property(key)) {
        return Err("table cell".into());
    }
    Ok(())
}

fn cell_property(key: &str) -> bool {
    key.starts_with("padding-")
        || key.starts_with("border-")
        || key.starts_with("font-")
        || matches!(
            key,
            "line-height"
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

impl Build<'_, '_, '_> {
    pub(super) fn table(&mut self, index: usize, key: NodeKey) -> Result<(), String> {
        let mut style = self.computed[index].style.clone();
        let element = &self.doc.elements[index];
        let empty_grid_item = element.children.is_empty()
            && element.parent.is_some_and(|p| {
                grid(self.styles[p].display) && !self.styles[p].writing.mode.is_vertical()
            });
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
            || (style.writing.mode.is_vertical() && !empty_grid_item)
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
            self.native_rows(index, key)?
        } else {
            self.anonymous_cell(index, key, style.writing)?
        };
        if columns > 0 {
            style.grid.columns = vec![GridTrackSize::Auto; columns];
            style.gap = self.styles[index].border_spacing.map(LengthValue::Px);
        } else if style.aspect_ratio.is_some()
            && style.size[0] == LengthValue::Auto
            && self.styles[index].border_spacing != [0.; 2]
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

    fn parts(&self, index: usize, tag: &str) -> Result<Vec<usize>, String> {
        let mut parts = Vec::new();
        for child in &self.doc.elements[index].children {
            match child {
                Child::Text(text) if css_whitespace(text) => (),
                Child::Element(id)
                    if self.doc.elements[*id].name == tag && self.before_boxes[*id].is_none() =>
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

    fn row_box(&mut self, table: NodeKey, id: usize, row: i32, span: usize) -> Result<(), String> {
        if !self.styles[id].unstyled || span == 0 {
            return Err("table row".into());
        }
        let mut style = self.computed[id].style.clone();
        style.grid_item.placement = [
            [GridLine::Line(1), GridLine::Line(-1)],
            [GridLine::Line(row), GridLine::Span(span as u32)],
        ];
        self.nodes[id] = self.tree.insert(Some(table), style);
        Ok(())
    }

    fn native_rows(&mut self, index: usize, table: NodeKey) -> Result<usize, String> {
        // Rows and groups cover the same tracks as their cells. Their DOM
        // nodes remain available to selectors and the geometry checker.
        let mut columns = 0;
        let mut line = 1;
        for group in self.parts(index, "tbody")? {
            let rows = self.parts(group, "tr")?;
            if line as usize - 1 + rows.len() > exact_layout_grid::MAX_GRID_TRACKS {
                return Err("table track limit".into());
            }
            self.row_box(table, group, line, rows.len())?;
            for row in rows {
                let cells = self.parts(row, "td")?;
                if cells.is_empty() || (columns != 0 && cells.len() != columns) {
                    return Err("table columns".into());
                }
                columns = cells.len();
                self.row_box(table, row, line, 1)?;
                for (column, cell) in cells.into_iter().enumerate() {
                    self.node(cell, Some(table), false)?;
                    let mut style = self.computed[cell].style.clone();
                    if !style
                        .padding
                        .iter()
                        .all(|v| matches!(v, LengthValue::Px(_)))
                    {
                        return Err("table cell".into());
                    }
                    style.align_content = AlignContent::Center;
                    style.grid_item.placement = [
                        [GridLine::Line(column as i32 + 1), GridLine::Span(1)],
                        [GridLine::Line(line), GridLine::Span(1)],
                    ];
                    self.tree.set_style(self.nodes[cell], style);
                }
                line += 1;
            }
        }
        Ok(columns)
    }
}
