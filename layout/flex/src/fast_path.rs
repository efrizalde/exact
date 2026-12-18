//! Admission for the single-pass stack (LLP 1186 §6a).
use crate::distribution::{factor, PhaseShares, Target};
use crate::geometry::*;
use crate::item::Item;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// The node owning the computed declaration and its physical CSS property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FastPathExitReason {
    pub node: NodeKey,
    pub property: &'static str,
}

pub(crate) fn in_flow(s: &BoxStyle) -> bool {
    !matches!(s.position, Position::Absolute | Position::Fixed)
}

const SIZE: [&str; 2] = ["width", "height"];
const MIN: [&str; 2] = ["min-width", "min-height"];
const MAX: [&str; 2] = ["max-width", "max-height"];
const GAP: [&str; 2] = ["column-gap", "row-gap"];
const MARGIN: [&str; 4] = ["margin-top", "margin-right", "margin-bottom", "margin-left"];
const PADDING: [&str; 4] = [
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
];

#[inline]
fn indefinite(v: LengthValue, basis: Option<U>, calc: &CalcTable) -> bool {
    basis.is_none() && !v.is_non_basis() && v.reads_basis(calc)
}

#[inline]
fn percentages(
    s: &BoxStyle,
    basis: [Option<U>; 2],
    inline: Option<U>,
    calc: &CalcTable,
) -> Option<&'static str> {
    let maybe_basis = (basis[0].is_none()
        && !(s.size[0].is_non_basis()
            && s.min_size[0].is_non_basis()
            && s.max_size[0].is_non_basis()))
        || (basis[1].is_none()
            && !(s.size[1].is_non_basis()
                && s.min_size[1].is_non_basis()
                && s.max_size[1].is_non_basis()))
        || (inline.is_none()
            && !(s.margin[0].is_non_basis()
                && s.margin[1].is_non_basis()
                && s.margin[2].is_non_basis()
                && s.margin[3].is_non_basis()
                && s.padding[0].is_non_basis()
                && s.padding[1].is_non_basis()
                && s.padding[2].is_non_basis()
                && s.padding[3].is_non_basis()));
    if !maybe_basis {
        return None;
    }
    percentages_slow(s, basis, inline, calc)
}

#[cold]
#[inline(never)]
fn percentages_slow(
    s: &BoxStyle,
    basis: [Option<U>; 2],
    inline: Option<U>,
    calc: &CalcTable,
) -> Option<&'static str> {
    for (a, axis_basis) in basis.into_iter().enumerate() {
        if axis_basis.is_some() {
            continue;
        }
        let p = physical(a, s.writing);
        for (v, name) in [
            (s.size[a], SIZE[p]),
            (s.min_size[a], MIN[p]),
            (s.max_size[a], MAX[p]),
        ] {
            if v.reads_basis(calc) {
                return Some(name);
            }
        }
    }
    if inline.is_none() {
        for i in 0..4 {
            for (v, name) in [(s.margin[i], MARGIN[i]), (s.padding[i], PADDING[i])] {
                if v.reads_basis(calc) {
                    return Some(name);
                }
            }
        }
    }
    None
}
#[derive(Clone, Copy)]
pub(crate) struct Admission {
    pub exit: Option<FastPathExitReason>,
    pub grows: f64,
    parent: NodeKey,
    grow_node: Option<NodeKey>,
}
impl Admission {
    pub fn new(
        node: NodeKey,
        s: &BoxStyle,
        c: &Container,
        space: &ConstraintSpace,
        calc: &CalcTable,
    ) -> Self {
        let property = if s.flex_wrap != FlexWrap::Nowrap {
            Some("flex-wrap")
        } else if s.align_content == AlignContent::Baseline {
            Some("align-content")
        } else {
            percentages(s, space.percent_basis, space.percent_basis[0], calc).or_else(|| {
                (0..2)
                    .find(|&a| indefinite(s.gap[a], c.basis()[a], calc))
                    .map(|a| GAP[a])
            })
        };
        Self {
            exit: property.map(|property| FastPathExitReason { node, property }),
            grows: 0.,
            parent: node,
            grow_node: None,
        }
    }
    #[inline]
    pub fn item(
        &mut self,
        node: NodeKey,
        parent: &BoxStyle,
        s: &BoxStyle,
        c: &Container,
        calc: &CalcTable,
    ) -> Result<(), UnitDiagnostic> {
        if s.flex_grow > 0. {
            self.grows += factor(s.flex_grow);
            self.grow_node = Some(node);
        }
        if self.exit.is_some() {
            return Ok(());
        }
        let swapped = usize::from(vertical(s.writing) != vertical(c.writing));
        let a = c.main ^ swapped;
        let basis = c.item_basis();
        let alignment = s.alignment_in(parent);
        let auto_margin = s.margin[0] == LengthValue::Auto
            || s.margin[1] == LengthValue::Auto
            || s.margin[2] == LengthValue::Auto
            || s.margin[3] == LengthValue::Auto;
        let max_some = s.max_size[a] != LengthValue::Auto
            && resolve_length(s.max_size[a], basis[c.main], calc)?.is_some();
        let min_nonzero = !s.min_size[a].is_zero_px()
            && resolve_length(s.min_size[a], basis[c.main], calc)? != Some(ZERO);
        let stretch_indefinite = matches!(alignment, AlignItems::Stretch | AlignItems::Normal)
            && s.size[1 - a] == LengthValue::Auto
            && !c.definite[1 - c.main];
        let property = if s.max_size[a].is_intrinsic_keyword()
            || (s.max_size[a].is_stretch() && basis[c.main].is_some())
        {
            Some(MAX[physical(a, s.writing)])
        } else if !c.definite[1 - c.main] && s.uses_stretch(1 - a) {
            let property = if s.size[1 - a].is_stretch() {
                SIZE
            } else if s.min_size[1 - a].is_stretch() {
                MIN
            } else {
                MAX
            };
            Some(property[physical(1 - a, s.writing)])
        } else if s.order != 0
            || alignment == AlignItems::Baseline
            || auto_margin
            || s.aspect_ratio.is_some()
            || indefinite(s.flex_basis, basis[c.main], calc)
            || max_some
            || min_nonzero
            || stretch_indefinite
        {
            self.item_exit_property(s, c, a, alignment, basis, calc)?
        } else {
            percentages(s, [basis[swapped], basis[1 ^ swapped]], basis[0], calc)
        };
        if let Some(property) = property {
            self.exit = Some(FastPathExitReason {
                node: if property == "align-items" {
                    self.parent
                } else {
                    node
                },
                property,
            });
        }
        Ok(())
    }
    #[cold]
    #[inline(never)]
    fn item_exit_property(
        &self,
        s: &BoxStyle,
        c: &Container,
        a: usize,
        alignment: AlignItems,
        basis: [Option<U>; 2],
        calc: &CalcTable,
    ) -> Result<Option<&'static str>, UnitDiagnostic> {
        let swapped = usize::from(vertical(s.writing) != vertical(c.writing));
        let p = physical(a, s.writing);
        let align_prop = if s.align_self == AlignSelf::Auto {
            "align-items"
        } else {
            "align-self"
        };
        Ok(if s.order != 0 {
            Some("order")
        } else if alignment == AlignItems::Baseline {
            Some(align_prop)
        } else if let Some(i) = s.margin.iter().position(|v| *v == LengthValue::Auto) {
            Some(MARGIN[i])
        } else if s.aspect_ratio.is_some() {
            Some("aspect-ratio")
        } else if indefinite(s.flex_basis, basis[c.main], calc) {
            Some("flex-basis")
        } else if let Some(name) =
            percentages(s, [basis[swapped], basis[1 ^ swapped]], basis[0], calc)
        {
            Some(name)
        } else if resolve_length(s.max_size[a], basis[c.main], calc)?.is_some() {
            Some(MAX[p])
        } else if resolve_length(s.min_size[a], basis[c.main], calc)? != Some(ZERO) {
            Some(MIN[p])
        } else if matches!(alignment, AlignItems::Stretch | AlignItems::Normal)
            && s.size[1 - a] == LengthValue::Auto
            && !c.definite[1 - c.main]
        {
            Some(align_prop)
        } else {
            None
        })
    }
    pub fn finish(self, node: NodeKey) -> Option<FastPathExitReason> {
        self.exit.or_else(|| {
            (0. < self.grows && self.grows < 1.).then_some(FastPathExitReason {
                node: self.grow_node.unwrap_or(node),
                property: "flex-grow",
            })
        })
    }
}

/// Post-base admission uses the same totals as the line's distribution.
#[derive(Default)]
pub(crate) struct Bases {
    pub growing_total: i64,
    /// The grow factors so far, added in CSS order in binary64.
    pub grows: f64,
    pub shrink: Option<NodeKey>,
}
impl Bases {
    /// An inner base is never negative: the content box is floored at zero.
    pub fn add(&mut self, node: NodeKey, base: U, s: &BoxStyle) {
        debug_assert!(base >= ZERO, "a flex base below the content floor");
        self.growing_total += i64::from(base.raw());
        self.grows += factor(s.flex_grow);
        if s.flex_shrink > 0. {
            self.shrink.get_or_insert(node);
        }
    }
    pub fn exit(&self, capacity: i64, hypothetical: i64) -> Option<FastPathExitReason> {
        if capacity < hypothetical {
            if let Some(node) = self.shrink {
                return Some(FastPathExitReason {
                    node,
                    property: "flex-shrink",
                });
            }
        }
        None
    }
}

pub(crate) struct Stack {
    index: usize,
    shares: PhaseShares,
}
impl Stack {
    pub fn new(capacity: i64, bases: &Bases, items: &[Target]) -> Self {
        let free = (capacity - bases.growing_total).max(0);
        Self {
            index: items.len(),
            shares: PhaseShares::new(free),
        }
    }
    pub fn step(&mut self, items: &mut [Target]) -> bool {
        self.index -= 1;
        let t = &mut items[self.index];
        let share = self.shares.next(factor(t.css.grow), t.through);
        let raw = i64::from(t.css.base.raw()) + share;
        t.size = U::from_raw(raw.clamp(0, i32::MAX.into()) as i32);
        self.index == 0
    }
}

/// Report style exclusions and post-base exits inferable without measuring a child.
/// Content-dependent bases are checked by the frame when the child answers.
pub fn diagnose_fast_path_exit(
    tree: &dyn LayoutTree,
    node: NodeKey,
    space: &ConstraintSpace,
) -> Result<Option<FastPathExitReason>, UnitDiagnostic> {
    let s = tree.style(node);
    let calc = tree.calc_table();
    let c = Container::new(s, space, calc)?;
    let mut admission = Admission::new(node, s, &c, space, calc);
    let mut children = BoxChildren::new(node);
    let mut known = Some(Bases::default());
    let mut outer = LayoutSum::ZERO;
    let mut extras = 0;
    let mut count = 0;
    while let Some(child) = children.step(tree) {
        if let Some(key) = child {
            let item = tree.style(key);
            if in_flow(item) {
                admission.item(key, s, item, &c, calc)?;
                if let Some(bases) = known.as_mut() {
                    let metrics = Item::new(key, s, item, &c, calc, false)?;
                    if let Some(base) = metrics.base {
                        bases.add(key, base, item);
                        let gap = if count == 0 {
                            0
                        } else {
                            i64::from(c.gap[c.main].raw())
                        };
                        extras += gap
                            + metrics.margin_sum(&c, c.main)
                            + i64::from(metrics.metrics.edges[metrics.axis].raw());
                        outer = outer.add_unit(base.max(ZERO));
                    } else {
                        known = None;
                    }
                }
                count += 1;
            }
        }
    }
    Ok(admission.finish(node).or_else(|| {
        let bases = known?;
        let mut natural = unit(extras + outer.raw());
        if let (0, Available::Definite(offer)) = (c.main, space.available[c.main]) {
            natural = natural.min((offer - c.metrics.edges[c.main]).max(ZERO));
        }
        let capacity = i64::from(c.used_inner(c.main, natural).raw()) - extras;
        bases.exit(capacity, outer.raw())
    }))
}
