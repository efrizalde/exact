//! Relative offsets, absolute sizing and self-alignment (CSS Position 3).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

type U = LayoutUnit;
const Z: U = U::ZERO;

/// CSS Position 3 §3.3 resolves over-constrained insets from the start edge.
/// A percentage on an indefinite axis has no used inset.
pub fn relative_offset(
    inset: [LengthValue; 4],
    basis: [Option<U>; 2],
    writing: Writing,
    calc: &CalcTable,
) -> Result<LayoutPoint, UnitDiagnostic> {
    let [width, height] = if writing.mode == WritingMode::HorizontalTb {
        basis
    } else {
        [basis[1], basis[0]]
    };
    let physical_basis = [height, width, height, width];
    let [top, right, bottom, left] = resolve_lengths(inset, physical_basis, calc)?;
    let reverse = writing.reversed_physical_axes();
    let shift = |reversed, near, far: Option<U>| {
        let far = far.map(|v| Z - v);
        if reversed { far.or(near) } else { near.or(far) }.unwrap_or(Z)
    };
    Ok(LayoutPoint {
        x: shift(reverse[0], left, right),
        y: shift(reverse[1], top, bottom),
    })
}

/// The child’s own alignment in a logical axis of its containing block.
pub fn abspos_self_alignment(style: &BoxStyle, axis: usize) -> GridAlignment {
    if axis == 0 {
        style.grid_item.justify_self
    } else if style.grid_item.align_self != GridAlignment::default() {
        style.grid_item.align_self
    } else {
        GridAlignment::Standard(style.align_self)
    }
}

/// Low edge and extent between insets. Crossed insets preserve the
/// containing block's start edge. In logical order the start is always low.
pub fn inset_modified_axis(bound: U, lo: U, hi: U, reverse: bool) -> (U, U) {
    let lo = if reverse { lo.min(bound - hi) } else { lo };
    (lo, (bound - lo - hi).max(Z))
}

/// Return one of a pair of automatic margins. Pass `true` when measuring
/// from the child's logical end. That end takes any remaining layout unit,
/// including a negative one.
pub fn abspos_margin_share(space: U, child_end: bool) -> U {
    let start = U::from_raw(space.raw() / 2);
    if child_end {
        space - start
    } else {
        start
    }
}

pub struct PositionedMargins {
    pub placement: [Option<U>; 4],
    pub sizing: [U; 4],
}

impl BoxStyle {
    /// Block and flex can fill the space between opposing insets directly
    /// only when neither axis needs a content fit or an alignment offset.
    pub fn has_simple_absolute_sizing(&self) -> bool {
        self.position == Position::Absolute
            && self.writing == Writing::default()
            && self.aspect_ratio.is_none()
            && self.columns.is_none()
            && !self.margin.contains(&LengthValue::Auto)
            && [0, 1].into_iter().all(|axis| {
                !self.uses_stretch(axis)
                    && !self.uses_intrinsic_keyword(axis)
                    && matches!(
                        abspos_self_alignment(self, axis),
                        GridAlignment::Standard(
                            AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch
                        )
                    )
            })
    }

    /// Resolve insets against the cleared padding box. Subtract clearance
    /// (top, right, bottom, left) only where the inset already includes it.
    pub fn positioned_insets(
        &self,
        rect: LayoutRect,
        clearance: [U; 4],
        calc: &CalcTable,
    ) -> Result<[Option<U>; 4], UnitDiagnostic> {
        let basis = [rect.height, rect.width, rect.height, rect.width].map(Some);
        let mut insets = resolve_lengths(self.inset, basis, calc)?;
        if self.inset_credit != 0 {
            for (side, amount) in clearance.into_iter().enumerate() {
                if self.inset_credit & (1 << side) != 0 && amount > Z {
                    insets[side] = insets[side].map(|v| (v - amount).max(Z));
                }
            }
        }
        Ok(insets)
    }

    /// Placement uses the containing block's inline size. An orthogonal
    /// replaced box fits its margin box along its own inline axis.
    pub fn positioned_margins(
        &self,
        containing_inline: U,
        child_inline: U,
        calc: &CalcTable,
    ) -> Result<PositionedMargins, UnitDiagnostic> {
        let placement = resolve_lengths(self.margin, [Some(containing_inline); 4], calc)?;
        let sizing = if self.leaf_sizing.is_replaced() && containing_inline != child_inline {
            resolve_signed_edges(&self.margin, Some(child_inline), calc)?
        } else {
            placement.map(Option::unwrap_or_default)
        };
        Ok(PositionedMargins { placement, sizing })
    }
}

/// The inset-modified space in one child axis, before and after margins.
/// Only opposing definite insets can stretch an automatic size.
#[derive(Clone, Copy)]
pub struct PositionedAxis {
    available: U,
    room: U,
    auto: AutoSize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AutoSize {
    FitContent,
    Normal,
    Stretch,
}

/// Crossed insets leave zero space before negative margins enlarge the box.
fn positioned_room(available: U, [start, end]: [U; 2]) -> U {
    (available.max(Z) - start - end).max(Z)
}

/// Callers supply at least one definite inset per axis in horizontal
/// writing. An automatic opposite inset takes no space.
pub fn simple_positioned_room(cb: LayoutRect, inset: [Option<U>; 4], margin: [U; 4]) -> [U; 2] {
    let [top, right, bottom, left] = inset.map(Option::unwrap_or_default);
    [
        positioned_room(cb.width - left - right, [margin[3], margin[1]]),
        positioned_room(cb.height - top - bottom, [margin[0], margin[2]]),
    ]
}

impl PositionedAxis {
    pub fn new(available: U, margins: [U; 2], opposed: bool, alignment: GridAlignment) -> Self {
        let auto = match alignment {
            GridAlignment::Standard(AlignSelf::Stretch) if opposed => AutoSize::Stretch,
            GridAlignment::Standard(AlignSelf::Normal | AlignSelf::Auto) if opposed => {
                AutoSize::Normal
            }
            _ => AutoSize::FitContent,
        };
        Self {
            available: available.max(Z),
            room: positioned_room(available, margins),
            auto,
        }
    }
}

/// Fit the inline size before layout. A preferred ratio transfers that
/// size to intrinsic block limits. Otherwise the child resolves those
/// limits while laying out its contents.
pub struct PositionedFit {
    space: ConstraintSpace,
    inline: Option<InlineFit>,
}

struct InlineFit {
    block: Option<U>,
    bounds: Option<InlineBounds>,
}

struct InlineBounds {
    preferred: Option<U>,
    intrinsic: [U; 2],
    transferred: [U; 2],
    limits: [U; 2],
    content_min: bool,
    block: Option<RatioBlock>,
}

struct RatioBlock {
    ratio: AspectRatio,
    edges: [U; 2],
    fit: BlockFit,
}

impl InlineBounds {
    /// Resolve without a child question when neither an intrinsic keyword
    /// nor the automatic content minimum depends on the child's contents.
    fn resolve(&self, style: &BoxStyle, offer: U, sizes: Option<MinMaxSizes>) -> Option<U> {
        let [lo, hi] = self.intrinsic;
        let intrinsic = |kw: SizeKeyword| {
            if lo == hi {
                return Some(lo);
            }
            kw.evaluate(sizes?.constrained(self.intrinsic, None, None), Some(offer))
        };
        let mut min = match style.min_size[0].intrinsic_keyword() {
            Some(kw) => self.limits[0].max(intrinsic(kw)?),
            None => self.limits[0],
        };
        let max = match style.max_size[0].intrinsic_keyword() {
            Some(kw) => intrinsic(kw)?,
            None => self.limits[1],
        };
        if self.content_min {
            min = min.max(sizes?.min_content.min(max));
        }
        let preferred = match self.preferred {
            Some(width) => width,
            None => intrinsic(
                style.size[0]
                    .intrinsic_keyword()
                    .unwrap_or(SizeKeyword::FitContent),
            )?,
        };
        let [floor, ceiling] = self.transferred;
        Some(preferred.min(ceiling).max(floor).min(max).max(min))
    }
}

impl PositionedFit {
    pub fn question(&self, epoch: Epoch, measure: bool) -> QuestionKind {
        let space = self.space;
        if let Some(inline) = &self.inline {
            return QuestionKind::Intrinsic(IntrinsicInput {
                // Positioned intrinsic sizing uses the child's inline
                // axis. The final fit enforces the actual padding floor.
                orthogonal_flow: false,
                definite_block: inline.block,
                ignore_preferred_inline_size: inline.bounds.is_some(),
                ignore_inline_bounds: inline.bounds.is_some() || space.stretch_fit[0].is_some(),
                ..space.intrinsic_input(epoch)
            });
        }
        if measure {
            QuestionKind::Measure(space)
        } else {
            QuestionKind::Layout(space)
        }
    }

    pub fn accept(&mut self, answer: FrameAnswer, style: &BoxStyle) -> Option<FragmentId> {
        let space = &mut self.space;
        if let Some(inline) = self.inline.take() {
            let FrameAnswer::Intrinsic(sizes) = answer else {
                unreachable!("positioned intrinsic question returns inline sizes")
            };
            let Available::Definite(offer) = space.available[0] else {
                unreachable!("positioned size has a definite offer")
            };
            if let Some(fit) = inline.bounds {
                let size = fit
                    .resolve(style, offer, Some(sizes))
                    .expect("measured positioned content");
                space.fix_positioned_inline(style, size, fit.block);
            } else {
                space.available[0] =
                    Available::Definite(offer.min(sizes.max_content).max(sizes.min_content));
            }
            return None;
        }
        let FrameAnswer::Layout(id) = answer else {
            unreachable!("positioned layout returns a fragment")
        };
        Some(id)
    }
}

impl ConstraintSpace {
    fn fix_positioned_inline(&mut self, style: &BoxStyle, inline: U, block: Option<RatioBlock>) {
        self.fixed[0] = Some((inline, Definite(true)));
        self.ignore_own_size[0] = true;
        self.ignore_own_bounds[0] = true;
        if let Some(block) = block {
            let size = style.transfer_border_size(block.ratio, block.edges, 1, inline);
            block.fit.apply(self, style, size);
        }
    }

    /// Establish stretch targets before asking the child about its content.
    pub fn size_positioned(
        mut self,
        style: &BoxStyle,
        mut axes: [PositionedAxis; 2],
        calc: &CalcTable,
    ) -> Result<PositionedFit, UnitDiagnostic> {
        // Between opposing insets only explicit stretch fills a table's axis.
        if style.display == Display::Table {
            for axis in &mut axes {
                if axis.auto == AutoSize::Normal {
                    axis.auto = AutoSize::FitContent;
                }
            }
        }
        let replaced = style.leaf_sizing.is_replaced();
        let ratio = AspectRatio::preferred(style.aspect_ratio)?.filter(|_| !replaced);
        let mut bounds = None;
        let mut block_fit = None;
        for (axis, a) in axes.iter().enumerate() {
            self.available[axis] = Available::Definite(a.room);
            self.stretch_fit[axis] = style.uses_stretch(axis).then_some(a.room);
            if axis == 0 && ratio.is_some() {
                // Its inline limits can depend on the resolved block size.
                continue;
            }
            let aligned = style.size[axis] == LengthValue::Auto
                && (a.auto == AutoSize::Stretch
                    || (a.auto == AutoSize::Normal && !replaced && ratio.is_none()));
            if replaced {
                if aligned {
                    // The leaf clamps this target after measuring its natural dimensions.
                    self.fixed[axis] = Some((a.room, Definite(true)));
                }
            } else if style.size[axis].is_stretch()
                || aligned
                || (style.has_intrinsic_bounds(axis)
                    && (style.uses_stretch(axis) || ratio.is_some()))
                || (axis == 0 && self.orthogonal_flow && style.uses_intrinsic_keyword(0))
            {
                let edges = box_edges(style, self.padding_basis(), calc)?[axis];
                let limits = self.border_limits(style, axis, edges, calc)?;
                let preferred = if aligned {
                    Some(a.room)
                } else {
                    self.border_size(style, axis, style.size[axis], edges, calc)?
                };
                if (axis == 1 && ratio.is_none()) || !style.uses_intrinsic_keyword(axis) {
                    self.fixed[axis] = preferred
                        .map(|value| (value.min(limits[1]).max(limits[0]), Definite(true)));
                } else if axis == 0 {
                    bounds = Some(InlineBounds {
                        preferred,
                        intrinsic: [edges, U::MAX],
                        transferred: [Z, U::MAX],
                        limits,
                        content_min: false,
                        block: None,
                    });
                } else {
                    block_fit = Some(BlockFit {
                        target: preferred,
                        limits,
                    });
                }
            }
        }
        let inline = if let Some(ratio) = ratio {
            self.positioned_ratio_fit(style, axes, ratio, block_fit, calc)?
        } else {
            let shrink = style.size[0] == LengthValue::Auto
                && !replaced
                && axes[0].auto == AutoSize::FitContent;
            if shrink && style.display.is_grid_like() {
                self.auto_inline = AutoInline::FitContent;
            }
            (shrink || bounds.is_some()).then_some(InlineFit {
                block: self.fixed[1].map(|v| v.0),
                bounds,
            })
        };
        Ok(PositionedFit {
            space: self,
            inline,
        })
    }

    fn positioned_ratio_fit(
        &mut self,
        style: &BoxStyle,
        [inline, block]: [PositionedAxis; 2],
        ratio: AspectRatio,
        block_fit: Option<BlockFit>,
        calc: &CalcTable,
    ) -> Result<Option<InlineFit>, UnitDiagnostic> {
        let auto_inline = style.size[0] == LengthValue::Auto;
        let auto_block = style.size[1] == LengthValue::Auto;
        let fill = match inline.auto {
            AutoSize::Stretch => true,
            AutoSize::Normal if auto_block => block.auto != AutoSize::Stretch,
            AutoSize::Normal => style.size[1].is_intrinsic_keyword(),
            AutoSize::FitContent => false,
        };
        let containing_inline = self.padding_basis();
        let actual = box_edges(style, containing_inline, calc)?;
        // A fit-content size reads percentage edges on the child's inline
        // axis. A stretch fit uses the containing block's inline axis.
        let edges = if self.orthogonal_flow && !fill {
            box_edges(style, self.percent_basis[0], calc)?
        } else {
            actual
        };
        let transfer = |v: U| style.transfer_border_size(ratio, edges, 0, v);
        let range = |lo, hi| [transfer(lo), if hi == U::MAX { hi } else { transfer(hi) }];
        let stretch = |basis, inline| resolve_stretch(style, 1, basis, inline, edges[1], calc);
        let block_length = |v: LengthValue| {
            if v.is_stretch() {
                stretch(Some(block.available), self.percent_basis[0])
            } else {
                self.border_size(style, 1, v, edges[1], calc)
            }
        };
        let min = block_length(style.min_size[1])?.unwrap_or(edges[1]);
        let max = block_length(style.max_size[1])?.unwrap_or(U::MAX);
        let preferred = if auto_block && block.auto != AutoSize::FitContent {
            LengthValue::Keyword(SizeKeyword::Stretch)
        } else {
            style.size[1]
        };
        let block_size = block_length(preferred)?.map(|v| v.min(max).max(min));
        // Intrinsic keywords use the inset-adjusted block size. Transfer
        // stretch limits to an automatic inline size from the original box.
        let intrinsic = match block_size {
            Some(v) => [transfer(v); 2],
            None => range(min, max),
        };
        let transferred = if auto_inline {
            let original = |v: LengthValue, used| {
                if v.is_stretch() {
                    stretch(self.percent_basis[1], containing_inline).map(|n| n.unwrap_or(used))
                } else {
                    Ok(used)
                }
            };
            range(
                original(style.min_size[1], min)?,
                original(style.max_size[1], max)?,
            )
        } else {
            [Z, U::MAX]
        };
        let fit = InlineBounds {
            preferred: if auto_inline && fill {
                Some(inline.room)
            } else {
                self.border_size(style, 0, style.size[0], actual[0], calc)?
            },
            intrinsic,
            transferred,
            limits: self.border_limits(style, 0, actual[0], calc)?,
            block: block_fit.map(|fit| RatioBlock {
                ratio,
                edges: actual,
                fit,
            }),
            content_min: block_size.is_some() && !fill && style.automatic_content_minimum(0),
        };
        if let Some(size) = fit.resolve(style, inline.room, None) {
            self.fix_positioned_inline(style, size, fit.block);
            Ok(None)
        } else {
            Ok(Some(InlineFit {
                block: block_size,
                bounds: Some(fit),
            }))
        }
    }
}
