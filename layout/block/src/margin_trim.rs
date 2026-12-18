//! Block-axis margin trimming (CSS Box 4 §3.3.1, CSS 2 §8.3.1).
use crate::geometry::{positioned, separate, Metrics, Z};
use alloc::{vec, vec::Vec};
use exact_layout::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockMarginTrim {
    Start,
    End,
    Both,
}

impl BlockMarginTrim {
    /// Mark each returned physical edge in the child's `BoxStyle::trimmed_margins`.
    /// Union the edges of nested containers and recompute them from the
    /// untrimmed styles after edits. Refuse edges that depend on layout.
    pub fn resolve(
        self,
        tree: &dyn LayoutTree,
        container: NodeKey,
    ) -> Result<Vec<(NodeKey, usize)>, &'static str> {
        let owner = tree.node_info(container);
        if !matches!(
            owner.style.display,
            Display::Block | Display::FlowRoot | Display::InlineBlock
        ) || owner.style.establishes_columns()
            || owner.has_text
            || owner.has_leaf
        {
            return Err("margin-trim block container");
        }
        let mut margins = Vec::new();
        if self != Self::End && collect(tree, container, false, &mut margins)? {
            // All children collapse through, so both ends share one group.
            return Ok(margins);
        }
        if self != Self::Start {
            collect(tree, container, true, &mut margins)?;
        }
        Ok(margins)
    }
}

struct Level<'a> {
    node: NodeKey,
    children: core::slice::Iter<'a, NodeKey>,
    can_collapse_through: bool,
    fixed_end: Option<usize>,
}

/// Walk inward from one edge, crossing a sibling only when the entire
/// subtree between its two margins collapses through.
fn collect(
    tree: &dyn LayoutTree,
    container: NodeKey,
    end: bool,
    margins: &mut Vec<(NodeKey, usize)>,
) -> Result<bool, &'static str> {
    let writing = tree.style(container).writing;
    let sides = writing.logical_sides(1);
    let near = sides[usize::from(end)];
    let far = sides[usize::from(!end)];
    let mut stack = vec![Level {
        node: container,
        children: tree.children(container).iter(),
        can_collapse_through: false,
        fixed_end: None,
    }];
    while let Some(level) = stack.last_mut() {
        let next = if end {
            level.children.next_back()
        } else {
            level.children.next()
        };
        let Some(&node) = next else {
            let finished = stack.pop().unwrap();
            if finished.node == container {
                return Ok(true);
            }
            if !finished.can_collapse_through {
                break;
            }
            margins.push((finished.node, far));
            continue;
        };
        let info = tree.node_info(node);
        let s = info.style;
        if s.display == Display::None || positioned(s) || s.float != FloatSide::None {
            continue;
        }
        if s.clear != ClearSide::None
            || s.position == Position::Sticky
            || !matches!(
                s.display,
                Display::Block | Display::FlowRoot | Display::Grid | Display::Flex
            )
        {
            return Err("margin-trim block flow");
        }
        margins.push((node, near));
        if separate(s) || info.has_leaf || s.writing.mode != writing.mode {
            break;
        }
        if info.has_text
            || s.aspect_ratio.is_some()
            || !(s.size[1] == LengthValue::Auto || s.size[1].is_nonneg_finite_px())
            || !(s.min_size[1] == LengthValue::Auto || s.min_size[1].is_zero_px())
            || s.max_size[1] != LengthValue::Auto
            || !sides.iter().all(|&i| s.padding[i].is_nonneg_finite_px())
        {
            return Err("margin-trim requires layout");
        }
        let metrics = Metrics::new(s, &ConstraintSpace::default(), tree.calc_table())
            .map_err(|_| "margin-trim invalid length")?;
        let fixed_end = end && !metrics.can_collapse_end();
        if (!end && metrics.start.y != Z) || (fixed_end && !metrics.empty()) {
            break;
        }
        stack.push(Level {
            node,
            children: info.children.iter(),
            can_collapse_through: metrics.empty(),
            fixed_end: fixed_end.then_some(margins.len()),
        });
    }
    // A fixed zero block size can collapse through an entirely empty subtree.
    // With content, its last child's margin cannot escape the fixed end.
    if let Some(limit) = stack.iter().find_map(|level| level.fixed_end) {
        margins.truncate(limit);
    }
    Ok(false)
}
