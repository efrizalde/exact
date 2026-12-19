use super::{css_whitespace, parity, Child, Document, Family, Resolved};
use crate::compare::{checked_size_axis, integer_px};
use crate::mutations::ScriptAction;
use exact_layout::*;
use std::collections::BTreeSet;

// Even a height check can read the row's intrinsic width. Percentage
// block margins use that width and reduce the space available to stretch.
fn intrinsic_width(item: &BoxStyle) -> bool {
    item.flex_item_keywords.preferred(0).is_some() || item.uses_intrinsic_keyword(0)
}

fn independent_width(item: &BoxStyle, parent: &BoxStyle) -> bool {
    if !matches!(item.display, Display::Block | Display::Flex) {
        return false;
    }
    match parent.display {
        Display::Block => !exact_layout_block::requests_alignment(item, parent),
        Display::Flex => {
            let (_, stretches) = item.cross_alignment(parent, 0);
            matches!(
                parent.flex_direction,
                FlexDirection::Column | FlexDirection::ColumnReverse
            ) && parent.flex_wrap == FlexWrap::Nowrap
                && (item.size[0] != LengthValue::Auto || stretches)
        }
        _ => false,
    }
}

// In a single-line row a definite cross size does not depend on the main
// size of the text. Whole pixel heights and padding keep a body child's
// client height independent of the origin used for snapping.
fn independent_height(
    item: &BoxStyle,
    parent: &BoxStyle,
    direct: bool,
    align: VerticalAlign,
) -> bool {
    if !integer_px(item.size[1])
        || !integer_px(item.padding[0])
        || !integer_px(item.padding[2])
        || ![item.min_size[1], item.max_size[1]]
            .into_iter()
            .all(|v| v == LengthValue::Auto || v.is_stretch() || integer_px(v))
    {
        return false;
    }
    match item.display {
        Display::Block => direct || matches!(parent.display, Display::Flex | Display::InlineFlex),
        Display::Flex | Display::InlineFlex => {
            direct
                && (item.display == Display::Flex || align == VerticalAlign::Top)
                && integer_px(item.size[0])
                && matches!(
                    item.flex_direction,
                    FlexDirection::Row | FlexDirection::RowReverse
                )
                && item.flex_wrap == FlexWrap::Nowrap
        }
        _ => false,
    }
}

/// Prove one axis at a time. Line breaking can change a column's height,
/// and a text run's advance can change its share of a row's width.
pub(super) fn text(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    body: usize,
) -> Option<BTreeSet<usize>> {
    if !styles[0].unstyled
        || !styles[body].unstyled
        || doc
            .rules
            .iter()
            .any(|rule| rule.reads_later_siblings() || rule.reads_style())
    {
        return None;
    }
    let axis = checked_size_axis(doc, body, |i| {
        doc.elements[i].parent.is_some_and(|p| {
            computed[p].style.display == Display::Block
                && computed[p].style.position == Position::Relative
        })
    })?;
    // An expectation written after conversion could read the unmeasured axis.
    if !doc.actions.iter().all(|action| match action {
        ScriptAction::SetStyle { prop, .. } => matches!(prop.as_str(), "width" | "height"),
        ScriptAction::Check { .. } | ScriptAction::ForceLayout => true,
        _ => false,
    }) || (axis == 1 && !doc.actions.is_empty())
    {
        return None;
    }
    let mut text = BTreeSet::new();
    for (i, node) in doc.elements.iter().enumerate() {
        if node.attrs.get("id").is_some_and(|id| id == "log")
            && !(node.parent == Some(body)
                && node.name == "div"
                && node.attrs.len() == 1
                && node.children.is_empty()
                && styles[i].unstyled)
        {
            return None;
        }
        if i <= body || super::metadata(&node.name) {
            continue;
        }
        let s = &computed[i].style;
        let p = node.parent?;
        let parent = &computed[p].style;
        if styles[i].hidden
            || !matches!(s.position, Position::Static | Position::Relative)
            || s.float != FloatSide::None
            || s.writing != Writing::default()
            || s.aspect_ratio.is_some()
            || intrinsic_width(s)
            || s.overflow != [Overflow::Visible; 2]
            || styles[i].margin_trim.is_some()
            || (axis == 0 && !independent_width(s, parent))
            || (axis == 1 && !independent_height(s, parent, p == body, styles[i].vertical_align))
        {
            return None;
        }
        if node
            .children
            .iter()
            .any(|c| matches!(c, Child::Text(t) if !css_whitespace(t)))
        {
            if s.display != Display::Block
                || styles[i].font.family != Family::Serif
                || computed[i].text.white_space != WhiteSpace::Normal
                || !node.children.iter().all(|c| matches!(c, Child::Text(_)))
            {
                return None;
            }
            text.insert(i);
        }
    }
    (!text.is_empty()).then_some(text)
}
