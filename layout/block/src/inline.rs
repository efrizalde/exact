//! A contiguous inline run shares a paragraph and asks the frame stack for its atomics.
use super::{geometry::*, shaper::BatchShaper, *};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use core::task::Poll as Ready;
use exact_layout::no_std_collections::HashMap;
use exact_text::{
    items::{ItemKind, Items},
    lines::{BalancedLines, BreakFilter, LineJob, Preparation, Prepared, Settings},
};

struct Span {
    node: NodeKey,
    next: usize,
    style: Option<usize>,
}
pub(crate) struct Paragraph {
    items: Items,
    minimum_items: Option<Items>,
    styles: alloc::rc::Rc<Vec<TextStyle>>,
    stack: Vec<Span>,
    atomic: Option<(NodeKey, usize)>,
    shrink: Option<(NodeKey, usize)>,
    float: Option<Child>,
    /// Float encountered inside an inline run during an intrinsic query: its
    /// source offset and node key, accumulated into `inline_floats` rather
    /// than emitted as an atomic inline box.
    intrinsic_float: Option<(usize, NodeKey)>,
    /// Intrinsic floats encountered during this paragraph, in source order:
    /// `(source_offset, node, contribution)` so `max-content` sums floats on
    /// the same line with their line text and applies side-aware clearance.
    inline_floats: Vec<(usize, NodeKey, U)>,
    /// Pre-paragraph active float run carried in from preceding block-level
    /// floats, consumed by the first line in `max-content`.
    leading_float_run: [U; 2],
    leading_float_peak: U,
    text_cursor: Option<(NodeKey, usize, usize)>,
    fragments: BTreeMap<NodeKey, FragmentId>,
    arena: FragmentArena,
    piece_indices: HashMap<NodeKey, u32>,
    prepared: Option<Prepared>,
    preparing: Option<(
        Preparation<BatchShaper>,
        alloc::rc::Rc<crate::shaper::PreparationReply>,
    )>,
    job: LineJob,
    min_pass: bool,
    has_varying_atomic: bool,
    min_filter: Option<(usize, usize)>,
    intrinsic_width: U,
    shaper: BatchShaper,
    waiting: bool,
    configured: usize,
    source: usize,
    committed: usize,
    replay: usize,
    start: LayoutPoint,
    initialized: bool,
    bands: bands::Bands,
    indexed: usize,
    emit: Option<crate::line_output::LineOutput>,
    balanced: Option<Box<BalancedLines>>,
    /// By text style index: the inline boxes with block-axis padding or
    /// border that enclose its text, each as the text style that gives its
    /// content area and the padding plus border above and below it.
    box_edges: HashMap<usize, Vec<(usize, [U; 2])>>,
    shifts: Option<crate::line_output::Shifts>,
    /// The `calc()` vertical alignments, renumbered for the paragraph.
    vertical_calc: Vec<CalcExpression>,
    /// Floats with content before them in the paragraph, by source offset:
    /// each enters the exclusion space when the line holding it is broken.
    deferred: alloc::collections::VecDeque<(usize, NodeKey)>,
    /// A deferred float being laid out, and whether the line job restarts
    /// after it.
    placing: Option<(Child, bool)>,
    /// The run was opened by its first box, which it takes whatever follows.
    opener: bool,
    /// In-flow inline content has been met in the run.
    inline_met: bool,
    /// Index of this inline run within its owning block frame.
    run_index: u32,
    /// Default-deny gate (`LLP 1186.004` D3): remains `true` strictly for plain
    /// single-style text runs with zero inline boxes, floats, positioned boxes,
    /// atomics, or `display: contents` nodes.
    plain_cacheable: bool,
    /// Incremental O(1)-per-node digest of visited text node versions/epochs.
    text_digest: u64,
}
pub(crate) enum InlineStep {
    Work(FrameStep),
    Done,
}

/// The inline phase a frame built with inline formatting starts.
/// What a frame with an inline phase keeps between its runs.
#[derive(Default)]
pub(crate) struct Held {
    pub(crate) balance: Option<exact_text::lines::BalancePolicy>,
    /// The look-ahead of the positioned boxes before a run, made and read
    /// only by a frame registered with it.
    pub(crate) lookahead: Option<Box<dyn core::any::Any>>,
}

/// The paragraph of a run that starts at the frame's cursor.
fn start(f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>, text: Option<NodeKey>) -> Paragraph {
    let y = if f.adjoins {
        f.cursor()
    } else {
        f.cursor() + sum(f.pending)
    };
    let run_index = f.inline_run_index;
    f.inline_run_index = f.inline_run_index.wrapping_add(1);
    f.own_text = false;
    f.phase = Phase::Inline;
    let mut p = Paragraph::new(
        ctx,
        point(f.metrics.start.x, y),
        text,
        f.intrinsic(),
        run_index,
    );
    if f.intrinsic() {
        p.leading_float_run = core::mem::take(&mut f.float_run);
        p.leading_float_peak = core::mem::take(&mut f.float_run_peak);
    }
    p
}

pub(crate) fn paragraph(f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>, text: Option<NodeKey>) {
    f.paragraph = Some(Box::new(start(f, ctx, text)));
}

struct ClampedParagraph(Paragraph, core::num::NonZeroU32);

pub(crate) fn clamped_paragraph(
    f: &mut MeasuredBlockFrame,
    ctx: &StepContext<'_>,
    text: Option<NodeKey>,
) {
    let paragraph = start(f, ctx, text);
    f.paragraph = Some(match ctx.tree.paragraph_limit(ctx.node) {
        Some(limit) => Box::new(ClampedParagraph(paragraph, limit)),
        None => Box::new(paragraph),
    });
}

impl InlinePhase for ClampedParagraph {
    fn step(
        &mut self,
        frame: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
        scan: &mut ScanText<'_>,
    ) -> InlineStep {
        let paragraph = &mut self.0;
        if paragraph.emit.is_none() && paragraph.committed == self.1.get() as usize {
            return paragraph.finish_pass(frame, ctx);
        }
        paragraph.step(frame, ctx, budget, scan)
    }
}

impl InlinePhase for Paragraph {
    fn step(
        &mut self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
        scan: &mut ScanText<'_>,
    ) -> InlineStep {
        Paragraph::step(self, f, ctx, budget, scan)
    }
}
impl Paragraph {
    pub fn new(
        ctx: &StepContext<'_>,
        start: LayoutPoint,
        text: Option<NodeKey>,
        intrinsic: bool,
        run_index: u32,
    ) -> Self {
        let mut p = Self {
            items: Preparation::<BatchShaper>::collect_items(ctx.arena.clone()),
            minimum_items: intrinsic
                .then(|| Preparation::<BatchShaper>::collect_items(ctx.arena.clone())),
            styles: alloc::rc::Rc::new(vec![baseline(ctx.tree.text_style(ctx.node))]),
            stack: vec![],
            atomic: None,
            shrink: None,
            float: None,
            intrinsic_float: None,
            inline_floats: Vec::new(),
            leading_float_run: [Z; 2],
            leading_float_peak: Z,
            text_cursor: None,
            fragments: BTreeMap::new(),
            arena: ctx.arena.clone(),
            piece_indices: HashMap::new(),
            prepared: None,
            preparing: None,
            job: LineJob::default(),
            min_pass: false,
            has_varying_atomic: false,
            min_filter: None,
            intrinsic_width: Z,
            shaper: BatchShaper::default(),
            waiting: false,
            configured: 0,
            source: 0,
            committed: 0,
            replay: 0,
            start,
            initialized: false,
            bands: bands::Bands::default(),
            indexed: 0,
            emit: None,
            box_edges: HashMap::new(),
            shifts: None,
            vertical_calc: Vec::new(),
            deferred: Default::default(),
            placing: None,
            balanced: None,
            opener: text.is_none(),
            inline_met: text.is_some(),
            run_index,
            plain_cacheable: true,
            text_digest: 0,
        };
        if let Some(node) = text {
            p.anonymous_text(ctx, node);
        }
        p
    }
    fn text(&mut self, s: &str, style: usize) {
        self.items.push_text(s, self.source, style);
        if let Some(m) = &mut self.minimum_items {
            m.push_text(s, self.source, style)
        }
        self.source += s.len();
    }
    fn push(&mut self, k: ItemKind, style: usize) {
        self.items.push(k.clone(), self.source..self.source, style);
        if let Some(m) = &mut self.minimum_items {
            m.push(k, self.source..self.source, style)
        }
    }
    fn bidi(&mut self, ctx: &StepContext<'_>, n: NodeKey, style: usize, opening: bool) {
        let mode = self.styles[style].unicode_bidi;
        let dir = ctx.tree.style(n).writing.direction;
        self.items
            .push_bidi_edge(mode, dir, opening, self.source, style);
        if let Some(m) = &mut self.minimum_items {
            m.push_bidi_edge(mode, dir, opening, self.source, style)
        }
    }
    fn intern_style(&mut self, style: TextStyle, reusable: bool) -> usize {
        if reusable {
            if self.styles.first() == Some(&style) && !self.box_edges.contains_key(&0) {
                return 0;
            }
            let last = self.styles.len() - 1;
            if last > 0 && self.styles[last] == style && !self.box_edges.contains_key(&last) {
                return last;
            }
        }
        let index = self.styles.len();
        alloc::rc::Rc::make_mut(&mut self.styles).push(style);
        index
    }

    fn anonymous_text(&mut self, ctx: &StepContext<'_>, node: NodeKey) {
        let style = if node == ctx.node {
            0
        } else {
            self.intern_style(baseline(ctx.tree.text_style(node)), true)
        };
        if style != 0 {
            self.plain_cacheable = false;
        }
        let (_, version, _) = ctx.tree.text_source(node);
        self.text_digest = crate::inline_cache::mix_text_node(
            self.text_digest,
            node,
            ctx.tree.epoch(node),
            version,
        );
        self.text_cursor = Some((node, 0, style));
    }
    fn next_node(
        &mut self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        scan: &mut ScanText<'_>,
    ) -> Result<FlowChild, LayoutRefusal> {
        if let Some(top) = self.stack.last_mut() {
            let n = ctx.tree.children(top.node).get(top.next).copied();
            top.next += 1;
            return Ok(n.map_or(FlowChild::End, FlowChild::Box));
        }
        Ok(match f.peek(ctx, scan) {
            FlowChild::Box(n) => {
                // A positioned box of either level is in the run whose
                // in-flow inline content stands before it or follows it:
                // its hypothetical static box sits on a line (CSS 2.2
                // §10.3.7).
                let s = ctx.tree.style(n);
                let opened = positioned(s) && core::mem::take(&mut self.opener);
                let kept = self.inline_met && f.applies(BlockRule::InlineBeforePlaceKeepsIt);
                let mut placed = positioned(s) && (opened || kept);
                let decided = kept || (opened && (f.follows.is_some() || f.inline_place(s)));
                if positioned(s) && !decided {
                    // The look-ahead decides, reading a sibling a step; a
                    // frame registered without it refuses the box by name.
                    let Some(follows) = f.follows else {
                        return Err(LayoutRefusal::UnlinkedSolver("place"));
                    };
                    let Some(follows) = follows(f, ctx) else {
                        return Ok(FlowChild::Advanced);
                    };
                    placed = follows;
                }
                let keep_float = f.intrinsic()
                    && !positioned(s)
                    && s.float != FloatSide::None
                    && self.inline_met;
                if !is_inline(s) && !placed && !keep_float && s.display != Display::None {
                    return Ok(FlowChild::End);
                }
                self.inline_met |= is_inline(s);
                f.bump();
                FlowChild::Box(n)
            }
            FlowChild::Text(n) => {
                self.inline_met = true;
                FlowChild::Text(n)
            }
            other => other,
        })
    }
    fn collect(
        &mut self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        scan: &mut ScanText<'_>,
    ) -> Result<Option<FrameStep>, UnitDiagnostic> {
        if let Some((n, at, style)) = self.text_cursor.take() {
            let s = ctx.tree.text(n);
            let end = s.floor_char_boundary((at + 1024).min(s.len()));
            self.text(&s[at..end], style);
            if end < s.len() {
                self.text_cursor = Some((n, end, style));
            }
            return Ok(Some(FrameStep::Continue));
        }
        if let Some((at, n)) = self.intrinsic_float.take() {
            let FrameAnswer::Intrinsic(v) = ctx.child.unwrap().unwrap() else {
                unreachable!()
            };
            let outer = f.intrinsic_child_contribution(ctx, n, v)?;
            f.intrinsics.min_content = f.intrinsics.min_content.max(outer.min_content);
            self.inline_floats.push((at, n, outer.max_content));
            return Ok(Some(FrameStep::Continue));
        }
        if let Some(mut float) = self.float.take() {
            let step = float.step(f, ctx);
            if matches!(f.phase, Phase::Children) {
                f.phase = Phase::Inline
            } else {
                self.float = Some(float)
            }
            return Ok(Some(step));
        }
        if let Some((n, style)) = self.shrink.take() {
            let parent_writing = ctx.tree.style(ctx.node).writing;
            let intr = match ctx.child.unwrap().unwrap() {
                FrameAnswer::Intrinsic(intr) => intr,
                FrameAnswer::Layout(id) => {
                    let sz = ctx.arena.with(id, |frag| {
                        logical::logical_size(parent_writing, frag.size)[0]
                    });
                    MinMaxSizes::fixed(sz)
                }
            };
            let mut space = f.child_space(ctx, n);
            space.new_formatting_context = true;
            let child_style = ctx.tree.style(n);
            let m = sides(
                child_style.margin,
                space.percent_basis[0],
                ctx.tree.calc_table(),
            )?;
            let lm = logical::LogicalMargins::from_physical(parent_writing, m);
            if !logical::is_orthogonal(parent_writing, child_style.writing) {
                let offer = match space.available[0] {
                    Available::Definite(w) => w - lm.inline_low - lm.inline_high,
                    Available::MinContent => intr.min_content,
                    Available::MaxContent => intr.max_content,
                };
                space.fixed[0] = Some((
                    intr.max_content.min(offer).max(intr.min_content),
                    Definite(false),
                ));
            }
            self.atomic = Some((n, style));
            return Ok(Some(f.ask_box(ctx, n, space)));
        }
        if let Some((n, style)) = self.atomic.take() {
            let (sizes, h, base) = match ctx.child.unwrap().expect("completed atomic child answer")
            {
                FrameAnswer::Layout(id) => {
                    let s = ctx.tree.style(n);
                    let parent = ctx.tree.style(ctx.node);
                    let parent_writing = parent.writing;
                    let m = sides(s.margin, f.metrics.inner(0), ctx.tree.calc_table())?;
                    let lm = logical::LogicalMargins::from_physical(parent_writing, m);
                    let (frag_size, baselines) = ctx.arena.with(id, |a| (a.size, a.baselines));
                    let [width, height] = logical::logical_size(parent_writing, frag_size);
                    f.hold(ctx, id);
                    self.fragments.insert(n, id);
                    let h = height + lm.block_start + lm.block_end;
                    let mode = parent_writing.mode;
                    let baseline = if mode == s.writing.mode && s.overflow == [Overflow::Visible; 2]
                    {
                        super::alignment_baseline(s.display, baselines)
                    } else {
                        None
                    };
                    let base = match baseline {
                        Some(v) => logical::line_offset(mode, h, lm.block_start + v),
                        None if parent.text_orientation.uses_central_baseline(mode) => {
                            // The midpoint truncates from the left. Line-over
                            // is on the right in both vertical writing modes.
                            h - U::from_raw(h.raw() / 2)
                        }
                        None => h,
                    };
                    let outer = MinMaxSizes::fixed(width + lm.inline_low + lm.inline_high);
                    (outer, h, base)
                }
                FrameAnswer::Intrinsic(v) => (f.intrinsic_child_contribution(ctx, n, v)?, Z, Z),
            };
            let kind = |width| ItemKind::AtomicInline {
                node: n,
                width,
                height: h,
                baseline: base,
                vertical_align: self.styles[style].vertical_align,
                out_of_flow: false,
            };
            self.items
                .push(kind(sizes.max_content), self.source..self.source + 1, style);
            if sizes.min_content != sizes.max_content {
                self.has_varying_atomic = true;
            }
            if let Some(m) = &mut self.minimum_items {
                m.push(kind(sizes.min_content), self.source..self.source + 1, style)
            }
            self.source += 1;
        }
        let next = match self.next_node(f, ctx, scan) {
            Ok(next) => next,
            Err(refusal) => return Ok(Some(FrameStep::Refuse(refusal))),
        };
        let node = match next {
            FlowChild::Box(n) => Some(n),
            FlowChild::Text(n) => {
                self.anonymous_text(ctx, n);
                return Ok(Some(FrameStep::Continue));
            }
            FlowChild::Advanced => return Ok(Some(FrameStep::Continue)),
            FlowChild::End => None,
        };
        if let Some(n) = node {
            // Strict default-deny (`LLP 1186.004` D3): any element child
            // (inline box, float, positioned box, atomic, display: contents,
            // or display: none) disables plain single-style PreparedCore caching.
            self.plain_cacheable = false;
            let s = ctx.tree.style(n);
            if s.display == Display::None {
                return Ok(Some(FrameStep::Continue));
            }
            if s.display == Display::Contents {
                if !ctx.tree.text(n).is_empty() {
                    self.anonymous_text(ctx, n);
                }
                self.stack.push(Span {
                    node: n,
                    next: 0,
                    style: None,
                });
                return Ok(Some(FrameStep::Continue));
            }
            let mut text_style = ctx.tree.text_style(n).clone();
            if let VerticalAlign::Length(LengthValue::Calc(id)) = text_style.vertical_align {
                // The text engine resolves one linear entry against the line
                // height. Other calculation trees need the owning table.
                if ctx.tree.calc_table().get(id).fraction.is_infinite() {
                    return Ok(Some(FrameStep::Refuse(LayoutRefusal::UnlinkedSolver(
                        "vertical-align calculation tree",
                    ))));
                }
                let at = CalcId(self.vertical_calc.len() as u32);
                self.vertical_calc.push(*ctx.tree.calc_table().get(id));
                text_style.vertical_align = VerticalAlign::Length(LengthValue::Calc(at));
            }
            if positioned(s) {
                if !f.intrinsic() {
                    if let Err(refusal) = f.place_alignment(ctx, n) {
                        return Ok(Some(FrameStep::Refuse(refusal)));
                    }
                }
                // Its zero-width place can separate two intrinsic contributions.
                let style = self.intern_style(text_style, true);
                self.push(
                    ItemKind::AtomicInline {
                        node: n,
                        width: Z,
                        height: Z,
                        baseline: Z,
                        vertical_align: VerticalAlign::Baseline,
                        out_of_flow: f.applies(BlockRule::SpaceBeforePlaceTrails),
                    },
                    style,
                );
                return Ok(Some(FrameStep::Continue));
            }
            if s.float != FloatSide::None {
                if f.intrinsic() {
                    self.intrinsic_float = Some((self.source, n));
                    return Ok(Some(f.ask_intrinsic(ctx, n)));
                }
                // A float is placed no higher than the line holding it
                // (CSS 2 §9.5.1): one after content waits for its line.
                if self.source > 0 {
                    self.deferred.push_back((self.source, n));
                } else {
                    self.float = Some(Child::new(f, ctx, n)?);
                }
                return Ok(Some(FrameStep::Continue));
            }
            let reusable = s.display != Display::Inline || ctx.tree.has_measured_leaf(n);
            let style = self.intern_style(text_style, reusable);
            if s.display != Display::Inline || ctx.tree.has_measured_leaf(n) {
                let parent_writing = ctx.tree.style(ctx.node).writing;
                if f.intrinsic() {
                    self.atomic = Some((n, style));
                    return Ok(Some(f.ask_intrinsic(ctx, n)));
                }
                let parallel = !logical::is_orthogonal(parent_writing, s.writing);
                if parallel && s.size[0] == LengthValue::Auto && !s.leaf_sizing.is_replaced() {
                    self.shrink = Some((n, style));
                    return Ok(Some(f.ask_intrinsic(ctx, n)));
                }
                self.atomic = Some((n, style));
                let mut space = f.child_space(ctx, n);
                space.new_formatting_context = true;
                if parallel && s.leaf_sizing.is_replaced() {
                    if let Available::Definite(width) = space.available[0] {
                        let m = sides(s.margin, space.percent_basis[0], ctx.tree.calc_table())?;
                        let lm = logical::LogicalMargins::from_physical(parent_writing, m);
                        space.available[0] =
                            Available::Definite((width - lm.inline_low - lm.inline_high).max(Z));
                    }
                }
                return Ok(Some(f.ask_box(ctx, n, space)));
            }
            let basis = f.metrics.inner(0);
            let calc = ctx.tree.calc_table();
            let p = sides(s.padding, basis, calc)?;
            let m = sides(s.margin, basis, calc)?;
            let start = |sides: LayoutSides| match s.writing.direction {
                Direction::Ltr => sides.left,
                Direction::Rtl => sides.right,
            };
            self.bidi(ctx, n, style, true);
            self.push(
                ItemKind::InlineBoxStart {
                    node: n,
                    direction: s.writing.direction,
                    continuation: false,
                    padding_start: start(p),
                    border_start: start(s.border),
                    margin_start: start(m),
                    vertical_align: self.styles[style].vertical_align,
                    paint_only: culled(ctx, n, p, m)?,
                },
                style,
            );
            // vertical-align is not inherited: the box shifts its text.
            let mut text = style;
            if self.styles[style].vertical_align != VerticalAlign::Baseline {
                text = self.styles.len();
                let inherited = baseline(&self.styles[style]);
                alloc::rc::Rc::make_mut(&mut self.styles).push(inherited);
            }
            // An inline box's border box extends its content area by its
            // block-axis padding and border (CSS Inline 3 §5, CSS Overflow 3
            // §2.2).
            // An enclosing box's edges extend the content inside it too.
            let mut chain = self
                .stack
                .iter()
                .rev()
                .find_map(|span| span.style)
                .and_then(|outer| self.box_edges.get(&outer))
                .cloned()
                .unwrap_or_default();
            let edges = [p.top + s.border.top, p.bottom + s.border.bottom];
            if edges != [Z; 2] {
                chain.push((text, edges));
            }
            if !chain.is_empty() {
                self.box_edges.insert(style, chain.clone());
                self.box_edges.insert(text, chain);
            }
            self.text_cursor = Some((n, 0, text));
            self.stack.push(Span {
                node: n,
                next: 0,
                style: Some(style),
            });
            Ok(Some(FrameStep::Continue))
        } else if let Some(top) = self.stack.pop() {
            let Some(style) = top.style else {
                return Ok(Some(FrameStep::Continue));
            };
            let s = ctx.tree.style(top.node);
            let basis = f.metrics.inner(0);
            let calc = ctx.tree.calc_table();
            let end = |sides: LayoutSides| match s.writing.direction {
                Direction::Ltr => sides.right,
                Direction::Rtl => sides.left,
            };
            self.push(
                ItemKind::InlineBoxEnd {
                    node: top.node,
                    padding_end: end(sides(s.padding, basis, calc)?),
                    border_end: end(s.border),
                    margin_end: end(sides(s.margin, basis, calc)?),
                },
                style,
            );
            self.bidi(ctx, top.node, style, false);
            Ok(Some(FrameStep::Continue))
        } else {
            self.initialized = true;
            Ok(None)
        }
    }
    fn request(&mut self, ctx: &StepContext<'_>) -> InlineStep {
        self.waiting = true;
        InlineStep::Work(self.shaper.batch(ctx.node))
    }
    pub fn step(
        &mut self,
        f: &mut MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
        scan: &mut ScanText<'_>,
    ) -> InlineStep {
        if let Some((mut float, restart)) = self.placing.take() {
            let step = float.step(f, ctx);
            if matches!(f.phase, Phase::Children) {
                f.phase = Phase::Inline;
                if restart {
                    // Break again from the paragraph start, replaying the
                    // committed lines, with the float in the exclusions.
                    if let Some(p) = &self.prepared {
                        self.job = p.job();
                    }
                    self.balanced = None;
                    self.replay = self.committed;
                }
            } else {
                self.placing = Some((float, restart));
            }
            return InlineStep::Work(step);
        }
        if let Some(output) = &mut self.emit {
            let shifts = self.shifts.get_or_insert_with(Default::default);
            match shifts.advance(f, ctx, self.prepared.as_ref().unwrap()) {
                Ok(true) => (),
                Ok(false) => return InlineStep::Work(FrameStep::Continue),
                Err(error) => return InlineStep::Work(error.into()),
            }
            match output.step(
                f,
                ctx,
                &self.fragments,
                &mut self.piece_indices,
                self.prepared.as_ref().unwrap(),
                &self.box_edges,
                self.shifts.as_ref().unwrap(),
                &mut self.shaper,
                budget,
            ) {
                Ok(true) => self.emit = None,
                Ok(false) => (),
                Err(error) => return InlineStep::Work(error.into()),
            }
            return InlineStep::Work(FrameStep::Continue);
        }
        if !self.initialized {
            match self.collect(f, ctx, scan) {
                Ok(Some(step)) => return InlineStep::Work(step),
                Err(error) => return InlineStep::Work(error.into()),
                Ok(None) => (),
            }
        }
        if self.configured < self.styles.len() {
            if self.configured == 0 {
                let style = ctx.tree.style(ctx.node);
                self.shaper.vertical_orientation = style
                    .writing
                    .mode
                    .is_vertical()
                    .then_some(style.text_orientation);
                self.shaper.services = f.font_services.take();
                self.shaper.releases = Some(ctx.arena.clone());
            }
            self.configured = self.shaper.configure(
                &self.styles,
                self.configured,
                f.space.env,
                ctx.tree.epoch(ctx.node),
            );
            if self.configured < self.styles.len() {
                return InlineStep::Work(FrameStep::Continue);
            }
        }
        if self.waiting {
            if let Some((_, io)) = &self.preparing {
                if !io.receive(ctx.shaping) {
                    return InlineStep::Work(FrameStep::Continue);
                }
            } else {
                self.shaper.deliver(ctx.shaping);
            }
            self.waiting = false;
        }
        if let Some((mut cursor, mut kept)) = self.min_filter.take() {
            let p = self.prepared.as_mut().unwrap();
            if p.switch_to_min_intrinsic_step(&mut cursor, &mut kept, budget) {
                self.job = p.job();
            } else {
                self.min_filter = Some((cursor, kept));
            }
            return InlineStep::Work(FrameStep::Continue);
        }
        if self.prepared.is_none() {
            let cache_key = self.cache_key(f, ctx);
            if self.preparing.is_none() {
                if (f.has_content || f.preceding_block)
                    && self.styles[0]
                        .properties
                        .as_ref()
                        .is_some_and(|p| p.indent != TextIndent::default())
                {
                    return InlineStep::Work(FrameStep::Refuse(LayoutRefusal::UnlinkedSolver(
                        "text-indent",
                    )));
                }
                let settings = Settings {
                    width: f.metrics.inner(0).unwrap_or(match f.space.available[0] {
                        Available::MinContent => Z,
                        _ => U::MAX,
                    }),
                    direction: ctx.tree.style(ctx.node).writing.direction,
                    vertical_calc: self.vertical_calc.as_slice().into(),
                    #[cfg(debug_assertions)]
                    omitted: f.omitted_place(),
                    ..Default::default()
                };
                let cached = cache_key.and_then(|key| {
                    ctx.inline_cache?
                        .with_if_present::<crate::inline_cache::PreparedCoreCache, _>(|cache| {
                            cache.get(key)
                        })
                        .flatten()
                        .filter(|core| {
                            core.styles.as_slice() == self.styles.as_slice()
                                && core.direction == settings.direction
                                && core.itemization.boxes.is_empty()
                        })
                });
                if let Some(core) = cached {
                    let resolved = match Prepared::resolve_settings(
                        &self.styles,
                        settings,
                        f.metrics.inner(0),
                        Some(ctx.tree.calc_table()),
                    ) {
                        Ok(s) => s,
                        Err(reason) => return InlineStep::Work(FrameStep::Refuse(reason)),
                    };
                    let mut p = Prepared::from_core(core, resolved, BreakFilter::Layout);
                    if f.intrinsic() {
                        p.set_filter(if self.min_pass {
                            BreakFilter::MinContent
                        } else {
                            BreakFilter::MaxContent
                        });
                    }
                    let _ = core::mem::take(&mut self.items);
                    let _ = self.minimum_items.take();
                    self.prepared = Some(p);
                } else {
                    let items = if self.min_pass {
                        self.minimum_items.take().unwrap()
                    } else {
                        core::mem::take(&mut self.items)
                    };
                    let io = alloc::rc::Rc::new(crate::shaper::PreparationReply::new(
                        ctx.node,
                        ctx.arena.clone(),
                    ));
                    self.shaper.preparation = Some(io.clone());
                    let job = Preparation::new(
                        items,
                        self.styles.clone(),
                        settings,
                        core::mem::take(&mut self.shaper),
                        f.metrics.inner(0),
                        ctx.tree.calc_table(),
                        f.intrinsic().then_some(if self.min_pass {
                            Available::MinContent
                        } else {
                            Available::MaxContent
                        }),
                        ctx.arena.clone(),
                    );
                    match job {
                        Ok(job) => self.preparing = Some((job, io)),
                        Err(reason) => return InlineStep::Work(FrameStep::Refuse(reason)),
                    }
                }
            }
            if self.prepared.is_none() {
                let (job, io) = self.preparing.as_mut().unwrap();
                let Ready::Ready(result) = job.step(budget) else {
                    if let Some(request) = io.take_post() {
                        self.waiting = true;
                        return InlineStep::Work(request);
                    }
                    return InlineStep::Work(FrameStep::Continue);
                };
                self.preparing = None;
                let (p, shaper) = match result {
                    Ok(pair) => pair,
                    Err(reason) => return InlineStep::Work(FrameStep::Refuse(reason)),
                };
                if shaper.undefined_metrics {
                    return InlineStep::Work(UnitDiagnostic::NanInput.into());
                }
                self.shaper = shaper;
                self.shaper.preparation = None;
                self.piece_indices.reserve(
                    p.itemization
                        .boxes
                        .len()
                        .saturating_sub(self.piece_indices.len()),
                );
                if let Some((key, slot)) = cache_key.zip(ctx.inline_cache) {
                    if p.shape_failure.is_none()
                        && ctx.provisional.is_none()
                        && p.styles.len() == 1
                        && p.itemization.boxes.is_empty()
                    {
                        let evicted = slot.with_or_init(
                            crate::inline_cache::PreparedCoreCache::default,
                            |cache| cache.insert(key, p.core.clone()),
                        );
                        if !evicted.is_empty() {
                            ctx.arena.retire_values(evicted);
                        }
                    }
                }
                self.prepared = Some(p);
            }
        }
        let p = self.prepared.as_ref().unwrap();
        let origin = translate(f.origin(), self.start);
        if let Some(&rect) = f.rects().get(self.indexed) {
            self.bands.add(rect);
            self.indexed += 1;
            return InlineStep::Work(FrameStep::Continue);
        }
        // A zero-width line's one interval is the float band's edge whichever
        // resolver is linked: a shape resolver has no interval of width zero.
        let rects = f.rects();
        let bands = |top: U, bottom: U| match f.shape_bands {
            Some(policy) if p.settings.width > Z => {
                policy(rects, origin, top, bottom, p.settings.width)
            }
            _ => self
                .bands
                .free(origin, top, bottom, p.settings.width, p.settings.direction),
        };
        let policy = f
            .held
            .as_ref()
            .and_then(|held| held.downcast_ref::<Held>())
            .and_then(|held| held.balance)
            .filter(|_| {
                !f.intrinsic() && self.styles[0].text_wrap == TextWrap::Balance && rects.is_empty()
            });
        let result = if let Some(policy) = policy {
            self.balanced.get_or_insert_with(Default::default).next(
                p,
                &mut self.shaper,
                policy,
                budget,
            )
        } else if rects.is_empty() {
            self.job.next(p, &mut self.shaper, None, budget)
        } else {
            // Inspect one band at a time. A word that fits no segment can start
            // at the next float bottom, even midway through the previous strut.
            let old = self.job.block;
            let mut probe = Budget::new(budget.remaining.min(1));
            let result = self.job.next(p, &mut self.shaper, Some(&bands), &mut probe);
            budget.charge(probe.spent);
            if result.is_pending() && self.job.block > old {
                if let Some(next) = self.bands.next_bottom(origin.y + old) {
                    self.job.block = next - origin.y;
                }
            }
            result
        };
        if !self.shaper.pending.is_empty() {
            return self.request(ctx);
        }
        match result {
            Ready::Pending => InlineStep::Work(FrameStep::Continue),
            Ready::Ready(Some(line)) => {
                if self.replay > 0 {
                    self.replay -= 1;
                } else if let Some(&(_, node)) = self.deferred.front().filter(|&&(at, _)| {
                    !f.intrinsic()
                        && at >= line.source.start
                        && (at < line.source.end || at == line.source.end && !line.forced)
                }) {
                    self.deferred.pop_front();
                    match Child::new(f, ctx, node) {
                        Ok(child) => self.placing = Some((child, true)),
                        Err(error) => return InlineStep::Work(error.into()),
                    }
                } else {
                    self.committed += 1;
                    if f.intrinsic() {
                        let width = if self.min_pass {
                            p.minimum_line_width(&line)
                        } else {
                            line.max_content_used
                        };
                        let indent = if self.committed == 1 {
                            p.settings.indent
                        } else {
                            Z
                        };
                        if !self.min_pass {
                            let float_width = self.inline_line_float_width(
                                ctx,
                                line.source.start,
                                line.source.end,
                                !line.forced,
                            );
                            self.intrinsic_width =
                                self.intrinsic_width.max(indent + width + float_width);
                        } else {
                            self.intrinsic_width = self.intrinsic_width.max(indent + width);
                        }
                    } else {
                        #[cfg(debug_assertions)]
                        {
                            budget.layout_work.line_boxes += 1;
                        }
                        // An overfull line stays aligned to the start edge of
                        // its paragraph's resolved base, whatever `text-align`
                        // says (CSS Text 3 §6.1). A right-to-left start is the
                        // right end of the line's own offer.
                        let inline_shift = if p.line_direction(&line) == Direction::Rtl {
                            let offer = if rects.is_empty() {
                                p.settings.width
                            } else {
                                bands(line.block, line.block + line.height)
                                    .first()
                                    .map_or(p.settings.width, |&(_, right)| right)
                            };
                            (offer - line.origin - line.used).min(Z)
                        } else {
                            Z
                        };
                        // Only positioned boxes' places: no glyph, no forced
                        // break, no box of its own on the line.
                        let placeholders = f.applies(BlockRule::PlaceholderPhantomLine)
                            && !line.forced
                            && line.glyphs.is_empty()
                            && !line.atomics.is_empty()
                            && line
                                .atomics
                                .iter()
                                .all(|a| !self.fragments.contains_key(&a.node))
                            && line.pieces.iter().all(|piece| piece.atomic.is_some());
                        let direction = p.line_direction(&line);
                        self.emit = Some(crate::line_output::LineOutput::new(
                            f,
                            line,
                            self.start,
                            inline_shift,
                            placeholders,
                            direction,
                        ));
                    }
                }
                InlineStep::Work(FrameStep::Continue)
            }
            Ready::Ready(None) if !self.deferred.is_empty() => {
                let (_, node) = self.deferred.pop_front().unwrap();
                match Child::new(f, ctx, node) {
                    Ok(child) => self.placing = Some((child, false)),
                    Err(error) => return InlineStep::Work(error.into()),
                }
                InlineStep::Work(FrameStep::Continue)
            }
            Ready::Ready(None) => self.finish_pass(f, ctx),
        }
    }

    fn cache_key(
        &self,
        f: &MeasuredBlockFrame,
        ctx: &StepContext<'_>,
    ) -> Option<crate::inline_cache::PreparedCacheKey> {
        #[cfg(debug_assertions)]
        if f.omitted_place().is_some() {
            return None;
        }
        if !self.plain_cacheable
            || self.styles.len() != 1
            || !self.box_edges.is_empty()
            || !self.vertical_calc.is_empty()
            || !self.deferred.is_empty()
            || !self.fragments.is_empty()
            || self.has_varying_atomic
        {
            return None;
        }
        Some(crate::inline_cache::PreparedCacheKey {
            block_node: ctx.node,
            run_index: self.run_index,
            block_epoch: ctx.tree.epoch(ctx.node),
            text_digest: self.text_digest,
            source_len: self.source,
            env_revision: f.space.env.0,
            direction: ctx.tree.style(ctx.node).writing.direction,
            tab_size_bits: 0x4020_0000_0000_0000, // default 8.0 tab-size; CSS tab-size is checked via `styles[0]`
        })
    }

    fn inline_line_float_width(
        &mut self,
        ctx: &StepContext<'_>,
        line_start: usize,
        line_end: usize,
        include_end: bool,
    ) -> U {
        let dir = ctx.tree.style(ctx.node).writing.direction;
        let mut run = if self.committed <= 1 {
            core::mem::take(&mut self.leading_float_run)
        } else {
            [Z; 2]
        };
        let mut peak = if self.committed <= 1 {
            core::mem::take(&mut self.leading_float_peak)
        } else {
            Z
        };
        peak = peak.max(run[0] + run[1]);
        let mut next = 0usize;
        while let Some(&(at, node, max_outer)) = self.inline_floats.get(next) {
            let on_line = at >= line_start && (at < line_end || (at == line_end && include_end));
            if !on_line {
                if at < line_start {
                    next += 1;
                    continue;
                }
                break;
            }
            let style = ctx.tree.style(node);
            let clear_left = clears(style.clear, true, dir);
            let clear_right = clears(style.clear, false, dir);
            if (clear_left && run[0] > Z) || (clear_right && run[1] > Z) {
                let sum = run[0] + run[1];
                if clear_left {
                    run[0] = Z;
                }
                if clear_right {
                    run[1] = Z;
                }
                peak = if run == [Z; 2] && clear_left && clear_right {
                    Z
                } else {
                    peak.max(sum)
                };
            }
            let side = usize::from(!left(style.float, dir));
            run[side] = run[side] + max_outer;
            peak = peak.max(run[0] + run[1]);
            next += 1;
        }
        if next > 0 {
            self.inline_floats.drain(..next);
        }
        peak
    }

    fn finish_pass(&mut self, f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>) -> InlineStep {
        if f.intrinsic() && !self.min_pass {
            if self.committed == 0 {
                // Paragraph produced no lines (e.g. only floats or collapsible space):
                // flush any leading + inline floats without text.
                let float_width = self.inline_line_float_width(ctx, 0, usize::MAX, true);
                self.intrinsic_width = self.intrinsic_width.max(float_width);
            } else if !self.inline_floats.is_empty() {
                let float_width = self.inline_line_float_width(ctx, 0, usize::MAX, true);
                self.intrinsic_width = self.intrinsic_width.max(float_width);
            }
            f.intrinsics.max_content = f.intrinsics.max_content.max(self.intrinsic_width);
            self.min_pass = true;
            self.intrinsic_width = Z;
            self.committed = 0;
            self.shifts = None;
            if self.has_varying_atomic {
                self.prepared = None;
                self.job = LineJob::default();
            } else {
                self.min_filter = Some((0, 0));
            }
            InlineStep::Work(FrameStep::Continue)
        } else {
            if f.intrinsic() {
                f.intrinsics.min_content = f.intrinsics.min_content.max(self.intrinsic_width);
            }
            f.font_services = self.shaper.services.take();
            InlineStep::Done
        }
    }
}
/// A box with no padding, border or margin on any side, not positioned,
/// none of whose inline children has an inline margin, another font or a
/// shifted baseline, generates no box of its own: its rectangles are its
/// contents' (the pinned browser's culled-inline controls).
fn culled(
    ctx: &StepContext<'_>,
    n: NodeKey,
    padding: LayoutSides,
    margin: LayoutSides,
) -> Result<bool, UnitDiagnostic> {
    let s = ctx.tree.style(n);
    if padding != LayoutSides::default()
        || s.border != LayoutSides::default()
        || margin != LayoutSides::default()
        || s.position != Position::Static
    {
        return Ok(false);
    }
    let font = &ctx.tree.text_style(n).font;
    for &child in ctx.tree.children(n) {
        let c = ctx.tree.style(child);
        if c.display != Display::Inline || ctx.tree.has_measured_leaf(child) {
            continue;
        }
        let text = ctx.tree.text_style(child);
        let [left, right] = [c.margin[3], c.margin[1]];
        let zero = |v: LengthValue| match v {
            LengthValue::Px(px) => px == 0.,
            LengthValue::Percent(p) => p == 0.,
            LengthValue::Auto => true,
            _ => false,
        };
        if !zero(left)
            || !zero(right)
            || text.font != *font
            || text.vertical_align != VerticalAlign::Baseline
        {
            return Ok(false);
        }
    }
    Ok(true)
}
fn baseline(style: &TextStyle) -> TextStyle {
    TextStyle {
        vertical_align: VerticalAlign::Baseline,
        ..style.clone()
    }
}

impl Drop for Paragraph {
    fn drop(&mut self) {
        self.preparing = None;
        self.prepared = None;
        if self.styles.len() > 8 {
            if let Ok(styles) = alloc::rc::Rc::try_unwrap(core::mem::replace(
                &mut self.styles,
                alloc::rc::Rc::new(Vec::new()),
            )) {
                self.arena.retire_values(styles);
            }
        }
        self.arena
            .retire_values(core::mem::take(&mut self.fragments));
    }
}
