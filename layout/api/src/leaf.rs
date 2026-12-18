//! Retained content-box measurements, in logical inline and block order.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::rc::Rc;

type U = LayoutUnit;
const ZERO: U = U::ZERO;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeafSizing {
    #[default]
    Intrinsic,
    /// A block whose content size is `em` multiples of its own font size,
    /// whatever its host reports, and whose automatic inline size in a block
    /// container fills the offer (a determinate progress: 10 by 1).
    Block {
        em: [u8; 2],
    },
    /// A block-level host-measured text leaf: in block flow (or as a layout root)
    /// its automatic inline size fills a definite inline offer and wraps there,
    /// while still answering intrinsic min/max contributions and constrained
    /// widths from the host source.
    BlockText,
    Replaced {
        ratio_from_host: bool,
    },
    /// HTML button sizing uses the anonymous content box and keeps it
    /// monolithic in an enclosing fragmentation context.
    Button,
}
impl LeafSizing {
    pub fn is_replaced(self) -> bool {
        matches!(self, Self::Replaced { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafFailure {
    Unavailable,
    InvalidReply,
    HasChildren,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafMetrics {
    pub size: [U; 2],
    pub has_natural_size: bool,
    pub contributions: [MinMaxSizes; 2],
    pub ratio: Option<f64>,
    pub baseline: Option<U>,
}

/// A read of immutable, already acquired host data. A changed source is installed
/// through a tree write. A constrained answer must echo each known content size.
pub trait MeasureLeaf {
    /// At a fixed inline size the source has no ratio and both block contributions equal its natural height.
    /// Supplying the returned block size again preserves the size and baseline.
    fn natural_block_is_final(&self) -> bool {
        false
    }
    fn measure(&self, known: [Option<U>; 2]) -> Result<LeafMetrics, LeafFailure>;
}

impl LeafMetrics {
    pub fn fixed(size: [U; 2]) -> Self {
        Self {
            size,
            has_natural_size: true,
            contributions: size.map(|v| MinMaxSizes {
                min_content: v,
                max_content: v,
            }),
            ratio: None,
            baseline: None,
        }
    }

    pub(crate) fn valid(&self, known: [Option<U>; 2]) -> bool {
        self.ratio.is_none_or(|r| r.is_finite() && r > 0.)
            && (0..2).all(|a| {
                let pair = self.contributions[a];
                self.size[a] >= ZERO
                    && known[a].is_none_or(|v| v == self.size[a])
                    && pair.min_content >= ZERO
                    && pair.min_content <= pair.max_content
            })
    }
}

fn ratio_components(ratio: f64, size: [U; 2]) -> Option<[U; 2]> {
    let [inline, block] = size;
    (inline > ZERO && block > ZERO && ratio == inline.to_f64() / block.to_f64()).then_some(size)
}

fn transfer_natural(
    ratio: f64,
    components: Option<[U; 2]>,
    axis: usize,
    from: U,
) -> Result<U, UnitDiagnostic> {
    if let Some(parts) = components {
        return Ok(mul_div(
            from,
            i64::from(parts[1 - axis].raw()),
            i64::from(parts[axis].raw()),
            Rounding::Trunc,
        )
        .0);
    }
    let from = from.to_f64();
    U::saturating_from_f64(
        if axis == 0 {
            from / ratio
        } else {
            from * ratio
        },
        Rounding::Trunc,
    )
}

/// Deterministic fixed metrics, optionally related by a natural content-box ratio.
impl MeasureLeaf for LeafMetrics {
    fn measure(&self, known: [Option<U>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let mut answer = *self;
        if !self.valid([None; 2]) {
            return Err(LeafFailure::InvalidReply);
        }
        for axis in 0..2 {
            if let Some(v) = known[axis] {
                answer.size[axis] = v;
                if let Some(ratio) = self.ratio.filter(|_| known[1 - axis].is_none()) {
                    answer.size[1 - axis] =
                        transfer_natural(ratio, ratio_components(ratio, self.size), axis, v)
                            .map_err(|_| LeafFailure::InvalidReply)?;
                    answer.contributions[1 - axis] = MinMaxSizes {
                        min_content: answer.size[1 - axis],
                        max_content: answer.size[1 - axis],
                    };
                }
            }
        }
        Ok(answer)
    }
}

type Source = Rc<dyn MeasureLeaf>;

/// A refused post: the node was written after the epoch the measurement cites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeafSuperseded;

/// Each measured node's posted source, or `None` while the node awaits a post
/// for its current font. The first post creates it, so a tree that measures no
/// leaf carries no table and links none of this.
pub(crate) trait LeafTable {
    fn get(&self, node: NodeKey) -> Option<Option<&Source>>;
    fn set(&mut self, node: NodeKey, entry: Option<Option<Source>>);
    fn save(&mut self, node: NodeKey) -> bool;
    fn restore(&mut self, node: NodeKey, was_present: bool);
    fn clear_saved(&mut self, keep: usize);
    fn retire_saved(&mut self) -> bool;
}

#[derive(Default)]
struct MeasuredLeaves {
    entries: crate::pages::Pages<Option<Source>>,
    // Posted and awaiting entries in undo order. The job records only membership.
    saved: Vec<Option<Source>>,
}

impl LeafTable for MeasuredLeaves {
    fn get(&self, node: NodeKey) -> Option<Option<&Source>> {
        self.entries.get(&node).map(Option::as_ref)
    }
    fn set(&mut self, node: NodeKey, entry: Option<Option<Source>>) {
        match entry {
            Some(entry) => {
                self.entries.insert(node, entry);
            }
            None => {
                self.entries.remove(&node);
            }
        }
    }
    fn save(&mut self, node: NodeKey) -> bool {
        let Some(entry) = self.entries.get(&node) else {
            return false;
        };
        self.saved.push(entry.clone());
        true
    }
    fn restore(&mut self, node: NodeKey, was_present: bool) {
        let entry = was_present.then(|| self.saved.pop().expect("saved measured leaf"));
        self.set(node, entry);
    }
    fn retire_saved(&mut self) -> bool {
        self.saved.pop().is_some()
    }
    fn clear_saved(&mut self, keep: usize) {
        if self.saved.capacity() > keep {
            self.saved = Vec::new();
        } else {
            self.saved.clear();
        }
    }
}

/// Whether `new` is the source a box has: posting it again changes nothing.
fn same_source(current: Option<Option<&Source>>, new: Option<&Source>) -> bool {
    match (current, new) {
        (None, None) => true,
        (Some(Some(old)), Some(new)) => core::ptr::addr_eq(Rc::as_ptr(old), Rc::as_ptr(new)),
        _ => false,
    }
}

impl SimpleTree {
    /// Whether `source` is the one `node` has.
    #[cfg(debug_assertions)]
    pub(crate) fn has_source(&self, node: NodeKey, source: Option<&Source>) -> bool {
        same_source(self.leaves.as_ref().and_then(|t| t.get(node)), source)
    }

    /// Post the host's measurement of `node`, taken against the node as it
    /// stood at `measured_at` (its epoch when the host read it), or `None` when
    /// the node is no longer a measured leaf. A post that cites an older epoch
    /// is refused, so a late write cannot replace newer metrics; reposting the
    /// installed source, or absence, changes nothing.
    pub fn set_measured_leaf(
        &mut self,
        node: NodeKey,
        measured_at: Epoch,
        source: Option<Source>,
    ) -> Result<(), LeafSuperseded> {
        assert!(self.contains(node), "measured leaf requires a live node");
        let current = self.leaves.as_ref().and_then(|t| t.get(node));
        let was = current.is_some();
        if same_source(current, source.as_ref()) {
            return Ok(());
        }
        if measured_at != self.epoch(node) {
            return Err(LeafSuperseded);
        }
        let reads_d = |present: bool| SubtreeDeps {
            available_block: u64::from(present),
            ..Default::default()
        };
        let reads_h = |present: bool, final_block: Option<bool>| SubtreeHints {
            unproven_natural_height: u64::from(present && final_block != Some(true)),
            ..Default::default()
        };
        let present = source.is_some();
        let old_final = current.and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
        let new_final = source.as_ref().map(|s| s.natural_block_is_final());
        self.leaves
            .get_or_insert_with(|| Box::<MeasuredLeaves>::default())
            .set(node, source.map(Some));
        self.set_node_has_leaf(node, present);
        self.refresh_node_flags(node, None);
        if was != present || old_final != new_final {
            self.bump_natural_gen();
        }
        self.adjust(
            Some(node),
            reads_d(was),
            reads_d(present),
            reads_h(was, old_final),
            reads_h(present, new_final),
        );
        self.touch(node);
        Ok(())
    }

    /// Replace an existing measured leaf's source without walking ancestor epochs.
    /// Returns `true` when table membership (and therefore `SubtreeDeps`) did not
    /// change, so only `node`'s local epoch was bumped.
    pub fn replace_measured_leaf_local(&mut self, node: NodeKey, source: Option<Source>) -> bool {
        assert!(self.contains(node), "measured leaf requires a live node");
        let current = self.leaves.as_ref().and_then(|t| t.get(node));
        let was = current.is_some();
        if same_source(current, source.as_ref()) {
            return true;
        }
        let present = source.is_some();
        let old_final = current.and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
        let new_final = source.as_ref().map(|s| s.natural_block_is_final());
        let was_unfinal = was && old_final != Some(true);
        let now_unfinal = present && new_final != Some(true);
        self.leaves
            .get_or_insert_with(|| Box::<MeasuredLeaves>::default())
            .set(node, source.map(Some));
        self.set_node_has_leaf(node, present);
        self.refresh_node_flags(node, None);
        if was != present || old_final != new_final {
            self.bump_natural_gen();
        }
        if was == present && was_unfinal == now_unfinal {
            self.touch_local(node);
            true
        } else {
            let reads_d = |on: bool| SubtreeDeps {
                available_block: u64::from(on),
                ..Default::default()
            };
            let reads_h = |unfinal: bool| SubtreeHints {
                unproven_natural_height: u64::from(unfinal),
                ..Default::default()
            };
            self.adjust(
                Some(node),
                reads_d(was),
                reads_d(present),
                reads_h(was_unfinal),
                reads_h(now_unfinal),
            );
            self.touch_local(node);
            was == present
        }
    }

    /// The source posted for `node`'s current inputs, if any.
    pub fn measured_leaf(&self, node: NodeKey) -> Option<&Source> {
        self.leaves.as_ref()?.get(node)?
    }
}

struct LeafFrame {
    source: Option<Source>,
    space: ConstraintSpace,
    intrinsic: bool,
}

/// Project the formatting parent's offer into the question before cache lookup.
pub(crate) fn apply_block_offer(
    tree: &dyn LayoutTree,
    node: NodeKey,
    space: &mut ConstraintSpace,
) -> Result<(), LayoutRefusal> {
    let Available::Definite(width) = space.available[0] else {
        return Ok(());
    };
    if space.fixed[0].is_some() || !tree.has_measured_leaf(node) {
        return Ok(());
    }
    let style = tree.style(node);
    let fills_block = match style.leaf_sizing {
        LeafSizing::Block { .. } => {
            space.ignore_own_size[0]
                || resolve_length(style.size[0], space.percent_basis[0], tree.calc_table())?
                    .is_none()
        }
        LeafSizing::BlockText => {
            style.float == FloatSide::None
                && !space.ignore_own_size[0]
                && resolve_length(style.size[0], space.percent_basis[0], tree.calc_table())?
                    .is_none()
        }
        _ => false,
    };
    if fills_block
        && !style.size[0].is_intrinsic_keyword()
        && style.aspect_ratio.is_none()
        && !matches!(style.position, Position::Absolute | Position::Fixed)
        && tree
            .parent(node)
            .is_none_or(|p| matches!(tree.style(p).display, Display::Block | Display::InlineBlock))
    {
        space.fixed[0] = Some((width, Definite(true)));
    }
    Ok(())
}

fn intrinsic_space(i: &IntrinsicInput) -> ConstraintSpace {
    ConstraintSpace {
        writing: i.writing,
        env: i.env,
        percent_basis: i.percent_basis,
        fixed: [None, i.definite_block.map(|v| (v, Definite(true)))],
        ignore_own_size: [i.ignore_preferred_inline_size, false],
        ignore_own_bounds: [i.ignore_inline_bounds, false],
        ..Default::default()
    }
}

pub(crate) fn frame(kind: &QuestionKind, source: Option<Source>) -> Box<dyn SolverFrame> {
    let space = match kind {
        QuestionKind::Intrinsic(i) => intrinsic_space(i),
        QuestionKind::Measure(s) | QuestionKind::Layout(s) => *s,
    };
    Box::new(LeafFrame {
        source,
        space,
        intrinsic: matches!(kind, QuestionKind::Intrinsic(_)),
    })
}

pub(crate) fn answer_inline(
    kind: &QuestionKind,
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    epoch: Epoch,
    memos: &mut crate::pages::Pages<crate::fragment::LeafMemo>,
    budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    match kind {
        QuestionKind::Intrinsic(i) => {
            let space = intrinsic_space(i);
            answer(source, &space, true, ctx, epoch, Some(memos), budget)
        }
        QuestionKind::Measure(space) | QuestionKind::Layout(space) => {
            answer(source, space, false, ctx, epoch, Some(memos), budget)
        }
    }
}

#[inline]
fn baseline_safe(baseline: i32, cap: i32, req_h: Option<U>) -> bool {
    cap == crate::fragment::NO_LEAF_UNIT
        || req_h.is_some_and(|h| h.raw() == cap)
        || baseline == crate::fragment::NO_LEAF_UNIT
        || baseline < cap
}

#[inline]
fn memo_baseline(baseline: i32, h: U) -> Option<U> {
    (baseline != crate::fragment::NO_LEAF_UNIT).then(|| U::from_raw(baseline).min(h))
}

#[inline]
fn lookup_memo(
    memo: &crate::fragment::LeafMemo,
    known: [Option<U>; 2],
    allow_definite_reuse: bool,
) -> Option<LeafMetrics> {
    use crate::fragment::NO_LEAF_UNIT;
    match known[0] {
        None => {
            if memo.min_w != NO_LEAF_UNIT
                && baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1])
            {
                let max_w = U::from_raw(memo.max_w);
                let nat_h = U::from_raw(memo.nat_h);
                let h = known[1].unwrap_or(nat_h);
                let mut out = LeafMetrics::fixed([max_w, h]);
                out.baseline = memo_baseline(memo.nat_baseline, h);
                out.contributions[0] = MinMaxSizes {
                    min_content: U::from_raw(memo.min_w),
                    max_content: max_w,
                };
                out.contributions[1] = MinMaxSizes {
                    min_content: nat_h,
                    max_content: nat_h,
                };
                return Some(out);
            }
        }
        Some(w) => {
            if memo.last_w == w.raw()
                && baseline_safe(memo.last_baseline, memo.last_block_cap, known[1])
            {
                let nat_h = U::from_raw(memo.last_h);
                let h = known[1].unwrap_or(nat_h);
                let mut out = LeafMetrics::fixed([w, h]);
                out.baseline = memo_baseline(memo.last_baseline, h);
                out.contributions[1] = MinMaxSizes {
                    min_content: nat_h,
                    max_content: nat_h,
                };
                return Some(out);
            }
            if memo.min_w != NO_LEAF_UNIT
                && w.raw() >= memo.max_w
                && baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1])
            {
                let nat_h = U::from_raw(memo.nat_h);
                let h = known[1].unwrap_or(nat_h);
                let mut out = LeafMetrics::fixed([w, h]);
                out.baseline = memo_baseline(memo.nat_baseline, h);
                out.contributions[1] = MinMaxSizes {
                    min_content: nat_h,
                    max_content: nat_h,
                };
                return Some(out);
            }
            if allow_definite_reuse && memo.min_w != NO_LEAF_UNIT {
                if let Some(h) = known[1] {
                    if baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1]) {
                        let mut out = LeafMetrics::fixed([w, h]);
                        out.baseline = memo_baseline(memo.nat_baseline, h);
                        return Some(out);
                    }
                }
            }
        }
    }
    None
}

#[inline]
fn record_memo(memo: &mut crate::fragment::LeafMemo, known: [Option<U>; 2], m: &LeafMetrics) {
    use crate::fragment::NO_LEAF_UNIT;
    if m.ratio.is_some()
        || !m.has_natural_size
        || m.contributions[1].min_content != m.contributions[1].max_content
    {
        return;
    }
    let baseline = m.baseline.map_or(NO_LEAF_UNIT, |u| u.raw());
    let cap = known[1].map_or(NO_LEAF_UNIT, |u| u.raw());
    match known[0] {
        None => {
            if m.size[0] == m.contributions[0].max_content
                && (memo.min_w == NO_LEAF_UNIT || cap == NO_LEAF_UNIT)
            {
                memo.min_w = m.contributions[0].min_content.raw();
                memo.max_w = m.contributions[0].max_content.raw();
                memo.nat_h = m.contributions[1].max_content.raw();
                memo.nat_baseline = baseline;
                memo.nat_block_cap = cap;
            }
        }
        Some(w) => {
            memo.last_w = w.raw();
            memo.last_h = m.contributions[1].max_content.raw();
            memo.last_baseline = baseline;
            memo.last_block_cap = cap;
        }
    }
}

#[inline(never)]
fn read_memoized_miss(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    env: EnvRevision,
    epoch: Epoch,
    known: [Option<U>; 2],
    memos: &mut crate::pages::Pages<crate::fragment::LeafMemo>,
) -> Result<LeafMetrics, LayoutRefusal> {
    let m = read(source, ctx, known)?;
    let entry = memos.get_or_insert_with(ctx.node, || crate::fragment::LeafMemo::empty(epoch, env));
    if entry.epoch != epoch || entry.env != env {
        *entry = crate::fragment::LeafMemo::empty(epoch, env);
    }
    record_memo(entry, known, &m);
    Ok(m)
}

/// Measures a `natural_block_is_final()` leaf using the session `LeafMemo` cache.
/// Returns `(min_w, max_w, nat_h, baseline)` (with `min_w == max_w == w` when `known[0]` is `Some(w)`).
#[inline]
pub fn measure_leaf_cached(
    tree: &dyn LayoutTree,
    node: NodeKey,
    src: &dyn MeasureLeaf,
    env: EnvRevision,
    known: [Option<U>; 2],
    leaf_memos: &mut crate::pages::Pages<crate::fragment::LeafMemo>,
) -> Option<(U, U, U, Option<U>)> {
    use crate::fragment::NO_LEAF_UNIT;
    let epoch = tree.epoch(node);
    if let Some(memo) = leaf_memos.get(&node) {
        if memo.epoch == epoch && memo.env == env {
            match known[0] {
                None => {
                    if memo.min_w != NO_LEAF_UNIT
                        && baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1])
                    {
                        let bl = (memo.nat_baseline != NO_LEAF_UNIT)
                            .then(|| U::from_raw(memo.nat_baseline));
                        return Some((
                            U::from_raw(memo.min_w),
                            U::from_raw(memo.max_w),
                            U::from_raw(memo.nat_h),
                            bl,
                        ));
                    }
                }
                Some(w) => {
                    if memo.last_w == w.raw()
                        && baseline_safe(memo.last_baseline, memo.last_block_cap, known[1])
                    {
                        let bl = (memo.last_baseline != NO_LEAF_UNIT)
                            .then(|| U::from_raw(memo.last_baseline));
                        return Some((w, w, U::from_raw(memo.last_h), bl));
                    }
                    if memo.min_w != NO_LEAF_UNIT
                        && w.raw() >= memo.max_w
                        && baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1])
                    {
                        let bl = (memo.nat_baseline != NO_LEAF_UNIT)
                            .then(|| U::from_raw(memo.nat_baseline));
                        return Some((w, w, U::from_raw(memo.nat_h), bl));
                    }
                }
            }
        }
    }
    let m = src.measure(known).ok()?;
    if m.ratio.is_some()
        || !m.has_natural_size
        || m.contributions[1].min_content != m.contributions[1].max_content
        || (known[0].is_none() && m.size[0] != m.contributions[0].max_content)
    {
        return None;
    }
    let entry =
        leaf_memos.get_or_insert_with(node, || crate::fragment::LeafMemo::empty(epoch, env));
    if entry.epoch != epoch || entry.env != env {
        *entry = crate::fragment::LeafMemo::empty(epoch, env);
    }
    let bl_raw = m.baseline.map_or(NO_LEAF_UNIT, |u| u.raw());
    let cap_raw = known[1].map_or(NO_LEAF_UNIT, |u| u.raw());
    match known[0] {
        None => {
            if entry.min_w == NO_LEAF_UNIT || cap_raw == NO_LEAF_UNIT {
                entry.min_w = m.contributions[0].min_content.raw();
                entry.max_w = m.contributions[0].max_content.raw();
                entry.nat_h = m.contributions[1].max_content.raw();
                entry.nat_baseline = bl_raw;
                entry.nat_block_cap = cap_raw;
            }
            Some((
                m.contributions[0].min_content,
                m.contributions[0].max_content,
                m.contributions[1].max_content,
                m.baseline,
            ))
        }
        Some(w) => {
            entry.last_w = w.raw();
            entry.last_h = m.contributions[1].max_content.raw();
            entry.last_baseline = bl_raw;
            entry.last_block_cap = cap_raw;
            Some((w, w, m.contributions[1].max_content, m.baseline))
        }
    }
}

#[inline(never)]
fn read_memoized(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    env: EnvRevision,
    epoch: Epoch,
    known: [Option<U>; 2],
    allow_definite_reuse: bool,
    memos: Option<&mut crate::pages::Pages<crate::fragment::LeafMemo>>,
) -> Result<LeafMetrics, LayoutRefusal> {
    let can_memo = !matches!(
        ctx.tree.style(ctx.node).leaf_sizing,
        LeafSizing::Block { .. }
    ) && source.is_some_and(|s| s.natural_block_is_final());
    let Some(memos) = memos.filter(|_| can_memo) else {
        return read(source, ctx, known);
    };
    if let Some(memo) = memos.get(&ctx.node) {
        if memo.epoch == epoch && memo.env == env {
            if let Some(hit) = lookup_memo(memo, known, allow_definite_reuse) {
                return Ok(hit);
            }
        }
    }
    read_memoized_miss(source, ctx, env, epoch, known, memos)
}

#[cold]
#[inline(never)]
fn read_em_block(
    em: [u8; 2],
    ctx: &StepContext<'_>,
    known: [Option<U>; 2],
) -> Result<LeafMetrics, LayoutRefusal> {
    let font = f64::from(ctx.tree.text_style(ctx.node).font.size);
    let size = |a: usize| U::saturating_from_f64(f64::from(em[a]) * font, Rounding::Trunc);
    let mut answer = LeafMetrics::fixed([size(0)?, size(1)?]);
    for (size, known) in answer.size.iter_mut().zip(known) {
        *size = known.unwrap_or(*size);
    }
    Ok(answer)
}

#[inline(never)]
fn read(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    known: [Option<U>; 2],
) -> Result<LeafMetrics, LayoutRefusal> {
    if let LeafSizing::Block { em } = ctx.tree.style(ctx.node).leaf_sizing {
        return read_em_block(em, ctx, known);
    }
    let answer = source
        .ok_or(LeafFailure::Unavailable)
        .and_then(|source| source.measure(known))
        .map_err(LayoutRefusal::Leaf)?;
    if !answer.valid(known) {
        return Err(LayoutRefusal::Leaf(LeafFailure::InvalidReply));
    }
    Ok(answer)
}

#[cold]
#[inline(never)]
fn check_unsupported_measurement(
    ctx: &StepContext<'_>,
    writing: Writing,
) -> Result<(), LayoutRefusal> {
    let text = ctx.tree.text_style(ctx.node);
    if let Some(name) = text
        .properties
        .as_ref()
        .and_then(|props| props.unsupported_measurement(text, writing))
    {
        return Err(LayoutRefusal::UnlinkedSolver(name));
    }
    Ok(())
}

#[inline(never)]
fn answer(
    source: Option<&dyn MeasureLeaf>,
    space: &ConstraintSpace,
    intrinsic_query: bool,
    ctx: &StepContext<'_>,
    epoch: Epoch,
    mut memos: Option<&mut crate::pages::Pages<crate::fragment::LeafMemo>>,
    budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    if !ctx.tree.children(ctx.node).is_empty() || !ctx.tree.text(ctx.node).is_empty() {
        return Err(LayoutRefusal::Leaf(LeafFailure::HasChildren));
    }
    let style = ctx.tree.style(ctx.node);
    if matches!(
        style.leaf_sizing,
        LeafSizing::BlockText | LeafSizing::Button
    ) {
        check_unsupported_measurement(ctx, style.writing)?;
    }
    let calc = ctx.tree.calc_table();
    let [top, right, bottom, left] =
        resolve_nonneg_edges(&style.padding, space.percent_basis[0], calc)?;
    let border = style.padding_edge_inset();
    let vertical = style.writing.mode.is_vertical();
    let edges = if vertical {
        [
            top + bottom + border.top + border.bottom,
            left + right + border.left + border.right,
        ]
    } else {
        [
            left + right + border.left + border.right,
            top + bottom + border.top + border.bottom,
        ]
    };
    let resolve_axis =
        |values: [LengthValue; 2], default_val: U| -> Result<[Option<U>; 2], UnitDiagnostic> {
            let mut out = [None; 2];
            for a in 0..2 {
                if values[a].is_stretch() {
                    if let Some(border_sz) = resolve_stretch(
                        style,
                        a,
                        space.percent_basis[a],
                        space.percent_basis[0],
                        edges[a],
                        calc,
                    )? {
                        out[a] = Some((border_sz - edges[a]).max(ZERO));
                    }
                } else if values[a] != LengthValue::Auto {
                    if let Some(v) = resolve_length(values[a], space.percent_basis[a], calc)? {
                        out[a] = Some(match style.box_sizing {
                            BoxSizing::ContentBox => (v - style.gutter_extent(a)).max(ZERO),
                            BoxSizing::BorderBox => (v - edges[a]).max(ZERO),
                        });
                    }
                }
            }
            let _ = default_val;
            Ok(out)
        };
    let specified = if style.size == [LengthValue::Auto; 2] {
        [None; 2]
    } else {
        resolve_axis(style.size, ZERO)?
    };
    let mut min = if (style.min_size[0] == LengthValue::Auto || style.min_size[0].is_zero_px())
        && (style.min_size[1] == LengthValue::Auto || style.min_size[1].is_zero_px())
    {
        [ZERO; 2]
    } else {
        resolve_axis(style.min_size, ZERO)?.map(Option::unwrap_or_default)
    };
    if intrinsic_query && style.leaf_sizing.is_replaced() && space.percent_basis[0].is_none() {
        if let Some(v) = resolve_length(style.min_size[0], Some(ZERO), calc)? {
            min[0] = match style.box_sizing {
                BoxSizing::ContentBox => v.max(ZERO),
                BoxSizing::BorderBox => (v - edges[0]).max(ZERO),
            };
        }
    }
    let mut max = if style.max_size == [LengthValue::Auto; 2] {
        [U::MAX; 2]
    } else {
        resolve_axis(style.max_size, U::MAX)?.map(|v| v.unwrap_or(U::MAX))
    };
    for a in 0..2 {
        if space.ignore_own_bounds[a] {
            min[a] = ZERO;
            max[a] = U::MAX;
        }
    }
    let clamp = |a: usize, v: U| v.min(max[a]).max(min[a]);
    let mut known = [0, 1].map(|a| {
        space.fixed[a]
            .map(|(v, _)| clamp(a, (v - edges[a]).max(ZERO)))
            .or_else(|| {
                specified[a]
                    .filter(|_| !space.ignore_own_size[a])
                    .map(|v| clamp(a, v))
            })
    });
    let positioned = matches!(style.position, Position::Absolute | Position::Fixed);
    let inline_insets = if vertical { [0, 2] } else { [3, 1] };
    if positioned
        && !style.leaf_sizing.is_replaced()
        && !style.size[0].is_intrinsic_keyword()
        && inline_insets
            .iter()
            .all(|&i| style.inset[i] != LengthValue::Auto)
        && known[0].is_none()
        && (known[1].is_none() || style.aspect_ratio.is_none())
        && !intrinsic_query
    {
        if let Available::Definite(v) = space.available[0] {
            known[0] = Some(clamp(0, (v - edges[0]).max(ZERO)));
        }
    }
    let allow_definite_reuse = style.aspect_ratio.is_none() && !style.leaf_sizing.is_replaced();
    // A constrained text measurement reports the offered width as both
    // contributions. Resolve intrinsic limits from the unwrapped content.
    let intrinsic_bounds = !space.ignore_own_bounds[0]
        && (style.min_size[0].is_intrinsic_keyword() || style.max_size[0].is_intrinsic_keyword());
    let mut probe = known;
    if intrinsic_bounds && !style.leaf_sizing.is_replaced() {
        probe[0] = None;
    }
    let answer = read_memoized(
        source,
        ctx,
        space.env,
        epoch,
        probe,
        allow_definite_reuse,
        memos.as_deref_mut(),
    )?;
    let simple = !style.leaf_sizing.is_replaced()
        && style.aspect_ratio.is_none()
        && answer.ratio.is_none()
        && !style.is_scroll_container()
        && !style.size[0].is_intrinsic_keyword()
        && !intrinsic_bounds;
    if !simple {
        return answer_complex(
            source,
            space,
            intrinsic_query,
            ctx,
            style,
            [top, right, bottom, left],
            border,
            edges,
            min,
            max,
            known,
            positioned,
            answer,
            budget,
        );
    }
    if intrinsic_query {
        let intrinsic = answer.contributions[0];
        return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
            min_content: known[0].unwrap_or_else(|| clamp(0, intrinsic.min_content)) + edges[0],
            max_content: known[0].unwrap_or_else(|| clamp(0, intrinsic.max_content)) + edges[0],
        }));
    }
    let offered = |metrics: &LeafMetrics| {
        [0, 1].map(|a| match space.available[a] {
            Available::MinContent => metrics.contributions[a].min_content,
            Available::MaxContent => metrics.contributions[a].max_content,
            Available::Definite(_) => metrics.size[a],
        })
    };
    let requested = offered(&answer);
    let mut size = [0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, requested[a])) + edges[a]);
    let mut measured = answer;
    if known == [None; 2] {
        let used = [0, 1].map(|a| size[a] - edges[a]);
        let measured_at = [answer.size[0], requested[1]];
        if let Some(axis) = (0..2).find(|&a| used[a] != measured_at[a]) {
            let mut constrained = [None; 2];
            constrained[axis] = Some(used[axis]);
            measured = read_memoized(
                source,
                ctx,
                space.env,
                epoch,
                constrained,
                true,
                memos.as_deref_mut(),
            )?;
            let mut revised = offered(&measured);
            revised[axis] = used[axis];
            size = [0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, revised[a])) + edges[a]);
        }
    }
    let final_known = [0, 1].map(|a| Some(size[a] - edges[a]));
    let baseline = if final_known.map(Option::unwrap) == measured.size {
        measured.baseline
    } else {
        read_memoized(
            source,
            ctx,
            space.env,
            epoch,
            final_known,
            true,
            memos.as_deref_mut(),
        )?
        .baseline
    };
    let block_start = match style.writing.mode {
        WritingMode::HorizontalTb => top + border.top,
        WritingMode::VerticalRl | WritingMode::SidewaysRl => right + border.right,
        WritingMode::VerticalLr | WritingMode::SidewaysLr => left + border.left,
    };
    let baseline = baseline.map(|b| b + block_start);
    let [width, height] = if style.writing.mode.is_vertical() {
        [size[1], size[0]]
    } else {
        size
    };
    Ok(FrameAnswer::Layout(ctx.arena.insert(Fragment {
        node: ctx.node,
        key: ctx.key.unwrap(),
        size: LayoutSize { width, height },
        overflow: LayoutRect {
            width,
            height,
            ..Default::default()
        },
        padding: LayoutSides {
            top,
            right,
            bottom,
            left,
        },
        border: style.border,
        scroll: None,
        baselines: Baselines {
            first: baseline,
            last: baseline,
        },
        bfc_block_offset: (!space.new_formatting_context).then(|| {
            space.bfc_offset.map_or(
                space.margin_strut.positive + space.margin_strut.negative,
                |p| p.y,
            )
        }),
        exclusions_out: space.exclusions.filter(|_| !space.new_formatting_context),
        proof: if known[1].is_some() && space.fixed[1].is_none_or(|(_, d)| d.0) {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        },
        ..Default::default()
    })))
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn answer_complex(
    source: Option<&dyn MeasureLeaf>,
    space: &ConstraintSpace,
    intrinsic_query: bool,
    ctx: &StepContext<'_>,
    style: &BoxStyle,
    padding: [U; 4],
    border: LayoutSides,
    edges: [U; 2],
    min: [U; 2],
    max: [U; 2],
    known: [Option<U>; 2],
    positioned: bool,
    mut answer: LeafMetrics,
    _budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    let [top, right, bottom, left] = padding;
    let calc = ctx.tree.calc_table();
    let mut min = min;
    let mut max = max;
    let mut known = known;
    let clamp_bounds = |a: usize, min: [U; 2], max: [U; 2], v: U| v.min(max[a]).max(min[a]);
    let available_inline = match space.available[0] {
        Available::Definite(v) => Some((v - edges[0]).max(ZERO)),
        _ => None,
    };
    let authored = if style.aspect_ratio.is_some() {
        AspectRatio::preferred(style.aspect_ratio)?
    } else {
        None
    };
    let natural_ratio = matches!(
        style.leaf_sizing,
        LeafSizing::Replaced {
            ratio_from_host: true
        }
    ) || authored.is_none();
    let natural = answer.ratio.filter(|_| natural_ratio);
    let natural_components = natural
        .filter(|_| style.leaf_sizing.is_replaced())
        .and_then(|ratio| ratio_components(ratio, answer.size));
    let authored = authored.filter(|_| !natural_ratio);
    let has_ratio = natural.is_some() || authored.is_some();
    let cyclic_inline =
        intrinsic_query && style.leaf_sizing.is_replaced() && space.percent_basis[0].is_none();
    let cyclic_preferred =
        cyclic_inline && !space.ignore_own_size[0] && style.size[0].reads_basis(calc);
    let cyclic_maximum =
        cyclic_inline && !space.ignore_own_bounds[0] && style.max_size[0].reads_basis(calc);
    let round_trip_default = cyclic_preferred && style.size[0].is_percentage_in(calc);
    if style.leaf_sizing.is_replaced() && !answer.has_natural_size && has_ratio {
        answer.contributions[0].min_content = ZERO;
        if !style.size[0].reads_basis(calc) {
            answer.contributions[0].max_content = ZERO;
        }
    }
    let ratio_edges = if !natural_ratio && style.ratio_box_sizing() == BoxSizing::BorderBox {
        edges
    } else {
        [ZERO; 2]
    };
    let transfer = |axis: usize, value: U| -> Result<U, UnitDiagnostic> {
        let from = value + ratio_edges[axis];
        let vertical = style.writing.mode.is_vertical();
        let to_width = (axis == 1) ^ vertical;
        let to = match (natural, authored) {
            (Some(ratio), _) => transfer_natural(ratio, natural_components, axis, from)?,
            (None, Some(ratio)) => ratio.transfer(from, to_width),
            (None, None) => unreachable!("a ratio was selected"),
        };
        Ok((to - ratio_edges[1 - axis]).max(ZERO))
    };
    // Replaced leaves resolve block limits before transferring a definite
    // block size to inline. Text and controls wrap at the resolved inline size.
    let replaced = style.leaf_sizing.is_replaced();
    let ratio_only = replaced && has_ratio && !answer.has_natural_size;
    let axes: &[usize] = if replaced { &[1, 0] } else { &[0] };
    for &axis in axes {
        if !style.size[axis].is_intrinsic_keyword()
            && !style.min_size[axis].is_intrinsic_keyword()
            && !style.max_size[axis].is_intrinsic_keyword()
        {
            continue;
        }
        let stretch =
            positioned && space.fixed[axis].is_some() && style.size[axis] == LengthValue::Auto;
        let available = match space.available[axis] {
            Available::Definite(v) => Some((v - edges[axis]).max(ZERO)),
            Available::MinContent if !replaced => Some(ZERO),
            _ => None,
        };
        let fixed = |v| MinMaxSizes {
            min_content: v,
            max_content: v,
        };
        let sizes = match (axis, known[1 - axis]) {
            (1, Some(inline)) if stretch && has_ratio => fixed(transfer(0, inline)?),
            (0, Some(block)) if has_ratio => fixed(transfer(1, block)?),
            // A ratio alone contributes zero during intrinsic measurement.
            // Leave the inline size automatic until layout has an offer.
            (0, None) if ratio_only => continue,
            (1, _) if ratio_only => {
                let inline = known[0].or(available_inline).unwrap_or(ZERO);
                fixed(transfer(0, clamp_bounds(0, min, max, inline))?)
            }
            _ => answer.contributions[axis],
        };
        let keyword = |value: LengthValue| value.intrinsic_keyword()?.evaluate(sizes, available);
        if !space.ignore_own_bounds[axis] {
            if let Some(v) = keyword(style.min_size[axis]) {
                min[axis] = min[axis].max(v);
            }
            if let Some(v) = keyword(style.max_size[axis]) {
                max[axis] = max[axis].min(v);
            }
        }
        if space.fixed[axis].is_none() || stretch || !replaced {
            // A ratio-only block size follows the used inline size. Keep
            // that direction of transfer to avoid rounding twice.
            // Fit-content contributes its two bounds separately until layout has an offer.
            let fit_query = !replaced
                && intrinsic_query
                && style.size[axis] == LengthValue::Keyword(SizeKeyword::FitContent);
            if !space.ignore_own_size[axis] && !fit_query && !(axis == 1 && ratio_only) {
                known[axis] = known[axis].or_else(|| keyword(style.size[axis]));
            }
            known[axis] = known[axis].map(|v| clamp_bounds(axis, min, max, v));
        }
    }
    let clamp = |a: usize, v: U| clamp_bounds(a, min, max, v);
    let size_for = |inline: U, block: U| -> Result<[U; 2], LayoutRefusal> {
        let mut size = [known[0].unwrap_or(inline), known[1].unwrap_or(block)];
        if has_ratio {
            if known[0].is_none() && known[1].is_some() {
                size[0] = transfer(1, size[1])?;
            } else if known[1].is_none() {
                if !answer.has_natural_size && known[0].is_none() {
                    size[0] = size[0].max(transfer(1, ZERO)?);
                }
                size[0] = clamp(0, size[0]);
                size[1] = transfer(0, size[0])?;
                let block = clamp(1, size[1]);
                if known[0].is_none()
                    && (block != size[1]
                        || style.leaf_sizing.is_replaced()
                            && (answer.has_natural_size || positioned || round_trip_default))
                {
                    size[0] = transfer(1, block)?;
                }
            }
        }
        Ok([0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, size[a])) + edges[a]))
    };
    let intrinsic = answer.contributions[0];
    if intrinsic_query {
        let min_content = if cyclic_preferred || cyclic_maximum {
            #[cfg(debug_assertions)]
            {
                _budget.layout_work.cyclic_leaf_preferred += u32::from(cyclic_preferred);
                _budget.layout_work.cyclic_leaf_maxima += u32::from(cyclic_maximum);
            }
            min[0] + edges[0]
        } else {
            size_for(intrinsic.min_content, answer.size[1])?[0]
        };
        return Ok(FrameAnswer::Intrinsic(MinMaxSizes {
            min_content,
            max_content: size_for(intrinsic.max_content, answer.size[1])?[0],
        }));
    }
    let offered = |metrics: &LeafMetrics| {
        [0, 1].map(|a| match space.available[a] {
            Available::MinContent => metrics.contributions[a].min_content,
            Available::MaxContent => metrics.contributions[a].max_content,
            Available::Definite(_) if a == 0 && !metrics.has_natural_size && has_ratio => {
                available_inline.unwrap()
            }
            Available::Definite(_) => metrics.size[a],
        })
    };
    let requested = offered(&answer);
    let mut size = size_for(requested[0], requested[1])?;
    let mut measured = answer;
    if !has_ratio && (known == [None; 2] || known[0].is_some_and(|w| w != answer.size[0])) {
        let used = [0, 1].map(|a| size[a] - edges[a]);
        let measured_at = [answer.size[0], requested[1]];
        if let Some(axis) = (0..2).find(|&a| used[a] != measured_at[a]) {
            let mut constrained = known;
            constrained[axis] = Some(used[axis]);
            measured = read(source, ctx, constrained)?;
            let mut revised = offered(&measured);
            revised[axis] = used[axis];
            size = size_for(revised[0], revised[1])?;
        }
    }
    if matches!(
        style.leaf_sizing,
        LeafSizing::Intrinsic | LeafSizing::Button
    ) && style.aspect_ratio.is_some()
        && style.size[1] == LengthValue::Auto
        && style.min_size[1] == LengthValue::Auto
        && matches!(style.overflow[1], Overflow::Visible | Overflow::Clip)
    {
        let floor = clamp(1, answer.contributions[1].min_content) + edges[1];
        size[1] = size[1].max(floor);
    }
    let final_known = [0, 1].map(|a| Some(size[a] - edges[a]));
    let baseline = if final_known.map(Option::unwrap) == measured.size {
        measured.baseline
    } else {
        read(source, ctx, final_known)?.baseline
    };
    let block_start = match style.writing.mode {
        WritingMode::HorizontalTb => top + border.top,
        WritingMode::VerticalRl | WritingMode::SidewaysRl => right + border.right,
        WritingMode::VerticalLr | WritingMode::SidewaysLr => left + border.left,
    };
    let baseline = baseline.map(|b| b + block_start);
    let [width, height] = if style.writing.mode.is_vertical() {
        [size[1], size[0]]
    } else {
        size
    };
    Ok(FrameAnswer::Layout(ctx.arena.insert(Fragment {
        node: ctx.node,
        key: ctx.key.unwrap(),
        size: LayoutSize { width, height },
        overflow: LayoutRect {
            width,
            height,
            ..Default::default()
        },
        padding: LayoutSides {
            top,
            right,
            bottom,
            left,
        },
        border: style.border,
        scroll: if style.is_scroll_container() {
            ScrollContent::default().finish(
                style,
                LayoutSize { width, height },
                space.writing.reversed_physical_axes(),
            )
        } else {
            None
        },
        baselines: Baselines {
            first: baseline,
            last: baseline,
        },
        bfc_block_offset: (!space.new_formatting_context).then(|| {
            space.bfc_offset.map_or(
                space.margin_strut.positive + space.margin_strut.negative,
                |p| p.y,
            )
        }),
        exclusions_out: space.exclusions.filter(|_| !space.new_formatting_context),
        proof: if known[1].is_some() && space.fixed[1].is_none_or(|(_, d)| d.0) {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        },
        ..Default::default()
    })))
}

impl SolverFrame for LeafFrame {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        match answer(
            self.source.as_deref(),
            &self.space,
            self.intrinsic,
            ctx,
            Epoch(0),
            None,
            budget,
        ) {
            Ok(answer) => FrameStep::Finish(answer),
            Err(error) => FrameStep::Refuse(error),
        }
    }
}
