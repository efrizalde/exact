//! Grid checks over literal arguments or pairs of track limits. Bind values
//! directly to CSS and expectations so none can introduce a script statement.

use super::{
    parse_string_lit, skip_comments, ElementRef, Input, LoadHandler, ParsedScript, ScriptAction,
    MAX_ACTIONS,
};
use crate::{css::Selectors, document::Document};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod resize;

// The cascade precedes both the helper's writes and the harness log.
// An authored class must not pick up another element's ::before rule
// or change the first class match in the reading.
pub(super) fn stable_targets(doc: &Document<'_>) -> bool {
    !doc.rules
        .iter()
        .any(|rule| rule.reads_attributes() || rule.reads_later_siblings())
        && !doc
            .elements
            .iter()
            .filter_map(|node| node.attrs.get("class"))
            .flat_map(|names| names.split(crate::css::space))
            .any(|class| class.starts_with(crate::reading::BEFORE_CLASS))
}

impl<'a> Input<'a> {
    fn name(&mut self) -> Option<&'a str> {
        let name = self.word()?;
        super::binding_name(name).then_some(name)
    }

    fn literal(&mut self) -> Option<&'a str> {
        let (text, tail) = parse_string_lit(skip_comments(self.0).ok()?)?;
        self.0 = tail;
        Some(text)
    }

    fn argument(&mut self) -> Option<Argument<'a>> {
        if !self.eat("{") {
            return Some(Argument::Text(self.literal()?));
        }
        let mut fields = BTreeMap::new();
        loop {
            let key = self.literal().or_else(|| self.word())?;
            self.expect(":")?;
            if key == "__proto__" || fields.insert(key, self.literal()?).is_some() {
                return None;
            }
            if self.eat("}") {
                return Some(Argument::Record(fields));
            }
            self.expect(",")?;
        }
    }

    fn binding(&mut self, params: &Params) -> Option<Binding<'a>> {
        let index = *params.get(self.word()?)?;
        Some(if self.eat(".") {
            Binding::Field(index, self.word()?)
        } else {
            Binding::Argument(index)
        })
    }

    fn target(&mut self, params: &Params) -> Option<Target<'a>> {
        if self.eat("document.getElementById(") {
            let id = match self.literal() {
                Some(id) => Binding::Literal(id),
                None => self.binding(params)?,
            };
            self.expect(")")?;
            return Some(Target::Id(id));
        }
        self.expect("document.getElementsByClassName(")?;
        let class = self.literal()?;
        if class.is_empty() || class.contains(crate::css::space) {
            return None;
        }
        self.expect(")[0]")?;
        Some(Target::FirstClass(class))
    }
}

type Params<'a> = BTreeMap<&'a str, usize>;

enum Argument<'a> {
    Text(&'a str),
    Record(BTreeMap<&'a str, &'a str>),
}

#[derive(Clone, Copy)]
enum Binding<'a> {
    Literal(&'a str),
    Argument(usize),
    Field(usize, &'a str),
}

impl<'a> Binding<'a> {
    fn value(self, args: &[Argument<'a>]) -> Option<&'a str> {
        match self {
            Self::Literal(value) => Some(value),
            Self::Argument(index) => match args.get(index)? {
                Argument::Text(value) => Some(value),
                _ => None,
            },
            Self::Field(index, key) => match args.get(index)? {
                Argument::Record(fields) => fields.get(key).copied(),
                _ => None,
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    FirstClass(&'a str),
    Id(Binding<'a>),
}

impl<'a> Target<'a> {
    fn resolve(self, args: &[Argument<'a>]) -> Option<ElementRef> {
        Some(match self {
            Self::FirstClass(class) => ElementRef::FirstClass(class.into()),
            Self::Id(id) => ElementRef::Id(id.value(args).filter(|id| !id.is_empty())?.into()),
        })
    }
}

enum Write<'a> {
    Style(Target<'a>, String, Binding<'a>),
    Expect(Target<'a>, &'a str, Binding<'a>),
}

enum Arguments {
    Fixed(usize),
    Records,
    Array,
}

struct Helper<'a> {
    arguments: Arguments,
    writes: Vec<Write<'a>>,
    selector: Option<Selectors>,
}

impl<'a> Helper<'a> {
    fn bind(&self, args: &[Argument<'a>], actions: &mut Vec<ScriptAction>) -> Option<()> {
        if actions.len() + self.writes.len() > MAX_ACTIONS {
            return None;
        }
        for write in &self.writes {
            actions.push(match write {
                Write::Style(target, prop, value) => ScriptAction::SetStyle {
                    target: target.resolve(args)?,
                    prop: prop.clone(),
                    value: value.value(args)?.into(),
                },
                Write::Expect(target, attr, value) => ScriptAction::SetDataAttr {
                    target: target.resolve(args)?,
                    attr: (*attr).into(),
                    value: value.value(args)?.into(),
                },
            });
        }
        Some(())
    }

    fn call(&self, input: &mut Input<'a>, actions: &mut Vec<ScriptAction>) -> Option<()> {
        input.expect("(")?;
        match self.arguments {
            Arguments::Fixed(count) => {
                let mut args = Vec::with_capacity(count);
                for index in 0..count {
                    if index > 0 {
                        input.expect(",")?;
                    }
                    args.push(input.argument()?);
                }
                self.bind(&args, actions)?;
            }
            Arguments::Records | Arguments::Array => {
                let array = matches!(self.arguments, Arguments::Array);
                if array {
                    input.expect("[")?;
                }
                loop {
                    self.bind(&[input.argument()?], actions)?;
                    if !input.eat(",") {
                        break;
                    }
                }
                if array {
                    input.expect("]")?;
                }
            }
        }
        input.expect(")")?;
        input.expect(";")?;
        if let Some(selector) = &self.selector {
            if actions.len() == MAX_ACTIONS {
                return None;
            }
            actions.push(ScriptAction::Check {
                selectors: selector.clone(),
                done: false,
            });
        }
        Some(())
    }
}

impl<'a> Input<'a> {
    fn checker_query(&mut self) -> Option<&'a str> {
        self.expect("(")?;
        let query = self.literal()?;
        self.expect(",")?;
        self.expect("false")?;
        self.expect(")")?;
        self.expect(";")?;
        Some(query)
    }

    fn checker(&mut self) -> Option<Selectors> {
        Selectors::grid_check(self.checker_query()?)
    }

    fn write(&mut self, target: Target<'a>, params: &Params, records: bool) -> Option<Write<'a>> {
        if !records && self.eat(".style.") {
            let prop = self.word()?;
            if !matches!(
                prop,
                "gridTemplateRows"
                    | "gridTemplateColumns"
                    | "gridTemplateAreas"
                    | "gridRow"
                    | "gridColumn"
                    | "gridAutoFlow"
                    | "order"
                    | "width"
                    | "height"
            ) {
                return None;
            }
            self.expect("=")?;
            let value = self.binding(params)?;
            return Some(Write::Style(target, super::camel_to_kebab(prop)?, value));
        }
        let attr = self.expectation()?;
        let value = self.binding(params)?;
        if !matches!(value, Binding::Field(..)) {
            return None;
        }
        self.expect(")")?;
        Some(Write::Expect(target, attr, value))
    }

    fn expectation(&mut self) -> Option<&'a str> {
        self.expect(".setAttribute(")?;
        let attr = self.literal()?;
        if !matches!(
            attr,
            "data-expected-width" | "data-expected-height" | "data-offset-x" | "data-offset-y"
        ) {
            return None;
        }
        self.expect(",")?;
        Some(attr)
    }

    fn parameters(&mut self) -> Option<(Params<'a>, Option<&'a str>)> {
        self.expect("(")?;
        let mut params = Params::new();
        let list = if self.eat("...") {
            // The rest parameter can only supply a flat list of expectations.
            // Each record is bound separately, followed by one check for the list.
            let list = self.name()?;
            self.expect(")")?;
            self.expect("{")?;
            if self.word()? != "for" {
                return None;
            }
            self.expect("(")?;
            if !matches!(self.word()?, "let" | "const") {
                return None;
            }
            let item = self.name()?;
            if item == list || self.word()? != "of" || self.word()? != list {
                return None;
            }
            params.insert(item, 0);
            self.expect(")")?;
            Some(list)
        } else {
            loop {
                if params.len() == MAX_ACTIONS
                    || params.insert(self.name()?, params.len()).is_some()
                {
                    return None;
                }
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
            None
        };
        self.expect("{")?;
        Some((params, list))
    }

    fn helper(&mut self) -> Option<Helper<'a>> {
        let (params, list) = self.parameters()?;
        let mut targets = BTreeMap::new();
        let mut writes = Vec::new();
        let selector = loop {
            if self.eat("}") {
                if list.is_none() {
                    break None;
                }
                if self.word()? != "checkLayout" {
                    return None;
                }
                break Some(self.checker()?);
            }
            let lhs = self.word()?;
            if lhs == "checkLayout" && list.is_none() {
                break Some(self.checker()?);
            }
            if matches!(lhs, "let" | "const" | "var") {
                let name = self.name()?;
                self.expect("=")?;
                if Some(name) == list
                    || params.contains_key(name)
                    || targets.insert(name, self.target(&params)?).is_some()
                {
                    return None;
                }
            } else {
                if writes.len() == MAX_ACTIONS {
                    return None;
                }
                writes.push(self.write(*targets.get(lhs)?, &params, list.is_some())?);
            }
            self.expect(";")?;
        };
        if selector.is_some() {
            self.expect("}")?;
        }
        if writes.is_empty() {
            return None;
        }
        Some(Helper {
            arguments: if list.is_some() {
                Arguments::Records
            } else {
                Arguments::Fixed(params.len())
            },
            writes,
            selector,
        })
    }
}

pub(super) fn parse(
    source: &str,
    entry: Option<&LoadHandler>,
    doc: &Document<'_>,
) -> Option<ParsedScript> {
    let mut input = Input(source);
    let mut helpers = BTreeMap::new();
    let mut call = loop {
        let word = input.word()?;
        if word != "function" {
            if entry.is_some() {
                return None;
            }
            break word;
        }
        let name = input.word()?;
        if !super::global_function_name(name) {
            return None;
        }
        if entry.is_some_and(|handler| handler.name == name) {
            input.expect("()")?;
            input.expect("{")?;
            break input.word()?;
        }
        if helpers.len() == MAX_ACTIONS || helpers.insert(name, input.helper()?).is_some() {
            return None;
        }
    };
    let mut actions = Vec::new();
    if call == "checkLayout" {
        actions.push(ScriptAction::Check {
            selectors: input.checker()?,
            done: false,
        });
        call = input.word()?;
    }
    let done_after_return = entry.is_some_and(|handler| handler.calls_done);
    loop {
        helpers.get(call)?.call(&mut input, &mut actions)?;
        if done_after_return && input.eat("}") {
            break;
        }
        call = input.word()?;
        if call == "done" && !done_after_return {
            input.expect("()")?;
            input.expect(";")?;
            if entry.is_some() {
                input.expect("}")?;
            }
            break;
        }
    }
    if !skip_comments(input.0).ok()?.is_empty()
        || !matches!(actions.last(), Some(ScriptAction::Check { .. }))
    {
        return None;
    }
    let mut template = false;
    let mut placement = false;
    for action in &mut actions {
        let target = match action {
            ScriptAction::SetStyle { target, prop, .. } => {
                template |= prop.starts_with("grid-template-");
                placement |= matches!(prop.as_str(), "grid-auto-flow" | "order");
                target
            }
            ScriptAction::SetDataAttr { target, .. } => target,
            _ => continue,
        };
        *target = ElementRef::Index(target.resolve(doc)?);
    }
    if (!template && !placement) || (placement && !doc.stable_when_logging()) {
        return None;
    }
    Some(ParsedScript {
        actions,
        has_done_call: true,
        guard: None,
        grid_resize: None,
    })
}

// Each phase consumes every binding exactly once, in the authored order.
type Targets<'a> = BTreeMap<&'a str, (&'a str, usize)>;

impl<'a> Input<'a> {
    fn fresh_name(&mut self, names: &mut BTreeSet<&'a str>) -> Option<&'a str> {
        let name = self.name()?;
        names.insert(name).then_some(name)
    }

    fn list_name(&mut self, names: &mut BTreeSet<&'a str>) -> Option<&'a str> {
        if !matches!(self.word()?, "let" | "const") {
            return None;
        }
        let name = self.fresh_name(names)?;
        self.expect("=")?;
        Some(name)
    }

    fn track_list(&mut self) -> Option<Vec<&'a str>> {
        self.expect("[")?;
        let mut list = Vec::new();
        loop {
            let value = self.literal()?;
            let pixels = value
                .strip_suffix("px")
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u16>().is_ok());
            if list.len() == MAX_ACTIONS
                || !(pixels || matches!(value, "auto" | "min-content" | "max-content"))
            {
                return None;
            }
            list.push(value);
            if self.eat("]") {
                return Some(list);
            }
            self.expect(",")?;
        }
    }

    fn exact_word(&mut self, word: &str) -> Option<()> {
        (self.word()? == word).then_some(())
    }

    fn exact_literal(&mut self, text: &str) -> Option<()> {
        (self.literal()? == text).then_some(())
    }

    fn each(&mut self, list: &str, names: &mut BTreeSet<&'a str>) -> Option<&'a str> {
        self.exact_word(list)?;
        self.expect(".forEach(")?;
        self.expect("function")?;
        self.expect("(")?;
        let value = self.fresh_name(names)?;
        self.expect(")")?;
        self.expect("{")?;
        Some(value)
    }

    fn join_pair(&mut self, low: &str, separator: &str, high: &str) -> Option<()> {
        self.expect("+")?;
        self.exact_word(low)?;
        self.expect("+")?;
        self.exact_literal(separator)?;
        self.expect("+")?;
        self.exact_word(high)
    }

    fn end_assignment(&mut self) -> Option<()> {
        if self.eat(";") {
            return Some(());
        }
        let tail = self.0.trim_start_matches(crate::document::js_space);
        self.0[..self.0.len() - tail.len()]
            .contains(super::LINE_END)
            .then_some(())
    }

    fn targets(
        &mut self,
        names: &mut BTreeSet<&'a str>,
        ids: &BTreeMap<String, usize>,
    ) -> Option<Targets<'a>> {
        let mut targets = Targets::new();
        while matches!(Input(self.0).word()?, "var" | "let" | "const") {
            self.word()?;
            let name = self.fresh_name(names)?;
            self.expect("=")?;
            self.expect("document.getElementById(")?;
            let id = self.literal()?;
            self.expect(");")?;
            if !css_name(id) || targets.len() == MAX_ACTIONS {
                return None;
            }
            targets.insert(name, (id, *ids.get(id)?));
        }
        (!targets.is_empty()).then_some(targets)
    }

    fn renames(&mut self, mut targets: Targets, low: &str, high: &str) -> Option<()> {
        while !targets.is_empty() {
            let (id, _) = targets.remove(self.word()?)?;
            self.expect(".id")?;
            self.expect("=")?;
            self.exact_literal(&format!("{id}-"))?;
            self.join_pair(low, "-", high)?;
            self.end_assignment()?;
        }
        Some(())
    }

    fn track_property(&mut self) -> Option<&'static str> {
        match self.word()? {
            "gridTemplateColumns" => Some("grid-template-columns"),
            "gridTemplateRows" => Some("grid-template-rows"),
            _ => None,
        }
    }

    fn tracks(
        &mut self,
        mut targets: Targets,
        low: &str,
        high: &str,
    ) -> Option<Vec<(usize, &'static str)>> {
        let mut edits = Vec::new();
        while !targets.is_empty() {
            let (_, index) = targets.remove(self.word()?)?;
            self.expect(".style.")?;
            let prop = self.track_property()?;
            self.expect("=")?;
            self.exact_literal("minmax(")?;
            self.join_pair(low, ", ", high)?;
            self.expect("+")?;
            self.exact_literal(")")?;
            self.expect(";")?;
            edits.push((index, prop));
        }
        Some(edits)
    }

    fn checks(&mut self, mut targets: Targets<'a>) -> Option<Vec<(&'a str, usize)>> {
        let mut checks = Vec::new();
        while !targets.is_empty() {
            self.expect("checkLayout(")?;
            self.exact_literal("#")?;
            self.expect("+")?;
            checks.push(targets.remove(self.word()?)?);
            self.expect(".id,")?;
            self.expect("false")?;
            self.expect(");")?;
        }
        Some(checks)
    }
}

fn css_name(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn unique_ids(doc: &Document<'_>) -> Option<BTreeMap<String, usize>> {
    let mut ids = BTreeMap::new();
    for (index, element) in doc.elements.iter().enumerate() {
        if let Some(id) = element.attrs.get("id") {
            if ids.insert(id.clone(), index).is_some() {
                return None;
            }
        }
    }
    Some(ids)
}

/// A nested pair of literal lists supplies the arguments to minmax().
/// Each iteration renames the elements, writes their tracks, then checks
/// each new ID. A unique ID with no effect on the cascade lets the reader
/// keep the element index throughout the incremental layout.
pub(super) fn track_pairs(source: &str, entry: &str, doc: &Document<'_>) -> Option<ParsedScript> {
    let mut input = Input(source);
    if !input.eat(r#""use strict";"#) {
        input.eat("'use strict';");
    }
    if !super::global_function_name(entry) {
        return None;
    }
    input.exact_word("function")?;
    input.exact_word(entry)?;
    input.expect("()")?;
    input.expect("{")?;
    let mut names = BTreeSet::new();
    let upper = input.list_name(&mut names)?;
    let maxima = input.track_list()?;
    input.expect(";")?;
    let lower = input.list_name(&mut names)?;
    input.exact_word(upper)?;
    input.expect(".concat(")?;
    let mut minima = maxima.clone();
    minima.extend(input.track_list()?);
    input.expect(");")?;
    if !doc.stable_when_logging()
        || doc
            .rules
            .iter()
            .any(|r| r.reads_attributes() || r.reads_id())
    {
        return None;
    }
    let mut ids = unique_ids(doc)?;
    let targets = input.targets(&mut names, &ids)?;
    // Count all three operations, including each ID assignment.
    if minima.len() * maxima.len() * targets.len() * 3 > MAX_ACTIONS {
        return None;
    }
    let low = input.each(lower, &mut names)?;
    let high = input.each(upper, &mut names)?;
    input.renames(targets.clone(), low, high)?;
    let edits = input.tracks(targets.clone(), low, high)?;
    let checks = input.checks(targets)?;
    input.expect("});")?;
    input.expect("});")?;
    input.expect("done();")?;
    input.expect("}")?;
    if !skip_comments(input.0).ok()?.is_empty() {
        return None;
    }
    let mut actions = Vec::new();
    for min in minima {
        for max in &maxima {
            for &(index, prop) in &edits {
                actions.push(ScriptAction::SetStyle {
                    target: ElementRef::Index(index),
                    prop: prop.to_owned(),
                    value: format!("minmax({min}, {max})"),
                });
            }
            for &(id, index) in &checks {
                if ids.insert(format!("{id}-{min}-{max}"), index).is_some() {
                    return None;
                }
                actions.push(ScriptAction::CheckTargets {
                    targets: vec![ElementRef::Index(index)],
                });
            }
        }
    }
    Some(ParsedScript {
        actions,
        has_done_call: true,
        guard: None,
        grid_resize: None,
    })
}
