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

/// Convert logical `(inline_from_low, block_from_block_start)` of a child box with physical `child_size`
/// inside a parent whose final physical border-box size is `parent_size` into a physical top-left point.
///
/// Notice:
/// - `inline_from_low` is already measured from the physical low edge of the inline axis (left in HTB,
///   top in vertical modes), because `inline_offset` computes RTL from the high edge!
/// - `block_from_start` is measured from the parent's block-start edge (top in HTB, left in VLR, right in VRL).
#[inline]
pub(crate) fn physical_child_origin(
    writing: Writing,
    parent_physical: LayoutSize,
    child_physical: LayoutSize,
    logical_inline_from_low: U,
    logical_block_from_start: U,
) -> LayoutPoint {
    match writing.mode {
        WritingMode::HorizontalTb => LayoutPoint {
            x: logical_inline_from_low,
            y: logical_block_from_start,
        },
        WritingMode::VerticalLr | WritingMode::SidewaysLr => LayoutPoint {
            x: logical_block_from_start,
            y: logical_inline_from_low,
        },
        WritingMode::VerticalRl | WritingMode::SidewaysRl => LayoutPoint {
            x: parent_physical.width - logical_block_from_start - child_physical.width,
            y: logical_inline_from_low,
        },
    }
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

/// Convert a physical relative-positioning delta `(dx, dy)` into logical `(d_inline_low, d_block_start)`
/// for a parent writing mode so that when `remap_vertical_placements` maps logical coordinates back
/// to physical coordinates, the exact physical shift `(dx, dy)` is applied!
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

/// Convert a vertical block's `Bubble` list and placed children/pending OOFs to physical coordinates
/// after flow and content-alignment complete, BEFORE `Phase::Position` resolves positioned boxes.
pub(crate) fn finalize_vertical_flow(
    writing: Writing,
    parent_physical: LayoutSize,
    children: &mut ChildList,
    pending_oof: &mut alloc::collections::VecDeque<OutOfFlow>,
    arena: &FragmentArena,
    tree: &dyn LayoutTree,
) {
    if !writing.mode.is_vertical() {
        return;
    }
    // A point has no extent. A static rectangle needs its width to find its left edge.
    for entry in pending_oof.iter_mut() {
        let rect_size = entry.static_rect.map_or(LayoutSize::default(), |r| r.size);
        entry.static_position = physical_child_origin(
            writing,
            parent_physical,
            rect_size,
            entry.static_position.x,
            entry.static_position.y,
        );
    }
    for i in 0..children.len() {
        let placed = *children.get(i).unwrap();
        let child_size = arena.with(placed.fragment, |f| f.size);
        let phys = physical_child_origin(
            writing,
            parent_physical,
            child_size,
            placed.offset.x,
            placed.offset.y,
        );
        children[i] = phys;
        let has_oof = arena.with(placed.fragment, |f| !f.out_of_flow.is_empty());
        if has_oof {
            let frag = arena.get(placed.fragment);
            for oof in frag.out_of_flow.iter() {
                pending_oof.push_back(oof.forwarded(phys, &frag, tree));
            }
        }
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
