use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

type U = LayoutUnit;
const ZERO: U = U::ZERO;

#[derive(Clone, Copy)]
struct Axis {
    bounds: U,
    origin: U,
    inset: [Option<U>; 2],
    margin: [Option<U>; 2],
    static_start: U,
    static_size: U,
    align: AlignSelf,
    safe: bool,
}

impl Axis {
    fn available(self) -> U {
        (self.bounds - self.inset[0].unwrap_or_default() - self.inset[1].unwrap_or_default())
            .max(ZERO)
    }

    fn offset(self, axis: usize, extent: U) -> U {
        let before = self.margin[0].unwrap_or_default();
        let after = self.margin[1].unwrap_or_default();
        match self.inset {
            [Some(lo), Some(_)] => {
                let free = self.available() - before - after - extent;
                let shift = match self.margin {
                    [None, None] if axis == 1 || free >= ZERO => U::from_raw(free.raw() / 2),
                    [None, None] | [Some(_), None] => ZERO,
                    [None, Some(_)] => free,
                    [Some(_), Some(_)] => match self.align {
                        _ if self.safe && free < ZERO => ZERO,
                        AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::LastBaseline => free,
                        AlignSelf::Center => U::from_raw(free.raw() / 2),
                        _ => ZERO,
                    },
                };
                self.origin + lo + before + shift
            }
            [Some(lo), None] => self.origin + lo + before,
            [None, Some(hi)] => self.origin + self.bounds - hi - extent - after,
            // The containing block resolves a static position
            // (`Positioned::offset`).
            [None, None] => self.static_start,
        }
    }
}

pub(crate) struct Positioned {
    pub node: NodeKey,
    pub fit: PositionedFit,
    axes: [Axis; 2],
    writing: Writing,
    parent_size: [U; 2],
    parent_offset: LayoutPoint,
    physical_margins: LayoutSides,
    inherited: Option<OutOfFlow>,
    /// The containing block a static position is resolved in: a forwarded
    /// entry's, or the padding box or positioned grid area of this grid.
    containing: PositioningContainer,
}

impl Positioned {
    pub fn new(
        ctx: &StepContext<'_>,
        parent: &BoxGeometry,
        size: [U; 2],
        node: NodeKey,
        inherited: Option<OutOfFlow>,
        establishes: bool,
        track_edges: [[Option<U>; 2]; 2],
    ) -> Result<Self, UnitDiagnostic> {
        let container = ctx.tree.style(ctx.node);
        let style = ctx.tree.style(node);
        let calc = ctx.tree.calc_table();
        let cb = inherited.and_then(|entry| entry.containing_block);
        let (writing, size, parent_offset, borders) = if let Some(cb) = cb {
            let r = cb.padding_box;
            (
                cb.writing,
                logical_size(
                    cb.writing,
                    LayoutSize {
                        width: r.width,
                        height: r.height,
                    },
                ),
                LayoutPoint { x: r.x, y: r.y },
                [[ZERO; 2]; 2],
            )
        } else {
            (
                parent.writing,
                size,
                LayoutPoint::default(),
                logical_sides(parent.writing, parent.border),
            )
        };
        let cl_sides = if cb.is_some() {
            LayoutSides::default()
        } else {
            container.absolute_clearance
        };
        let cl_logical = logical_sides(writing, cl_sides);
        let origins = [0, 1].map(|a| track_edges[a][0].unwrap_or(borders[a][0] + cl_logical[a][0]));
        let ends =
            [0, 1].map(|a| track_edges[a][1].unwrap_or(size[a] - borders[a][1] - cl_logical[a][1]));
        let bounds = [0, 1].map(|a| (ends[a] - origins[a]).max(ZERO));
        let physical = physical_size(writing, bounds);
        let area = physical_offset(writing, size, bounds, origins.map(|o| i64::from(o.raw())));
        let containing = PositioningContainer {
            padding_box: LayoutRect {
                x: area.x + parent_offset.x,
                y: area.y + parent_offset.y,
                width: physical.width,
                height: physical.height,
            },
            writing,
        };
        let mut phys_insets = resolve_lengths(
            style.inset,
            [
                physical.height,
                physical.width,
                physical.height,
                physical.width,
            ]
            .map(Some),
            calc,
        )?;
        let credit = style.inset_credit;
        if credit != 0 && cb.is_none() {
            // Credit clearance only on physical edges that used the cleared padding box
            // (not explicit grid track lines, which are already inside the cover).
            let cleared_phys = if writing.mode == WritingMode::HorizontalTb {
                let (l_edge, r_edge) = if writing.direction == Direction::Rtl {
                    (track_edges[0][1], track_edges[0][0])
                } else {
                    (track_edges[0][0], track_edges[0][1])
                };
                [
                    track_edges[1][0].is_none(),
                    r_edge.is_none(),
                    track_edges[1][1].is_none(),
                    l_edge.is_none(),
                ]
            } else {
                [false; 4]
            };
            let cl_arr = [cl_sides.top, cl_sides.right, cl_sides.bottom, cl_sides.left];
            for i in 0..4 {
                if cleared_phys[i] && (credit & (1 << i)) != 0 && cl_arr[i] > ZERO {
                    if let Some(v) = phys_insets[i].as_mut() {
                        *v = (*v - cl_arr[i]).max(ZERO);
                    }
                }
            }
        }
        let inset = logical_edges(writing, phys_insets);
        let orthogonal = writing.mode.is_vertical() != style.writing.mode.is_vertical();
        let inline_basis = bounds[usize::from(orthogonal)];
        let margins = style.positioned_margins(bounds[0], inline_basis, calc)?;
        let physical_margins = physical_sides(margins.placement.map(Option::unwrap_or_default));
        let margin = logical_edges(writing, margins.placement);
        let sizing = logical_edges(writing, margins.sizing);
        let axes = core::array::from_fn(|axis| {
            let (align, safe) = if inset[axis] == [None; 2] && inherited.is_none() {
                item_alignment(container, style, axis)
            } else {
                resolve_alignment(
                    abspos_self_alignment(style, axis),
                    AlignSelf::Normal,
                    axis,
                    writing,
                    style.writing,
                )
            };
            // CSS Position 3 §3.5.2: a grid that establishes the containing
            // block also supplies the positioned grid area's static rectangle.
            let static_grid_area =
                establishes && inherited.is_none() && style.position == Position::Absolute;
            Axis {
                bounds: bounds[axis],
                origin: origins[axis],
                inset: inset[axis],
                margin: margin[axis],
                static_start: if static_grid_area {
                    origins[axis]
                } else {
                    parent.start[axis]
                },
                static_size: if static_grid_area {
                    bounds[axis]
                } else {
                    size[axis] - parent.edges[axis]
                },
                align,
                safe,
            }
        });
        let space = ConstraintSpace {
            writing: style.writing,
            orthogonal_flow: orthogonal,
            percent_basis: [0, 1].map(|axis| Some(bounds[axis ^ usize::from(orthogonal)])),
            env: parent.env,
            new_formatting_context: true,
            ..Default::default()
        };
        let offers = core::array::from_fn(|child_axis| {
            let grid_axis = child_axis ^ usize::from(orthogonal);
            let a = axes[grid_axis];
            let mut available = a.available();
            if let Some(entry) = inherited.filter(|_| a.inset == [None; 2]) {
                // A forwarded box with both insets automatic fits the space
                // its static position, or its static rectangle, leaves in
                // the containing block (CSS Position 3 §4, CSS Flexbox 1 §4.1).
                let physical_axis = grid_axis ^ usize::from(writing.mode.is_vertical());
                let origin = match cb {
                    Some(cb) => [cb.padding_box.x, cb.padding_box.y][physical_axis],
                    None => [parent.border.left, parent.border.top][physical_axis],
                };
                available = entry.static_offer(
                    physical_axis,
                    origin,
                    [physical.width, physical.height][physical_axis],
                );
            }
            PositionedAxis::new(
                available,
                sizing[grid_axis],
                !a.inset.contains(&None),
                abspos_self_alignment(style, grid_axis),
            )
        });
        Ok(Self {
            node,
            fit: space.size_positioned(style, offers, calc)?,
            axes,
            writing,
            parent_size: size,
            parent_offset,
            physical_margins,
            inherited,
            containing,
        })
    }

    /// The static position another box resolves: the static rectangle and
    /// the child's alignment in each axis. A centred or end position is
    /// left to that box, which knows the space it leaves around the
    /// rectangle, and so is a safe start, which that box holds at the start
    /// of the space when the child overflows it; any other start position
    /// is the rectangle's start edge.
    pub fn static_entry(&self) -> OutOfFlow {
        let size = self.axes.map(|a| a.static_size);
        let start = self.axes.map(|a| i64::from(a.static_start.raw()));
        let inline = usize::from(self.writing.mode != WritingMode::HorizontalTb);
        let reversed = self.writing.reversed_physical_axes();
        let mut align = [StaticAlignment::Near; 2];
        for (axis, a) in self.axes.iter().enumerate() {
            let physical = axis ^ inline;
            align[physical] = match (a.align, a.safe) {
                (AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::LastBaseline, false) => {
                    StaticAlignment::SpaceEnd
                }
                (AlignSelf::End | AlignSelf::FlexEnd | AlignSelf::LastBaseline, true) => {
                    StaticAlignment::SafeSpaceEnd
                }
                (AlignSelf::Center, false) => StaticAlignment::SpaceCenter,
                (AlignSelf::Center, true) => StaticAlignment::SafeSpaceCenter,
                (AlignSelf::Start | AlignSelf::FlexStart, true) => StaticAlignment::SafeSpaceStart,
                _ if reversed[physical] => StaticAlignment::Far,
                _ => StaticAlignment::Near,
            };
        }
        OutOfFlow {
            node: self.node,
            static_position: physical_offset(self.writing, self.parent_size, size, start),
            static_writing: self.writing,
            containing_block: None,
            static_rect: Some(StaticPositionRect {
                size: physical_size(self.writing, size),
                align,
            }),
        }
    }

    pub fn offset(&self, physical: LayoutSize) -> LayoutPoint {
        let size = logical_size(self.writing, physical);
        let offset =
            core::array::from_fn(|axis| i64::from(self.axes[axis].offset(axis, size[axis]).raw()));
        let mut p = physical_offset(self.writing, self.parent_size, size, offset);
        p.x = p.x + self.parent_offset.x;
        p.y = p.y + self.parent_offset.y;
        // A static position is resolved in the containing block by one rule
        // (`OutOfFlow::static_offset`), whichever box exported it: this
        // grid's own child states its entry here.
        let entry = self.inherited.unwrap_or_else(|| self.static_entry());
        let inline = usize::from(self.writing.mode != WritingMode::HorizontalTb);
        let margins = self.physical_margins;
        for (axis, a) in self.axes.iter().enumerate() {
            if a.inset == [None; 2] {
                if axis ^ inline == 0 {
                    p.x = entry.static_offset(0, physical.width, margins, self.containing);
                } else {
                    p.y = entry.static_offset(1, physical.height, margins, self.containing);
                }
            }
        }
        p
    }
}
