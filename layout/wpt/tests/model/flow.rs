use super::{css_whitespace, Child, Display, Document, FloatSide, Resolved, Writing};
use crate::mutations::ScriptAction;

/// In ordinary block flow a preceding line box can move later siblings but
/// cannot size them (CSS 2 §9.4.1, §10.3.3, §10.6.3). Leave its unmeasured
/// text out of shaping only when no check can observe that translation or
/// the height of its ancestors. Both browser documents keep the text and
/// must still pass the full viewport check.
pub(super) fn independent_leading_text(
    doc: &Document<'_>,
    styles: &[Resolved],
    has_generated_boxes: bool,
) -> Option<usize> {
    if has_generated_boxes
        || styles
            .iter()
            .any(|s| s.positioned || s.float != FloatSide::None)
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
                first.get_or_insert(*id);
            }
            _ => (),
        }
    }
    let first = first?;
    let plain_block = |i: usize| {
        styles[i].unstyled
            && styles[i].writing == Writing::default()
            && styles[i].display == Display::Block
    };
    let text = &doc.elements[first].children;
    ([0, body, first].into_iter().all(plain_block)
        && !styles[first].font.monospace()
        && !text.is_empty()
        && text.iter().all(|c| matches!(c, Child::Text(_)))
        && crate::compare::only_later_sizes(doc, first))
    .then_some(first)
}
