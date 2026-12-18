//! Row mounts reuse the plan's parsed constants. The table only contains wire values
//! that the scalar parser cannot represent on its own.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{translate, Links, PlanRef};
use alloc::collections::{BTreeMap, BTreeSet};
use exact_core::scene_delta::Field;
use exact_core::style_ir::{literal::Literal, StylePropId, StyleValue};
use exact_plan::{BindingKind, BindingsRow, Plan};

/// A plan without retained style operands carries only the absent pointer.
pub(crate) struct Mounted {
    pub(crate) plan: PlanRef,
    pub(crate) paint: Option<crate::paint::PaintRows>,
    pub(crate) values: Option<Box<dyn exact_core::style_ir::literal::Baked>>,
    pub(crate) dynamic: Option<(
        crate::StyleLink,
        BTreeMap<(u32, StylePropId, bool), BindingsRow>,
    )>,
}
pub(crate) trait Operands {
    fn paint(&self) -> Option<&crate::paint::PaintRows>;
    fn values(&self) -> Option<&dyn exact_core::style_ir::literal::Baked>;
}
impl Operands for Mounted {
    fn paint(&self) -> Option<&crate::paint::PaintRows> {
        self.paint.as_ref()
    }
    fn values(&self) -> Option<&dyn exact_core::style_ir::literal::Baked> {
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
    ) -> Option<crate::Declaration> {
        let (parse, bindings) = self.dynamic.as_ref()?;
        let binding = bindings.get(&(node?, prop, written))?;
        let val = match value {
            Literal::Number(n) => exact_plan::Value::Number(n),
            Literal::Str(s) => exact_plan::Value::str(s),
            Literal::Bool(b) => exact_plan::Value::Bool(b),
        };
        parse(&self.plan, binding, &val)
    }
}
impl exact_core::style_ir::literal::Baked for Mounted {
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
            crate::Declaration::Set(value) => Some(value),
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
                Some(crate::Declaration::Clear)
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
    let values = if stateful {
        unit.baked.and_then(|prepare| prepare(p, links))
    } else {
        None
    };
    let dynamic = if stateful {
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
                    && crate::code::Scan::scalar(p.code(b.expr)).is_none()
                    && (links.product.is_none() || unit.prepare(p, &b, false).is_some())
                {
                    map.insert(slot, b);
                } else {
                    map.remove(&slot);
                }
            }
        }
        (!map.is_empty()).then_some((unit.parse, map))
    } else {
        None
    };
    (paint.is_some() || values.is_some() || dynamic.is_some()).then(|| {
        Box::new(Mounted {
            plan: p.clone(),
            paint,
            values,
            dynamic,
        }) as _
    })
}

pub type Prepare = fn(&Plan, Links) -> Option<Box<dyn exact_core::style_ir::literal::Baked>>;

#[derive(Default)]
struct Values {
    numbers: BTreeMap<(StylePropId, bool, u64), StyleValue>,
    strings: BTreeMap<(StylePropId, bool), BTreeMap<String, StyleValue>>,
    clears: BTreeMap<(StylePropId, bool), BTreeSet<String>>,
}
impl exact_core::style_ir::literal::Baked for Values {
    fn get(
        &self,
        _: Option<u32>,
        prop: StylePropId,
        written: bool,
        value: Literal<'_>,
    ) -> Option<StyleValue> {
        match value {
            Literal::Number(n) => self.numbers.get(&(prop, written, n.to_bits())),
            Literal::Str(s) => self.strings.get(&(prop, written))?.get(s),
            _ => None,
        }
        .copied()
    }

    fn clears(&self, _: Option<u32>, prop: StylePropId, written: bool, value: Literal<'_>) -> bool {
        match value {
            Literal::Str(s) => self
                .clears
                .get(&(prop, written))
                .is_some_and(|set| set.contains(s)),
            _ => false,
        }
    }

    fn paint(&self, _: u32, _: u16, _: Literal<'_>) -> Option<u32> {
        None
    }
}

/// The named styles' link a product's style unit holds.
type Names = Option<exact_core::style_ir::named::NamedStyles>;

pub(crate) fn scalar(p: StylePropId, v: &exact_plan::Value, names: Names) -> Option<StyleValue> {
    let literal = match v {
        exact_plan::Value::Number(n) => Literal::Number(*n),
        v => Literal::Str(v.as_str()?),
    };
    exact_core::style_ir::literal::value_in(p, literal, names)
}

fn table_clear(v: &exact_plan::Value) -> Option<&str> {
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
pub fn needs_table(
    p: StylePropId,
    v: &exact_plan::Value,
    declaration: &crate::Declaration,
) -> bool {
    let names = Some(exact_core::style_ir::named::NAMED_STYLES);
    match declaration {
        crate::Declaration::Clear => table_clear(v).is_some(),
        _ => selected_in(p, v, declaration, names).is_some(),
    }
}

/// The table entry a mounted row needs in addition to the scalar parser of a product
/// whose style unit holds `names`.
fn selected_in(
    p: StylePropId,
    v: &exact_plan::Value,
    declaration: &crate::Declaration,
    names: Names,
) -> Option<StyleValue> {
    if scalar(p, v, names).is_some() {
        return None;
    }
    match declaration {
        crate::Declaration::Set(value) => Some(*value),
        _ => None,
    }
}

pub(crate) fn region_value(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    prop: StylePropId,
    v: &exact_plan::Value,
    unit: Option<&crate::StyleUnit>,
) -> Option<()> {
    let names = unit.and_then(|unit| unit.named);
    if scalar(prop, v, names).is_some() {
        return Some(());
    }
    let unit = unit?;
    match (unit.parse)(p, b, v)? {
        crate::Declaration::Clear if table_clear(v).is_none() => Some(()),
        crate::Declaration::Clear | crate::Declaration::Set(_) => unit.baked.map(drop),
        _ => None,
    }
}

impl Values {
    fn insert_clear(&mut self, prop: StylePropId, written: bool, s: &str) {
        self.clears
            .entry((prop, written))
            .or_default()
            .insert(s.to_owned());
    }
    fn insert(
        &mut self,
        prop: StylePropId,
        written: bool,
        v: exact_plan::Value,
        typed: StyleValue,
    ) -> Option<()> {
        match v {
            exact_plan::Value::Number(n) => {
                self.numbers.insert((prop, written, n.to_bits()), typed);
            }
            s => {
                self.strings
                    .entry((prop, written))
                    .or_default()
                    .insert(s.as_str()?.into(), typed);
            }
        }
        Some(())
    }
}

pub fn prepare(p: &Plan, links: Links) -> Option<Box<dyn exact_core::style_ir::literal::Baked>> {
    prepare_with::<0>(p, links)
}

/// [`prepare`] for a product whose plan has a guard that makes a call of the admission
/// table's `guards` block ([`crate::guard_calls`]).
pub fn prepare_guarded(
    p: &Plan,
    links: Links,
) -> Option<Box<dyn exact_core::style_ir::literal::Baked>> {
    prepare_with::<{ crate::GUARD_CALLS }>(p, links)
}

/// Prepare mounted values with the same guard and display proofs as the binder.
pub fn prepare_with<const SELECT: u32>(
    p: &Plan,
    links: Links,
) -> Option<Box<dyn exact_core::style_ir::literal::Baked>> {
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
            let declaration = translate::linked_declaration(p, &b, links);
            if let Some(crate::Declaration::Set(typed)) = declaration {
                let raw = crate::literal_value(p, &b)?;
                if let Some(theme) = links.theme {
                    let themed = (theme.themed)(p, Field::Style(prop, b.written), raw.clone());
                    if themed != raw {
                        table.insert(prop, b.written, themed, typed)?;
                    }
                }
                table.insert(prop, b.written, raw, typed)?;
            } else if matches!(declaration, Some(crate::Declaration::Clear)) {
                if let Some(raw) = crate::literal_value(p, &b) {
                    if scalar_clear(p, raw.as_str()) {
                        continue;
                    }
                    if let Some(s) = raw.as_str() {
                        table.insert_clear(prop, b.written, s);
                    }
                    if let Some(theme) = links.theme {
                        let themed = (theme.themed)(p, Field::Style(prop, b.written), raw);
                        if let Some(s) = themed.as_str() {
                            table.insert_clear(prop, b.written, s);
                        }
                    }
                }
            } else if forest && crate::code::Scan::scalar(p.code(b.expr)).is_none() {
                let unit = links.styles?;
                // A closed set of scalar numbers needs no mounted declarations.
                if crate::code::guarded_values::<SELECT>(p, &b, |v| match v {
                    exact_plan::Value::Number(_) => scalar(prop, &v, unit.named).map(drop),
                    _ => None,
                })
                .is_some()
                {
                    continue;
                }
                if let Some(forms) = crate::guarded_forms::<SELECT>(p, &b, unit.parse) {
                    for (v, d) in forms {
                        if matches!(d, crate::Declaration::Clear) {
                            if let Some(s) = table_clear(&v) {
                                table.insert_clear(prop, b.written, s);
                            }
                        } else if let Some(typed) = selected_in(prop, &v, &d, unit.named) {
                            table.insert(prop, b.written, v, typed)?;
                        }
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
