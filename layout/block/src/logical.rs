//! Logical-to-physical coordinate helpers for `layout/block` (`WritingMode::{HorizontalTb, VerticalRl, VerticalLr}`).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
pub(crate) use exact_layout::logical_size;
use exact_layout::*;

pub(crate) type U = LayoutUnit;

/// Convert between distances from line-over and block-start. In both
/// vertical modes line-over is on the right (CSS Writing Modes 4 §6.3).
pub(crate) fn line_offset(mode: WritingMode, span: U, offset: U) -> U {
    if mode == WritingMode::VerticalLr {
        span - offset
    } else {
        offset
    }
}

#[inline]
pub(crate) fn physical_axis_sides(writing: Writing, s: LayoutSides) -> [[U; 2]; 2] {
    let edges = [s.top, s.right, s.bottom, s.left];
    [writing.axis_sides(0), writing.logical_sides(1)].map(|pair| pair.map(|i| edges[i]))
}

/// Whether `child` has a perpendicular block axis relative to `parent`.
#[inline]
pub(crate) fn is_orthogonal(parent: Writing, child: Writing) -> bool {
    parent.mode.is_vertical() != child.mode.is_vertical()
}

/// Logical-coordinate representation of an in-flow child's physical `Fragment` size and margins
/// expressed in the parent block container's logical `[inline, block]` coordinate system.
#[derive(Clone, Copy)]
pub(crate) struct LogicalMargins {
    pub inline_low: U,
    pub inline_high: U,
    pub block_start: U,
    pub block_end: U,
}

impl LogicalMargins {
    #[inline]
    pub fn from_physical(writing: Writing, m: LayoutSides) -> Self {
        let [[inline_low, inline_high], [block_start, block_end]] = physical_axis_sides(writing, m);
        Self {
            inline_low,
            inline_high,
            block_start,
            block_end,
        }
    }
}

/// A physical shift in block flow's coordinates, before vertical placement.
#[inline]
pub(crate) fn physical_shift_to_logical(writing: Writing, delta: LayoutPoint) -> LayoutPoint {
    match writing.mode {
        WritingMode::HorizontalTb => delta,
        WritingMode::VerticalLr | WritingMode::SidewaysLr => LayoutPoint {
            x: delta.y,
            y: delta.x,
        },
        WritingMode::VerticalRl | WritingMode::SidewaysRl => LayoutPoint {
            x: delta.y,
            y: U::ZERO - delta.x,
        },
    }
}

/// Convert offsets once the final block size and content alignment are known.
pub(crate) fn finalize_vertical_flow(
    writing: Writing,
    parent_physical: LayoutSize,
    children: &mut ChildList,
    pending_oof: &mut alloc::collections::VecDeque<OutOfFlow>,
    arena: &FragmentArena,
    tree: &dyn LayoutTree,
) {
    debug_assert!(writing.mode.is_vertical());
    let from_right = writing.reversed_physical_axes()[0];
    // Inline offsets are already measured from the top, even for RTL text.
    let origin = |offset: LayoutPoint, width: U| LayoutPoint {
        x: if from_right {
            parent_physical.width - offset.y - width
        } else {
            offset.y
        },
        y: offset.x,
    };
    for entry in pending_oof.iter_mut() {
        let width = entry.static_rect.map_or(U::ZERO, |r| r.size.width);
        entry.static_position = origin(entry.static_position, width);
    }
    for i in 0..children.len() {
        let placed = *children.get(i).unwrap();
        children[i] = arena.with(placed.fragment, |fragment| {
            let point = origin(placed.offset, fragment.size.width);
            for entry in fragment.out_of_flow.iter() {
                pending_oof.push_back(entry.forwarded(point, fragment, tree));
            }
            point
        });
    }
}

/// Recompute physical `overflow` and `scroll_content` for a vertical block container after all
/// children (in-flow + positioned) have been placed in physical coordinates.
pub(crate) fn rebuild_vertical_overflow_and_scroll(
    writing: Writing,
    style: &BoxStyle,
    parent_physical: LayoutSize,
    children: &ChildList,
    arena: &FragmentArena,
    tree: &dyn LayoutTree,
) -> (LayoutRect, Option<alloc::boxed::Box<ScrollGeometry>>) {
    let mut overflow = LayoutRect {
        width: parent_physical.width,
        height: parent_physical.height,
        ..Default::default()
    };
    let mut scroll = style.is_scroll_container().then(ScrollContent::default);
    let port = style.scrollport(parent_physical);
    let reverse = writing.reversed_physical_axes();
    for child in children.iter() {
        let (node, f_size, r) = arena.with(child.fragment, |f| {
            let cs = tree.style(f.node);
            (f.node, f.size, f.overflow_for_parent(cs))
        });
        let cs = tree.style(node);
        if let Some(sc) = &mut scroll {
            if matches!(cs.position, Position::Absolute | Position::Fixed) {
                sc.include_positioned(r, child.offset, f_size, port, reverse);
            } else {
                sc.include_in_flow(r, child.offset, port, reverse);
                sc.include_flow(
                    child.offset,
                    f_size,
                    LayoutSides::default(),
                    style.border,
                    reverse,
                );
            }
        } else if has_scrollable_area(r) {
            super::geometry::extend_overflow(&mut overflow, r, child.offset);
        }
    }
    let finished_scroll = scroll.and_then(|sc| sc.finish(style, parent_physical, reverse));
    if let Some(sc) = finished_scroll.as_deref() {
        overflow = sc.border_overflow(parent_physical);
    }
    (overflow, finished_scroll)
}
