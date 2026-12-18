//! Empty form controls whose border boxes are independent of native text metrics.
use super::{
    css_whitespace, parity, values, BTreeMap, Child, Display, Document, FloatSide, LengthValue,
    Position, Resolved, VerticalAlign, WhiteSpace, Writing,
};
use crate::{document::form_control, mutations::ScriptAction};

pub(super) fn declarations(rules: &BTreeMap<String, String>) -> Result<(), String> {
    let pixel = |value: &str| matches!(values::dimension(value), Some((_, "px")));
    let edges = ["top", "right", "bottom", "left"].into_iter().all(|side| {
        rules.contains_key(&format!("padding-{side}"))
            && rules.contains_key(&format!("border-{side}-width"))
            && rules.contains_key(&format!("border-{side}-style"))
    });
    if edges
        && rules.contains_key("width")
        && rules.contains_key("height")
        && rules.iter().all(|(name, value)| match name.as_str() {
            "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" => {
                value == "stretch" || pixel(value)
            }
            "box-sizing" | "background" | "background-color" | "color" => true,
            key if key.starts_with("border-") => true,
            key if key.starts_with("margin-") || key.starts_with("padding-") => pixel(value),
            _ => false,
        })
    {
        Ok(())
    } else {
        Err("form control".into())
    }
}

pub(super) fn validate(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &[parity::Computed],
    generated: bool,
) -> Result<(), String> {
    let elements = &doc.elements;
    let mut controls = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| form_control(&e.name))
        .peekable();
    if controls.peek().is_none() {
        return Ok(());
    }
    let body = elements
        .iter()
        .position(|e| e.name == "body")
        .ok_or("form control")?;
    let local = crate::compare::only_local_geometry(doc, |id| id > body, |_| false);
    if generated
        || !local
        || !doc.stable_when_logging()
        || !styles[0].unstyled
        || !styles[body].unstyled
        || doc.actions.iter().any(|action| match action {
            ScriptAction::Check { .. } => false,
            ScriptAction::SetStyle { prop, .. } => prop != "box-sizing",
            _ => true,
        })
    {
        return Err("form control".into());
    }
    for (id, control) in controls {
        let parent = control.parent.ok_or("form control")?;
        let container = &computed[parent].style;
        let isolated = elements[parent].children.iter().all(|child| match child {
            Child::Element(child) => *child == id,
            Child::Text(text) => css_whitespace(text),
        });
        if !isolated
            || !control.children.is_empty()
            || styles[id].hidden
            || styles[id].writing != Writing::default()
            || elements[parent].parent != Some(body)
            || container.display != Display::InlineBlock
            || container.position != Position::Static
            || container.writing != Writing::default()
            || container.float != FloatSide::None
            || container.is_scroll_container()
            || computed[parent].text.white_space != WhiteSpace::Normal
            || styles[parent].vertical_align != VerticalAlign::Top
            || !container
                .size
                .into_iter()
                .all(LengthValue::is_nonneg_finite_px)
            || container.min_size != [LengthValue::Auto; 2]
            || container.max_size != [LengthValue::Auto; 2]
        {
            return Err("form control".into());
        }
    }
    Ok(())
}
