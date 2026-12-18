//! Support helpers for the synchronous inline flex fast path: compact item model,
//! CSS §9.7 distribution, read-only intrinsic probing, and simple `position: absolute`
//! child placement.
use super::abs::abs_child_is_simple;
use crate::distribution::{factor, PhaseShares};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(super) const MAX_INLINE_ITEMS: usize = 16;
pub(super) const MAX_VEC_INLINE_ITEMS: usize = 16_384;
pub(super) const MAX_NESTED_CHECK_ITEMS: usize = 256;
pub(super) const MAX_INLINE_DEPTH: u8 = 32;
pub(super) const SIMPLE_FLEX_SLOT: u8 = 3;
const MAX_CACHED_FLEX_HEIGHT: u8 = 28;
pub(super) const ALLOW_BLOCK: u8 = 1 << 0;
pub(super) const ALLOW_GRID: u8 = 1 << 1;
pub(super) const ALLOW_LEAF: u8 = 1 << 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SubtreeCheck {
    Yes(u8),
    No,
    TooDeep,
}

/// Compact optional non-negative `LayoutUnit` (4 bytes instead of 8).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub(super) struct OptU(i32);

impl OptU {
    pub(super) const NONE: Self = Self(i32::MIN);

    #[inline(always)]
    pub(super) fn from_opt(v: Option<U>) -> Self {
        match v {
            Some(u) => {
                debug_assert!(u.raw() != i32::MIN);
                Self(u.raw())
            }
            None => Self::NONE,
        }
    }

    #[inline(always)]
    pub(super) fn some(u: U) -> Self {
        debug_assert!(u.raw() != i32::MIN);
        Self(u.raw())
    }

    #[inline(always)]
    pub(super) fn get(self) -> Option<U> {
        (self.0 != i32::MIN).then(|| U::from_raw(self.0))
    }

    #[inline(always)]
    pub(super) fn is_some(self) -> bool {
        self.0 != i32::MIN
    }

    #[inline(always)]
    pub(super) fn unwrap_or(self, default: U) -> U {
        if self.0 == i32::MIN {
            default
        } else {
            U::from_raw(self.0)
        }
    }
}

const FLAG_STRETCH: u8 = 1 << 0;
const FLAG_BASIS_DEFINITE: u8 = 1 << 1;
const FLAG_IS_LEAF: u8 = 1 << 2;
const FLAG_IS_CONTAINER: u8 = 1 << 3;
const FLAG_MEASURED_UNCONSTRAINED: u8 = 1 << 4;
const FLAG_MEASURED_CONSTRAINED: u8 = 1 << 5;
const FLAG_HAS_RATIO: u8 = 1 << 6;
const FLAG_NEEDS_AUTO_MIN: u8 = 1 << 7;
const OBS_CONTENT_MAIN: u8 = 1 << 0;
const OBS_REUSED_PREV: u8 = 1 << 1;
const OBS_HAS_REL_INSET: u8 = 1 << 2;

#[derive(Clone, Copy)]
pub(super) struct SimpleItem {
    pub(super) node: NodeKey,
    pub(super) padding: LayoutSides,
    pub(super) border: LayoutSides,
    pub(super) edges: [U; 2],
    pub(super) margin: [U; 4],
    pub(super) min: [U; 2],
    pub(super) max: [OptU; 2],
    pub(super) size: [OptU; 2],
    pub(super) align: AlignItems,
    pub(super) child_display: Display,
    pub(super) prebuilt_proof: HeightProof,
    pub(super) flags: u8,
    pub(super) auto_margin: u8,
    pub(super) viol_sign: i8,
    pub(super) frozen: bool,
    pub(super) obs_flags: u8,
    pub(super) obs_serial: u64,
    pub(super) grow: f32,
    pub(super) shrink: f32,
    pub(super) through: f64,
    pub(super) base: U,
    pub(super) min_content_main: U,
    pub(super) hypothetical: U,
    pub(super) target: U,
    pub(super) cross_known: OptU,
    pub(super) cross_used: U,
    pub(super) prebuilt_size: [U; 2],
    pub(super) prebuilt_overflow: LayoutRect,
    pub(super) prebuilt_baselines: Baselines,
    pub(super) nat_min_w: U,
    pub(super) nat_w: U,
    pub(super) nat_h: U,
    pub(super) nat_block_cap: OptU,
    pub(super) nat_baseline: Option<U>,
    pub(super) baseline: Option<U>,
}

impl SimpleItem {
    pub(super) const EMPTY: Self = Self {
        node: NodeKey {
            index: 0,
            generation: 0,
        },
        padding: LayoutSides {
            top: ZERO,
            right: ZERO,
            bottom: ZERO,
            left: ZERO,
        },
        border: LayoutSides {
            top: ZERO,
            right: ZERO,
            bottom: ZERO,
            left: ZERO,
        },
        edges: [ZERO; 2],
        margin: [ZERO; 4],
        min: [ZERO; 2],
        max: [OptU::NONE; 2],
        size: [OptU::NONE; 2],
        align: AlignItems::Stretch,
        child_display: Display::Flex,
        prebuilt_proof: HeightProof::Measured,
        flags: 0,
        auto_margin: 0,
        viol_sign: 0,
        frozen: false,
        obs_flags: 0,
        obs_serial: 0,
        grow: 0.,
        shrink: 1.,
        through: 0.,
        base: ZERO,
        min_content_main: ZERO,
        hypothetical: ZERO,
        target: ZERO,
        cross_known: OptU::NONE,
        cross_used: ZERO,
        prebuilt_size: [ZERO; 2],
        prebuilt_overflow: LayoutRect {
            x: ZERO,
            y: ZERO,
            width: ZERO,
            height: ZERO,
        },
        prebuilt_baselines: Baselines {
            first: None,
            last: None,
        },
        nat_min_w: ZERO,
        nat_w: ZERO,
        nat_h: ZERO,
        nat_block_cap: OptU::NONE,
        nat_baseline: None,
        baseline: None,
    };

    #[inline(always)]
    pub(super) fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    #[inline(always)]
    pub(super) fn stretch(&self) -> bool {
        (self.flags & FLAG_STRETCH) != 0
    }
    #[inline(always)]
    pub(super) fn set_stretch(&mut self, on: bool) {
        self.set_flag(FLAG_STRETCH, on);
    }
    #[inline(always)]
    pub(super) fn basis_definite(&self) -> bool {
        (self.flags & FLAG_BASIS_DEFINITE) != 0
    }
    #[inline(always)]
    pub(super) fn set_basis_definite(&mut self, on: bool) {
        self.set_flag(FLAG_BASIS_DEFINITE, on);
    }
    #[inline(always)]
    pub(super) fn is_leaf(&self) -> bool {
        (self.flags & FLAG_IS_LEAF) != 0
    }
    #[inline(always)]
    pub(super) fn set_is_leaf(&mut self, on: bool) {
        self.set_flag(FLAG_IS_LEAF, on);
    }
    #[inline(always)]
    pub(super) fn is_container(&self) -> bool {
        (self.flags & FLAG_IS_CONTAINER) != 0
    }
    #[inline(always)]
    pub(super) fn set_is_container(&mut self, on: bool) {
        self.set_flag(FLAG_IS_CONTAINER, on);
    }
    #[inline(always)]
    pub(super) fn measured_unconstrained(&self) -> bool {
        (self.flags & FLAG_MEASURED_UNCONSTRAINED) != 0
    }
    #[inline(always)]
    pub(super) fn set_measured_unconstrained(&mut self, on: bool) {
        self.set_flag(FLAG_MEASURED_UNCONSTRAINED, on);
    }
    #[inline(always)]
    pub(super) fn measured_constrained(&self) -> bool {
        (self.flags & FLAG_MEASURED_CONSTRAINED) != 0
    }
    #[inline(always)]
    pub(super) fn set_measured_constrained(&mut self, on: bool) {
        self.set_flag(FLAG_MEASURED_CONSTRAINED, on);
    }
    #[inline(always)]
    pub(super) fn has_ratio(&self) -> bool {
        (self.flags & FLAG_HAS_RATIO) != 0
    }
    #[inline(always)]
    pub(super) fn set_has_ratio(&mut self, on: bool) {
        self.set_flag(FLAG_HAS_RATIO, on);
    }
    #[inline(always)]
    pub(super) fn needs_auto_min(&self) -> bool {
        (self.flags & FLAG_NEEDS_AUTO_MIN) != 0
    }
    #[inline(always)]
    pub(super) fn set_needs_auto_min(&mut self, on: bool) {
        self.set_flag(FLAG_NEEDS_AUTO_MIN, on);
    }
    #[inline(always)]
    pub(super) fn obs_content_main(&self) -> bool {
        (self.obs_flags & OBS_CONTENT_MAIN) != 0
    }
    #[inline(always)]
    pub(super) fn set_obs_content_main(&mut self, on: bool) {
        if on {
            self.obs_flags |= OBS_CONTENT_MAIN;
        } else {
            self.obs_flags &= !OBS_CONTENT_MAIN;
        }
    }
    #[inline(always)]
    pub(super) fn obs_reused_prev(&self) -> bool {
        (self.obs_flags & OBS_REUSED_PREV) != 0
    }
    #[inline(always)]
    pub(super) fn set_obs_reused_prev(&mut self, on: bool) {
        if on {
            self.obs_flags |= OBS_REUSED_PREV;
        } else {
            self.obs_flags &= !OBS_REUSED_PREV;
        }
    }
    #[inline(always)]
    pub(super) fn has_rel_inset(&self) -> bool {
        (self.obs_flags & OBS_HAS_REL_INSET) != 0
    }
    #[inline(always)]
    pub(super) fn set_has_rel_inset(&mut self, on: bool) {
        if on {
            self.obs_flags |= OBS_HAS_REL_INSET;
        } else {
            self.obs_flags &= !OBS_HAS_REL_INSET;
        }
    }

    #[inline(always)]
    pub(super) fn clamp(&self, axis: usize, border: U) -> U {
        border
            .min(self.max[axis].unwrap_or(U::MAX))
            .max(self.min[axis])
    }

    #[inline(always)]
    pub(super) fn margin_sum(&self, axis: usize) -> i64 {
        if axis == 0 {
            i64::from(self.margin[3].raw()) + i64::from(self.margin[1].raw())
        } else {
            i64::from(self.margin[0].raw()) + i64::from(self.margin[2].raw())
        }
    }

    #[inline(always)]
    pub(super) fn auto_side(&self, side: usize) -> bool {
        (self.auto_margin & (1 << side)) != 0
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SimpleLine {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) extras: i64,
    pub(super) hyp_sum: i64,
    pub(super) grow_total: f64,
    pub(super) grow_clamped: bool,
    pub(super) any_shrink: bool,
    pub(super) auto_main_margins: usize,
    pub(super) cross: U,
    pub(super) ascent: Option<U>,
    pub(super) descent: U,
    pub(super) main_used: i64,
    pub(super) offset: i64,
}

pub(super) enum SmallLines {
    One([SimpleLine; 1]),
    Many(Vec<SimpleLine>),
}

impl SmallLines {
    #[inline]
    pub(super) fn new_one() -> Self {
        Self::One([SimpleLine::default()])
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[SimpleLine] {
        match self {
            Self::One(arr) => arr,
            Self::Many(v) => v,
        }
    }

    #[inline]
    pub(super) fn as_mut_slice(&mut self) -> &mut [SimpleLine] {
        match self {
            Self::One(arr) => arr,
            Self::Many(v) => v,
        }
    }

    #[inline]
    pub(super) fn last_mut(&mut self) -> &mut SimpleLine {
        match self {
            Self::One(arr) => &mut arr[0],
            Self::Many(v) => v.last_mut().unwrap(),
        }
    }

    #[inline]
    pub(super) fn push(&mut self, line: SimpleLine) {
        match self {
            Self::One(arr) => {
                let first = arr[0];
                let mut v = Vec::with_capacity(8);
                v.push(first);
                v.push(line);
                *self = Self::Many(v);
            }
            Self::Many(v) => v.push(line),
        }
    }
}

/// Full CSS Flexbox §9.7 freeze loop matching `distribution::Resolution` bit-for-bit.
#[inline(never)]
pub(super) fn resolve_line_flex(
    line: &mut [SimpleItem],
    capacity: i64,
    growing: bool,
    a: usize,
) -> Option<()> {
    if !growing {
        for it in line.iter() {
            if it.needs_auto_min() && factor(it.shrink) > 0. {
                return None;
            }
        }
    }
    let mut initial = capacity;
    for it in line.iter_mut() {
        let f = factor(if growing { it.grow } else { it.shrink });
        let frozen = f == 0.
            || if growing {
                it.base > it.hypothetical
            } else {
                it.base < it.hypothetical
            };
        it.frozen = frozen;
        it.target = if frozen { it.hypothetical } else { it.base };
        initial -= i64::from(it.target.raw());
    }
    loop {
        let mut free = capacity;
        let mut factors = 0.0f64;
        let mut weights = 0.0f64;
        let mut active = 0usize;
        for it in line.iter_mut() {
            if it.frozen {
                free -= i64::from(it.target.raw());
            } else {
                let base = i64::from(it.base.raw());
                free -= base;
                active += 1;
                let f = factor(if growing { it.grow } else { it.shrink });
                factors += f;
                let w = if growing {
                    f
                } else {
                    f * f64::from(it.base.raw().max(0))
                };
                weights += w;
                it.through = weights;
            }
        }
        if active == 0 {
            return Some(());
        }
        if factors < 1. {
            let part = (initial as f64 * factors) as i64;
            if part.abs() < free.abs() {
                free = part;
            }
        }
        let mut shares = PhaseShares::new(free);
        let mut violations = 0i64;
        for it in line.iter_mut().rev() {
            if it.frozen {
                continue;
            }
            let f = factor(if growing { it.grow } else { it.shrink });
            let w = if growing {
                f
            } else {
                f * f64::from(it.base.raw().max(0))
            };
            let raw = i64::from(it.base.raw()) + shares.next(w, it.through);
            let max_c = i64::from((it.max[a].unwrap_or(U::MAX) - it.edges[a]).raw());
            let min_c = i64::from(it.min_content_main.raw());
            let clamped = raw.min(max_c).max(min_c).max(0);
            it.target = U::from_raw(clamped as i32);
            let viol = clamped - raw;
            it.viol_sign = viol.signum() as i8;
            violations += viol;
        }
        if violations == 0 {
            return Some(());
        }
        let target_sign = violations.signum() as i8;
        for it in line.iter_mut() {
            if !it.frozen && it.viol_sign == target_sign {
                it.frozen = true;
            }
        }
    }
}

#[inline]
pub(super) fn ratio_transfer(
    r: AspectRatio,
    cs: &BoxStyle,
    edges: [U; 2],
    to: usize,
    from: U,
) -> U {
    let re = match cs.ratio_box_sizing() {
        BoxSizing::ContentBox => edges,
        BoxSizing::BorderBox => [ZERO; 2],
    };
    r.transfer(from - re[1 - to], to == 0) + re[to]
}

/// Releases any speculatively built child fragments if the fast-path bails out.
pub(super) struct PrebuiltGuard<'a> {
    pub(super) arena: &'a FragmentArena,
    pub(super) ids: &'a mut [Option<FragmentId>],
}

impl<'a> PrebuiltGuard<'a> {
    #[inline]
    pub(super) fn new(arena: &'a FragmentArena, ids: &'a mut [Option<FragmentId>]) -> Self {
        Self { arena, ids }
    }
    #[inline]
    pub(super) fn set(&mut self, idx: usize, id: FragmentId) {
        if let Some(old) = self.ids[idx].replace(id) {
            self.arena.release(old);
        }
    }
    #[inline]
    pub(super) fn take(&mut self, idx: usize) -> Option<FragmentId> {
        self.ids[idx].take()
    }
}

impl Drop for PrebuiltGuard<'_> {
    fn drop(&mut self) {
        for slot in self.ids.iter_mut() {
            if let Some(id) = slot.take() {
                self.arena.release(id);
            }
        }
    }
}

pub(super) struct ContainerMetrics {
    pub(super) a: usize,
    pub(super) b: usize,
    pub(super) c_pad: [U; 4],
    pub(super) c_border: LayoutSides,
    pub(super) c_edges: [U; 2],
    pub(super) c_min: [U; 2],
    pub(super) c_max: [Option<U>; 2],
    pub(super) c_inner: [Option<U>; 2],
    pub(super) c_definite: [bool; 2],
    pub(super) fit_offer: Option<U>,
    pub(super) col_max_content: bool,
    pub(super) c_gap: [U; 2],
    pub(super) item_basis: [Option<U>; 2],
    pub(super) sole_flex: Option<NodeKey>,
    pub(super) abs_count: usize,
}

impl ContainerMetrics {
    #[inline]
    pub(super) fn clamp(&self, axis: usize, v: U) -> U {
        v.min(self.c_max[axis].unwrap_or(U::MAX))
            .max(self.c_min[axis])
    }
}

#[inline]
pub(super) fn prebuilt_info(
    arena: &FragmentArena,
    id: FragmentId,
    cs: &BoxStyle,
) -> ([U; 2], LayoutRect, Baselines, HeightProof, bool) {
    let clips = cs.overflow[0] != Overflow::Visible || cs.overflow[1] != Overflow::Visible;
    arena.with(id, |f| {
        (
            [f.size.width, f.size.height],
            if clips {
                f.overflow_for_parent(cs)
            } else {
                f.overflow
            },
            f.baselines,
            f.proof,
            f.out_of_flow.is_empty(),
        )
    })
}

#[inline]
pub(super) fn container_is_simple(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    root_container_is_simple(tree, node, s)
        && (s.aspect_ratio.is_none() || block_has_only_abs_children(tree, tree.children(node)))
}

#[inline]
pub(super) fn needs_general_sizing(s: &BoxStyle) -> bool {
    // An intrinsic block limit can depend on the distributed main size.
    s.has_stretch_size() || s.has_intrinsic_bounds(1)
}

#[inline]
pub(super) fn zero_gutter_overflow(s: &BoxStyle) -> bool {
    s.gutter_extent(0) == ZERO
        && s.gutter_extent(1) == ZERO
        && !(s.is_scroll_container() && s.align_items == AlignItems::Baseline)
}

#[inline]
pub(super) fn root_container_is_simple(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    s.display == Display::Flex
        && s.writing == Writing::default()
        && matches!(s.flex_wrap, FlexWrap::Nowrap | FlexWrap::Wrap)
        && matches!(s.flex_direction, FlexDirection::Row | FlexDirection::Column)
        && zero_gutter_overflow(s)
        && s.columns.is_none()
        && !s.uses_intrinsic_keyword(0)
        && !needs_general_sizing(s)
        && tree.text(node).is_empty()
}

#[inline]
pub(super) fn block_has_only_abs_children(tree: &dyn LayoutTree, kids: &[NodeKey]) -> bool {
    !kids.is_empty()
        && kids.iter().all(|&c| {
            let cs = tree.style(c);
            cs.display == Display::None || cs.position == Position::Absolute
        })
}

#[inline]
fn nested_child_unsolvable(
    tree: &dyn LayoutTree,
    a: usize,
    cs: &BoxStyle,
    kids: &[NodeKey],
) -> bool {
    cs.flex_grow > 0.
        && cs.size[a] == LengthValue::Auto
        && cs.flex_basis == LengthValue::Auto
        && cs.automatic_content_minimum(a)
        && !(cs.display == Display::Block && block_has_only_abs_children(tree, kids))
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn child_is_simple(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    parent: &BoxStyle,
    a: usize,
    ch: NodeKey,
    cinfo: &NodeInfo<'_>,
    depth: u8,
    allowed: u8,
) -> SubtreeCheck {
    child_is_simple_inner(tree, arena, parent, a, ch, cinfo, depth, allowed, true)
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn child_is_simple_inner(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    parent: &BoxStyle,
    a: usize,
    ch: NodeKey,
    cinfo: &NodeInfo<'_>,
    depth: u8,
    allowed: u8,
    recurse_flex: bool,
) -> SubtreeCheck {
    let cs = cinfo.style;
    let simple_pos = cs.position == Position::Static || cs.position == Position::Relative;
    let has_kids = !cinfo.children.is_empty();
    let is_grid = matches!(cs.display, Display::Grid | Display::GridLanes);
    let blockified_inline = cs.display == Display::Inline && !has_kids;
    if (!matches!(cs.display, Display::Block | Display::Flex)
        && !blockified_inline
        && !(is_grid && has_kids))
        || !simple_pos
        || cs.order != 0
        || cs.float != FloatSide::None
        || cs.writing != Writing::default()
        || cs.columns.is_some()
        || crate::item::has_item_keywords(cs)
        || needs_general_sizing(cs)
        || cinfo.has_text
        || cinfo.deps.nan_lengths != 0
        || matches!(
            cs.alignment_in(parent),
            AlignItems::Baseline | AlignItems::LastBaseline
        )
    {
        return SubtreeCheck::No;
    }
    if has_kids {
        let abs_ratio_ok = a == 1
            && cs.display == Display::Flex
            && cs.size[0] != LengthValue::Auto
            && cs.size[1] == LengthValue::Auto
            && cs.flex_basis == LengthValue::Auto
            && cs.min_size[1] == LengthValue::Auto
            && cs.max_size[1] == LengthValue::Auto
            && block_has_only_abs_children(tree, cinfo.children);
        if nested_child_unsolvable(tree, a, cs, cinfo.children)
            || cinfo.has_leaf
            || (cs.aspect_ratio.is_some() && !abs_ratio_ok)
            || !(if cs.display == Display::Flex {
                zero_gutter_overflow(cs)
            } else {
                non_scrolling_overflow(cs)
            })
            || (cs.flex_basis == LengthValue::Auto
                && cs.size[a] == LengthValue::Auto
                && cs.flex_grow == 0.
                && (!(cs.min_size[a] == LengthValue::Auto || cs.min_size[a].is_zero_px())
                    || cs.max_size[a] != LengthValue::Auto)
                && !(a == 0
                    && cs.display == Display::Block
                    && block_has_only_abs_children(tree, cinfo.children)))
        {
            return SubtreeCheck::No;
        }
        if depth == 0 {
            return SubtreeCheck::TooDeep;
        }
        match cs.display {
            Display::Flex => {
                if !recurse_flex {
                    SubtreeCheck::Yes(1)
                } else {
                    match can_simple_flex_subtree(tree, arena, ch, depth - 1, allowed) {
                        SubtreeCheck::Yes(h) => SubtreeCheck::Yes(h.saturating_add(1)),
                        other => other,
                    }
                }
            }
            Display::Block | Display::Grid | Display::GridLanes => {
                let solver_ok = if cs.display == Display::Block {
                    (allowed & ALLOW_BLOCK) != 0
                } else {
                    (allowed & ALLOW_GRID) != 0
                };
                if !solver_ok {
                    return SubtreeCheck::No;
                }
                let known_min = cs.min_size[0] != LengthValue::Auto
                    || !matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip);
                if a == 1
                    || cs.size[0] != LengthValue::Auto
                    || cs.flex_basis != LengthValue::Auto
                    || (cs.flex_grow >= 1. && cs.flex_shrink >= 1. && known_min)
                    || (cs.display == Display::Block
                        && ((cs.flex_grow == 0.
                            && crate::item::natural_width_item(tree, arena, ch, cs))
                            || block_has_only_abs_children(tree, cinfo.children)))
                {
                    SubtreeCheck::Yes(1)
                } else {
                    SubtreeCheck::No
                }
            }
            _ => SubtreeCheck::No,
        }
    } else if cinfo.has_leaf {
        if (allowed & ALLOW_LEAF) != 0
            && cs.aspect_ratio.is_none()
            && !cs.is_scroll_container()
            && matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip)
            && matches!(cs.overflow[1], Overflow::Visible | Overflow::Clip)
            && !cs.leaf_sizing.is_replaced()
            && !matches!(cs.leaf_sizing, LeafSizing::Block { .. })
            && tree.text_style(ch).properties.is_none()
            && tree
                .leaf_source(ch)
                .flatten()
                .is_some_and(|src| src.natural_block_is_final())
        {
            SubtreeCheck::Yes(0)
        } else {
            SubtreeCheck::No
        }
    } else if (!matches!(cs.display, Display::Block | Display::Inline)
        || (allowed & ALLOW_BLOCK) != 0)
        && !cs.is_scroll_container()
        && matches!(cs.overflow[0], Overflow::Visible | Overflow::Clip)
        && matches!(cs.overflow[1], Overflow::Visible | Overflow::Clip)
    {
        SubtreeCheck::Yes(0)
    } else {
        SubtreeCheck::No
    }
}

/// Read-only eligibility check for nested child flex containers, memoized per tree
/// generation in `FragmentArena::natural_flag` so ineligible subtrees fail in O(1).
pub(super) fn can_simple_flex_subtree(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    depth: u8,
    allowed: u8,
) -> SubtreeCheck {
    let gen = tree.natural_gen();
    if let Some(g) = gen {
        if let Some(ok) = arena.natural_flag(node, g, SIMPLE_FLEX_SLOT) {
            if !ok {
                return SubtreeCheck::No;
            }
            if depth >= MAX_CACHED_FLEX_HEIGHT {
                return SubtreeCheck::Yes(MAX_CACHED_FLEX_HEIGHT);
            }
        }
    }
    let info = tree.node_info(node);
    let s = info.style;
    if !container_is_simple(tree, node, s) {
        if let Some(g) = gen {
            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
        }
        return SubtreeCheck::No;
    }
    let kids = info.children;
    if kids.is_empty() || kids.len() > MAX_NESTED_CHECK_ITEMS {
        if let Some(g) = gen {
            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
        }
        return SubtreeCheck::No;
    }
    let a = usize::from(s.flex_direction == FlexDirection::Column);
    let mut has_in_flow = false;
    let mut has_abs = false;
    let mut max_h = 0u8;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            if s.position == Position::Static || s.is_scroll_container() {
                if let Some(g) = gen {
                    arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
                }
                return SubtreeCheck::No;
            }
            match abs_child_is_simple(tree, ch, &cinfo, depth, allowed) {
                SubtreeCheck::Yes(h) => max_h = max_h.max(h),
                SubtreeCheck::No => {
                    if let Some(g) = gen {
                        arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
                    }
                    return SubtreeCheck::No;
                }
                SubtreeCheck::TooDeep => return SubtreeCheck::TooDeep,
            }
            has_abs = true;
            continue;
        }
        has_in_flow = true;
        match child_is_simple(tree, arena, s, a, ch, &cinfo, depth, allowed) {
            SubtreeCheck::Yes(h) => max_h = max_h.max(h),
            SubtreeCheck::No => {
                if let Some(g) = gen {
                    arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
                }
                return SubtreeCheck::No;
            }
            SubtreeCheck::TooDeep => return SubtreeCheck::TooDeep,
        }
    }
    if has_in_flow || (has_abs && s.position != Position::Static) {
        if max_h <= MAX_CACHED_FLEX_HEIGHT {
            if let Some(g) = gen {
                arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, true);
            }
        }
        SubtreeCheck::Yes(max_h)
    } else {
        if let Some(g) = gen {
            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
        }
        SubtreeCheck::No
    }
}

#[inline]
pub(super) fn resolve_border_axis(
    value: LengthValue,
    basis: Option<U>,
    box_sizing: BoxSizing,
    edge: U,
    calc: &CalcTable,
) -> Option<Option<U>> {
    if value == LengthValue::Auto {
        return Some(None);
    }
    let resolved = resolve_length(value, basis, calc).ok()?;
    Some(resolved.map(|n| box_sizing.border_size(n, edge).max(edge)))
}

#[inline]
pub(super) fn all_zero_edges(edges: &[LengthValue; 4]) -> bool {
    edges[0].is_zero_px() && edges[1].is_zero_px() && edges[2].is_zero_px() && edges[3].is_zero_px()
}

/// Pure read-only `max-content` width probe for a simple nested flex subtree (zero
/// fragment allocations, zero arena writes). Only called for a `flex-grow > 0` nested
/// flex child whose fragment would otherwise be built and discarded.
pub(super) fn simple_max_content_width(
    tree: &dyn LayoutTree,
    node: NodeKey,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
    depth: u8,
) -> Option<U> {
    let info = tree.node_info(node);
    let s = info.style;
    let calc = tree.calc_table();
    let pad = if all_zero_edges(&s.padding) {
        [ZERO; 4]
    } else {
        resolve_nonneg_edges(&s.padding, None, calc).ok()?
    };
    let border = s.border;
    let edges = pad[3] + pad[1] + border.left + border.right;
    let min_w = if s.min_size[0] != LengthValue::Auto && !s.min_size[0].is_zero_px() {
        resolve_border_axis(s.min_size[0], None, s.box_sizing, edges, calc)?.unwrap_or(edges)
    } else {
        edges
    };
    let max_w = if s.max_size[0] != LengthValue::Auto {
        resolve_border_axis(s.max_size[0], None, s.box_sizing, edges, calc)?
    } else {
        None
    };
    let clamp = |v: U| v.min(max_w.unwrap_or(U::MAX)).max(min_w);
    if s.size[0] != LengthValue::Auto {
        if let Some(fixed) = resolve_border_axis(s.size[0], None, s.box_sizing, edges, calc)? {
            return Some(clamp(fixed));
        }
    }
    let kids = info.children;
    if kids.is_empty() {
        if info.has_leaf {
            let src = tree.leaf_source(node).flatten()?;
            let (_, max_w, _, _) =
                measure_leaf_cached(tree, node, src.as_ref(), env, [None, None], leaf_memos)?;
            return Some(clamp(max_w + edges));
        }
        return Some(clamp(edges));
    }
    if depth == 0 || s.display != Display::Flex {
        return None;
    }
    let is_row = s.flex_direction == FlexDirection::Row;
    let gap = if is_row {
        resolve_length(s.gap[0], None, calc)
            .ok()?
            .unwrap_or(ZERO)
            .max(ZERO)
    } else {
        ZERO
    };
    let mut acc = 0i64;
    let mut count = 0usize;
    for &ch in kids {
        let cs = tree.style(ch);
        if cs.display == Display::None || cs.position == Position::Absolute {
            continue;
        }
        if is_row && cs.flex_basis != LengthValue::Auto {
            return None;
        }
        let margin = if all_zero_edges(&cs.margin) {
            [ZERO; 4]
        } else {
            resolve_signed_edges(&cs.margin, None, calc).ok()?
        };
        let cw = simple_max_content_width(tree, ch, env, leaf_memos, depth - 1)?;
        let outer_w = i64::from(cw.raw()) + i64::from(margin[3].raw()) + i64::from(margin[1].raw());
        if is_row {
            if count > 0 {
                acc += i64::from(gap.raw());
            }
            acc += outer_w;
        } else {
            acc = acc.max(outer_w);
        }
        count += 1;
    }
    let content = LayoutSum::from_raw(acc).saturate_to_unit();
    Some(clamp(content + edges))
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn validate_flex_children(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
    a: usize,
    kids: &[NodeKey],
    prev: Option<FragmentId>,
    depth: u8,
    allowed: u8,
    validated: bool,
) -> Option<(Option<NodeKey>, usize, usize)> {
    let nat_gen = tree.natural_gen();
    let cache_root = !validated && kids.len() <= MAX_NESTED_CHECK_ITEMS && s.aspect_ratio.is_none();
    if cache_root {
        if let Some(g) = nat_gen {
            if arena.natural_flag(node, g, SIMPLE_FLEX_SLOT) == Some(false) {
                return None;
            }
        }
    }
    let mut sole_flex = None;
    let mut flex_count = 0u8;
    let mut visible_kids = 0usize;
    let mut abs_count = 0usize;
    for &ch in kids {
        let cinfo = tree.node_info(ch);
        let cs = cinfo.style;
        if cs.display == Display::None {
            continue;
        }
        if cs.position == Position::Absolute {
            if s.position == Position::Static || s.is_scroll_container() {
                if cache_root {
                    if let Some(g) = nat_gen {
                        arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
                    }
                }
                return None;
            }
            if !validated {
                match abs_child_is_simple(tree, ch, &cinfo, depth, allowed) {
                    SubtreeCheck::Yes(_) => {}
                    SubtreeCheck::No => {
                        if cache_root {
                            if let Some(g) = nat_gen {
                                arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
                            }
                        }
                        return None;
                    }
                    SubtreeCheck::TooDeep => return None,
                }
            }
            abs_count += 1;
            continue;
        }
        // A clean previous child can skip recursive validation above us.
        if s.aspect_ratio.is_some() || validated && needs_general_sizing(cs) {
            return None;
        }
        let inflow_idx = visible_kids;
        visible_kids += 1;
        if !validated {
            let clean_prev = prev.is_some_and(|pf| {
                arena
                    .prev_child_at(pf, inflow_idx, ch)
                    .is_some_and(|(_, pe)| pe == cinfo.epoch)
            });
            match child_is_simple_inner(tree, arena, s, a, ch, &cinfo, depth, allowed, !clean_prev)
            {
                SubtreeCheck::Yes(_) => {}
                SubtreeCheck::No => {
                    if cache_root {
                        if let Some(g) = nat_gen {
                            arena.set_natural_flag(node, g, SIMPLE_FLEX_SLOT, false);
                        }
                    }
                    return None;
                }
                SubtreeCheck::TooDeep => return None,
            }
        }
        if cs.flex_grow > 0. || cs.flex_shrink > 0. {
            flex_count = flex_count.saturating_add(1);
            sole_flex = (flex_count == 1).then_some(ch);
        }
    }
    Some((sole_flex, visible_kids, abs_count))
}

#[inline]
pub(super) fn baseline_unclamped(baseline: Option<U>, cap: OptU, req: Option<U>) -> bool {
    let cap = cap.get();
    cap.is_none() || cap == req || baseline.is_none_or(|b| b < cap.unwrap())
}

#[inline]
pub(super) fn leaf_layout_space(
    ctx: &StepContext<'_>,
    space: &ConstraintSpace,
    m: &ContainerMetrics,
    single_line: bool,
    it: &SimpleItem,
    style: &BoxStyle,
    cross: U,
) -> ConstraintSpace {
    let (a, b) = (m.a, m.b);
    // Match the question the general solver keeps. A fixed size in place
    // of the natural measurement would hide a later change in content.
    let stretch = it.stretch()
        && !(a == 0
            && (!single_line || m.c_inner[b].is_none())
            && cross == it.cross_used
            && (it.has_ratio() || natural_height_item(ctx.tree, ctx.arena, it.node, style)));
    let natural = !it.basis_definite()
        && it.target == it.base
        && (it.grow == 0. || m.c_inner[a].is_none())
        && (!stretch || it.cross_known.get() == Some(cross))
        && if a == 0 {
            space.available[0] != Available::MinContent
                && crate::item::natural_width_item(ctx.tree, ctx.arena, it.node, style)
        } else {
            single_line
                && it.stretch()
                && m.c_definite[0]
                && !it.size[0].is_some()
                && natural_height_item(ctx.tree, ctx.arena, it.node, style)
        };
    let fitted = a == 1 && !it.stretch() && !it.has_ratio() && m.c_inner[0].is_some();
    child_layout_space(
        space.env,
        m,
        it,
        !natural,
        (stretch || fitted).then_some(cross),
    )
}

#[inline]
pub(super) fn child_layout_space(
    env: EnvRevision,
    m: &ContainerMetrics,
    it: &SimpleItem,
    fix_main: bool,
    stretched_cross: Option<U>,
) -> ConstraintSpace {
    let (a, b) = (m.a, m.b);
    let mut child_space = ConstraintSpace {
        env,
        new_formatting_context: true,
        percent_basis: m.item_basis,
        ..Default::default()
    };
    if fix_main {
        let main = it.target + it.edges[a];
        child_space.fixed[a] = Some((main, Definite(m.c_definite[a] || it.basis_definite())));
        child_space.available[a] = Available::Definite(main);
    }
    if let Some(cb) = stretched_cross.or_else(|| it.cross_known.get()) {
        child_space.fixed[b] = Some((cb, Definite(true)));
        child_space.available[b] = Available::Definite(cb);
    } else if let Some(v) = m.c_inner[b] {
        child_space.ignore_own_size[b] = b == 0;
        child_space.available[b] = Available::Definite(unit(i64::from(v.raw()) - it.margin_sum(b)));
    } else if b == 0 {
        child_space.ignore_own_size[0] = true;
    }
    child_space
}

/// Whether making `node`'s cross axis `axis` definite can be observed by any unshielded
/// descendant percentage/calc length on `axis`.
pub(super) fn reads_incoming_percent(
    tree: &dyn LayoutTree,
    node: NodeKey,
    axis: usize,
    depth: u8,
) -> bool {
    let calc = tree.calc_table();
    for &ch in tree.children(node) {
        let d = tree.deps(ch);
        if d.percentage[axis] == 0 && d.calc[axis] == 0 {
            continue;
        }
        let cs = tree.style(ch);
        if cs.display == Display::None {
            continue;
        }
        let own = cs.dependencies(calc);
        if own.percentage[axis] != 0 || own.calc[axis] != 0 {
            return true;
        }
        if matches!(
            cs.display,
            Display::Block | Display::Flex | Display::Grid | Display::GridLanes
        ) && cs.writing.mode == WritingMode::HorizontalTb
            && cs.aspect_ratio.is_none()
            && cs.size[axis].is_nonneg_finite_px()
            && !matches!(cs.min_size[axis], LengthValue::Keyword(_))
            && !matches!(cs.max_size[axis], LengthValue::Keyword(_))
            && cs.flex_item_keywords == FlexItemKeywords::default()
        {
            continue;
        }
        if depth == 0 || reads_incoming_percent(tree, ch, axis, depth - 1) {
            return true;
        }
    }
    false
}

/// Measure or reuse a `natural_block_is_final()` leaf item's cross size and baseline
/// after main-axis flex distribution.
#[inline]
pub(super) fn measure_leaf_cross(
    a: usize,
    col_max_content: bool,
    it: &mut SimpleItem,
    tree: &dyn LayoutTree,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<()> {
    if a == 0 {
        let w_content = it.target;
        let h_fixed = it.cross_known.get().map(|v| (v - it.edges[1]).max(ZERO));
        let min_h_c = (it.min[1] - it.edges[1]).max(ZERO);
        let max_h_c = it.max[1]
            .get()
            .map_or(U::MAX, |v| (v - it.edges[1]).max(ZERO));
        let hit = it.measured_unconstrained()
            && w_content >= it.nat_w
            && baseline_unclamped(it.nat_baseline, it.nat_block_cap, h_fixed);
        let (nat_h, bl) = if hit {
            (it.nat_h, it.nat_baseline)
        } else {
            let src = tree.leaf_source(it.node).flatten()?;
            let (_, _, nh, b) = measure_leaf_cached(
                tree,
                it.node,
                src.as_ref(),
                env,
                [Some(w_content), h_fixed],
                leaf_memos,
            )?;
            (nh, b)
        };
        let h_c = h_fixed.unwrap_or(nat_h).min(max_h_c).max(min_h_c);
        let bl = bl.map(|bl| bl.min(h_c));
        it.cross_used = h_c + it.edges[1];
        it.baseline = bl.map(|bl| bl + it.padding.top + it.border.top);
    } else {
        let h_content = it.target;
        if let Some(w_border) = it.cross_known.get() {
            let w_content = (w_border - it.edges[0]).max(ZERO);
            let bl = if it.measured_constrained()
                && baseline_unclamped(it.nat_baseline, it.nat_block_cap, Some(h_content))
            {
                it.nat_baseline.map(|bl| bl.min(h_content))
            } else {
                let src = tree.leaf_source(it.node).flatten()?;
                let (_, _, _, bl) = measure_leaf_cached(
                    tree,
                    it.node,
                    src.as_ref(),
                    env,
                    [Some(w_content), Some(h_content)],
                    leaf_memos,
                )?;
                bl.map(|bl| bl.min(h_content))
            };
            it.cross_used = w_border;
            it.baseline = bl.map(|bl| bl + it.padding.top + it.border.top);
        } else if col_max_content {
            let (w_c, bl) = if it.measured_unconstrained()
                && baseline_unclamped(it.nat_baseline, it.nat_block_cap, Some(h_content))
            {
                (it.nat_w, it.nat_baseline.map(|bl| bl.min(h_content)))
            } else {
                let src = tree.leaf_source(it.node).flatten()?;
                let (_, max_w, nat_h, bl) = measure_leaf_cached(
                    tree,
                    it.node,
                    src.as_ref(),
                    env,
                    [None, Some(h_content)],
                    leaf_memos,
                )?;
                it.set_measured_unconstrained(true);
                it.nat_w = max_w;
                it.nat_h = nat_h;
                it.nat_baseline = bl;
                it.nat_block_cap = OptU::some(h_content);
                (it.nat_w, bl.map(|bl| bl.min(h_content)))
            };
            it.cross_used = it.clamp(0, w_c + it.edges[0]);
            it.baseline = bl.map(|bl| bl + it.padding.top + it.border.top);
        } else {
            return None;
        }
    }
    Some(())
}

#[cfg(test)]
#[path = "support_tests.rs"]
mod tests;
