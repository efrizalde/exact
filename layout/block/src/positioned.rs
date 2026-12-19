//! Sizing and placement of an absolutely positioned box within the padding
//! box of its containing block (CSS Position 3 §4). Block and flex step it;
//! it is solver support, not part of the layout interface.
use super::geometry::{U, Z};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

const SIDES: [[usize; 2]; 2] = [[3, 1], [0, 2]];

pub struct PositionedBox {
    entry: OutOfFlow,
    solver: Solver,
    fit: PositionedFit,
    insets: [Option<U>; 4],
    margin: LayoutSides,
    containing: PositioningContainer,
    started: bool,
    /// A development seed: the static position is resolved as its exporter
    /// would have to, knowing no containing block.
    #[cfg(debug_assertions)]
    exporter_resolves: bool,
}

pub enum PositionedStep {
    Ask(Question),
    Place(FragmentId, LayoutPoint),
}

fn abspos_alignment_shift(
    align: GridAlignment,
    physical_axis: usize,
    spare: U,
    cb_writing: Writing,
    child_writing: Writing,
) -> Option<U> {
    use super::flow::{alignment_offset, self_position};
    let position = self_position(align, physical_axis, cb_writing, child_writing)?;
    let shift = alignment_offset(position, spare);
    // Halve from logical start before converting to the physical low edge.
    Some(if cb_writing.reversed_physical_axes()[physical_axis] {
        spare - shift
    } else {
        shift
    })
}

impl PositionedBox {
    /// The answer belongs to this position until its final layout is placed.
    pub fn waiting(slot: &Option<Box<Self>>) -> bool {
        slot.as_ref().is_some_and(|p| p.started)
    }

    pub fn install(self, slot: &mut Option<Box<Self>>) {
        match slot {
            Some(old) => **old = self,
            None => *slot = Some(Box::new(self)),
        }
    }

    pub fn containing_block(
        entry: OutOfFlow,
        parent: &BoxStyle,
        b: LayoutSides,
        size: LayoutSize,
    ) -> (PositioningContainer, LayoutSides) {
        if let Some(cb) = entry.containing_block {
            return (cb, LayoutSides::default());
        }
        let cl = parent.absolute_clearance;
        let padding_box = LayoutRect {
            x: b.left + cl.left,
            y: b.top + cl.top,
            width: (size.width - b.left - b.right - cl.left - cl.right).max(Z),
            height: (size.height - b.top - b.bottom - cl.top - cl.bottom).max(Z),
        };
        let writing = parent.writing;
        (
            PositioningContainer {
                padding_box,
                writing,
            },
            cl,
        )
    }

    pub fn new(
        entry: OutOfFlow,
        solver: Solver,
        containing: PositioningContainer,
        env: EnvRevision,
        tree: &dyn LayoutTree,
    ) -> Result<Self, UnitDiagnostic> {
        Self::new_with_clearance(entry, solver, containing, LayoutSides::default(), env, tree)
    }

    pub fn new_with_clearance(
        entry: OutOfFlow,
        solver: Solver,
        containing: PositioningContainer,
        clearance: LayoutSides,
        env: EnvRevision,
        tree: &dyn LayoutTree,
    ) -> Result<Self, UnitDiagnostic> {
        let containing = entry.containing_block.unwrap_or(containing);
        let rect = containing.padding_box;
        let bounds = [rect.width, rect.height];
        let s = tree.style(entry.node);
        let inline = usize::from(s.writing.mode != WritingMode::HorizontalTb);
        let basis = [bounds[inline], bounds[1 - inline]];
        let calc = tree.calc_table();
        let mut insets = resolve_lengths(
            s.inset,
            [
                Some(rect.height),
                Some(rect.width),
                Some(rect.height),
                Some(rect.width),
            ],
            calc,
        )?;
        let credit = s.inset_credit;
        if credit != 0 {
            let cl = [
                clearance.top,
                clearance.right,
                clearance.bottom,
                clearance.left,
            ];
            for i in 0..4 {
                if (credit & (1 << i)) != 0 && cl[i] > Z {
                    if let Some(v) = insets[i].as_mut() {
                        *v = (*v - cl[i]).max(Z);
                    }
                }
            }
        }
        let cb_inline = usize::from(containing.writing.mode.is_vertical());
        let margins = s.positioned_margins(bounds[cb_inline], basis[0], calc)?;
        let margin = physical_sides(margins.placement.map(Option::unwrap_or_default));
        let space = ConstraintSpace {
            available: basis.map(Available::Definite),
            percent_basis: basis.map(Some),
            orthogonal_flow: inline != cb_inline,
            new_formatting_context: true,
            env,
            writing: s.writing,
            ..Default::default()
        };
        let axes = core::array::from_fn(|axis| {
            let physical = axis ^ inline;
            let cb_axis = physical ^ cb_inline;
            let [lo, hi] = SIDES[physical];
            let available = match (insets[lo], insets[hi]) {
                (None, None) => {
                    entry.static_offer(physical, [rect.x, rect.y][physical], bounds[physical])
                }
                (lo, hi) => bounds[physical] - lo.unwrap_or(Z) - hi.unwrap_or(Z),
            };
            PositionedAxis::new(
                available,
                [margins.sizing[lo], margins.sizing[hi]],
                insets[lo].is_some() && insets[hi].is_some(),
                abspos_self_alignment(s, cb_axis),
            )
        });
        let fit = space.size_positioned(s, axes, calc)?;
        Ok(Self {
            entry,
            solver,
            fit,
            insets,
            margin,
            containing,
            started: false,
            #[cfg(debug_assertions)]
            exporter_resolves: false,
        })
    }

    /// Resolves the static position without this containing block (a seed):
    /// in an unbounded space that runs the exporter's way, which is all an
    /// exporter can assume.
    #[cfg(debug_assertions)]
    pub(crate) fn resolving_in_the_exporter(mut self) -> Self {
        self.exporter_resolves = true;
        self
    }

    /// The box a static position is resolved in: the containing block.
    #[inline(always)]
    fn static_container(&self) -> PositioningContainer {
        #[cfg(debug_assertions)]
        if self.exporter_resolves {
            let far = U::from_raw(1 << 28);
            let at = self.entry.static_position;
            let size = self.entry.static_rect.map(|r| r.size).unwrap_or_default();
            return PositioningContainer {
                padding_box: LayoutRect {
                    x: at.x - far,
                    y: at.y - far,
                    width: far + far + size.width,
                    height: far + far + size.height,
                },
                writing: self.entry.static_writing,
            };
        }
        self.containing
    }

    fn offset(&self, axis: usize, extent: U, style: &BoxStyle) -> U {
        let r = self.containing.padding_box;
        let m = self.margin;
        let (origin, bound, ms, me) = if axis == 0 {
            (r.x, r.width, m.left, m.right)
        } else {
            (r.y, r.height, m.top, m.bottom)
        };
        let [start, end] = SIDES[axis];
        match (self.insets[start], self.insets[end]) {
            (Some(lo), Some(hi)) => {
                let writing = self.containing.writing;
                let reverse = writing.reversed_physical_axes()[axis];
                // If the insets cross, retain the containing block's start inset.
                let lo = if reverse { lo.min(bound - hi) } else { lo };
                let spare = (bound - lo - hi).max(Z) - extent - ms - me;
                let inline = usize::from(writing.mode != WritingMode::HorizontalTb);
                let shift = match (style.margin[start], style.margin[end]) {
                    (LengthValue::Auto, LengthValue::Auto) if axis != inline || spare >= Z => {
                        U::from_raw(spare.raw() / 2)
                    }
                    (LengthValue::Auto, LengthValue::Auto) if !reverse => Z,
                    (LengthValue::Auto, _) => spare,
                    (_, LengthValue::Auto) => Z,
                    _ => {
                        let align = abspos_self_alignment(style, axis ^ inline);
                        abspos_alignment_shift(align, axis, spare, writing, style.writing)
                            .unwrap_or(if reverse { spare } else { Z })
                    }
                };
                origin + lo + ms + shift
            }
            (Some(lo), None) => origin + lo + ms,
            (None, Some(hi)) => origin + bound - hi - extent - me,
            (None, None) => self
                .entry
                .static_offset(axis, extent, m, self.static_container()),
        }
    }

    pub fn step(&mut self, ctx: &StepContext<'_>) -> PositionedStep {
        let node = self.entry.node;
        let style = ctx.tree.style(node);
        if self.started {
            let answer = ctx.child.unwrap().unwrap();
            if let Some(id) = self.fit.accept(answer, style) {
                self.started = false;
                let size = ctx.arena.with(id, |f| f.size);
                return PositionedStep::Place(
                    id,
                    LayoutPoint {
                        x: self.offset(0, size.width, style),
                        y: self.offset(1, size.height, style),
                    },
                );
            }
        }
        self.started = true;
        PositionedStep::Ask(Question {
            node,
            solver: self.solver,
            kind: self.fit.question(ctx.tree.epoch(node), false),
        })
    }
}

#[cfg(debug_assertions)]
impl super::MeasuredBlockFrame {
    /// The static position this development frame resolves with a rule of
    /// its resolution left out (a seed): a safe start read as the
    /// rectangle's start edge, the rectangle read from the physical left,
    /// as a left-to-right exporter states it, or a safely centred box whose
    /// static midpoint lies outside the containing block moved past the
    /// midpoint by its distance from the nearer edge, as a space measured
    /// through that edge places it.
    pub(crate) fn seeded_static_entry(
        &self,
        mut e: OutOfFlow,
        cb: PositioningContainer,
    ) -> OutOfFlow {
        use StaticAlignment::{Far, Near, SafeSpaceCenter, SafeSpaceStart};
        let reversed = e.static_writing.reversed_physical_axes();
        if !self.applies(super::BlockRule::CentredSpaceInContainingBlock) {
            let (origin, bound) = (cb.padding_box.x, cb.padding_box.width);
            if let Some(r) = e.static_rect.filter(|r| r.align[0] == SafeSpaceCenter) {
                let half = U::from_raw(r.size.width.raw() / 2);
                let from_start = if reversed[0] {
                    r.size.width - half
                } else {
                    half
                };
                let point = e.static_position.x + from_start;
                let reach = (point - origin).min(origin + bound - point);
                if reach < Z {
                    e.static_position.x = if cb.writing.reversed_physical_axes()[0] {
                        e.static_position.x + reach
                    } else {
                        e.static_position.x - reach
                    };
                }
            }
        }
        let Some(rect) = &mut e.static_rect else {
            return e;
        };
        if !self.applies(super::BlockRule::SafeStartHeld) {
            for axis in 0..2 {
                if rect.align[axis] == SafeSpaceStart {
                    rect.align[axis] = if reversed[axis] { Far } else { Near };
                }
            }
        }
        if !self.applies(super::BlockRule::StaticRectangleFromItsStart)
            && e.static_writing.direction == Direction::Rtl
        {
            e.static_writing.direction = Direction::Ltr;
            if rect.align[0] == Far {
                rect.align[0] = Near;
            }
        }
        e
    }
}
