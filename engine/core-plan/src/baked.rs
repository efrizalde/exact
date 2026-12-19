//! Row mounts reuse the plan's parsed constants. The table only contains wire values
//! that the scalar parser cannot represent on its own.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{translate, Declaration, Links, PlanRef};
use alloc::collections::{BTreeMap, BTreeSet};
use exact_core::style_ir::{
    literal::{Baked, Literal},
    StylePropId, StyleValue,
};
use exact_plan::{BindingKind, BindingsRow, Plan, Value};

impl Links {
    pub(crate) fn sheet_headers(self, p: &Plan) -> Option<Box<crate::tags::SheetHeaders>> {
        if !self.admission_host().uikit_viewport(self.style_column) {
            return None;
        }
        (self.native?.sheet_headers?)(p)
    }
}

/// A plan without retained style operands carries only the absent pointer.
pub(crate) struct Mounted {
    pub(crate) plan: PlanRef,
    pub(crate) paint: Option<crate::paint::PaintRows>,
    sheet_headers: Option<Box<crate::tags::SheetHeaders>>,
    pub(crate) values: Option<Box<dyn Baked>>,
    pub(crate) dynamic: Option<(
        &'static crate::StyleUnit,
        BTreeMap<(u32, StylePropId, bool), BindingsRow>,
    )>,
}
pub(crate) trait Operands {
    fn sheet_headers(&self) -> Option<&crate::tags::SheetHeaders>;
    fn paint(&self) -> Option<&crate::paint::PaintRows>;
    fn values(&self) -> Option<&dyn Baked>;
}
pub(crate) fn sheet_headers<const SELECT: u32>(
    styles: Option<&dyn Operands>,
) -> Option<&crate::tags::SheetHeaders> {
    if SELECT & crate::MOUNTED_STYLE == 0 {
        return None;
    }
    styles.and_then(|s| s.sheet_headers())
}

impl Operands for Mounted {
    fn sheet_headers(&self) -> Option<&crate::tags::SheetHeaders> {
        self.sheet_headers.as_deref()
    }
    fn paint(&self) -> Option<&crate::paint::PaintRows> {
        self.paint.as_ref()
    }
    fn values(&self) -> Option<&dyn Baked> {
        (self.values.is_some()
            || self.dynamic.is_some()
            || self.paint.as_ref().is_some_and(|p| p.has_regional()))
        .then_some(self)
    }
}
impl Mounted {
    fn dynamic_decl(
        &self,
        node: Option<u32>,
        prop: StylePropId,
        written: bool,
        value: Literal<'_>,
    ) -> Option<Declaration> {
        let (unit, bindings) = self.dynamic.as_ref()?;
        let binding = bindings.get(&(node?, prop, written))?;
        let val = match value {
            Literal::Number(n) => Value::Number(n),
            Literal::Str(s) => Value::str(s),
            Literal::Bool(b) => Value::Bool(b),
        };
        (unit.parse)(&self.plan, binding, &val).or_else(|| {
            (prop == StylePropId::LINE_HEIGHT).then_some(())?;
            match (unit.line_height?.open?)(&self.plan, binding, &val)? {
                Declaration::Set(v) if unit.missing_environment(prop, v).is_some() => None,
                d => Some(d),
            }
        })
    }
}
impl Baked for Mounted {
    fn get(
        &self,
        node: Option<u32>,
        prop: StylePropId,
        written: bool,
        value: Literal<'_>,
    ) -> Option<StyleValue> {
        if let Some(typed) = self
            .values
            .as_ref()
            .and_then(|b| b.get(node, prop, written, value))
        {
            return Some(typed);
        }
        match self.dynamic_decl(node, prop, written, value)? {
            Declaration::Set(value) => Some(value),
            _ => None,
        }
    }
    fn clears(
        &self,
        node: Option<u32>,
        prop: StylePropId,
        written: bool,
        value: Literal<'_>,
    ) -> bool {
        self.values
            .as_ref()
            .is_some_and(|b| b.clears(node, prop, written, value))
            || matches!(
                self.dynamic_decl(node, prop, written, value),
                Some(Declaration::Clear)
            )
    }
    fn paint(&self, declaration: u32, ordinal: u16, value: Literal<'_>) -> Option<u32> {
        self.paint
            .as_ref()?
            .regional_choice(&self.plan, declaration, ordinal, value)
    }
}
#[inline(never)]
pub(crate) fn mount_operands(
    p: &PlanRef,
    links: Links,
    stateful: bool,
) -> Option<Box<dyn Operands>> {
    let unit = links.styles?;
    let paint = unit
        .paint
        .and_then(|paint| (paint.prepare)(p, unit.parse, unit.metric, links.style_column));
    let (mut values, mut dynamic) = (None, None);
    if stateful {
        values = unit.baked.and_then(|prepare| prepare(p, links));
        let mut map = BTreeMap::new();
        let span = links.regions.and_then(|r| (r.interval)(p));
        for (index, node) in p.nodes.iter().enumerate() {
            if !crate::regions::in_forest(p, span, node) {
                continue;
            }
            for b in node
                .bindings
                .iter()
                .map(|id| p.binding(id))
                .filter(|b| b.kind == BindingKind::Style)
            {
                let Some(prop) = crate::rule_of(&b, None).and_then(|r| r.style()) else {
                    continue;
                };
                // The last binding wins. A literal removes the earlier dynamic entry.
                let slot = (index as u32, prop, b.written);
                if crate::computed::open_style_supported(prop)
                    && crate::code::Scan::scalar(&p.code_at(b.expr)).is_none()
                    && (links.product.is_none() || unit.prepare(p, &b, false).is_some())
                {
                    map.insert(slot, b);
                } else {
                    map.remove(&slot);
                }
            }
        }
        dynamic = (!map.is_empty()).then_some((unit, map));
    }
    let sheet_headers = links.sheet_headers(p);
    (paint.is_some() || values.is_some() || dynamic.is_some() || sheet_headers.is_some()).then(
        || {
            Box::new(Mounted {
                plan: p.clone(),
                sheet_headers,
                paint,
                values,
                dynamic,
            }) as _
        },
    )
}

pub type Prepare = fn(&Plan, Links) -> Option<Box<dyn Baked>>;

#[derive(Default)]
struct Values {
    numbers: BTreeMap<(StylePropId, bool, u64), StyleValue>,
    strings: BTreeMap<(StylePropId, bool), BTreeMap<String, StyleValue>>,
    clears: BTreeMap<(StylePropId, bool), BTreeSet<String>>,
}
// Metric declarations and the generated line-height guard share the same key.
fn word(p: StylePropId, s: &str) -> &str {
    match p {
        StylePropId::LINE_HEIGHT => s.trim_ascii(),
        _ => s,
    }
}
impl Baked for Values {
    fn get(
        &self,
        _: Option<u32>,
        p: StylePropId,
        written: bool,
        value: Literal<'_>,
    ) -> Option<StyleValue> {
        match value {
            Literal::Number(n) => self.numbers.get(&(p, written, n.to_bits())),
            Literal::Str(s) => self.strings.get(&(p, written))?.get(word(p, s)),
            _ => None,
        }
        .copied()
    }

    fn clears(&self, _: Option<u32>, prop: StylePropId, written: bool, value: Literal<'_>) -> bool {
        match value {
            Literal::Str(s) => self
                .clears
                .get(&(prop, written))
                .is_some_and(|set| set.contains(word(prop, s))),
            _ => false,
        }
    }

    fn paint(&self, _: u32, _: u16, _: Literal<'_>) -> Option<u32> {
        None
    }
}

/// The named styles' link a product's style unit holds.
type Names = Option<exact_core::style_ir::named::NamedStyles>;

pub(crate) fn scalar(p: StylePropId, v: &Value, names: Names) -> Option<StyleValue> {
    let literal = match v {
        Value::Number(n) => Literal::Number(*n),
        v => Literal::Str(v.as_str()?),
    };
    exact_core::style_ir::literal::value_in(p, literal, names)
}

fn table_clear(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !exact_core::style_ir::literal::clears(s))
}

/// A theme can replace even a clear keyword before the row sees it.
#[inline]
pub fn scalar_clear(p: &Plan, word: Option<&str>) -> bool {
    let Some(s) = word else { return false };
    exact_core::style_ir::literal::clears(s) && crate::theme::any_token(p, s).is_none()
}

/// Only the keyed forest publishes raw computed values. Static boxes select their
/// prepared declarations directly, even beside a condition.
pub fn mounts_any(p: &Plan, bindings: &BTreeSet<exact_plan::BindingsId>) -> bool {
    if bindings.is_empty() {
        return false;
    }
    let span = exact_core_regions::template::interval(p);
    p.nodes.iter().any(|node| {
        node.bindings.iter().any(|id| bindings.contains(&id))
            && crate::regions::in_forest(p, span, node)
    })
}

/// Whether a generated product needs a mounted table for this regional alternative.
pub fn needs_table(p: StylePropId, v: &Value, declaration: &Declaration) -> bool {
    let names = Some(exact_core::style_ir::named::NAMED_STYLES);
    match declaration {
        Declaration::Clear => table_clear(v).is_some(),
        _ => selected_in(p, v, declaration, names).is_some(),
    }
}

/// The table entry a mounted row needs in addition to the scalar parser of a product
/// whose style unit holds `names`.
fn selected_in(
    p: StylePropId,
    v: &Value,
    declaration: &Declaration,
    names: Names,
) -> Option<StyleValue> {
    match declaration {
        Declaration::Set(value) if scalar(p, v, names).is_none() => Some(*value),
        _ => None,
    }
}

pub(crate) fn region_value(
    p: &Plan,
    b: &BindingsRow,
    prop: StylePropId,
    v: &Value,
    unit: Option<&crate::StyleUnit>,
) -> Option<()> {
    let names = unit.and_then(|unit| unit.named);
    if scalar(prop, v, names).is_some() {
        return Some(());
    }
    let unit = unit?;
    match (unit.parse)(p, b, v)? {
        Declaration::Set(value) if unit.missing_environment(prop, value).is_some() => None,
        Declaration::Clear if table_clear(v).is_none() => Some(()),
        Declaration::Clear | Declaration::Set(_) => unit.baked.map(drop),
        _ => None,
    }
}

impl Values {
    fn store(
        &mut self,
        key: (StylePropId, bool),
        value: &Value,
        typed: Option<StyleValue>,
    ) -> Option<()> {
        if let (Some(v), Value::Number(n)) = (typed, value) {
            self.numbers.insert((key.0, key.1, n.to_bits()), v);
        } else if let Some(s) = value.as_str() {
            let text = word(key.0, s).into();
            if let Some(v) = typed {
                self.strings.entry(key).or_default().insert(text, v);
            } else {
                self.clears.entry(key).or_default().insert(text);
            }
        } else if typed.is_some() {
            return None;
        }
        Some(())
    }
}

pub fn prepare(p: &Plan, links: Links) -> Option<Box<dyn Baked>> {
    prepare_with::<0>(p, links)
}

/// [`prepare`] for a product whose plan has a guard that makes a call of the admission
/// table's `guards` block ([`crate::guard_calls`]).
pub fn prepare_guarded(p: &Plan, links: Links) -> Option<Box<dyn Baked>> {
    prepare_with::<{ crate::GUARD_CALLS }>(p, links)
}

/// Prepare mounted values with the same guard and display proofs as the binder.
pub fn prepare_with<const SELECT: u32>(p: &Plan, links: Links) -> Option<Box<dyn Baked>> {
    let mut table = Values::default();
    let (slots, slot_of) = p.bindings.fact_slots();
    let mut seen = alloc::vec![0u8; slots];
    let span = links.regions.and_then(|r| (r.interval)(p));
    for node in p.nodes.iter() {
        let forest = crate::regions::in_forest(p, span, node);
        let mask = 1u8 | (u8::from(forest) << 1);
        for id in node.bindings.iter() {
            let entry = &mut seen[slot_of(id)];
            if *entry & mask == mask {
                continue;
            }
            *entry |= mask;
            let b = p.binding(id);
            if b.kind != BindingKind::Style {
                continue;
            }
            let Some(prop) = crate::rule_of(&b, None).and_then(|r| r.style()) else {
                continue;
            };
            if let Some(decl) = translate::linked_declaration(p, &b, links) {
                let raw = crate::literal_value(p, &b)?;
                let typed = match decl {
                    Declaration::Set(v) => Some(v),
                    Declaration::Clear if !scalar_clear(p, raw.as_str()) => None,
                    _ => continue,
                };
                let mut store = |v: &Value| table.store((prop, b.written), v, typed);
                if let Some(theme) = links.theme {
                    let field = exact_core::scene_delta::Field::Style(prop, b.written);
                    let themed = (theme.themed)(p, field, raw.clone());
                    if themed != raw {
                        store(&themed)?;
                    }
                }
                store(&raw)?;
            } else if forest && crate::code::Scan::scalar(&p.code_at(b.expr)).is_none() {
                let unit = links.styles?;
                // A closed set of scalar numbers needs no mounted declarations.
                if crate::code::guarded_values::<SELECT>(p, &b, |v| match v {
                    Value::Number(_) => scalar(prop, &v, unit.named).map(drop),
                    _ => None,
                })
                .is_some()
                {
                    continue;
                }
                if let Some(forms) = crate::guarded_forms::<SELECT>(p, &b, unit.parse) {
                    for (v, d) in forms {
                        let value = match d {
                            Declaration::Clear if table_clear(&v).is_some() => None,
                            _ => match selected_in(prop, &v, &d, unit.named) {
                                Some(t) => Some(t),
                                None => continue,
                            },
                        };
                        table.store((prop, b.written), &v, value)?;
                    }
                } else if (links.product.is_some() && unit.prepare(p, &b, false).is_none())
                    || !crate::computed::open_style_supported(prop)
                    || crate::code::guarded_values::<SELECT>(p, &b, |_| Some(())).is_some()
                {
                    return None;
                }
            }
        }
    }
    (!table.numbers.is_empty() || !table.strings.is_empty() || !table.clears.is_empty())
        .then(|| Box::new(table) as _)
}
