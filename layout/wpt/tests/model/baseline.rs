//! Cross-axis observations of unbreakable lines (CSS Align 3 §9).
use super::{css_whitespace, Build, Child, Family, LineHeight};
use exact_layout::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

fn independent_axes(style: &BoxStyle) -> bool {
    style.aspect_ratio.is_none()
        && style.columns.is_none()
        && style.float == FloatSide::None
        && style.overflow == [Overflow::Visible; 2]
        && style.min_size == [LengthValue::Auto; 2]
        && style.max_size == [LengthValue::Auto; 2]
        && style.flex_item_keywords == FlexItemKeywords::default()
        && style.flex_basis == LengthValue::Auto
        && style.flex_grow == 0.
        && style.flex_shrink == 1.
        && style.inset == [LengthValue::Auto; 4]
        && style
            .margin
            .into_iter()
            .all(LengthValue::is_nonneg_finite_px)
        && style
            .padding
            .into_iter()
            .all(LengthValue::is_nonneg_finite_px)
        && style.gap.into_iter().all(LengthValue::is_nonneg_finite_px)
}

fn single_cell(style: &BoxStyle) -> bool {
    let normal = GridAlignment::Standard(AlignSelf::Normal);
    simple_tracks(style)
        && style.grid_container.justify_items == normal
        && style.grid_container.align_items == normal
        && matches!(style.grid.columns.as_slice(), [] | [GridTrackSize::Auto])
        && matches!(style.grid.rows.as_slice(), [] | [GridTrackSize::Auto])
}

fn simple_tracks(style: &BoxStyle) -> bool {
    let grid = &style.grid_container;
    grid.auto_repeat.iter().all(Option::is_none)
        && grid.auto_tracks.iter().all(Vec::is_empty)
        && style.grid.rows.iter().chain(&style.grid.columns).all(|t| {
            matches!(
                t,
                GridTrackSize::Auto | GridTrackSize::Length(LengthValue::Px(_))
            )
        })
}

fn offset_axis(container: &BoxStyle) -> Option<usize> {
    let vertical = container.writing.mode.is_vertical();
    let width = container.size[usize::from(vertical)];
    let height = container.size[usize::from(!vertical)];
    if height != LengthValue::Auto {
        return None;
    }
    let column = container.flex_direction == FlexDirection::Column;
    let nowrap = container.flex_wrap == FlexWrap::Nowrap;
    if container.display == Display::Flex && vertical && column && nowrap {
        return (width == LengthValue::Auto || width.is_nonneg_finite_px()).then_some(1);
    }
    if !width.is_nonneg_finite_px() {
        return None;
    }
    match container.display {
        // A column with no height limit has one line even with wrap-reverse.
        Display::Flex if !vertical && column => Some(0),
        Display::Flex if vertical && container.flex_direction == FlexDirection::Row && nowrap => {
            Some(0)
        }
        Display::Grid if simple_tracks(container) => Some(0),
        _ => None,
    }
}

fn shares_vertical_baseline(container: &BoxStyle, item: &BoxStyle) -> bool {
    if container.display == Display::Flex {
        return matches!(
            item.alignment_in(container),
            AlignItems::Baseline | AlignItems::LastBaseline
        );
    }
    let (own, inherited) = if container.writing.mode.is_vertical() {
        (
            item.grid_item.align_self,
            container.grid_container.align_items,
        )
    } else {
        (
            item.grid_item.justify_self,
            container.grid_container.justify_items,
        )
    };
    let align = if own == GridAlignment::default() {
        inherited
    } else {
        own
    };
    matches!(
        align,
        GridAlignment::Standard(AlignSelf::Baseline | AlignSelf::LastBaseline)
    )
}

fn single_baseline_row(container: &BoxStyle) -> bool {
    match container.display {
        Display::Flex => {
            container.flex_direction == FlexDirection::Row
                && container.flex_wrap == FlexWrap::Nowrap
                && matches!(
                    container.align_items,
                    AlignItems::Baseline | AlignItems::LastBaseline
                )
        }
        Display::Grid => {
            container.grid_container.auto_flow.axis == GridFlowAxis::Column
                && simple_tracks(container)
                && container.grid.rows.is_empty()
                && container.grid.columns.is_empty()
                && matches!(
                    container.grid_container.align_items,
                    GridAlignment::Standard(AlignSelf::Baseline | AlignSelf::LastBaseline)
                )
        }
        _ => false,
    }
}

impl Build<'_, '_, '_> {
    fn blocks(&self, parent: usize, tables: bool) -> Option<Vec<usize>> {
        let mut blocks = Vec::new();
        for child in &self.doc.elements[parent].children {
            match child {
                Child::Text(t) if css_whitespace(t) => (),
                Child::Element(id) if self.styles[*id].hidden => (),
                Child::Element(id)
                    if self.doc.elements[*id].name == "div"
                        || tables && self.doc.elements[*id].name == "table" =>
                {
                    blocks.push(*id)
                }
                _ => return None,
            }
        }
        Some(blocks)
    }

    fn text_block(&self, item: usize, container: &BoxStyle) -> Option<usize> {
        let style = &self.computed[item].style;
        if !independent_axes(style)
            || style.position != Position::Static
            || style.size != [LengthValue::Auto; 2]
            || self.computed[item].text.white_space != WhiteSpace::Normal
        {
            return None;
        }
        match style.display {
            Display::Block => return Some(item),
            Display::Table
                if self.doc.stable_when_logging()
                    && container.display == Display::Flex
                    && container.flex_direction == FlexDirection::Column
                    && container.flex_wrap == FlexWrap::Nowrap
                    && style.writing.mode.is_vertical() != container.writing.mode.is_vertical()
                    && style.alignment_in(container) == AlignItems::Baseline =>
            {
                return self.table_text_block(item);
            }
            Display::Flex
                if style.flex_direction == FlexDirection::Row
                    && style.flex_wrap == FlexWrap::Nowrap
                    && style.align_items == AlignItems::Normal =>
            {
                ()
            }
            Display::Grid if single_cell(style) => (),
            _ => return None,
        }
        let [child] = self.blocks(item, false)?[..] else {
            return None;
        };
        let inner = &self.styles[child];
        (inner.unstyled && inner.writing == style.writing).then_some(child)
    }

    fn fixed_height(&self, block: usize) -> Option<LayoutUnit> {
        let font = self.styles[block].font;
        let text = &self.computed[block].text;
        let height = text.used_line_height()?;
        if !matches!(font.family, Family::Monospace | Family::Serif)
            || font.weight != 400
            || font.size <= 0.
            || text.overflow_wrap != OverflowWrap::Normal
            || !matches!(font.line_height, LineHeight::Px(v) if v.fract() == 0.)
            || height <= LayoutUnit::ZERO
            || height.raw() % (2 * LayoutUnit::SCALE) != 0
        {
            return None;
        }
        // Only break_text may introduce a line separator. An authored
        // U+2028 need not have the same effect as a br in normal white space.
        let mut has_word = false;
        for child in &self.doc.elements[block].children {
            match child {
                Child::Text(t) if t.is_ascii() => has_word |= !css_whitespace(t),
                Child::Element(id) if self.doc.elements[*id].name == "br" => (),
                _ => return None,
            }
        }
        has_word.then_some(height)
    }

    fn baseline_containers(&self) -> Option<Vec<usize>> {
        let body = self.doc.elements.iter().position(|e| e.name == "body")?;
        if [0, body]
            .iter()
            .any(|&i| !self.styles[i].unstyled || self.styles[i].writing != Writing::default())
            || self.before_boxes.iter().any(Option::is_some)
            || self.styles.iter().any(|s| s.margin_trim.is_some())
        {
            return None;
        }
        self.blocks(body, false)
    }

    // A single flex line or grid with no axis coupling cannot use the
    // words' inline advances to place an item along its block axis.
    pub(super) fn baseline_lines(&self) -> Option<BTreeMap<usize, LeafMetrics>> {
        let [parent] = self.baseline_containers()?[..] else {
            return None;
        };
        let container = &self.computed[parent].style;
        let axis = offset_axis(container)?;
        if !crate::compare::only_item_offsets(self.doc, |p, a| p == parent && a == axis)
            || !independent_axes(container)
            || !matches!(container.position, Position::Static | Position::Relative)
            || self.computed[parent].text.white_space != WhiteSpace::Normal
        {
            return None;
        }
        let mut lines = BTreeMap::new();
        let mut common = None;
        for item in self.blocks(parent, true)? {
            let style = &self.computed[item].style;
            let block = self.text_block(item, container)?;
            let height = self.fixed_height(block)?;
            let mut line = LeafMetrics::fixed([LayoutUnit::ZERO, height]);
            line.baseline = Some(if axis == 0 {
                let text = &self.computed[block].style;
                if !text
                    .text_orientation
                    .uses_central_baseline(text.writing.mode)
                    || !shares_vertical_baseline(container, style)
                {
                    return None;
                }
                // An even line height puts the central baseline at its midpoint.
                LayoutUnit::from_raw(height.raw() / 2)
            } else {
                let font = self.styles[block].font;
                let metrics = (font.size, height);
                if style.writing.mode != WritingMode::HorizontalTb
                    || style.alignment_in(container) != AlignItems::Baseline
                    || !font.monospace()
                    || *common.get_or_insert(metrics) != metrics
                {
                    return None;
                }
                // All first baselines contain the same ascent. Subtract it
                // from every baseline and the group maximum shifts equally.
                LayoutUnit::ZERO
            });
            lines.insert(block, line);
        }
        Some(lines)
    }

    // Fixed caption heights and one atom per forced line isolate the
    // block offsets from the caption text's unknown inline advance.
    pub(super) fn atomic_table_offsets(&self) -> Option<BTreeSet<usize>> {
        let needs_proof = self.styles.iter().enumerate().any(|(id, s)| {
            s.table.baseline
                || s.table.minimum
                || self.doc.elements[id].name == "caption"
                || s.display == Display::Table && s.writing.mode.is_vertical()
        });
        if !needs_proof || !self.doc.stable_when_logging() {
            return None;
        }
        let parents = self.baseline_containers()?;
        if !crate::compare::only_item_offsets(self.doc, |p, axis| {
            parents.binary_search(&p).is_ok()
                && axis == usize::from(!self.styles[p].writing.mode.is_vertical())
        }) {
            return None;
        }
        let mut tables = BTreeSet::new();
        for parent in parents {
            let container = &self.computed[parent].style;
            if !single_baseline_row(container)
                || !independent_axes(container)
                || container.position != Position::Relative
                || container.size != [LengthValue::Auto; 2]
                || self.computed[parent].text.white_space != WhiteSpace::Normal
            {
                return None;
            }
            for item in self.blocks(parent, true)? {
                let style = &self.computed[item].style;
                if !independent_axes(style)
                    || style.position != Position::Static
                    || style.size != [LengthValue::Auto; 2]
                    || style.writing != container.writing
                    || style.align_self != AlignSelf::Auto
                    || style.grid_item != GridItemStyle::default()
                    || self.computed[item].text.white_space != WhiteSpace::Normal
                {
                    return None;
                }
                match style.display {
                    Display::Table
                        if self.doc.elements[item].name == "table"
                            && self.styles[item].table.spacing == [0.; 2]
                            && style.padding.iter().all(|v| v.is_zero_px())
                            && style.border == LayoutSides::default() =>
                    {
                        tables.insert(item);
                    }
                    Display::Block if self.baseline_atoms(item) => (),
                    _ => return None,
                }
            }
        }
        Some(tables)
    }

    pub(super) fn baseline_atoms(&self, item: usize) -> bool {
        let children = &self.doc.elements[item].children;
        self.atomic_lines(item, children)
            && self.computed[item].text.white_space == WhiteSpace::Normal
            && children.iter().all(|child| match child {
                Child::Element(id) if self.doc.elements[*id].name != "br" => {
                    let style = &self.computed[*id].style;
                    self.styles[*id].vertical_align == VerticalAlign::Baseline
                        && style.position == Position::Static
                        && independent_axes(style)
                        && style.size.iter().all(|length| length.is_nonneg_finite_px())
                }
                _ => true,
            })
    }

    pub(super) fn add_lines(
        &mut self,
        key: NodeKey,
        writing: Writing,
        text: &str,
        line: LeafMetrics,
    ) -> Result<(), String> {
        for word in text.split('\u{2028}') {
            if word.is_empty() || !word.bytes().all(|c| c.is_ascii_alphanumeric()) {
                return Err("font".into());
            }
            let child = self.tree.insert(
                Some(key),
                BoxStyle {
                    display: Display::Block,
                    writing,
                    leaf_sizing: LeafSizing::BlockText,
                    ..Default::default()
                },
            );
            self.tree
                .set_measured_leaf(child, self.tree.epoch(child), Some(Rc::new(line)))
                .expect("new line has no children");
        }
        Ok(())
    }
}
