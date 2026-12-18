//! A development publication keeps the positions of its editable CSS declarations.
use crate::{census::Census, paint_ranges::Shift, plan::Plan as WebPlan};
use exact_kernel_style::{
    style::theme::{self, Kind},
    Color, StyleId,
};
use exact_plan::{BindingKind, BindingsRow, Code, Opcode, Operand, Plan, StrId, Value};
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Range,
    sync::Arc,
};

mod omission;
pub(crate) use omission::{direct as direct_omitted_color, literal_color};

#[derive(Clone, PartialEq)]
pub(crate) struct Record {
    pub css: String,
    pub parts: Vec<(usize, Range<usize>)>,
}

#[derive(Default)]
pub(crate) struct Preparation {
    pub install_ranges: bool,
    pub current: Option<Arc<Publication>>,
    pub token: bool,
    pub author_color: Option<String>,
    pub shift: Option<Shift>,
    pub draft: Option<(Plan, String, String)>,
    pub delta: Option<Delta>,
    pub records: BTreeMap<usize, Option<Record>>,
    #[cfg(test)]
    pub seed: Seed,
    #[cfg(test)]
    pub fallback: Option<&'static str>,
}

#[cfg(test)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Seed {
    #[default]
    None,
    DropReaderSet,
    SkipNodes,
    AppendColor,
    IgnoreTheme,
}

#[derive(Clone)]
pub(crate) struct Publication {
    plan: Plan,
    environment: String,
    pointer: String,
    records: BTreeMap<usize, Option<Record>>,
    has_omitted_sites: bool,
    retired: bool,
    omitted: omission::Omitted,
    readers: Arc<BTreeMap<usize, BTreeSet<usize>>>,
}

pub(crate) struct Delta {
    pub styles: BTreeMap<usize, String>,
    pub shift: Shift,
    pub dial_sites: Vec<(usize, &'static str)>,
    pub paired_color: bool,
    records: BTreeMap<usize, Record>,
}

pub(crate) enum Update {
    Replace(Option<Arc<Publication>>),
    Paint(Box<Plan>, Delta),
    Retire,
}

impl Update {
    pub fn apply(self, current: &mut Option<Arc<Publication>>) {
        match self {
            Self::Replace(publication) => *current = publication,
            Self::Retire => {
                if let Some(publication) = current {
                    Arc::make_mut(publication).retired = true;
                }
            }
            Self::Paint(plan, delta) => {
                let publication = Arc::make_mut(current.as_mut().expect("checked paint baseline"));
                publication.plan = *plan;
                publication.records.extend(
                    delta
                        .records
                        .into_iter()
                        .map(|(site, record)| (site, Some(record))),
                );
            }
        }
    }
}

impl Preparation {
    pub fn record(&mut self, site: usize, record: Record, omitted_color: bool) {
        if record.parts.is_empty() && !omitted_color && !self.records.contains_key(&site) {
            return;
        }
        self.records
            .entry(site)
            .and_modify(|prior| {
                if prior.as_ref() != Some(&record) {
                    *prior = None;
                }
            })
            .or_insert(Some(record));
    }

    pub fn finish(self, sites: &[Json]) -> Update {
        let Some((plan, environment, pointer)) = self.draft else {
            return Update::Replace(None);
        };
        if let Some(delta) = self.delta {
            return if delta.dial_sites.is_empty() {
                Update::Paint(Box::new(plan), delta)
            } else {
                // Insertion moves binding positions; the next full preparation records them.
                Update::Retire
            };
        }
        let mut readers = BTreeMap::<usize, BTreeSet<usize>>::new();
        for (&site, record) in &self.records {
            if let Some(record) = record {
                for (binding, _) in &record.parts {
                    if eligible(&plan.bindings.get(*binding).expect("retained binding")) {
                        readers.entry(*binding).or_default().insert(site);
                    }
                }
            }
        }
        let mut omitted = omission::Omitted::new();
        for (site, entry) in sites.iter().enumerate() {
            if let Some((dial, token)) = omission::direct(entry) {
                omitted
                    .entry(dial.into())
                    .or_default()
                    .insert(site, token.into());
            }
        }
        Update::Replace(Some(Arc::new(Publication {
            plan,
            environment,
            pointer,
            records: self.records,
            has_omitted_sites: sites
                .iter()
                .any(|site| site["origins"].get("omitted").is_some()),
            readers: Arc::new(readers),
            omitted,
            retired: false,
        })))
    }
}

impl Publication {
    #[cfg(test)]
    pub fn assert_same(&self, other: &Self) {
        assert!(
            self.plan.encode() == other.plan.encode(),
            "accepted encoded plans differ"
        );
        assert!(
            self.records == other.records,
            "accepted declaration positions differ"
        );
        assert_eq!(self.readers, other.readers, "accepted paint reader sets");
        assert_eq!(self.has_omitted_sites, other.has_omitted_sites);
        assert_eq!(self.omitted, other.omitted);
        assert_eq!(self.environment, other.environment);
        assert_eq!(self.pointer, other.pointer);
    }

    pub fn delta(
        &self,
        plan: &WebPlan,
        (environment, pointer): (&str, &str),
        token: bool,
        author_color: Option<&str>,
        shift: Shift,
        #[cfg(test)] seed: Seed,
    ) -> Result<Delta, &'static str> {
        if self.retired {
            return Err("the previous insertion moved paint binding positions");
        }
        if self.environment != environment || self.pointer != pointer {
            return Err("external inputs or pointer sheet changed");
        }
        if let Some(name) = author_color {
            return self.author_color(
                plan,
                name,
                shift,
                #[cfg(test)]
                seed,
            );
        }
        if token && self.has_omitted_sites {
            return Err("omitted style provenance needs full preparation");
        }
        let comparing = crate::edit_timing::start();
        let changed = changed_paint(
            &self.plan,
            plan,
            token,
            #[cfg(test)]
            seed,
        )?;
        if comparing.is_some() {
            crate::edit_timing::finish(
                comparing,
                "compare paint plan",
                serde_json::json!({
                    "bindings":plan.bindings.len(),"changes":changed.len()
                }),
            );
        }
        let lowering = crate::edit_timing::start();
        let mut styles = BTreeMap::new();
        let mut records = BTreeMap::new();
        let mut affected = BTreeSet::new();
        let bindings = changed.keys();
        #[cfg(test)]
        let bindings = bindings.skip(usize::from(seed == Seed::DropReaderSet));
        for binding in bindings {
            affected.extend(
                self.readers
                    .get(binding)
                    .ok_or("no retained reader for a paint binding")?,
            );
        }
        for site in affected {
            let record = self
                .records
                .get(&site)
                .and_then(Option::as_ref)
                .ok_or("no unique retained record for a paint site")?;
            let mut next = record.clone();
            let mut css = String::new();
            let mut end = 0;
            for (binding, range) in &mut next.parts {
                css.push_str(&record.css[end..range.start]);
                let start = css.len();
                if let Some((before, after)) = changed.get(binding) {
                    let row = plan
                        .bindings
                        .get(*binding)
                        .ok_or("paint binding is missing from the candidate")?;
                    let declaration = |plan: &WebPlan, value| {
                        let (declaration, themed) = crate::mode::leaf(
                            plan,
                            &row,
                            value,
                            &[0].into(),
                            &mut Census::default(),
                        )
                        .ok()?;
                        (themed == token && !declaration.root_height).then_some(declaration)
                    };
                    let before = declaration(&WebPlan::new(&self.plan), before)
                        .ok_or("the paint binding differs from its retained declaration")?;
                    if before.text != record.css[range.clone()] {
                        return Err("the paint binding differs from its retained declaration");
                    }
                    let after = declaration(plan, after)
                        .ok_or("the candidate needs a different declaration shape")?;
                    if before.paired != after.paired {
                        return Err("the paint binding changes the document scheme");
                    }
                    css.push_str(&after.text);
                } else {
                    css.push_str(&record.css[range.clone()]);
                }
                end = range.end;
                *range = start..css.len();
            }
            css.push_str(&record.css[end..]);
            if css != record.css {
                styles.insert(site, css.clone());
            }
            next.css = css;
            records.insert(site, next);
        }
        if styles.is_empty() {
            return Err("paint declarations did not change");
        }
        if lowering.is_some() {
            crate::edit_timing::finish(
                lowering,
                "lower paint declarations",
                serde_json::json!({
                    "style_records":records.len()
                }),
            );
        }
        Ok(Delta {
            styles,
            shift,
            records,
            dial_sites: vec![],
            paired_color: false,
        })
    }
}

pub(crate) fn eligible(row: &BindingsRow) -> bool {
    use StyleId::*;
    row.written
        && row.kind == BindingKind::Style
        && matches!(
            StyleId::from_bit(row.id.into()),
            Some(
                Opacity
                    | TextColor
                    | BackgroundColor
                    | AccentColor
                    | BorderColorTop
                    | BorderColorBottom
                    | BorderColorLeft
                    | BorderColorRight
                    | BoxShadow
            )
        )
}

fn value(plan: &Plan, code: Code) -> Option<Value> {
    let mut ops = exact_plan::bytecode::instructions(plan.code(code));
    let value = ops.next()?.ok()?;
    if ops.next()?.ok()?.op != Opcode::Return || ops.next().is_some() {
        return None;
    }
    match value.op {
        Opcode::Number => Some(Value::Number(value.number)),
        Opcode::Str => Some(Value::str(plan.str(StrId(value.args[0] as u32)))),
        _ => None,
    }
}

fn literal(plan: &Plan, row: BindingsRow) -> Option<Value> {
    if !eligible(&row) {
        return None;
    }
    let value = value(plan, row.expr)?;
    match row.id {
        x if x == StyleId::Opacity as u16 => {
            matches!(value, Value::Number(n) if (0.0..=1.0).contains(&n)).then_some(value)
        }
        x if x == StyleId::BoxShadow as u16 => {
            exact_kernel_style::style::BoxShadows::check(value.as_str()?).ok()?;
            Some(value)
        }
        _ => {
            Color::parse(value.as_str()?)?;
            Some(value)
        }
    }
}

/// Compare theme values explicitly before normalizing their pool indices.
/// The token path admits only fixed paint values read as complete literals.
fn paint_tokens<'a>(
    old: &'a Plan,
    new: &Plan,
    current: &mut Plan,
    candidate: &mut Plan,
) -> Option<BTreeMap<&'a str, Kind>> {
    if old.theme.len() != new.theme.len()
        || old.theme_slices.len() != new.theme_slices.len()
        || !old.axes.is_empty()
        || !new.axes.is_empty()
    {
        return None;
    }
    let mut tokens = BTreeMap::new();
    for (i, (a, b)) in old.theme.iter().zip(&new.theme).enumerate() {
        let before = old.str(a.value);
        let after = new.str(b.value);
        if before == after {
            continue;
        }
        let kind = Kind::of(a.kind)?;
        let plain = |text: &str| match kind {
            Kind::Color => Color::parse(text).is_some(),
            Kind::BoxShadow => exact_kernel_style::style::BoxShadows::check(text).is_ok(),
            _ => false,
        };
        if !plain(before)
            || !plain(after)
            || !old.str(a.role).is_empty()
            || !new.str(b.role).is_empty()
        {
            return None;
        }
        let name = old.str(a.name);
        tokens.insert(name, kind);
        current.theme[i].value = a.name;
        candidate.theme[i].value = b.name;
        for slice in a.slices.iter() {
            let at = slice.0 as usize;
            if old.str(old.theme_slices[at].value) != before
                || new.str(new.theme_slices[at].value) != after
            {
                return None;
            }
            current.theme_slices[at].value = a.name;
            candidate.theme_slices[at].value = b.name;
        }
    }
    (!tokens.is_empty()).then_some(tokens)
}

fn token_reader(
    old: &WebPlan,
    row: BindingsRow,
    tokens: &BTreeMap<&str, Kind>,
    #[cfg(test)] seed: Seed,
) -> Option<Option<Value>> {
    if row.kind != BindingKind::Style {
        return Some(None);
    }
    let id = StyleId::from_bit(row.id.into())?;
    if !tokens.values().any(|kind| theme::admits(*kind, id)) {
        return Some(None);
    }
    let value = value(old, row.expr)?;
    let text = value.as_str()?.trim();
    if tokens
        .get(text)
        .is_some_and(|kind| theme::admits(*kind, id))
    {
        return eligible(&row).then_some(Some(value));
    }
    #[cfg(test)]
    if seed == Seed::IgnoreTheme {
        return Some(None);
    }
    // The publication parser also sees colour names inside compound values.
    let (_, names) = crate::mode::read(old, &row, &value, 0).ok()?;
    (!names.iter().any(|name| tokens.contains_key(name.as_ref()))).then_some(None)
}

fn same_code(old: &Plan, before: Code, new: &Plan, after: Code, same_strings: bool) -> bool {
    if u64::from(after.offset) + u64::from(after.len) > new.code_len() as u64 {
        return false;
    }
    let a = old.code_at(before);
    let b = new.code_at(after);
    if same_strings {
        return a == b;
    }
    let a = exact_plan::bytecode::instructions(&a);
    let b = exact_plan::bytecode::instructions(&b);
    a.zip(b).all(|(a, b)| {
        let (Ok(a), Ok(b)) = (a, b) else { return false };
        a.op == b.op
            && a.pc == b.pc
            && a.number.to_bits() == b.number.to_bits()
            && a.op.operands().iter().enumerate().all(|(i, operand)| {
                if matches!(operand, Operand::Str) {
                    old.str(StrId(a.args[i] as u32)) == new.str(StrId(b.args[i] as u32))
                } else {
                    a.args[i] == b.args[i]
                }
            })
    }) && before.len == after.len
}

/// The plan's generated structure already compares table strings by value. A common
/// string universe makes the unused literals immaterial. Code and theme values are
/// compared separately, since the generated structure excludes theme values.
fn same_tables(mut old: Plan, mut next: Plan, same_strings: bool, #[cfg(test)] seed: Seed) -> bool {
    old.replace_code(Vec::new());
    next.replace_code(Vec::new());
    #[cfg(test)]
    if seed == Seed::SkipNodes {
        next.nodes.clone_from(&old.nodes);
    }
    if same_strings {
        return old.encode() == next.encode();
    }
    if !old
        .theme
        .iter()
        .map(|row| old.str(row.value))
        .eq(next.theme.iter().map(|row| next.str(row.value)))
        || !old
            .theme_slices
            .iter()
            .map(|row| old.str(row.value))
            .eq(next.theme_slices.iter().map(|row| next.str(row.value)))
    {
        return false;
    }
    let before: BTreeSet<_> = old.strings.iter().collect();
    let after: BTreeSet<_> = next.strings.iter().collect();
    let added: Vec<_> = after.difference(&before).map(|s| s.to_string()).collect();
    let removed: Vec<_> = before.difference(&after).map(|s| s.to_string()).collect();
    old.strings.extend(added);
    next.strings.extend(removed);
    old.structure() == next.structure()
}

/// Account for references to an interned body independently, including uses outside styles.
fn changed_paint(
    old: &Plan,
    new: &Plan,
    token: bool,
    #[cfg(test)] seed: Seed,
) -> Result<BTreeMap<usize, (Value, Value)>, &'static str> {
    if old.bindings.len() != new.bindings.len() {
        return Err("binding count changed");
    }
    let same_strings = old.strings == new.strings;
    let mut candidate = new.clone();
    let mut current = old.clone();
    let tokens = if token {
        Some(
            paint_tokens(old, new, &mut current, &mut candidate)
                .ok_or("token or theme is outside the fixed paint proof")?,
        )
    } else {
        None
    };
    let old_web = tokens.as_ref().map(|_| WebPlan::new(old));
    let mut changed = BTreeMap::new();
    let mut accounted = HashMap::<Code, usize>::new();
    for (i, (before, after)) in old.bindings.iter().zip(new.bindings.iter()).enumerate() {
        let mut expected = after;
        expected.expr = before.expr;
        if expected != before {
            return Err("binding shape changed");
        }
        if !same_code(old, before.expr, new, after.expr, same_strings) {
            if token {
                return Err("a token edit also changed executable bindings");
            }
            let previous =
                literal(old, before).ok_or("old binding is outside fixed paint literals")?;
            let next = literal(new, after).ok_or("new binding is outside fixed paint literals")?;
            changed.insert(i, (previous, next));
        }
        if let Some((old_web, tokens)) = old_web.as_ref().zip(tokens.as_ref()) {
            if let Some(value) = token_reader(
                old_web,
                before,
                tokens,
                #[cfg(test)]
                seed,
            )
            .ok_or("a token has a computed, nested or unsupported reader")?
            {
                changed.insert(i, (value.clone(), value));
            }
        }
        candidate.bindings.to_mut()[i].expr = before.expr;
        *accounted.entry(before.expr).or_default() += 1;
    }
    if changed.is_empty() {
        return Err("no editable paint binding changed");
    }
    if !same_tables(
        current,
        candidate,
        same_strings,
        #[cfg(test)]
        seed,
    ) {
        return Err("plan tables changed beyond fixed paint");
    }
    for look in &old.looks {
        if look
            .bindings
            .iter()
            .any(|id| changed.contains_key(&(id.0 as usize)))
        {
            return Err("interactive look reads a paint binding");
        }
    }
    let mut unaffected = true;
    old.each_code(&mut |code| {
        if let Some(remaining) = accounted.get_mut(&code).filter(|n| **n > 0) {
            *remaining -= 1;
        } else {
            unaffected &= same_code(old, code, new, code, same_strings);
        }
    });
    unaffected
        .then_some(changed)
        .ok_or("other executable code changed")
}

#[cfg(test)]
#[path = "../tests/paint_edits/proof_plans.rs"]
mod tests;
