use super::sites::selected_layout_kind;
use super::support::{Field, Lower};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::vocab::StyleId as S;
use core::any::Any;
use exact_core::keyed::{instances::Instances, schedule::Interval, tree::Node};
use exact_core::{CoreFault, SlotId, Turn};
use exact_core_regions::template::{component_scopes, Template};
use exact_plan::{NodesId, Plan, Value};

pub(crate) type RegionTemplate = fn(
    &Plan,
    Option<&'static crate::StyleUnit>,
    Option<&'static crate::ColumnLink>,
) -> Result<Template, &'static str>;

/// The admission and mount operations are selected together for regional descriptions.
pub struct DescriptionMargins {
    pub(crate) accepts: fn(&Plan, &exact_plan::NodesRow, &str) -> bool,
    pub(crate) mount: fn(&Plan, &mut Turn<'_>, SlotId, Option<&Value>) -> Result<(), CoreFault>,
}

/// The renderer shares these operations so each region needs only one pointer to them.
pub struct RegionTree {
    pub attach: fn(&mut Turn<'_>, SlotId) -> Result<(), CoreFault>,
    pub reconcile: fn(
        &mut Turn<'_>,
        SlotId,
        Vec<Node<Value>>,
        &Instances<Value>,
        &mut Instances<Value>,
        Option<&exact_core::keyed::tree::Siblings<Value>>,
        &crate::Repeated<'_>,
    ) -> Result<(), CoreFault>,
}

/// Keyed renderer operations selected by products with regions.
#[derive(Clone, Copy)]
pub struct RegionLinks {
    /// An authored test has no presenter to place the list or retain its initial rows.
    #[cfg(not(exact_core_product))]
    pub hostless_lists: bool,
    pub shape: crate::RegionShape,
    /// The child interval the plan's outer regions share, which places the marker.
    pub interval: fn(&Plan) -> Option<Interval<NodesId>>,
    pub lower: fn(
        &Plan,
        crate::BodyLink,
        Option<&'static crate::StyleUnit>,
        Option<&'static crate::ColumnLink>,
        Option<RegionTemplate>,
    ) -> Result<Box<dyn Any>, String>,
    pub tree: &'static RegionTree,
    pub render: crate::RegionRender,
    /// Implied margins for fixed description tags mounted by this region renderer.
    pub descriptions: Option<&'static DescriptionMargins>,
    /// A plan whose regions are all conditional links no kept rows.
    pub kept: Option<crate::KeptLinks>,
}

/// The keyed forest also mounts static siblings between outer regions and their descendants.
pub(crate) fn in_forest(
    p: &Plan,
    span: Option<Interval<NodesId>>,
    mut node: exact_plan::NodesRow,
) -> bool {
    let Some(span) = span else {
        return node.arm.is_some();
    };
    loop {
        if node.arm.is_some() || span.contains(node.parent, node.order) {
            return true;
        }
        let Some(parent) = node.parent else {
            return false;
        };
        node = p.node(parent);
    }
}

type CheckedBindings = alloc::collections::BTreeMap<(u8, u16, bool, u32, u32), Option<Field>>;

fn unread<const ROWS: u32>(b: &exact_plan::BindingsRow) -> bool {
    ROWS & crate::UNREAD_ROWS != 0
        && b.kind == exact_plan::BindingKind::Style
        && super::support::unread_style::<ROWS>(b.id)
}

#[inline(always)]
fn classify_binding<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    unit: Option<&crate::StyleUnit>,
    columns: Option<&'static crate::ColumnLink>,
    checked: &core::cell::RefCell<CheckedBindings>,
) -> Result<Option<Field>, &'static str> {
    if const { ROWS & crate::HIDDEN_TEXT != 0 } && crate::visibility::declaration(b) {
        return Ok(None);
    }
    let scalar = crate::code::Scan::scalar(&p.code_at(b.expr)).is_some();
    if unread::<ROWS>(b) {
        return scalar
            .then_some(None)
            .ok_or("regions.style-binding.computed");
    }
    let key = (!scalar).then_some((b.kind as u8, b.id, b.written, b.expr.offset, b.expr.len));
    if let Some(field) = key.and_then(|k| checked.borrow().get(&k).copied()) {
        return Ok(field);
    }
    let result = (|| match crate::rule_of(b, columns) {
        Some(Lower::Metadata) => Ok(None),
        Some(Lower::ControlType) => {
            Ok(columns.and_then(|_| crate::theme::dynamic_control_field(p, b)))
        }
        Some(rule @ (Lower::PlaceholderColour | Lower::Paint(_))) => {
            if scalar {
                return Ok(None);
            }
            unit.and_then(|unit| unit.prepare(p, b, true))
                .map(|_| rule.field(b.written))
                .ok_or("regions.style-binding.computed")
        }
        Some(rule) => {
            let Some(mut f) = rule.field(b.written) else {
                return if ROWS & crate::CONTROLS != 0 {
                    Ok(None)
                } else {
                    Err("regions.arm-bindings")
                };
            };
            if let Field::Style(property, _) = f {
                if !scalar {
                    let closed = super::code::guarded_values::<ROWS>(p, b, |v| {
                        crate::baked::region_value(p, b, property, &v, unit)
                    });
                    if closed.is_none()
                        && (super::code::guarded_values::<ROWS>(p, b, |_| Some(())).is_some()
                            // Regional line heights read live values through the mounted table.
                            || (property == exact_core::style_ir::StylePropId::LINE_HEIGHT
                                && unit.and_then(|u| u.baked).is_none())
                            || unit.and_then(|u| u.prepare(p, b, false)).is_none())
                    {
                        return Err("regions.style-binding.computed");
                    }
                    f = Field::border(b.id, property, b.written).unwrap_or(f);
                }
            }
            Ok(Some(f))
        }
        None if (p.surface == "terminal" || crate::IMAGE_NODES || ROWS & crate::IMAGES != 0)
            && b.kind == exact_plan::BindingKind::Prop
            && b.id == crate::vocab::PropId::ImageSource as u16 =>
        {
            Ok(Some(Field::String(
                exact_core::scene_delta::StringProperty::ImageSource,
            )))
        }
        None if ROWS & crate::IMAGES != 0
            && b.kind == exact_plan::BindingKind::Style
            && matches!(
                crate::vocab::StyleId::from_bit(u32::from(b.id)),
                Some(S::Mode | S::Widows | S::Orphans)
            ) =>
        {
            Ok(None)
        }
        None if LISTS && crate::lists::owned_option(b) => Ok(None),
        None if const { ROWS & crate::CONTROLS != 0 }
            && !crate::visibility::declaration(b)
            && !crate::style_selection::outline_binding(b) =>
        {
            Ok(None)
        }
        None => Err("regions.arm-bindings"),
    })()?;
    if let Some(k) = key {
        checked.borrow_mut().insert(k, result);
    }
    Ok(result)
}

/// The template of a plan's regions. `ROWS` selects the bindings, layout kinds
/// and component calls an arm can declare.
pub(crate) fn shape<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    unit: Option<&'static crate::StyleUnit>,
    columns: Option<&'static crate::ColumnLink>,
) -> Result<Template, &'static str> {
    let checked = core::cell::RefCell::new(CheckedBindings::new());
    Template::declared(
        p,
        if const { ROWS & crate::COMPONENTS != 0 } {
            component_scopes(p)
        } else {
            Vec::new()
        },
        if const { ROWS & crate::UNREAD_ROWS != 0 } {
            Some(unread::<ROWS>)
        } else {
            None
        },
        move |p, n| selected_layout_kind::<LISTS, ROWS>(p, n),
        move |p, b| classify_binding::<LISTS, ROWS>(p, b, unit, columns, &checked),
    )
}

pub(super) fn check<const LISTS: bool, const ROWS: u32>(
    p: &Plan,
    styles: Option<&crate::StyleUnit>,
    columns: Option<&'static crate::ColumnLink>,
) -> Result<(), &'static str> {
    let checked = core::cell::RefCell::new(CheckedBindings::new());
    Template::check(
        p,
        if const { ROWS & crate::COMPONENTS != 0 } {
            component_scopes(p)
        } else {
            Vec::new()
        },
        |n| selected_layout_kind::<LISTS, ROWS>(p, n),
        |b| classify_binding::<LISTS, ROWS>(p, b, styles, columns, &checked),
    )
}

pub(super) fn lower<const ROWS: u32>(
    p: &Plan,
    body: crate::BodyLink,
    styles: Option<&'static crate::StyleUnit>,
    columns: Option<&'static crate::ColumnLink>,
    template: Option<RegionTemplate>,
) -> Result<Box<dyn Any>, String> {
    let template = template.unwrap_or(shape::<false, ROWS>)(p, styles, columns)?;
    Ok(Box::new(template.lower_forest(p, body)?))
}

impl crate::RegionLinks {
    pub(crate) fn hostless_lists(&self) -> bool {
        #[cfg(not(exact_core_product))]
        return self.hostless_lists;
        #[cfg(exact_core_product)]
        false
    }

    /// Install the implied margins of fixed description tags on each region mount.
    pub const fn with_descriptions(mut self) -> Self {
        self.descriptions = Some(&DescriptionMargins {
            accepts: crate::tags::conditional_scope,
            mount: crate::tags::mount,
        });
        self
    }

    /// Select the same regional features for admission and lowering.
    /// [`crate::tab_regions_with`] wraps the lowering to place panels.
    pub(crate) const fn with_rows<const ROWS: u32>(self) -> Self {
        Self {
            shape: check::<false, ROWS>,
            lower: lower::<ROWS>,
            ..self
        }
    }
}

impl crate::Links {
    pub(super) fn selects_list_shape<const SELECT: u32>(&self, p: &Plan) -> bool {
        SELECT & self.property_mask & crate::LISTS != 0
            && p.nodes
                .iter()
                .any(|n| n.node_type == crate::vocab::NodeType::List as u8)
    }

    pub(super) fn region_shape<const SELECT: u32>(&self, p: &Plan) -> Option<crate::RegionShape> {
        let region = self.regions.as_ref()?;
        Some(if self.selects_list_shape::<SELECT>(p) {
            check::<true, SELECT>
        } else if SELECT & self.property_mask & crate::IMAGES != 0 {
            check::<false, SELECT>
        } else {
            region.shape
        })
    }
}
