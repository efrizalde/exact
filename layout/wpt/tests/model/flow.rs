use super::{
    css_whitespace, inline_spacing::plain_block, parity, Child, Display, Document, FloatSide,
    LengthValue, Resolved, Writing,
};
use crate::mutations::ScriptAction;

/// In ordinary block flow a preceding line box can move later siblings but
/// cannot size them (CSS 2 §9.4.1, §10.3.3, §10.6.3). Leave its unmeasured
/// text out of shaping only when no check can observe that translation or
/// the height of its ancestors. Both browser documents keep the text and
/// must still pass the full viewport check.
pub(super) fn independent_leading_text(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    has_generated_boxes: bool,
) -> Option<usize> {
    if has_generated_boxes
        || styles.iter().any(|s| s.positioned)
        || doc.actions.iter().any(|action| match action {
            ScriptAction::SetDataAttr { .. }
            | crate::mutations::ScriptAction::SetViewportSize { .. } => true,
            ScriptAction::SetStyle { prop, .. } => !matches!(prop.as_str(), "width" | "height"),
            _ => false,
        })
    {
        return None;
    }
    let body = doc.elements.iter().position(|node| node.name == "body")?;
    let mut first = None;
    let mut empty_prefix = false;
    let floats = styles.iter().any(|s| s.float != FloatSide::None);
    let mut group = None;
    for child in &doc.elements[body].children {
        match child {
            Child::Text(text) if !css_whitespace(text) => return None,
            Child::Element(id) if !styles[*id].hidden => {
                if !matches!(
                    styles[*id].display,
                    Display::Block | Display::FlowRoot | Display::Flex | Display::Grid
                ) {
                    return None;
                }
                if first.is_none() {
                    if plain_block(&styles[*id]) && doc.elements[*id].children.is_empty() {
                        empty_prefix = true;
                        continue;
                    }
                    first = Some(*id);
                } else {
                    if empty_prefix
                        && (!doc.actions.is_empty()
                            || !matches!(computed[*id].style.size[0], LengthValue::Px(_)))
                    {
                        return None;
                    }
                    if floats && group.replace(*id).is_some() {
                        return None;
                    }
                }
            }
            _ => (),
        }
    }
    let first = first?;
    if floats && !local_floats(doc, computed, group?) {
        return None;
    }
    let text = &doc.elements[first].children;
    ([0, body, first]
        .into_iter()
        .all(|i| plain_block(&styles[i]))
        && !styles[first].font.monospace()
        && !text.is_empty()
        && text.iter().all(|c| matches!(c, Child::Text(_)))
        && crate::compare::only_later_sizes(doc, first))
    .then_some(first)
}

// A fixed-width block moves as a unit when its children establish independent
// formatting contexts and no block margins can collapse through it.
fn local_floats(doc: &Document<'_>, computed: &[parity::Computed], group: usize) -> bool {
    let wrapper = &computed[group].style;
    doc.actions.is_empty()
        && wrapper.display == Display::Block
        && wrapper.float == FloatSide::None
        && wrapper.writing == Writing::default()
        && matches!(wrapper.size[0], LengthValue::Px(_))
        && doc.elements[group]
            .children
            .iter()
            .all(|child| match child {
                Child::Text(text) => css_whitespace(text),
                Child::Element(id) => {
                    let s = &computed[*id].style;
                    s.margin[0].is_zero_px()
                        && s.margin[2].is_zero_px()
                        && (s.float != FloatSide::None
                            || matches!(
                                s.display,
                                Display::FlowRoot | Display::Flex | Display::Grid | Display::Table
                            ))
                }
            })
}
