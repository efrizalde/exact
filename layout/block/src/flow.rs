use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

enum Stage {
    Clear,
    Intrinsic,
    Band,
    Layout,
    Receive,
    Export,
}
enum InlineFit {
    Child,
    /// A definite block size asks for the automatic content minimum only.
    Measure(Option<U>),
    MeasureAlignment,
    AlignTo(U),
    FitContent(U),
    Stretch,
}
type Assumption = (U, Option<ExclusionSpaceId>, bool);

pub(super) struct Child {
    node: NodeKey,
    stage: Stage,
    space: ConstraintSpace,
    m: LayoutSides,
    strut: MarginStrut,
    bfc: bool,
    float: bool,
    adjoins: bool,
    clearance: Option<U>,
    /// The box clears a float on its side, whether or not it moves.
    clears: bool,
    base: U,
    y: U,
    x: U,
    scan: usize,
    l: U,
    r: U,
    next: Option<U>,
    required: U,
    inline_fit: InlineFit,
    inline_limits: [U; 2],
    probe_height: U,
    assumed: Option<Assumption>,
    attempts: usize,
    export_origin: LayoutPoint,
    exports: Vec<ExclusionRect>,
    /// The box's inline alignment and whether it is safe (CSS Box
    /// Alignment 3 §6.1); none for `normal` and `stretch`.
    justify: Option<(SelfPosition, bool)>,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SelfPosition {
    Start,
    Center,
    End,
}
/// Block and static alignment rules, linked only by a frame built with them
/// (`BlockFrame::with_block_alignment`).
pub(crate) struct Alignment {
    pub(crate) block: fn(&BoxStyle, &BoxStyle) -> Option<(SelfPosition, bool)>,
    /// The static rectangle in physical axes, given the parent's inline size.
    pub(crate) positioned: fn(&BoxStyle, &BoxStyle, U) -> Option<StaticPositionRect>,
}
pub(crate) static ALIGNMENT: Alignment = Alignment {
    block: block_justify,
    positioned: static_rectangle,
};

/// The inline span is the parent's content box. The block position is a
/// point. Only the containing block knows the space on either side of it.
fn static_rectangle(child: &BoxStyle, parent: &BoxStyle, width: U) -> Option<StaticPositionRect> {
    use StaticAlignment as A;
    let writing = parent.writing;
    let inline = usize::from(writing.mode.is_vertical());
    let block = 1 - inline;
    let justify = match resolved_alignment(child, parent) {
        GridAlignment::Left { safe } => Some((SelfPosition::Start, safe)),
        GridAlignment::Right { safe } => Some((SelfPosition::End, safe)),
        value => self_position(value, inline, writing, child.writing),
    };
    let position = self_position(
        abspos_self_alignment(child, 1),
        block,
        writing,
        child.writing,
    );
    if justify.is_none() && position.is_none() {
        return None;
    }
    // Positions follow the parent. Overflow safety follows the child's own
    // axes and excludes a safe value supplied by justify-items.
    let mut inline_safe = child.grid_item.justify_self != GridAlignment::default()
        && justify.is_some_and(|(_, safe)| safe);
    let mut block_safe = position.is_some_and(|(_, safe)| safe);
    if logical::is_orthogonal(writing, child.writing) {
        core::mem::swap(&mut inline_safe, &mut block_safe);
    }
    let reverse = writing.reversed_physical_axes();
    let mut align = reverse.map(|reversed| if reversed { A::Far } else { A::Near });
    if let Some((edge, _)) = justify {
        align[inline] = match (edge, reverse[inline], inline_safe) {
            (SelfPosition::Center, false, true) => A::SafeCenterNear,
            (SelfPosition::Center, true, true) => A::SafeCenterFar,
            (SelfPosition::Center, ..) => A::Center,
            (SelfPosition::Start, ..) => align[inline],
            (SelfPosition::End, false, true) => A::SafeFar,
            (SelfPosition::End, true, true) => A::SafeNear,
            (SelfPosition::End, false, false) => A::Far,
            (SelfPosition::End, true, false) => A::Near,
        };
    }
    align[block] = match position.map(|(edge, _)| (edge, block_safe)) {
        Some((SelfPosition::Center, false)) => A::SpaceCenter,
        Some((SelfPosition::Center, true)) => A::SafeSpaceCenter,
        Some((SelfPosition::End, false)) => A::SpaceEnd,
        Some((SelfPosition::End, true)) => A::SafeSpaceEnd,
        Some((SelfPosition::Start, true)) => A::SafeSpaceStart,
        _ => align[block],
    };
    Some(StaticPositionRect {
        size: physical_size(writing, [width, Z]),
        align,
    })
}

pub(super) fn alignment_offset((position, safe): (SelfPosition, bool), spare: U) -> U {
    match position {
        _ if safe && spare < Z => Z,
        SelfPosition::Start => Z,
        SelfPosition::Center => U::from_raw(spare.raw() / 2),
        SelfPosition::End => spare,
    }
}

/// Whether a box asks its block container for an inline position, or a
/// positioned box for a block-axis one: a frame without the alignment rules
/// refuses it by name.
#[inline(never)]
pub fn requests_alignment(child: &BoxStyle, parent: &BoxStyle) -> bool {
    !child.rendered_legend
        && (!plain_align(child.grid_item.justify_self)
            || !plain_align(parent.grid_container.justify_items)
            || positioned(child) && !plain_align(child.grid_item.align_self))
}
/// `justify-self` of an in-flow block-level box, `auto` taking its parent's
/// `justify-items`, in the parent's inline direction. An aligned box fits its
/// content; auto inline margins then place it instead of the alignment, and
/// `baseline` falls back to `start`.
fn block_justify(child: &BoxStyle, parent: &BoxStyle) -> Option<(SelfPosition, bool)> {
    if positioned(child) || child.float != FloatSide::None {
        return None;
    }
    self_position(
        resolved_alignment(child, parent),
        usize::from(parent.writing.mode.is_vertical()),
        parent.writing,
        child.writing,
    )
}

pub(super) fn self_position(
    alignment: GridAlignment,
    physical: usize,
    parent: Writing,
    child: Writing,
) -> Option<(SelfPosition, bool)> {
    use GridAlignment as G;
    use SelfPosition::{Center, End, Start};
    let parent_rev = parent.reversed_physical_axes()[physical];
    let child_rev = child.reversed_physical_axes()[physical];
    let same = parent_rev == child_rev;
    let side = |start: bool| if start { Start } else { End };
    Some(match alignment {
        G::Standard(a) | G::Safe(a) => (
            match a {
                AlignSelf::Start | AlignSelf::FlexStart | AlignSelf::Baseline => Start,
                AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::LastBaseline => End,
                AlignSelf::Center => Center,
                _ => return None,
            },
            matches!(alignment, G::Safe(_)),
        ),
        G::SelfStart { safe } => (side(same), safe),
        G::SelfEnd { safe } => (side(!same), safe),
        G::Left { safe } => (side(!parent_rev), safe),
        G::Right { safe } => (side(parent_rev), safe),
    })
}
fn resolved_alignment(child: &BoxStyle, parent: &BoxStyle) -> GridAlignment {
    let own = child.grid_item.justify_self;
    if own == GridAlignment::Standard(AlignSelf::Auto) {
        parent.grid_container.justify_items
    } else {
        own
    }
}
/// Whether a block carries an alignment: its own or its parent's inline
/// alignment, a block-axis `align-self` or a `text-align` other than start.
/// Read only by a development frame that leaves out the rule that such a
/// block's margins adjoin as any block's do.
fn aligned(s: &BoxStyle, text: &TextStyle, justify: Option<(SelfPosition, bool)>) -> bool {
    justify.is_some() || !plain_align(s.grid_item.align_self) || text.text_align != TextAlign::Start
}
impl Child {
    pub fn new(
        f: &MeasuredBlockFrame,
        ctx: &StepContext<'_>,
        node: NodeKey,
    ) -> Result<Self, UnitDiagnostic> {
        let s = ctx.tree.style(node);
        let has_content = || !ctx.tree.children(node).is_empty() || !ctx.tree.text(node).is_empty();
        let mut space = f.child_space(ctx, node);
        let parent_style = ctx.tree.style(ctx.node);
        let parent_writing = parent_style.writing;
        let m = block_margins(s, space.padding_basis(), ctx.tree.calc_table())?;
        let lm = logical::LogicalMargins::from_physical(parent_writing, m);
        let float = s.float != FloatSide::None;
        let strut = if float {
            MarginStrut::default()
        } else {
            margin(f.pending, lm.block_start)
        };
        let adjoins = f.adjoins && !float;
        let base = f.cursor();
        let y = if adjoins { base } else { base + sum(strut) };
        let justify = if s.rendered_legend {
            // Chrome uses the legend's text-align, ignoring justify-self
            // and the fieldset's justify-items. Overflow keeps inline-start.
            let rtl = parent_writing.direction == Direction::Rtl;
            let edge = match ctx.tree.text_style(node).text_align {
                TextAlign::Center => SelfPosition::Center,
                TextAlign::Right if !rtl => SelfPosition::End,
                TextAlign::Left if rtl => SelfPosition::End,
                _ => SelfPosition::Start,
            };
            Some((edge, true))
        } else {
            f.justify.and_then(|rules| (rules.block)(s, parent_style))
        };
        let orthogonal = space.orthogonal_flow;
        let block = usize::from(!orthogonal);
        if !float && !f.separate && s.uses_stretch(block) {
            space.stretch_fit[block] =
                f.metrics
                    .flow_block_fit(space.percent_basis[block], lm.block_start, lm.block_end);
        }
        // Replaced elements, orthogonal flows, and measured controls have an independent flow box.
        let bfc = separate(s)
            || orthogonal
            || ctx.tree.has_measured_leaf(node)
            || !f.applies(BlockRule::AlignedBlockMargins)
                && aligned(s, ctx.tree.text_style(node), justify);
        space.new_formatting_context = bfc;
        let shrink = float || justify.is_some();
        let band = bfc && !float && !f.rects().is_empty() && s.uses_stretch(0);
        let automatic = !orthogonal && s.size[0] == LengthValue::Auto;
        let stretch = automatic
            && !shrink
            && (band
                || s.has_intrinsic_bounds(0)
                || s.aspect_ratio.is_some()
                || s.leaf_sizing.is_replaced())
            && resolved_alignment(s, parent_style) == GridAlignment::Standard(AlignSelf::Stretch);
        if automatic && (s.has_intrinsic_bounds(0) || band) {
            if shrink {
                space.auto_inline = AutoInline::FitContent;
            } else if stretch {
                space.auto_inline = AutoInline::Stretch;
            }
        }
        // An orthogonal child or one with intrinsic keywords fits its own
        // limits. Its raw content size cannot rule out a float band.
        let need_metrics =
            (shrink || !f.rects().is_empty()) && !orthogonal && !s.uses_intrinsic_keyword(0);
        // Ordinary LTR placement starts at the margin edge regardless of the box width.
        let placement_uses_width = || {
            justify.is_some()
                || parent_writing.direction == Direction::Rtl
                || parent_writing
                    .axis_sides(0)
                    .iter()
                    .any(|&i| s.margin[i] == LengthValue::Auto)
        };
        let (required, inline_fit, inline_limits, probe_height) =
            if stretch && (!s.has_intrinsic_bounds(0) || s.leaf_sizing.is_replaced()) {
                // Explicit alignment fills the band before ratio transfer. A stretch
                // minimum takes the whole offer even when a maximum is smaller.
                let calc = ctx.tree.calc_table();
                let edges = box_edges(s, space.padding_basis(), calc)?[0];
                let mut limits = space.border_limits(s, 0, edges, calc)?;
                if s.min_size[0].is_stretch() {
                    limits = [edges, U::MAX];
                } else if s.max_size[0].is_stretch() {
                    limits[1] = U::MAX;
                }
                (limits[0], InlineFit::Stretch, limits, Z)
            } else if !bfc
                && space.stretch_fit[1].is_some()
                && (lm.block_start != Z || lm.block_end != Z)
                && s.aspect_ratio.is_some()
                && s.size[0].is_auto_or_intrinsic()
                && placement_uses_width()
            {
                (Z, InlineFit::MeasureAlignment, [Z, U::MAX], Z)
            } else if need_metrics {
                let mut measure = space.clone();
                measure.available[0] = Available::MaxContent;
                let fit_band = band && space.auto_inline == AutoInline::FitContent;
                if band {
                    // An aligned box needs its content range before the band
                    // supplies a maximum. Only an independent minimum can reject it.
                    let unbounded = fit_band && !s.min_size[0].is_stretch();
                    measure.stretch_fit[0] = Some(if unbounded { U::MAX } else { Z });
                }
                let metrics = Metrics::new(s, &measure, ctx.tree.calc_table())?;
                let fit = if !shrink {
                    InlineFit::Child
                } else if !float
                    && metrics.grows[0]
                    && s.uses_stretch(1)
                    && !ctx.tree.has_measured_leaf(node)
                    && has_content()
                {
                    InlineFit::Measure(metrics.size[1])
                } else {
                    metrics.size[0]
                        .filter(|_| !fit_band || !metrics.grows[0])
                        .map_or(InlineFit::Measure(None), InlineFit::FitContent)
                };
                (
                    metrics.size[0].unwrap_or(metrics.min[0]),
                    fit,
                    [metrics.clamp(0, U::MIN), metrics.clamp(0, U::MAX)],
                    metrics.size[1].unwrap_or(Z),
                )
            } else {
                (Z, InlineFit::Child, [Z, U::MAX], Z)
            };
        let mut child = Self {
            node,
            stage: Stage::Clear,
            space,
            m,
            strut,
            bfc,
            float,
            adjoins,
            clearance: None,
            clears: false,
            base,
            y,
            x: Z,
            scan: 0,
            l: Z,
            r: Z,
            next: None,
            required,
            inline_fit,
            inline_limits,
            probe_height,
            assumed: None,
            attempts: 0,
            export_origin: LayoutPoint::default(),
            exports: vec![],
            justify,
        };
        if matches!(child.inline_fit, InlineFit::MeasureAlignment) && !has_content() {
            child.align_ratio(ctx, None)?;
        }
        Ok(child)
    }
    // An adjoining block aligns to its fit before margin collapse. Its
    // border box uses the final stretch fit. Both use one content range.
    fn align_ratio(
        &mut self,
        ctx: &StepContext<'_>,
        content: Option<MinMaxSizes>,
    ) -> Result<(), UnitDiagnostic> {
        let style = ctx.tree.style(self.node);
        let calc = ctx.tree.calc_table();
        let mut space = self.space;
        if self.justify.is_some() {
            space.auto_inline = AutoInline::FitContent;
        }
        let m = logical::LogicalMargins::from_physical(style.writing, self.m);
        let offer = space.percent_basis[0].map(|v| (v - m.inline_low - m.inline_high).max(Z));
        let fit = |mut probe: ConstraintSpace| {
            probe.available[0] = Available::MaxContent;
            let metrics = Metrics::new(style, &probe, calc)?;
            probe.available[0] = offer.map_or(Available::MaxContent, Available::Definite);
            let sizes = content.unwrap_or_else(|| MinMaxSizes::fixed(metrics.edges[0]));
            metrics.fit_inline(style, &probe, calc, sizes)
        };
        let (used, definite) = fit(space)?;
        space.stretch_fit[1] = None;
        self.inline_fit = InlineFit::AlignTo(fit(space)?.0);
        self.space.fixed[0] = Some((used, Definite(definite)));
        Ok(())
    }

    fn offer_width(&mut self, child: &BoxStyle, parent: &BoxStyle, width: U) {
        if !self.space.orthogonal_flow {
            if self.float || matches!(self.space.available[0], Available::Definite(_)) {
                self.space.available[0] = Available::Definite(width);
                if matches!(self.inline_fit, InlineFit::Stretch) {
                    let [min, max] = self.inline_limits;
                    self.space.fixed[0] = Some((width.min(max).max(min), Definite(true)));
                }
            }
        } else if !self.float
            && child.size[1] == LengthValue::Auto
            && resolved_alignment(child, parent) == GridAlignment::Standard(AlignSelf::Stretch)
            && parent
                .writing
                .axis_sides(0)
                .iter()
                .all(|&side| child.margin[side] != LengthValue::Auto)
        {
            self.space.fixed[1] = Some((width, Definite(true)));
        }
    }
    fn reset_band(&mut self, f: &MeasuredBlockFrame) {
        self.scan = 0;
        self.l = f.metrics.start.x;
        self.r = self.l + f.metrics.inner(0).unwrap_or(U::MAX);
        self.next = None;
        self.stage = Stage::Band;
    }
    // The first probe and the check at the child's actual height must
    // use the same exclusion edges. Only floats include block margins.
    fn fit_band(&mut self, f: &mut MeasuredBlockFrame, lm: logical::LogicalMargins) {
        let origin = f.origin();
        let start = if self.float { lm.block_start } else { Z };
        let height = if self.float {
            self.probe_height + start + lm.block_end
        } else {
            self.probe_height
        };
        let y = origin.y + self.y - start;
        #[cfg(debug_assertions)]
        {
            f.exclusion_visits += 1;
        }
        let ex = f.extras.as_deref().unwrap();
        debug_assert_eq!(ex.indexed_edges, ex.rects.len());
        let bands = &ex.exclusion_bands;
        let [l, r] = bands.edges(y, y + height.max(U::from_raw(1)));
        let low = f.metrics.start.x;
        let high = low + f.metrics.inner(0).unwrap_or(U::MAX);
        self.l = l.map_or(low, |v| low.max(v - origin.x));
        self.r = r.map_or(high, |v| high.min(v - origin.x));
        if l.is_some() || r.is_some() {
            self.next = bands.next_bottom(y).map(|end| end - origin.y + start);
        }
    }
    fn band_capacity(&self, lm: logical::LogicalMargins) -> U {
        let width = self.r - self.l;
        if self.float {
            (width - lm.inline_low - lm.inline_high).max(Z)
        } else {
            width.max(Z)
        }
    }
    /// The border box must avoid floats, but its margins may overlap them.
    fn band_offer(&self, f: &MeasuredBlockFrame, lm: logical::LogicalMargins) -> [U; 3] {
        let (low, high) = if self.float || self.next.is_none() {
            (lm.inline_low, lm.inline_high)
        } else {
            let start = f.metrics.start.x;
            let end = start + f.metrics.inner(0).unwrap_or(U::MAX);
            (
                (lm.inline_low - (self.l - start)).max(Z),
                (lm.inline_high - (end - self.r)).max(Z),
            )
        };
        // Floor the available margin box before removing the signed margins.
        let available = (self.r - self.l - low - high)
            .max(Z - lm.inline_low - lm.inline_high)
            .max(Z);
        [low, high, available]
    }
    /// CSS 2 §10.3.3: auto inline margins share the space the band leaves,
    /// never below zero, and the offset runs from the container's
    /// inline-start edge, the right one when its direction is rtl.
    fn inline_offset(&self, f: &MeasuredBlockFrame, ctx: &StepContext<'_>, width: U) -> U {
        let s = ctx.tree.style(self.node);
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let rtl = parent_writing.direction == Direction::Rtl
            && f.applies(BlockRule::RightToLeftPlacement);
        if f.metrics.inner(0).is_none() {
            return self.x;
        }
        let [lo_idx, hi_idx] = parent_writing.axis_sides(0);
        let lm = logical::LogicalMargins::from_physical(parent_writing, self.m);
        let [low, high, available] = self.band_offer(f, lm);
        let auto = |i: usize| s.margin[i] == LengthValue::Auto;
        let (start, start_auto, end_auto) = if rtl {
            (high, auto(hi_idx), auto(lo_idx))
        } else {
            (low, auto(lo_idx), auto(hi_idx))
        };
        let width = match self.inline_fit {
            InlineFit::AlignTo(estimate) => estimate,
            _ => width,
        };
        let spare = if start_auto {
            available - width
        } else {
            (self.r - self.l).max(Z) - width - lm.inline_low - lm.inline_high
        };
        let start = match (start_auto, end_auto, self.justify) {
            (true, true, _) => U::from_raw(spare.raw() / 2).max(Z),
            (true, false, _) => spare.max(Z),
            (false, false, Some(justify)) => start + alignment_offset(justify, spare),
            _ => start,
        };
        if rtl {
            // A box narrower than its padding, borders and gutters keeps its
            // inline-end content edge where those edges put it, left of the
            // clamped content box (CSS 2 §10.3.3 measures from that edge).
            let end = match f.metrics.size[0] {
                Some(w) if w < f.metrics.edges[0] && self.r == self.l => {
                    self.l + w - f.metrics.edges[0]
                }
                _ => self.r,
            };
            end - start - width
        } else {
            self.l + start
        }
    }
    fn answer(&mut self, f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>) -> FrameStep {
        let FrameAnswer::Layout(id) = ctx.child.unwrap().expect("completed block child answer")
        else {
            unreachable!()
        };
        let (
            frag_size,
            frag_bfc_block_offset,
            frag_exclusions_out,
            frag_self_collapsing,
            frag_proof,
            frag_baselines,
            frag_end_margin_strut,
        ) = ctx.arena.with(id, |frag| {
            (
                frag.size,
                frag.bfc_block_offset,
                frag.exclusions_out,
                frag.self_collapsing,
                frag.proof,
                frag.baselines,
                frag.end_margin_strut,
            )
        });
        let style = ctx.tree.style(self.node);
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let lm = logical::LogicalMargins::from_physical(parent_writing, self.m);
        let [child_inline, child_block] = logical::logical_size(parent_writing, frag_size);
        let has_rects = !f.rects().is_empty();
        if self.bfc && child_block > self.probe_height && has_rects {
            let previous = (self.l, self.r);
            self.probe_height = child_block;
            self.fit_band(f, lm);
            if (self.l, self.r) != previous {
                self.reset_band(f);
                return FrameStep::Continue;
            }
        }
        // CSS 2 §9.5. A float fits its margin box. An in-flow formatting
        // context must keep its aligned border box clear of the floats.
        let x = if self.float {
            if !left(style.float, parent_writing.direction) {
                self.x = self.r - lm.inline_high - child_inline;
            }
            self.x
        } else {
            self.inline_offset(f, ctx, child_inline)
        };
        if let Some(next) = self.next {
            let start = f.metrics.start.x;
            let end = start + f.metrics.inner(0).unwrap_or(U::MAX);
            if child_inline > self.band_capacity(lm)
                || !self.float
                    && ((self.l > start && x < self.l)
                        || (self.r < end || self.r < self.l)
                            && x + child_inline > self.r.max(self.l))
            {
                self.required = self.required.max(child_inline);
                self.y = next;
                self.reset_band(f);
                return FrameStep::Continue;
            }
        }
        let origin = f.origin();
        let mut lead = sum(self.strut);
        if !self.bfc && self.assumed.is_none() {
            lead = frag_bfc_block_offset.unwrap_or(lead)
        }
        let mut offset = if self.bfc {
            self.y
        } else if self.adjoins {
            self.base
        } else if self.assumed.is_some() {
            frag_bfc_block_offset.expect("resolved float placement") - origin.y
        } else {
            (self.base + lead).max(self.clearance.unwrap_or(U::MIN))
        };
        if !self.bfc {
            if let (Some(floor), Some(at)) = (f.space.clearance_floor, f.space.bfc_offset) {
                offset = offset.max(floor - at.y);
            }
        }
        if !self.bfc && has_rects {
            let empty_leaf = ctx.tree.children(self.node).is_empty()
                && ctx.tree.text(self.node).is_empty()
                && !ctx.tree.has_measured_leaf(self.node);
            if !empty_leaf {
                let produced = (origin.y + offset, frag_exclusions_out, frag_self_collapsing);
                if self.assumed != Some(produced) {
                    self.attempts += 1;
                    let bands = f
                        .extras
                        .as_deref()
                        .map_or(0, |e| e.rects.len().saturating_mul(2))
                        + 1;
                    let limit = bands + 2;
                    debug_assert!(self.attempts < limit, "float layout did not converge");
                    if self.attempts < limit {
                        if self.adjoins && self.assumed.is_none() {
                            f.resolved_leading = lead
                        }
                        self.assumed = Some(produced);
                        self.space.bfc_offset = Some(point(origin.x + self.x, produced.0));
                        self.stage = Stage::Layout;
                        return FrameStep::Continue;
                    }
                }
            }
        }
        let (block_offset, advance) = if style.rendered_legend {
            let border = ctx.tree.style(ctx.node).border;
            let start = logical::physical_axis_sides(parent_writing, border)[1][0];
            f.metrics.reserve_legend(start, child_block)
        } else {
            (offset, child_block)
        };
        let p = point(x, block_offset);
        let mut visual = p;
        if style.position == Position::Relative {
            let basis = f.child_percent_basis();
            let calc = ctx.tree.calc_table();
            let shift = match relative_offset(style.inset, basis, parent_writing, calc) {
                Ok(shift) => shift,
                Err(error) => return error.into(),
            };
            visual = translate(p, logical::physical_shift_to_logical(parent_writing, shift));
        }
        f.place(ctx, id, visual);
        let parent_padding = f.metrics.padding;
        if !parent_writing.mode.is_vertical() {
            if let Some(scroll) = f.scroll_content_mut() {
                let margin = if frag_self_collapsing && !self.float {
                    LayoutSides {
                        top: Z,
                        bottom: Z,
                        ..self.m
                    }
                } else {
                    self.m
                };
                scroll.include_flow(
                    p,
                    frag_size,
                    margin,
                    parent_padding,
                    parent_writing.reversed_physical_axes(),
                );
            }
        }
        f.width = f
            .width
            .max(self.x + child_inline + lm.inline_high - f.metrics.start.x);
        if self.float {
            let rect = LayoutRect {
                x: origin.x + p.x - lm.inline_low,
                y: origin.y + p.y - lm.block_start,
                width: (child_inline + lm.inline_low + lm.inline_high).max(Z),
                height: (child_block + lm.block_start + lm.block_end).max(Z),
            };
            let ex = f.extras();
            let side = if left(style.float, parent_writing.direction) {
                FloatSide::Left
            } else {
                FloatSide::Right
            };
            let side_idx = usize::from(side != FloatSide::Left);
            let bottom = rect.y + rect.height;
            ex.clear_bottom[side_idx] =
                Some(ex.clear_bottom[side_idx].map_or(bottom, |b| b.max(bottom)));
            ex.rects.push(ExclusionRect { rect, side });
            ex.float_bottom = ex.float_bottom.max(rect.y + rect.height - origin.y);
            ex.float_top = Some(rect.y - origin.y);
            ex.dirty_exclusions = true;
        } else {
            if f.independent {
                let inner_w = f.metrics.inner(0).unwrap_or(Z);
                let left_edge = f.metrics.start.x;
                f.independent = ctx.arena.with(id, |frag| {
                    super::resume::child_placed_ok(frag, style, self.m, x, inner_w, left_edge)
                });
            }
            f.measured &= frag_proof != HeightProof::Unproved;
            if !style.rendered_legend && parent_writing.mode == style.writing.mode {
                let last = super::alignment_baseline(style.display, frag_baselines);
                f.baseline(frag_baselines.first, last, visual.y);
            }
            // A self-collapsing box that clears a float, moved or not, ends
            // the collapse at its border edge (the pinned browser's margins
            // seeds 10142 and 10374).
            let cleared = self.clearance.is_some() || self.clears;
            if frag_self_collapsing && !cleared {
                f.pending = margin(join(self.strut, frag_end_margin_strut), lm.block_end);
                if self.adjoins {
                    f.leading = f.pending;
                    f.resolved_leading = sum(f.leading);
                }
            } else {
                if self.adjoins && self.assumed.is_none() {
                    f.resolved_leading = lead;
                }
                f.has_content = true;
                f.adjoins = false;
                // A self-collapsing box with clearance has its border edge at
                // the clearance. The margins collapsed through it (its own top
                // and its descendants') are measured back from that edge, and
                // they and its bottom margin follow it collapsed together
                // (CSS 2 §8.3.1; the pinned browser's cleared-empty-block
                // controls and margins seed 10094).
                f.cleared_end_margin = frag_self_collapsing && cleared;
                f.cursor = f
                    .cursor
                    .add_unit(offset - self.base)
                    .add_unit(advance)
                    .sub_unit(if f.cleared_end_margin {
                        sum(frag_end_margin_strut)
                    } else {
                        Z
                    });
                f.pending = margin(frag_end_margin_strut, lm.block_end);
            }
            if !self.bfc && frag_exclusions_out != self.space.exclusions {
                if let Some(e) = frag_exclusions_out {
                    self.exports = ctx.arena.exclusions(e).rects.into_vec();
                    self.scan = if self.space.exclusions.is_some() {
                        f.rects().len()
                    } else {
                        0
                    };
                    self.export_origin = translate(origin, p);
                    self.stage = Stage::Export;
                    return FrameStep::Continue;
                }
            }
        }
        f.phase = Phase::Children;
        FrameStep::Continue
    }
    pub fn step(&mut self, f: &mut MeasuredBlockFrame, ctx: &StepContext<'_>) -> FrameStep {
        let s = ctx.tree.style(self.node);
        let parent_writing = ctx.tree.style(ctx.node).writing;
        let lm = logical::LogicalMargins::from_physical(parent_writing, self.m);
        let origin = f.origin();
        match self.stage {
            Stage::Clear => {
                if matches!(self.inline_fit, InlineFit::MeasureAlignment) {
                    self.stage = Stage::Intrinsic;
                    let mut probe = self.space;
                    probe.ignore_own_size[0] = true;
                    probe.ignore_own_bounds[0] = true;
                    return MeasuredBlockFrame::intrinsic_question(ctx, self.node, &probe);
                }
                if !self.float && self.justify.is_none() && f.rects().is_empty() {
                    self.l = f.metrics.start.x;
                    self.r = self.l + f.metrics.inner(0).unwrap_or(U::MAX);
                    let available = (self.r - self.l - lm.inline_low - lm.inline_high).max(Z);
                    self.offer_width(s, ctx.tree.style(ctx.node), available);
                    self.x = self.l + lm.inline_low;
                    if !self.bfc {
                        self.space.exclusions = f.exclusion_id(ctx);
                        self.space.clearance_floor = f.space.clearance_floor;
                        self.space.margin_strut = self.strut;
                    }
                    self.stage = Stage::Receive;
                    return f.ask_box(ctx, self.node, self.space.clone());
                }
                if s.clear != ClearSide::None {
                    if let Some(ex) = f.extras.as_deref() {
                        let clear_left = clears(s.clear, true, parent_writing.direction);
                        let clear_right = clears(s.clear, false, parent_writing.direction);
                        for (want, max_bottom) in [
                            (clear_left, ex.clear_bottom[0]),
                            (clear_right, ex.clear_bottom[1]),
                        ] {
                            if want {
                                if let Some(abs_bottom) = max_bottom {
                                    self.clears = true;
                                    let bottom = abs_bottom - origin.y;
                                    if bottom > self.y {
                                        self.clearance =
                                            Some(self.clearance.map_or(bottom, |v| v.max(bottom)));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(clear) = self.clearance {
                    self.y = clear;
                    self.adjoins = false;
                }
                if self.float {
                    let float_top = f.extras.as_deref().and_then(|e| e.float_top);
                    self.y = (self.base + if f.adjoins { Z } else { sum(f.pending) })
                        .max(self.clearance.unwrap_or(U::MIN))
                        .max(float_top.unwrap_or(U::MIN))
                        + lm.block_start;
                }
                if let InlineFit::Measure(block) = self.inline_fit {
                    self.stage = Stage::Intrinsic;
                    let mut probe = self.space;
                    probe.fixed[1] = block.map(|v| (v, Definite(true)));
                    probe.ignore_own_bounds[0] = !self.float
                        && (s.uses_stretch(0)
                            || s.uses_stretch(1)
                                && s.aspect_ratio.is_some()
                                && !s.leaf_sizing.is_replaced());
                    return MeasuredBlockFrame::intrinsic_question(ctx, self.node, &probe);
                }
                self.reset_band(f);
            }
            Stage::Intrinsic => {
                let FrameAnswer::Intrinsic(v) = ctx.child.unwrap().unwrap() else {
                    unreachable!("an intrinsic width query returns the content range")
                };
                if matches!(self.inline_fit, InlineFit::MeasureAlignment) {
                    if let Err(e) = self.align_ratio(ctx, Some(v)) {
                        return e.into();
                    }
                    self.stage = Stage::Clear;
                    return FrameStep::Continue;
                }
                let [min, max] = self.inline_limits;
                self.required = self.required.max(v.min_content.clamp(min, max));
                self.inline_fit = InlineFit::FitContent(
                    if matches!(self.inline_fit, InlineFit::Measure(Some(_))) {
                        self.required
                    } else {
                        v.max_content.clamp(min, max)
                    },
                );
                self.reset_band(f)
            }
            Stage::Band => {
                if self.bfc && !f.rects().is_empty() {
                    let ex = f.extras.as_deref_mut().unwrap();
                    if ex.indexed_edges < ex.rects.len() {
                        let end = (ex.indexed_edges + 16).min(ex.rects.len());
                        for i in ex.indexed_edges..end {
                            ex.exclusion_bands.add(ex.rects[i]);
                        }
                        ex.indexed_edges = end;
                        if ex.indexed_edges < ex.rects.len() {
                            #[cfg(debug_assertions)]
                            {
                                f.exclusion_visits += 1;
                            }
                            return FrameStep::Continue;
                        }
                    }
                    self.fit_band(f, lm);
                }
                let [low, high, available] = self.band_offer(f, lm);
                let axis = usize::from(self.space.orthogonal_flow);
                if !self.float && s.uses_stretch(axis) {
                    self.space.stretch_fit[axis] = self.next.map(|_| available);
                }
                let mut required = self.required;
                if !self.float
                    && matches!(self.inline_fit, InlineFit::FitContent(_))
                    && self.space.auto_inline == AutoInline::FitContent
                {
                    if s.max_size[0].is_stretch() {
                        required = required.min(available.max(self.inline_limits[0]));
                    }
                    if s.min_size[0].is_stretch() {
                        required = required.max(available);
                    }
                }
                // A later float can close an inverted band. A gap of exactly
                // zero still accepts a box whose fitted width is zero.
                let closed = !self.float
                    && self.r < self.l
                    && f.extras
                        .as_deref()
                        .and_then(|e| e.float_top)
                        .is_some_and(|top| top > self.y);
                if closed || required > self.band_capacity(lm) {
                    if let Some(next) = self.next {
                        self.y = next;
                        self.reset_band(f);
                        return FrameStep::Continue;
                    }
                }
                // Earlier floats narrow the space for placing a float,
                // while its width still resolves against the containing block.
                let offer = if self.float {
                    (f.metrics.inner(0).unwrap_or(U::MAX) - low - high).max(Z)
                } else {
                    available
                };
                let width = match self.inline_fit {
                    InlineFit::FitContent(preferred) => preferred.min(offer).max(required),
                    _ => offer,
                };
                if matches!(self.inline_fit, InlineFit::FitContent(_))
                    && s.size[0] == LengthValue::Auto
                {
                    if s.display.is_grid_like() {
                        self.space.auto_inline = AutoInline::FitContent;
                    }
                    self.space.fixed[0] = Some((width.max(self.inline_limits[0]), Definite(true)))
                }
                self.offer_width(s, ctx.tree.style(ctx.node), width);
                self.x = self.l + low;
                if !self.bfc {
                    let empty_leaf = !f.rects().is_empty()
                        && ctx.tree.children(self.node).is_empty()
                        && ctx.tree.text(self.node).is_empty()
                        && !ctx.tree.has_measured_leaf(self.node);
                    self.space.exclusions = if empty_leaf {
                        None
                    } else {
                        f.exclusion_id(ctx)
                    };
                    self.space.clearance_floor = if let Some(clearance) = self.clearance {
                        Some((origin.y + clearance).max(f.space.clearance_floor.unwrap_or(U::MIN)))
                    } else {
                        f.space.clearance_floor
                    };
                    self.space.margin_strut = if self.clearance.is_some() {
                        margin(MarginStrut::default(), lm.block_start)
                    } else {
                        self.strut
                    };
                }
                self.stage = Stage::Layout
            }
            Stage::Layout => {
                self.stage = Stage::Receive;
                return f.ask_box(ctx, self.node, self.space.clone());
            }
            Stage::Receive => return self.answer(f, ctx),
            Stage::Export => {
                if let Some(mut e) = self.exports.get(self.scan).copied() {
                    self.scan += 1;
                    if self.space.exclusions.is_none() {
                        let p = self.export_origin;
                        e.rect.x = e.rect.x + p.x;
                        e.rect.y = e.rect.y + p.y;
                    }
                    let ex = f.extras();
                    ex.float_bottom = ex.float_bottom.max(e.rect.y + e.rect.height - origin.y);
                    ex.float_top = Some(ex.float_top.unwrap_or(U::MIN).max(e.rect.y - origin.y));
                    let side_idx = usize::from(e.side != FloatSide::Left);
                    let bottom = e.rect.y + e.rect.height;
                    ex.clear_bottom[side_idx] =
                        Some(ex.clear_bottom[side_idx].map_or(bottom, |b| b.max(bottom)));
                    ex.rects.push(e);
                    ex.dirty_exclusions = true;
                } else {
                    f.phase = Phase::Children;
                }
            }
        }
        FrameStep::Continue
    }
}

#[cfg(all(test, debug_assertions))]
mod work_seed {
    use super::*;
    use alloc::rc::Rc;

    /// Restarts a linear scan of every exclusion at each band probe, as a
    /// scan without the interval index would.
    struct Rescan {
        frame: BlockFrame,
        seeded: bool,
    }

    impl SolverFrame for Rescan {
        fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            let held = budget.remaining.saturating_sub(1);
            budget.remaining -= held;
            let probing = matches!(self.frame.flow.phase, Phase::Flow)
                && self
                    .frame
                    .flow
                    .child
                    .as_ref()
                    .is_some_and(|c| c.bfc && matches!(c.stage, Stage::Band));
            if self.seeded && probing {
                let mut visits = 0u32;
                for e in self.frame.flow.rects() {
                    core::hint::black_box(e.rect);
                    visits += 1;
                }
                self.frame.flow.exclusion_visits += visits;
            }
            let step = self.frame.step(ctx, budget);
            budget.remaining += held;
            step
        }
    }

    fn leaf() -> LeafMetrics {
        let px = |v: i32| U::from_raw(v * 64);
        LeafMetrics {
            size: [px(80), px(10)],
            has_natural_size: true,
            contributions: [
                MinMaxSizes {
                    min_content: px(20),
                    max_content: px(80),
                },
                MinMaxSizes {
                    min_content: px(10),
                    max_content: px(10),
                },
            ],
            ratio: None,
            baseline: None,
        }
    }

    /// Exclusion probes of `n` stacked floats followed by `n` measured blocks
    /// too wide to sit beside them.
    fn probes(n: usize, seeded: bool) -> (u32, U) {
        let px = |v: f32| LengthValue::Px(v);
        let mut tree = SimpleTree::default();
        let root = tree.insert(
            None,
            BoxStyle {
                display: Display::Block,
                size: [px(100.), LengthValue::Auto],
                ..Default::default()
            },
        );
        for _ in 0..n {
            let float = BoxStyle {
                display: Display::Block,
                float: FloatSide::Left,
                size: [px(60.), px(10.)],
                ..Default::default()
            };
            tree.insert(Some(root), float);
        }
        for _ in 0..n {
            let node = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Block,
                    ..Default::default()
                },
            );
            tree.set_measured_leaf(node, tree.epoch(node), Some(Rc::new(leaf())))
                .unwrap();
        }
        let mut registry = SolverRegistry::new(block_factory);
        registry.register_measured_leaves();
        let registry = registry.with_configured_factory(move |q| {
            let frame = BlockFrame::new(&q.kind);
            let rescan = Rescan { frame, seeded };
            (q.solver == Solver::Block).then(|| Ok(Box::new(rescan) as Box<dyn SolverFrame>))
        });
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, registry);
        let available = [
            Available::Definite(U::from_raw(100 * 64)),
            Available::MaxContent,
        ];
        job.start(
            root,
            ConstraintSpace::root(available, EnvRevision(1)),
            Solver::Block,
        )
        .unwrap();
        let mut visits = 0;
        loop {
            let mut budget = Budget::new(8);
            let poll = job.step(&mut budget);
            visits += budget.layout_work.exclusion_visits;
            match poll {
                Poll::Done(accepted) => {
                    return (visits, job.arena().get(accepted.root).size.height);
                }
                Poll::Yielded => (),
                other => panic!("{other:?}"),
            }
        }
    }

    /// Each float and each measured block probes the index at most twice,
    /// and the first block once more for each float bottom it passes:
    /// at most 5n probes for n floats and n blocks, at two sizes eightfold
    /// apart. Rescanning every rectangle at each probe is refused.
    #[test]
    fn band_probes_are_linear_in_floats_and_measured_blocks() {
        for n in [8, 64] {
            let start = std::time::Instant::now();
            let (visits, height) = probes(n, false);
            println!(
                "{n} floats and blocks: {visits} probes, {:?}",
                start.elapsed()
            );
            // The blocks stack below the floats.
            assert_eq!(height, U::from_raw((10 * n + 10 * n) as i32 * 64));
            let bound = 5 * n as u32;
            assert!(visits <= bound, "{n}: {visits} > {bound}");
            let (seeded, _) = probes(n, true);
            println!("{n} floats and blocks, rescanned: {seeded} probes");
            assert!(seeded > bound, "{n}: seed {seeded} within {bound}");
        }
    }
}
