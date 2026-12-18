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
    /// The sole inline offer, natural block size and unclamped baseline if
    /// these determine every retained answer. Recheck at the given width.
    fn text_offer(&self, _: Option<U>) -> Result<Option<[U; 3]>, LeafFailure> {
        Ok(None)
    }
    /// Unwrapped text width, height and baseline when no minimum is requested.
    fn unwrapped_text(&self) -> Result<Option<[U; 3]>, LeafFailure> {
        Ok(None)
    }
    /// The last measured first line from the content top, before the box clamps its baseline.
    fn first_line(&self) -> i32 {
        0
    }
    /// At a fixed inline size the source has no ratio and both block contributions equal its natural height.
    /// Supplying the returned block size again preserves the size and baseline.
    fn natural_block_is_final(&self) -> bool {
        false
    }
    /// Minimum inline width from which the most recent constrained measurement is guaranteed
    /// width-invariant (e.g. `Some(ZERO)` for `white-space: nowrap|pre`, or an unwrapped line's
    /// intrinsic width), allowing `LeafMemo` to reuse it across wider or equal offers.
    fn width_invariant_from(&self) -> Option<U> {
        None
    }
    fn measure(&self, known: [Option<U>; 2]) -> Result<LeafMetrics, LeafFailure>;
}

impl LeafMetrics {
    pub fn fixed(size: [U; 2]) -> Self {
        Self {
            size,
            has_natural_size: true,
            contributions: size.map(MinMaxSizes::fixed),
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
        let [num, den] = [parts[1 - axis].raw(), parts[axis].raw()].map(i64::from);
        return Ok(mul_div(from, num, den, Rounding::Trunc).0);
    }
    let from = from.to_f64();
    let scaled = if axis == 0 {
        from / ratio
    } else {
        from * ratio
    };
    U::saturating_from_f64(scaled, Rounding::Trunc)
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
                    answer.contributions[1 - axis] = MinMaxSizes::fixed(answer.size[1 - axis]);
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
    fn saved(&self, i: usize) -> &Source;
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
            Some(entry) => self.entries.insert(node, entry),
            None => self.entries.remove(&node),
        };
    }
    fn saved(&self, i: usize) -> &Source {
        self.saved[i].as_ref().unwrap()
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
        let old_final = current.and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
        self.install_leaf(node, source, was, old_final);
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
        let old_final = current.and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
        let local = self.install_leaf(node, source, was, old_final);
        self.touch_local(node);
        local
    }

    fn install_leaf(
        &mut self,
        node: NodeKey,
        source: Option<Source>,
        was: bool,
        old_final: Option<bool>,
    ) -> bool {
        let present = source.is_some();
        let new_final = source.as_ref().map(|s| s.natural_block_is_final());
        let was_unfinal = was && old_final != Some(true);
        let now_unfinal = present && new_final != Some(true);
        self.leaves
            .get_or_insert_with(|| Box::<MeasuredLeaves>::default())
            .set(node, source.map(Some));
        if was != present {
            self.set_node_has_leaf(node, present);
            self.refresh_node_flags(node, None);
        }
        if was != present || old_final != new_final {
            self.bump_natural_gen();
        }
        if was != present || was_unfinal != now_unfinal {
            let reads_d = |on: bool| SubtreeDeps {
                available_block: u32::from(on),
                ..Default::default()
            };
            let reads_h = |unfinal: bool| SubtreeHints {
                unproven_natural_height: u32::from(unfinal),
                ..Default::default()
            };
            self.adjust(
                Some(node),
                reads_d(was),
                reads_d(present),
                reads_h(was_unfinal),
                reads_h(now_unfinal),
            );
        }
        was == present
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

pub(crate) fn frame(kind: &QuestionKind, source: Option<Source>) -> Box<dyn SolverFrame> {
    let space = match kind {
        QuestionKind::Intrinsic(i) => i.constraint_space(),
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
            let space = i.constraint_space();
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
    let metrics = |w, nat_h, baseline| {
        let h = known[1].unwrap_or(nat_h);
        let mut out = LeafMetrics::fixed([w, h]);
        out.baseline = memo_baseline(baseline, h);
        out.contributions[1] = MinMaxSizes::fixed(nat_h);
        out
    };
    if let Some(w) = known[0] {
        if memo.last_w == w.raw()
            && baseline_safe(memo.last_baseline, memo.last_block_cap, known[1])
        {
            return Some(metrics(w, U::from_raw(memo.last_h), memo.last_baseline));
        }
    }
    if !baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1]) {
        return None;
    }
    let nat_h = U::from_raw(memo.nat_h);
    if let Some(w) = known[0] {
        if (memo.max_w != NO_LEAF_UNIT && w.raw() >= memo.max_w)
            || (memo.invariant_from != NO_LEAF_UNIT && w.raw() >= memo.invariant_from)
        {
            return Some(metrics(w, nat_h, memo.nat_baseline));
        }
        if allow_definite_reuse && memo.max_w != NO_LEAF_UNIT {
            return Some(metrics(w, known[1]?, memo.nat_baseline));
        }
        return None;
    }
    if memo.min_w == NO_LEAF_UNIT || memo.max_w == NO_LEAF_UNIT {
        return None;
    }
    let mut out = metrics(U::from_raw(memo.max_w), nat_h, memo.nat_baseline);
    out.contributions[0].min_content = U::from_raw(memo.min_w);
    Some(out)
}

#[inline]
fn record_memo(memo: &mut LeafMemo, known: [Option<U>; 2], m: &LeafMetrics, inv: Option<U>) {
    if m.ratio.is_some()
        || !m.has_natural_size
        || m.contributions[1].min_content != m.contributions[1].max_content
    {
        return;
    }
    let baseline = m.baseline.map_or(NO_LEAF_UNIT, U::raw);
    let cap = known[1].map_or(NO_LEAF_UNIT, U::raw);
    let nat_h = m.contributions[1].max_content.raw();
    match known[0] {
        None if m.size[0] == m.contributions[0].max_content
            && (memo.min_w == NO_LEAF_UNIT || cap == NO_LEAF_UNIT) =>
        {
            let unclamped = memo.nat_block_cap == NO_LEAF_UNIT
                && (memo.max_w != NO_LEAF_UNIT || memo.invariant_from != NO_LEAF_UNIT);
            memo.min_w = m.contributions[0].min_content.raw();
            memo.max_w = m.contributions[0].max_content.raw();
            // The later minimum need not discard an unclamped baseline.
            if !(unclamped && cap != NO_LEAF_UNIT) {
                (memo.nat_h, memo.nat_baseline, memo.nat_block_cap) = (nat_h, baseline, cap);
            }
        }
        Some(w) => {
            (
                memo.last_w,
                memo.last_h,
                memo.last_baseline,
                memo.last_block_cap,
            ) = (w.raw(), nat_h, baseline, cap);
            if let Some(f) = inv.filter(|&f| f <= w && cap == NO_LEAF_UNIT) {
                let prev = memo.invariant_from;
                memo.invariant_from = if prev == NO_LEAF_UNIT {
                    f.raw()
                } else {
                    prev.min(f.raw())
                };
                if memo.max_w == NO_LEAF_UNIT || memo.nat_block_cap != NO_LEAF_UNIT {
                    (memo.nat_h, memo.nat_baseline, memo.nat_block_cap) = (nat_h, baseline, cap);
                }
            }
        }
        _ => {}
    }
}

impl Pages<LeafMemo> {
    fn current(&mut self, node: NodeKey, epoch: Epoch, env: EnvRevision) -> &mut LeafMemo {
        let entry = self.get_or_insert_with(node, || LeafMemo::empty(epoch, env));
        if entry.epoch != epoch || entry.env != env {
            *entry = LeafMemo::empty(epoch, env);
        }
        entry
    }
}

#[inline(never)]
fn read_memoized_miss(
    source: Option<&dyn MeasureLeaf>,
    ctx: &StepContext<'_>,
    env: EnvRevision,
    epoch: Epoch,
    known: [Option<U>; 2],
    memos: &mut Pages<LeafMemo>,
) -> Result<LeafMetrics, LayoutRefusal> {
    let m = read(source, ctx, known)?;
    let inv = known[0].and_then(|_| source?.width_invariant_from());
    record_memo(memos.current(ctx.node, epoch, env), known, &m, inv);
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
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<(U, U, U, Option<U>)> {
    let epoch = tree.epoch(node);
    if let Some(hit) = leaf_memos
        .get(&node)
        .filter(|m| m.epoch == epoch && m.env == env)
        .and_then(|m| lookup_memo(m, known, false))
    {
        return Some((
            hit.contributions[0].min_content,
            hit.contributions[0].max_content,
            hit.contributions[1].max_content,
            hit.baseline,
        ));
    }
    let m = src.measure(known).ok()?;
    if m.ratio.is_some()
        || !m.has_natural_size
        || m.contributions[1].min_content != m.contributions[1].max_content
        || (known[0].is_none() && m.size[0] != m.contributions[0].max_content)
    {
        return None;
    }
    let inv = known[0].and_then(|_| src.width_invariant_from());
    record_memo(leaf_memos.current(node, epoch, env), known, &m, inv);
    Some((
        known[0].unwrap_or(m.contributions[0].min_content),
        known[0].unwrap_or(m.contributions[0].max_content),
        m.contributions[1].max_content,
        m.baseline,
    ))
}

struct LeafConstraints {
    min: [U; 2],
    max: [U; 2],
    known: [Option<U>; 2],
}

impl LeafConstraints {
    fn new(
        style: &BoxStyle,
        space: &ConstraintSpace,
        edges: [U; 2],
        calc: &CalcTable,
        intrinsic_query: bool,
    ) -> Result<Self, UnitDiagnostic> {
        let resolve_axis = |values: [LengthValue; 2]| -> Result<_, UnitDiagnostic> {
            let mut out = [None; 2];
            for a in 0..2 {
                if values[a].is_stretch() {
                    out[a] = space
                        .border_size(style, a, values[a], edges[a], calc)?
                        .map(|v| v - edges[a]);
                } else if values[a] != LengthValue::Auto {
                    let inset = match style.box_sizing {
                        BoxSizing::ContentBox => style.gutter_extent(a),
                        BoxSizing::BorderBox => edges[a],
                    };
                    out[a] = resolve_length(values[a], space.percent_basis[a], calc)?
                        .map(|v| (v - inset).max(ZERO));
                }
            }
            Ok(out)
        };
        let specified = if style.size == [LengthValue::Auto; 2] {
            [None; 2]
        } else {
            resolve_axis(style.size)?
        };
        let mut min = if (style.min_size[0] == LengthValue::Auto || style.min_size[0].is_zero_px())
            && (style.min_size[1] == LengthValue::Auto || style.min_size[1].is_zero_px())
        {
            [ZERO; 2]
        } else {
            resolve_axis(style.min_size)?.map(Option::unwrap_or_default)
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
            resolve_axis(style.max_size)?.map(|v| v.unwrap_or(U::MAX))
        };
        for a in 0..2 {
            if space.ignore_own_bounds[a] {
                (min[a], max[a]) = (ZERO, U::MAX);
            }
        }
        let clamp = |a: usize, v: U| v.min(max[a]).max(min[a]);
        let known = [0, 1].map(|a| {
            space.fixed[a]
                .map(|(v, _)| clamp(a, (v - edges[a]).max(ZERO)))
                .or_else(|| {
                    specified[a]
                        .filter(|_| !space.ignore_own_size[a])
                        .map(|v| clamp(a, v))
                })
        });
        Ok(Self { min, max, known })
    }
}

/// Measure a horizontal, non-replaced leaf whose natural block size is final.
/// The returned size includes the edges. The baseline is relative to the content.
pub fn measure_simple_leaf(
    tree: &dyn LayoutTree,
    node: NodeKey,
    src: &dyn MeasureLeaf,
    space: &ConstraintSpace,
    edges: [U; 2],
    memos: &mut Pages<LeafMemo>,
) -> Option<([U; 2], Option<U>, HeightProof)> {
    let LeafConstraints { min, max, known } =
        LeafConstraints::new(tree.style(node), space, edges, tree.calc_table(), false).ok()?;
    let mut measure = |sizes| measure_leaf_cached(tree, node, src, space.env, sizes, memos);
    let (_, natural_width, mut natural_height, mut baseline) = measure(known)?;
    let width = natural_width.min(max[0]).max(min[0]);
    if width != natural_width {
        (_, _, natural_height, baseline) = measure([Some(width), known[1]])?;
    }
    let height = known[1].unwrap_or_else(|| natural_height.min(max[1]).max(min[1]));
    if known[1].is_none() && height != natural_height {
        baseline = measure([Some(width), Some(height)])?.3;
    }
    let proof = if known[1].is_some() && space.fixed[1].is_none_or(|(_, d)| d.0) {
        HeightProof::Definite
    } else {
        HeightProof::Measured
    };
    Some(([width + edges[0], height + edges[1]], baseline, proof))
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
    if let Some(hit) = memos
        .get(&ctx.node)
        .filter(|m| m.epoch == epoch && m.env == env)
        .and_then(|m| lookup_memo(m, known, allow_definite_reuse))
    {
        return Ok(hit);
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
    let padding = resolve_nonneg_edges(&style.padding, space.padding_basis(), calc)?;
    let edges = edge_extents(style.writing, padding, style.padding_edge_inset());
    let LeafConstraints {
        min,
        max,
        mut known,
    } = LeafConstraints::new(style, space, edges, calc, intrinsic_query)?;
    let clamp = |a: usize, v: U| v.min(max[a]).max(min[a]);
    let positioned = matches!(style.position, Position::Absolute | Position::Fixed);
    let inline_insets = style.writing.axis_sides(0);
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
    let authored = AspectRatio::preferred(style.aspect_ratio)?.filter(|_| {
        !matches!(
            style.leaf_sizing,
            LeafSizing::Replaced {
                ratio_from_host: true
            }
        )
    });
    let replaced = style.leaf_sizing.is_replaced();
    let intrinsic_bounds = !space.ignore_own_bounds[0] && style.has_intrinsic_bounds(0);
    let probe = if replaced
        && ((!space.ignore_own_bounds[1] && style.has_intrinsic_bounds(1))
            || (!space.ignore_own_size[1] && style.size[1].is_intrinsic_keyword()))
        && (known[0].is_none() || intrinsic_bounds)
    {
        // A host given a block target can transfer it through its own ratio
        // before we have fitted the limits or applied an authored ratio.
        [None; 2]
    } else if !replaced && intrinsic_bounds {
        // Constrained text reports the offered width as both contributions.
        [None, known[1]]
    } else {
        known
    };
    let publish =
        |size, baseline| leaf_fragment(ctx, space, style, padding, size, baseline, known[1]);
    if !intrinsic_query
        && space.available[0] == Available::MaxContent
        && known == [None; 2]
        && allow_definite_reuse
        && !style.is_scroll_container()
        && style.size[0] == LengthValue::Auto
        && !intrinsic_bounds
        && min == [ZERO; 2]
        && max == [U::MAX; 2]
        && !matches!(style.leaf_sizing, LeafSizing::Block { .. })
    {
        if let Some(src) = source.filter(|s| s.natural_block_is_final()) {
            let saved = memos.as_deref().and_then(|m| m.get(&ctx.node));
            if let Some(m) = saved.filter(|m| {
                m.epoch == epoch
                    && m.env == space.env
                    && m.max_w != NO_LEAF_UNIT
                    && baseline_safe(m.nat_baseline, m.nat_block_cap, None)
            }) {
                let [w, h] = [m.max_w, m.nat_h].map(U::from_raw);
                return Ok(publish(
                    [w + edges[0], h + edges[1]],
                    memo_baseline(m.nat_baseline, h),
                ));
            }
            if let Some([w, h, b]) = src.unwrapped_text().map_err(LayoutRefusal::Leaf)? {
                if w < ZERO || b < ZERO || b > h {
                    return Err(LayoutRefusal::Leaf(LeafFailure::InvalidReply));
                }
                if let Some(memos) = memos.as_deref_mut() {
                    let memo = memos.current(ctx.node, epoch, space.env);
                    (
                        memo.max_w,
                        memo.nat_h,
                        memo.nat_baseline,
                        memo.nat_block_cap,
                    ) = (w.raw(), h.raw(), b.raw(), NO_LEAF_UNIT);
                    if let Some(floor) = src.width_invariant_from().filter(|&f| f < w) {
                        memo.invariant_from = floor.raw();
                    }
                }
                return Ok(publish([w + edges[0], h + edges[1]], Some(b)));
            }
        }
    }
    let mut measure = |constraints| {
        read_memoized(
            source,
            ctx,
            space.env,
            epoch,
            constraints,
            allow_definite_reuse,
            memos.as_deref_mut(),
        )
    };
    let answer = measure(probe)?;
    let simple = !replaced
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
            padding,
            edges,
            min,
            max,
            known,
            authored,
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
            measured = measure(constrained)?;
            let mut revised = offered(&measured);
            revised[axis] = used[axis];
            size = [0, 1].map(|a| known[a].unwrap_or_else(|| clamp(a, revised[a])) + edges[a]);
        }
    }
    let final_known = [0, 1].map(|a| Some(size[a] - edges[a]));
    let baseline = if final_known.map(Option::unwrap) == measured.size {
        measured.baseline
    } else {
        measure(final_known)?.baseline
    };
    Ok(publish(size, baseline))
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
    edges: [U; 2],
    mut min: [U; 2],
    mut max: [U; 2],
    mut known: [Option<U>; 2],
    authored: Option<AspectRatio>,
    mut answer: LeafMetrics,
    _budget: &mut Budget,
) -> Result<FrameAnswer, LayoutRefusal> {
    let calc = ctx.tree.calc_table();
    let replaced = style.leaf_sizing.is_replaced();
    let clamp_bounds = |a: usize, min: [U; 2], max: [U; 2], v: U| v.min(max[a]).max(min[a]);
    let available_inline = space.inline_offer().map(|v| (v - edges[0]).max(ZERO));
    let positioned = matches!(style.position, Position::Absolute | Position::Fixed);
    let natural = answer.ratio.filter(|_| authored.is_none());
    let natural_components = natural
        .filter(|_| replaced)
        .and_then(|ratio| ratio_components(ratio, answer.size));
    let has_ratio = natural.is_some() || authored.is_some();
    let cyclic_inline = intrinsic_query && replaced && space.percent_basis[0].is_none();
    let cyclic_preferred =
        cyclic_inline && !space.ignore_own_size[0] && style.size[0].reads_basis(calc);
    let cyclic_maximum =
        cyclic_inline && !space.ignore_own_bounds[0] && style.max_size[0].reads_basis(calc);
    let round_trip_default = cyclic_preferred && style.size[0].is_percentage_in(calc);
    if replaced && !answer.has_natural_size && has_ratio {
        answer.contributions[0].min_content = ZERO;
        if !style.size[0].reads_basis(calc) {
            answer.contributions[0].max_content = ZERO;
        }
    }
    let ratio_edges = if authored.is_some() && style.ratio_box_sizing() == BoxSizing::BorderBox {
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
    if replaced || style.uses_intrinsic_keyword(0) {
        // Fit the definite inline size before it supplies block limits.
        // Otherwise a constrained block size can determine the inline size.
        let ratio_only = replaced && has_ratio && !answer.has_natural_size;
        let inline_limits = answer.contributions[0].inline_limits(
            style,
            [min[0], max[0]],
            available_inline,
            space.ignore_own_bounds[0],
        );
        let natural_block = || {
            let inline = if ratio_only {
                available_inline.unwrap_or(ZERO)
            } else {
                answer.contributions[0].max_content
            };
            transfer(0, inline.min(inline_limits[1]).max(inline_limits[0]))
        };
        let pending_bounds =
            replaced && !space.ignore_own_bounds[1] && style.has_intrinsic_bounds(1);
        let order: &[usize] = if !replaced {
            &[0]
        } else if known[0].is_some() {
            &[0, 1]
        } else {
            &[1, 0]
        };
        for &axis in order {
            if !style.uses_intrinsic_keyword(axis) {
                continue;
            }
            let available = match space.available[axis] {
                Available::Definite(v) => Some((v - edges[axis]).max(ZERO)),
                Available::MinContent if !replaced => Some(ZERO),
                _ => None,
            };
            let sizes = match (axis, known[1 - axis]) {
                (0, Some(block))
                    if has_ratio
                        && answer.has_natural_size
                        && known[0].is_some()
                        && pending_bounds =>
                {
                    // The block target still depends on the inline fit. Start
                    // with the natural size, then transfer the fitted inline size.
                    let fit = BlockFit {
                        target: Some(block),
                        limits: [min[1], max[1]],
                    };
                    let block = fit.resolve(style, natural_block()?);
                    MinMaxSizes::fixed(transfer(1, block)?)
                }
                (_, Some(other)) if has_ratio => MinMaxSizes::fixed(transfer(1 - axis, other)?),
                // A ratio alone contributes zero during intrinsic measurement.
                // Leave the inline size automatic until layout has an offer.
                (0, None) if ratio_only => continue,
                (0, None) if replaced && has_ratio => {
                    let lower = transfer(1, min[1])?;
                    let upper = if max[1] == U::MAX {
                        U::MAX
                    } else if pending_bounds && style.min_size[1].is_intrinsic_keyword() {
                        transfer(1, max[1].max(natural_block()?))?
                    } else {
                        transfer(1, max[1])?
                    };
                    answer.contributions[0].constrained([lower, upper], None, None)
                }
                (1, None) if has_ratio => MinMaxSizes::fixed(natural_block()?),
                _ => answer.contributions[axis],
            };
            let keyword =
                |value: LengthValue| value.intrinsic_keyword()?.evaluate(sizes, available);
            if !space.ignore_own_bounds[axis] {
                if let Some(v) = keyword(style.min_size[axis]) {
                    min[axis] = min[axis].max(v);
                }
                if let Some(v) = keyword(style.max_size[axis]) {
                    max[axis] = max[axis].min(v);
                }
            }
            // Fit-content text contributes both endpoints until it has an offer.
            // A ratio-only block size follows the used inline size to avoid rounding twice.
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
                        || replaced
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
        && style.automatic_content_minimum(1)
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
    Ok(leaf_fragment(
        ctx, space, style, padding, size, baseline, known[1],
    ))
}

#[inline]
fn leaf_fragment(
    ctx: &StepContext<'_>,
    space: &ConstraintSpace,
    style: &BoxStyle,
    [top, right, bottom, left]: [U; 4],
    size: [U; 2],
    baseline: Option<U>,
    known_block: Option<U>,
) -> FrameAnswer {
    let border = style.padding_edge_inset();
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
    let size = LayoutSize { width, height };
    let scroll = style
        .is_scroll_container()
        .then(|| {
            ScrollContent::default().finish(style, size, space.writing.reversed_physical_axes())
        })
        .flatten();
    FrameAnswer::Layout(ctx.arena.insert(Fragment {
        node: ctx.node,
        key: ctx.key.unwrap(),
        size,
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
        scroll,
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
        proof: if known_block.is_some() && space.fixed[1].is_none_or(|(_, d)| d.0) {
            HeightProof::Definite
        } else {
            HeightProof::Measured
        },
        ..Default::default()
    }))
}

impl SolverFrame for LeafFrame {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        answer(
            self.source.as_deref(),
            &self.space,
            self.intrinsic,
            ctx,
            Epoch(0),
            None,
            budget,
        )
        .map_or_else(FrameStep::Refuse, FrameStep::Finish)
    }
}
