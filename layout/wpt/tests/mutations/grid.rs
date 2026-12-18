//! Grid checks written as a table of literal calls. Bind arguments directly to
//! CSS and expectation values so no argument can introduce a script statement.

use super::{
    is_ident, parse_string_lit, skip_comments, ElementRef, ParsedScript, ScriptAction, MAX_ACTIONS,
};
use crate::css::Selectors;
use std::collections::BTreeMap;

struct Input<'a>(&'a str);

impl<'a> Input<'a> {
    fn eat(&mut self, token: &str) -> bool {
        let Ok(rest) = skip_comments(self.0) else {
            return false;
        };
        let Some(tail) = rest.strip_prefix(token) else {
            return false;
        };
        self.0 = tail;
        true
    }

    fn expect(&mut self, token: &str) -> Option<()> {
        self.eat(token).then_some(())
    }

    fn word(&mut self) -> Option<&'a str> {
        let rest = skip_comments(self.0).ok()?;
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$')
            .unwrap_or(rest.len());
        self.0 = &rest[end..];
        is_ident(&rest[..end]).then_some(&rest[..end])
    }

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
            Arguments::Records => loop {
                self.bind(&[input.argument()?], actions)?;
                if !input.eat(",") {
                    break;
                }
            },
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
    fn checker(&mut self) -> Option<Selectors> {
        self.expect("(")?;
        let selector = Selectors::parse(self.literal()?).ok()?;
        self.expect(",")?;
        self.expect("false")?;
        self.expect(")")?;
        self.expect(";")?;
        self.expect("}")?;
        (!selector.reads_attributes()).then_some(selector)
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
                    | "width"
                    | "height"
            ) {
                return None;
            }
            self.expect("=")?;
            let value = Binding::Argument(*params.get(self.word()?)?);
            return Some(Write::Style(target, super::camel_to_kebab(prop)?, value));
        }
        self.expect(".setAttribute(")?;
        let attr = self.literal()?;
        if !matches!(
            attr,
            "data-expected-width" | "data-expected-height" | "data-offset-x" | "data-offset-y"
        ) {
            return None;
        }
        self.expect(",")?;
        let value = self.binding(params)?;
        if !matches!(value, Binding::Field(..)) {
            return None;
        }
        self.expect(")")?;
        Some(Write::Expect(target, attr, value))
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

pub(super) fn starts_with_helper(source: &str) -> bool {
    Input(source).word() == Some("function")
}

pub(super) fn parse(source: &str, entry: Option<&str>) -> Option<ParsedScript> {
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
        if Some(name) == entry {
            input.expect("()")?;
            input.expect("{")?;
            break input.word()?;
        }
        if helpers.len() == MAX_ACTIONS || helpers.insert(name, input.helper()?).is_some() {
            return None;
        }
    };
    let mut actions = Vec::new();
    while call != "done" {
        helpers.get(call)?.call(&mut input, &mut actions)?;
        call = input.word()?;
    }
    input.expect("()")?;
    input.expect(";")?;
    if entry.is_some() {
        input.expect("}")?;
    }
    if !skip_comments(input.0).ok()?.is_empty()
        || !matches!(actions.last(), Some(ScriptAction::Check { .. }))
        || !actions.iter().any(|action| {
            matches!(action,
                ScriptAction::SetStyle { prop, .. } if prop.starts_with("grid-template-")
            )
        })
    {
        return None;
    }
    Some(ParsedScript {
        actions,
        has_done_call: true,
        guard: None,
    })
}
