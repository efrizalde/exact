//! A named load handler can change an intrinsic grid width between checks.
//! Every item lookup and expectation still addresses the original element.
use super::*;
use crate::{
    css,
    mutations::{global_function_name, GridChecks, GridResize},
};

impl<'a> Input<'a> {
    fn array_field(&mut self, list: &str, index: &str) -> Option<Binding<'a>> {
        self.exact_word(list)?;
        self.expect("[")?;
        self.exact_word(index)?;
        self.expect("].")?;
        Some(Binding::Field(0, self.word()?))
    }

    fn array_helper(&mut self, counters: &mut BTreeSet<&'a str>) -> Option<Helper<'a>> {
        let mut names = BTreeSet::new();
        self.expect("(")?;
        let list = self.fresh_name(&mut names)?;
        self.expect(")")?;
        self.expect("{")?;
        self.exact_word("var")?;
        let count = self.fresh_name(&mut names)?;
        self.expect("=")?;
        self.exact_word(list)?;
        self.expect(".length;")?;
        self.exact_word("for")?;
        self.expect("(")?;
        let index = self.fresh_name(&mut names)?;
        // This classic script writes a global counter. Keep it distinct
        // from the functions it will call on later iterations.
        if index.len() != 1 || !index.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        counters.insert(index);
        self.expect("=")?;
        self.expect("0;")?;
        self.exact_word(index)?;
        self.expect("<")?;
        self.exact_word(count)?;
        self.expect(";")?;
        self.expect("++")?;
        self.exact_word(index)?;
        self.expect(")")?;
        self.expect("{")?;
        self.exact_word("var")?;
        let item = self.fresh_name(&mut names)?;
        self.expect("=")?;
        self.expect("document.getElementById(")?;
        let target = Target::Id(self.array_field(list, index)?);
        self.expect(");")?;
        let mut writes = Vec::new();
        while !self.eat("}") {
            if writes.len() == MAX_ACTIONS {
                return None;
            }
            self.exact_word(item)?;
            let attr = self.expectation()?;
            writes.push(Write::Expect(target, attr, self.array_field(list, index)?));
            self.expect(");")?;
        }
        if writes.is_empty() {
            return None;
        }
        self.exact_word("checkLayout")?;
        let query = self.checker_query()?;
        self.expect("}")?;
        if !css_name(query.strip_prefix(['.', '#'])?) {
            return None;
        }
        Some(Helper {
            arguments: Arguments::Array,
            writes,
            selector: Some(Selectors::grid_check(query)?),
        })
    }

    fn class_change(&mut self) -> Option<(&'a str, &'a str, &'a str, &'a str)> {
        let local = self.name()?;
        self.expect("=")?;
        self.expect("document.getElementById(")?;
        let id = self.literal()?;
        self.expect(");")?;
        self.exact_word(local)?;
        self.expect(".className")?;
        self.expect("=")?;
        self.exact_word(local)?;
        self.expect(".className.replace(")?;
        let from = self.literal()?;
        self.expect(",")?;
        let to = self.literal()?;
        self.expect(");")?;
        Some((local, id, from, to))
    }
}

fn replacement(classes: &str, from: &str, to: &str) -> Option<String> {
    let (prefix, suffix) = classes.split_once(from)?;
    // String.replace replaces the first substring, even inside a token.
    if (!prefix.is_empty() && !prefix.ends_with(css::space))
        || (!suffix.is_empty() && !suffix.starts_with(css::space))
        || classes.split(css::space).any(|class| class == to)
    {
        return None;
    }
    Some(format!("{prefix}{to}{suffix}"))
}

pub(crate) fn grid_load(
    source: &str,
    doc: &Document<'_>,
    style_change: bool,
) -> Option<ParsedScript> {
    if style_change || !source.contains("window.addEventListener(") || !stable_targets(doc) {
        return None;
    }
    let mut input = Input(source);
    let mut helpers = BTreeMap::new();
    let mut counters = BTreeSet::new();
    let mut checks = Vec::new();
    let entry = loop {
        input.exact_word("function")?;
        let name = input.word()?;
        if !global_function_name(name) || helpers.contains_key(name) {
            return None;
        }
        if input.eat("()") {
            break name;
        }
        if helpers.len() == MAX_ACTIONS {
            return None;
        }
        let start = input.0;
        let helper = input.helper().or_else(|| {
            input.0 = start;
            input.array_helper(&mut counters)
        })?;
        if let Some(selector) = &helper.selector {
            if !matches!(helper.arguments, Arguments::Array) {
                return None;
            }
            checks.push(selector.clone());
        }
        helpers.insert(name, helper);
    };
    if counters
        .iter()
        .any(|&n| n == entry || helpers.contains_key(n))
    {
        return None;
    }
    let ids = unique_ids(doc)?;
    input.expect("{")?;
    let mut actions = Vec::new();
    let mut grid = None;
    loop {
        let call = input.word()?;
        if call == "done" {
            break;
        }
        if call == "var" {
            let (local, id, from, to) = input.class_change()?;
            if grid.is_some()
                || helpers.contains_key(local)
                || actions.len() == MAX_ACTIONS
                || to.starts_with(crate::reading::BEFORE_CLASS)
                || ![id, from, to].into_iter().all(css_name)
            {
                return None;
            }
            let index = *ids.get(id)?;
            let classes = replacement(doc.elements[index].attrs.get("class")?, from, to)?;
            let width = doc.grid_width_after_class_change(index, &classes, &checks)?;
            grid = Some(index);
            actions.push(ScriptAction::WidthClass {
                index,
                class: to.into(),
                width,
            });
        } else {
            helpers.get(call)?.call(&mut input, &mut actions)?;
        }
    }
    input.expect("();")?;
    input.expect("}")?;
    input.expect("window.addEventListener(")?;
    input.exact_literal("load")?;
    input.expect(",")?;
    input.exact_word(entry)?;
    input.expect(",")?;
    input.exact_word("false")?;
    input.expect(");")?;
    if !skip_comments(input.0).ok()?.is_empty()
        || !matches!(actions.last(), Some(ScriptAction::Check { .. }))
    {
        return None;
    }
    let grid = grid?;
    bind_targets(&mut actions, doc, grid, &ids)?;
    Some(ParsedScript {
        actions,
        has_done_call: true,
        guard: None,
        grid_resize: Some(GridResize {
            grid,
            checks: GridChecks::SizesAndOffsets,
        }),
    })
}

fn bind_targets(
    actions: &mut [ScriptAction],
    doc: &Document<'_>,
    grid: usize,
    ids: &BTreeMap<String, usize>,
) -> Option<()> {
    for action in actions {
        let (target, template) = match action {
            ScriptAction::SetStyle { target, prop, .. } => match prop.as_str() {
                "grid-template-columns" | "grid-template-rows" => (target, true),
                "width" | "height" => (target, false),
                _ => return None,
            },
            ScriptAction::SetDataAttr { target, .. } => (target, false),
            ScriptAction::Check { selectors, .. } if doc.select_indices(selectors) == [grid] => {
                continue
            }
            ScriptAction::WidthClass { .. } => continue,
            _ => return None,
        };
        let ElementRef::Id(id) = target else {
            return None;
        };
        let index = *ids.get(id.as_str())?;
        if !(template && index == grid || !template && doc.elements[index].parent == Some(grid)) {
            return None;
        }
        *target = ElementRef::Index(index);
    }
    Some(())
}

/// A synchronous offset read separates the original layout from a series
/// of track edits. The lookup and the check must name the same single grid.
pub(in crate::mutations) fn track_edits(body: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    if !doc.stable_when_logging() || !stable_targets(doc) {
        return None;
    }
    let mut input = Input(body);
    if !matches!(input.word()?, "var" | "let" | "const") {
        return None;
    }
    let binding = input.name()?;
    input.expect("=")?;
    let Target::FirstClass(class) = input.target(&Params::new())? else {
        return None;
    };
    if !css_name(class) {
        return None;
    }
    let query = format!(".{class}");
    let selectors = Selectors::grid_check(&query)?;
    let indices = doc.select_indices(&selectors);
    let [grid] = indices.as_slice() else {
        return None;
    };
    let target = ElementRef::Index(*grid);
    input.expect(";")?;
    input.exact_word(binding)?;
    input.expect(".")?;
    if !matches!(
        input.word()?,
        "offsetLeft" | "offsetTop" | "offsetWidth" | "offsetHeight"
    ) {
        return None;
    }
    input.expect(";")?;
    let mut actions = vec![ScriptAction::ForceLayout];
    while !input.eat("checkLayout(") {
        if actions.len() >= MAX_ACTIONS - 1 {
            return None;
        }
        input.exact_word(binding)?;
        input.expect(".style.")?;
        let prop = input.track_property()?;
        input.expect("=")?;
        let value = input.literal()?;
        input.expect(";")?;
        actions.push(ScriptAction::SetStyle {
            target: target.clone(),
            prop: prop.into(),
            value: value.into(),
        });
    }
    input.exact_literal(&query)?;
    input.expect(");")?;
    if actions.len() == 1 || !skip_comments(input.0).ok()?.is_empty() {
        return None;
    }
    actions.push(ScriptAction::Check {
        selectors,
        done: true,
    });
    Some(ParsedScript {
        actions,
        has_done_call: false,
        guard: None,
        grid_resize: Some(GridResize {
            grid: *grid,
            checks: GridChecks::Edges,
        }),
    })
}
