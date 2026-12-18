//! HTML §15.3.12. The rendered legend precedes the content in the box tree
//! even when selectors and the checker visit it last in the document.
use super::*;
use crate::mutations::ScriptAction;

pub(super) fn defaults(
    name: &str,
    writing: Writing,
    rules: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let defaults: &[_] = match name {
        "legend" => &[("padding-inline", "2px")],
        "fieldset" => &[
            ("margin-inline", "2px"),
            ("border", "2px groove"),
            ("padding-block", "0.35em 0.625em"),
            ("padding-inline", "0.75em"),
            ("min-inline-size", "min-content"),
        ],
        _ => return Ok(()),
    };
    for &(property, value) in defaults {
        for (key, value) in values::expand(property, value)? {
            let key = values::physical(&key, writing).unwrap_or(key);
            rules.entry(key).or_insert(value);
        }
    }
    Ok(())
}

pub(super) fn prepare(
    doc: &Document<'_>,
    styles: &[Resolved],
    computed: &mut [parity::Computed],
) -> Result<(), String> {
    let mut boxes = doc
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.name.as_str(), "fieldset" | "legend"))
        .peekable();
    if boxes.peek().is_none() {
        return Ok(());
    }
    if !doc.stable_when_logging()
        || doc
            .actions
            .iter()
            .any(|a| !matches!(a, ScriptAction::Check { .. }))
    {
        return Err("fieldset context".into());
    }
    for (id, element) in boxes {
        let parent = element.parent.ok_or("fieldset parent")?;
        let style = &mut computed[id].style;
        if element.name == "legend" {
            if doc.elements[parent].name != "fieldset" {
                return Err("legend parent".into());
            }
            style.rendered_legend = true;
        } else if !atomic(styles[parent].display)
            || style.flex_item_keywords != FlexItemKeywords::default()
            || style.min_size[1] != LengthValue::Auto
        {
            return Err("fieldset context".into());
        }
        if styles[id].hidden
            || style.display != Display::Block
            || style.position != Position::Static
            || style.float != FloatSide::None
            || style.writing != styles[parent].writing
            || style.size != [LengthValue::Auto; 2]
            || style.max_size != [LengthValue::Auto; 2]
            || style.aspect_ratio.is_some()
            || style.align_content != AlignContent::Normal
            || style.overflow != [Overflow::Visible; 2]
            || style.columns.is_some()
            || styles[id].margin_trim.is_some()
            || computed[id].text.white_space != WhiteSpace::Normal
        {
            return Err("fieldset box".into());
        }
    }
    Ok(())
}

impl Build<'_, '_, '_> {
    fn fieldset_lines(&self, index: usize, children: &[Child]) -> bool {
        self.atomic_lines(index, children)
            && children.iter().all(|child| match child {
                Child::Element(id) => self.styles[*id].vertical_align == VerticalAlign::Baseline,
                Child::Text(_) => true,
            })
    }

    pub(super) fn fieldset(
        &mut self,
        index: usize,
        children: &mut Vec<Child>,
        key: NodeKey,
    ) -> Result<(), String> {
        let elements = &self.doc.elements;
        let mut legends = elements[index]
            .children
            .iter()
            .filter_map(|child| match child {
                Child::Element(id) if self.computed[*id].style.rendered_legend => Some(*id),
                _ => None,
            });
        let legend = legends.next().ok_or("fieldset legend")?;
        if legends.next().is_some() {
            return Err("multiple legends".into());
        }
        let label = &self.computed[legend].style;
        if label.margin != [LengthValue::Px(0.); 4]
            || label.min_size != [LengthValue::Auto; 2]
            || !self.fieldset_lines(legend, &elements[legend].children)
        {
            return Err("rendered legend".into());
        }
        children.retain(|child| !matches!(child, Child::Element(id) if *id == legend));
        if !self.fieldset_lines(index, children) {
            return Err("fieldset content".into());
        }
        self.node(legend, Some(key), false)
    }
}
