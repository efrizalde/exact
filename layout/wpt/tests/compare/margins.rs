use super::BoxGeometry;
use crate::model::LaidOut;
use exact_layout::*;
use std::collections::HashMap;

fn serialize(value: LayoutUnit) -> Option<String> {
    // Chrome converts the used margin to single precision before
    // formatting six significant digits. Below 1 px every unit fits.
    let px = value.to_f64() as f32;
    let Some(order) = (px.abs() as u32).checked_ilog10() else {
        return Some(px.to_string());
    };
    if px.abs().round() >= 1_000_000. {
        return None; // Exponential notation.
    }
    let decimals = (5 - order) as usize;
    let text = format!("{px:.decimals$}");
    Some(if decimals == 0 {
        text
    } else {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    })
}

pub(super) fn automatic(
    laid: &LaidOut,
    frames: &HashMap<NodeKey, BoxGeometry>,
    node: NodeKey,
    parent: NodeKey,
    side: usize,
) -> Option<String> {
    let tree = laid.job.tree();
    let style = tree.style(node);
    let container = tree.style(parent);
    let frame = frames.get(&node)?;
    let outer = &frames.get(&parent)?.fragment;
    let block = |s: &BoxStyle| {
        matches!(s.display, Display::Block | Display::FlowRoot)
            && !s.leaf_sizing.is_replaced()
            && !s.rendered_legend
            && s.columns.is_none()
    };
    if frame.parent != Some(parent)
        || tree.parent(node) != Some(parent)
        || !block(style)
        || !block(container)
        || style.float != FloatSide::None
    {
        return None;
    }
    let (axis, low, high) = if matches!(side, 1 | 3) {
        (0, 3, 1)
    } else {
        (1, 0, 2)
    };
    let border = [outer.border.left, outer.border.top][axis];
    let bound = [outer.size.width, outer.size.height][axis]
        - border
        - [outer.border.right, outer.border.bottom][axis];
    let (start, available) = match style.position {
        Position::Static
            if !container.writing.mode.is_vertical() && !style.writing.mode.is_vertical() =>
        {
            if axis == 1 {
                return Some("0".into());
            }
            (
                outer.padding.left,
                bound - outer.padding.left - outer.padding.right,
            )
        }
        Position::Absolute if container.position != Position::Static => {
            let inset = |i| resolve_length(style.inset[i], Some(bound), tree.calc_table()).ok();
            let (Some(lo), Some(hi)) = (inset(low)?, inset(high)?) else {
                return Some("0".into());
            };
            inset_modified_axis(
                bound,
                lo,
                hi,
                container.writing.reversed_physical_axes()[axis],
            )
        }
        _ => return None,
    };
    // Placement already includes any space excluded by a float. CSSOM
    // measures back to the containing edge even when a margin is negative.
    let before = frame.offset_in_parent[axis] - border - start;
    let size = frame.fragment.size;
    serialize(if side == low {
        before
    } else {
        available - before - [size.width, size.height][axis]
    })
}
