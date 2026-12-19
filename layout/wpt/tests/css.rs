use cssparser::{
    parse_important, AtRuleParser, CowRcStr, DeclarationParser, Delimiter, ParseError, Parser,
    ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser, Token,
};
use regex::Regex;
use scraper::{ElementRef, Selector};
use std::{collections::BTreeMap, sync::LazyLock};

use crate::values;

pub fn space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

type Specificity = (usize, usize, usize);
const IDENT: &str = r"-?[_a-zA-Z][-_a-zA-Z0-9]*";

#[derive(Clone)]
pub struct Selectors {
    reads_style: bool,
    reads_later_siblings: bool,
    normal: Vec<(Selector, Specificity)>,
    before: Vec<(Selector, Specificity)>,
    reads_attributes: bool,
}

impl Selectors {
    pub fn parse(source: &str) -> Result<Self, String> {
        Self::parse_inner(source, false)
    }

    /// The first check can append a classless div with ID "log". Each
    /// selector must end in a class or a different ID so later checks
    /// visit the same elements. The reading also adds classes for ::before.
    pub fn grid_check(source: &str) -> Option<Self> {
        static TARGET: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(&format!(r"[.#]{IDENT}$")).unwrap());
        let selectors = Self::parse(source).ok()?;
        if source
            .split('.')
            .skip(1)
            .any(|class| class.starts_with(crate::reading::BEFORE_CLASS))
        {
            return None;
        }
        let fixed = source
            .split(',')
            .map(|s| s.trim_matches(space))
            .all(|part| TARGET.is_match(part) && !part.ends_with("#log"));
        (fixed && !selectors.reads_attributes && !selectors.reads_later_siblings)
            .then_some(selectors)
    }

    /// The harness can append its log during the first check. Restrict both
    /// selectors to the loop class or an unchanged size expectation.
    pub fn recheck(source: &str, query: &str, guard: Option<&str>) -> Option<Self> {
        let base = match guard {
            Some(name) => source.strip_suffix(&format!(":not([{name}])"))?,
            None => source,
        };
        if base != query && !matches!(base, "[data-expected-width]" | "[data-expected-height]") {
            return None;
        }
        let selector = Selector::parse(source).ok()?;
        let weight = (0, 1 + usize::from(guard.is_some()), 0);
        Some(Self {
            normal: vec![(selector, weight)],
            before: Vec::new(),
            reads_style: false,
            reads_later_siblings: false,
            reads_attributes: source.contains('['),
        })
    }

    pub fn parse_sheet(source: &str) -> Result<Self, String> {
        Self::parse_inner(source, true)
    }

    fn parse_inner(source: &str, allow_before: bool) -> Result<Self, String> {
        const ATTR_VALUE: &str = r#"(?:'[-_a-zA-Z0-9 ]+'|"[-_a-zA-Z0-9 ]+"|[-_a-zA-Z0-9]+)"#;
        static SELECTOR: LazyLock<Regex> = LazyLock::new(|| {
            let attribute = format!(r"\[\s*{IDENT}\s*(?:[~|^$*]?=\s*{ATTR_VALUE}\s*)?\]");
            let structural = r":(?:root|(?:first|last|only)-(?:child|of-type)|nth-(?:last-)?(?:child|of-type)\((?:odd|even|[+-]?[0-9]+|[+-]?[0-9]*n(?:\s*[+-]\s*[0-9]+)?)\))";
            let suffix = format!(r"(?:[.#]{IDENT}|{attribute}|{structural})");
            let compound = format!(r"(?:(?:{IDENT}|\*){suffix}*|{suffix}+)");
            Regex::new(&format!(r"^{compound}(?:(?:\s*[>+~]\s*|\s+){compound})*$")).unwrap()
        });
        static CONTENT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").unwrap());
        static TYPE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(&format!(r"(?:^|[\s>+~]){IDENT}")).unwrap());
        let mut normal = Vec::new();
        let mut before = Vec::new();
        for part in source.split(',').map(|s| s.trim_matches(space)) {
            if !part.is_ascii() || part.contains('\x0b') {
                return Err(format!("selector {part}"));
            }
            let (base, is_before) = if allow_before {
                if let Some(stripped) = part.strip_suffix("::before") {
                    (stripped, true)
                } else {
                    (part, false)
                }
            } else {
                (part, false)
            };
            if !SELECTOR.is_match(base) {
                return Err(format!("selector {part}"));
            }
            let structure =
                CONTENT.replace_all(
                    base,
                    |c: &regex::Captures<'_>| {
                        if c[0].starts_with('[') {
                            "[]"
                        } else {
                            "()"
                        }
                    },
                );
            let count = |c| structure.bytes().filter(|byte| *byte == c).count();
            let specificity = (
                count(b'#'),
                count(b'.') + count(b'[') + count(b':'),
                TYPE.find_iter(&structure).count() + usize::from(is_before),
            );
            let parsed = Selector::parse(base).map_err(|_| format!("selector {part}"))?;
            if is_before {
                before.push((parsed, specificity));
            } else {
                normal.push((parsed, specificity));
            }
        }
        static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\[\s*style\b").unwrap());
        Ok(Self {
            normal,
            before,
            reads_style: STYLE.is_match(source),
            reads_later_siblings: source.contains(":last-")
                || source.contains(":only-")
                || source.contains(":nth-last-"),
            reads_attributes: source.contains('['),
        })
    }

    pub fn matches(&self, element: ElementRef<'_>) -> bool {
        self.specificity(element).is_some()
    }

    pub fn reads_attributes(&self) -> bool {
        self.reads_attributes
    }

    fn specificity(&self, element: ElementRef<'_>) -> Option<Specificity> {
        self.normal
            .iter()
            .filter_map(|(selector, weight)| selector.matches(&element).then_some(*weight))
            .max()
    }

    fn before_specificity(&self, element: ElementRef<'_>) -> Option<Specificity> {
        self.before
            .iter()
            .filter_map(|(selector, weight)| selector.matches(&element).then_some(*weight))
            .max()
    }
}

#[derive(Debug)]
struct RawDeclaration {
    expanded: Vec<(String, String)>,
    important: bool,
}

// A single unrecognized identifier is invalid only after accounting for
// CSS-wide keywords and valid forms outside the solver's vocabulary.
fn invalid_keyword(value: &str, recognized: impl FnOnce(&str) -> bool) -> bool {
    let mut input = Parser::new(value);
    let Ok(keyword) = input.expect_ident_cloned() else {
        return false;
    };
    let keyword = keyword.to_ascii_lowercase();
    input.is_exhausted()
        && !matches!(
            keyword.as_str(),
            "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule"
        )
        && !recognized(&keyword)
}

// CSS Writing Modes §3.1 also accepts sideways modes and legacy SVG aliases.
fn invalid_writing_mode(value: &str) -> bool {
    invalid_keyword(value, |word| {
        values::writing_mode(word).is_some()
            || matches!(
                word,
                "sideways-rl" | "sideways-lr" | "lr" | "lr-tb" | "rl" | "rl-tb" | "tb" | "tb-rl"
            )
    })
}

pub fn invalid_auto_flow(value: &str) -> bool {
    invalid_keyword(value, |word| matches!(word, "row" | "column" | "dense"))
}

struct Declarations;
impl<'i> DeclarationParser<'i> for Declarations {
    type Declaration = RawDeclaration;
    type Error = String;

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _: &ParserState,
    ) -> Result<RawDeclaration, ParseError<String>> {
        let value = input.parse_until_before(Delimiter::Bang, |input| Ok(raw(input)))?;
        let important = !input.is_exhausted();
        if important {
            parse_important(input)?;
        }
        let name = name.to_ascii_lowercase();
        let value = value.trim_matches(space);
        // Filter invalid values before ranking so even !important keeps the fallback.
        let invalid = match name.as_str() {
            "align-self" | "-webkit-align-self" => {
                value.eq_ignore_ascii_case("left") || value.eq_ignore_ascii_case("right")
            }
            "position" => value.eq_ignore_ascii_case("-webkit-sticky"),
            "writing-mode" => invalid_writing_mode(value),
            _ => false,
        };
        let expanded = if invalid {
            Vec::new()
        } else {
            values::expand_static(&name, value).map_err(ParseError::custom)?
        };
        Ok(RawDeclaration {
            expanded,
            important,
        })
    }
}
impl<'i> AtRuleParser<'i> for Declarations {
    type Prelude = ();
    type AtRule = RawDeclaration;
    type Error = String;
}
impl<'i> QualifiedRuleParser<'i> for Declarations {
    type Prelude = ();
    type QualifiedRule = RawDeclaration;
    type Error = String;
}
impl<'i> RuleBodyItemParser<'i, RawDeclaration, String> for Declarations {
    fn parse_declarations(&self) -> bool {
        true
    }
    fn parse_qualified(&self) -> bool {
        false
    }
}

fn raw<'i>(input: &mut Parser<'i>) -> &'i str {
    let start = input.position();
    while input.next_including_whitespace_and_comments().is_ok() {}
    input.slice_from(start)
}

fn declarations(input: &mut Parser<'_>) -> Result<Vec<RawDeclaration>, String> {
    RuleBodyParser::new(input, &mut Declarations)
        .map(|result| {
            result.map_err(|(error, source, _)| match error.kind {
                cssparser::ParseErrorKind::Custom(reason) => reason,
                _ => format!(
                    "declaration {}",
                    source.split_ascii_whitespace().next().unwrap_or("empty")
                ),
            })
        })
        .collect()
}

pub struct Rule(Selectors, Result<Vec<RawDeclaration>, String>);

impl Rule {
    pub fn unchanged_except_width(
        &self,
        old: ElementRef<'_>,
        new: ElementRef<'_>,
        target: bool,
    ) -> bool {
        if self.0.before_specificity(old) != self.0.before_specificity(new) {
            return false;
        }
        if self.0.specificity(old) == self.0.specificity(new) {
            return true;
        }
        target
            && self.1.as_ref().is_ok_and(|declarations| {
                declarations
                    .iter()
                    .all(|d| !d.important && d.expanded.iter().all(|(name, _)| name == "width"))
            })
    }

    pub fn reads_id(&self) -> bool {
        self.0
            .normal
            .iter()
            .chain(&self.0.before)
            .any(|(_, (ids, _, _))| *ids != 0)
    }

    pub fn reads_attributes(&self) -> bool {
        self.0.reads_attributes()
    }

    pub fn reads_style(&self) -> bool {
        self.0.reads_style
    }

    pub fn reads_later_siblings(&self) -> bool {
        self.0.reads_later_siblings
    }
}

// CSS Values 4 §6.1.2 assumes absent scrollbars in media queries.
// Integer dimensions in these units are exact at the replay viewport.
fn viewport_query(input: &mut Parser<'_>) -> Result<bool, ParseError<String>> {
    let dimension = match input.expect_ident()?.to_ascii_lowercase().as_str() {
        "width" => crate::VIEWPORT[0],
        "height" => crate::VIEWPORT[1],
        _ => return Err(ParseError::unexpected_token()),
    };
    input.expect_delim('=')?;
    let Token::Dimension {
        int_value: Some(n),
        unit,
        ..
    } = input.next()?
    else {
        return Err(ParseError::unexpected_token());
    };
    let scale = values::viewport_unit_px(&unit.to_ascii_lowercase())
        .ok_or_else(ParseError::unexpected_token)?;
    if !(0..=1_000_000).contains(n) {
        return Err(ParseError::unexpected_token());
    }
    Ok(dimension == *n as f32 * scale)
}

#[derive(Default)]
struct Rules {
    styles: Vec<Rule>,
    in_media: bool,
}

impl<'i> AtRuleParser<'i> for Rules {
    type Prelude = bool;
    type AtRule = ();
    type Error = String;

    fn parse_prelude(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<bool, ParseError<String>> {
        if self.in_media || !name.eq_ignore_ascii_case("media") {
            return Err(ParseError::unexpected_token());
        }
        input.expect_parenthesis_block()?;
        input.parse_nested_block(viewport_query)
    }

    fn parse_block(
        &mut self,
        matches: bool,
        _: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<String>> {
        let mut group = Rules {
            in_media: true,
            ..Rules::default()
        };
        for parsed in RuleBodyParser::new(input, &mut group) {
            parsed.map_err(|(error, _, _)| error)?;
        }
        if matches {
            self.styles.extend(group.styles);
        }
        Ok(())
    }
}

impl<'i> DeclarationParser<'i> for Rules {
    type Declaration = ();
    type Error = String;
}

impl<'i> RuleBodyItemParser<'i, (), String> for Rules {
    fn parse_declarations(&self) -> bool {
        false
    }
    fn parse_qualified(&self) -> bool {
        true
    }
}

impl<'i> QualifiedRuleParser<'i> for Rules {
    type Prelude = Selectors;
    type QualifiedRule = ();
    type Error = String;

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<Selectors, ParseError<String>> {
        Selectors::parse_sheet(raw(input)).map_err(ParseError::custom)
    }

    fn parse_block(
        &mut self,
        selectors: Selectors,
        _: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<String>> {
        // Finish the block even when declaration collection stops at its first error.
        let source = raw(input);
        self.styles
            .push(Rule(selectors, declarations(&mut Parser::new(source))));
        Ok(())
    }
}

pub fn sheet(source: &str) -> Result<(bool, Vec<Rule>), String> {
    let mut parser = Parser::new(source);
    let mut ahem = false;
    while parser
        .try_parse(|p| match p.next()?.clone() {
            Token::AtKeyword(name) if name.eq_ignore_ascii_case("import") => Ok(()),
            _ => Err(ParseError::<()>::unexpected_token()),
        })
        .is_ok()
    {
        let url = parser
            .expect_url_or_string()
            .map_err(|_| "stylesheet rule @import")?;
        if url.as_ref() != "/fonts/ahem.css" || parser.expect_semicolon().is_err() {
            return Err("stylesheet rule @import".into());
        }
        ahem = true;
    }
    let mut rules = Rules::default();
    for parsed in StyleSheetParser::new(&mut parser, &mut rules) {
        parsed.map_err(|(error, source, _)| match error.kind {
            cssparser::ParseErrorKind::Custom(reason) => reason,
            _ => format!(
                "stylesheet rule {}",
                source.trim().split_whitespace().next().unwrap_or("empty")
            ),
        })?;
    }
    Ok((ahem, rules.styles))
}

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
struct Priority {
    important: bool,
    inline: bool,
    specificity: Specificity,
    order: usize,
}

#[derive(Default)]
pub struct Cascade {
    winners: BTreeMap<String, (Priority, String)>,
    order: usize,
}

impl Cascade {
    pub fn for_element(element: ElementRef<'_>, rules: &[Rule]) -> Result<Self, String> {
        let mut cascade = Self::default();
        for Rule(selectors, declarations) in rules {
            if let Some(specificity) = selectors.specificity(element) {
                cascade.add(
                    declarations.as_ref().map_err(Clone::clone)?,
                    false,
                    specificity,
                );
            }
        }
        if let Some(style) = element.attr("style") {
            let inline = declarations(&mut Parser::new(style))?;
            cascade.add(&inline, true, (0, 0, 0));
        }
        Ok(cascade)
    }

    pub fn for_before(element: ElementRef<'_>, rules: &[Rule]) -> Result<Option<Self>, String> {
        let mut cascade = Self::default();
        let mut matched = false;
        for Rule(selectors, declarations) in rules {
            if let Some(specificity) = selectors.before_specificity(element) {
                matched = true;
                cascade.add(
                    declarations.as_ref().map_err(Clone::clone)?,
                    false,
                    specificity,
                );
            }
        }
        Ok(matched.then_some(cascade))
    }

    pub fn apply_inline_overrides(
        &mut self,
        overrides: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        for (prop, value) in overrides {
            // An empty CSSOM assignment removes the inline declaration. With no
            // original declaration the fresh cascade already has the right value.
            if matches!(prop.as_str(), "grid-template-areas" | "grid-auto-flow")
                && value.is_empty()
                && self.get(prop).is_none()
            {
                continue;
            }
            if prop == "box-sizing" && self.winners.get(prop).is_some_and(|(p, _)| p.important) {
                return Err("script".into());
            }
            let expanded = values::expand(prop, value)?;
            for (name, new) in &expanded {
                // The browser reading stores the winning declaration inline,
                // losing whether an important rule came from a sheet.
                let old = self.winners.get(name);
                if old.is_some_and(|(priority, _)| priority.important) {
                    return Err("script priority".into());
                }
                // Revalidation reuses the initial tree's calculation table.
                if new.contains("calc(") || old.is_some_and(|(_, value)| value.contains("calc(")) {
                    return Err("script dynamic calc".into());
                }
            }
            let decl = RawDeclaration {
                important: false,
                expanded,
            };
            self.add(&[decl], true, (0, 0, 0));
        }
        Ok(())
    }

    fn add(&mut self, declarations: &[RawDeclaration], inline: bool, specificity: Specificity) {
        for declaration in declarations {
            let priority = Priority {
                important: declaration.important,
                inline,
                specificity,
                order: self.order,
            };
            self.order += 1;
            for (name, value) in &declaration.expanded {
                Self::insert(&mut self.winners, name.clone(), value.clone(), priority);
            }
        }
    }

    fn insert(
        winners: &mut BTreeMap<String, (Priority, String)>,
        name: String,
        value: String,
        priority: Priority,
    ) {
        if winners.get(&name).is_none_or(|(old, _)| *old <= priority) {
            winners.insert(name, (priority, value));
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.winners.get(name).map(|(_, s)| s.as_str())
    }

    pub fn physical(self, writing: exact_layout::Writing) -> BTreeMap<String, String> {
        let mut physical = BTreeMap::new();
        for (name, (priority, value)) in self.winners {
            let name = values::physical(&name, writing).unwrap_or(name);
            Self::insert(&mut physical, name, value, priority);
        }
        physical
            .into_iter()
            .map(|(name, (_, value))| (name, value))
            .collect()
    }
}
