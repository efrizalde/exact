//! Reuse of an item's natural height after the parent assigns its block size.
use crate::*;

/// The natural-height probe has no row basis. Stretch sizes and limits
/// depend on that basis in the same way as percentages.
pub fn row_basis_independent(deps: &SubtreeDeps) -> bool {
    deps.percentage[1] == 0 && deps.calc[1] == 0
}

fn row_track_independent(track: &GridTrackSize, calc: &CalcTable) -> bool {
    match track {
        GridTrackSize::Auto | GridTrackSize::MinContent | GridTrackSize::MaxContent => true,
        GridTrackSize::Length(v) | GridTrackSize::FitContent(v) => !v.reads_basis(calc),
        GridTrackSize::MinLength([a, b]) => !a.reads_basis(calc) && !b.reads_basis(calc),
        GridTrackSize::MinMax(pair) => {
            row_track_independent(&pair.0, calc) && row_track_independent(&pair.1, calc)
        }
        GridTrackSize::Fr(_) => false,
    }
}

fn automatic_height(s: &BoxStyle, calc: &CalcTable) -> bool {
    s.aspect_ratio.is_none()
        && s.size[1] == LengthValue::Auto
        && min_block_is_zero_or_unresolved(s, calc)
        && s.max_size[1] == LengthValue::Auto
}

#[derive(Clone, Copy)]
enum Parent<'a> {
    Flex(Option<(&'a FragmentArena, u64)>),
    Grid,
}

impl Parent<'_> {
    fn cached(self, node: NodeKey) -> Option<bool> {
        match self {
            Self::Flex(Some((arena, gen))) => arena.natural_flag(node, gen, 0),
            _ => None,
        }
    }

    fn record(self, node: NodeKey, value: bool) {
        if let Self::Flex(Some((arena, gen))) = self {
            arena.set_natural_flag(node, gen, 0, value);
        }
    }
}

#[inline(never)]
pub fn natural_height_item(
    tree: &dyn LayoutTree,
    arena: &FragmentArena,
    node: NodeKey,
    s: &BoxStyle,
) -> bool {
    let cache = tree.natural_gen().map(|gen| (arena, gen));
    reusable(tree, Parent::Flex(cache), node, s)
}

pub fn natural_grid_item(tree: &dyn LayoutTree, node: NodeKey, s: &BoxStyle) -> bool {
    reusable(tree, Parent::Grid, node, s)
}

fn reusable(tree: &dyn LayoutTree, parent: Parent<'_>, node: NodeKey, s: &BoxStyle) -> bool {
    if s.size[1] == LengthValue::Auto && tree.hints(node).unproven_natural_height == 0 {
        return true;
    }
    if let Some(result) = parent.cached(node) {
        return result;
    }
    let result = s.writing.mode == WritingMode::HorizontalTb
        && automatic_height(s, tree.calc_table())
        && if tree.has_measured_leaf(node) {
            tree.leaf_source(node)
                .flatten()
                .is_some_and(|src| src.natural_block_is_final())
        } else {
            let mut budget = 64;
            natural_box(tree, parent, node, s, 12, &mut budget)
        };
    parent.record(node, result);
    result
}

fn natural_box(
    tree: &dyn LayoutTree,
    parent: Parent<'_>,
    node: NodeKey,
    s: &BoxStyle,
    depth: u8,
    budget: &mut u16,
) -> bool {
    let calc = tree.calc_table();
    if !matches!(s.position, Position::Static | Position::Relative)
        || s.float != FloatSide::None
        || s.writing.mode != WritingMode::HorizontalTb
        || !automatic_height(s, calc)
        || !non_scrolling_overflow(s)
        || s.columns.is_some()
        || !tree.text(node).is_empty()
        || tree.text_style(node).properties.is_some()
    {
        return false;
    }
    if s.display == Display::Grid {
        return s.grid_container.auto_repeat[1].is_none()
            && !s.gap[1].reads_basis(calc)
            && row_basis_independent(tree.deps(node))
            && s.grid
                .rows
                .iter()
                .chain(&s.grid_container.auto_tracks[1])
                .all(|track| row_track_independent(track, calc));
    }
    let is_flex = s.display == Display::Flex
        && (s.flex_wrap == FlexWrap::Nowrap
            || matches!(
                s.flex_direction,
                FlexDirection::Row | FlexDirection::RowReverse
            ));
    if depth == 0 || (s.display != Display::Block && !is_flex) {
        return false;
    }
    // A flex item must be independent of the block basis throughout.
    // A grid row can also reuse a fixed-height subtree that isolates it.
    let grid = matches!(parent, Parent::Grid);
    let children = tree.children(node);
    if grid && s.gap[1].reads_basis(calc) {
        return false;
    }
    if (!grid || children.is_empty()) && !row_basis_independent(tree.deps(node)) {
        return false;
    }
    if children.len() > usize::from(*budget) {
        return false;
    }
    *budget -= children.len() as u16;
    let col_flex = is_flex
        && matches!(
            s.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        );
    for &c in children {
        let cs = tree.style(c);
        if cs.display == Display::None {
            continue;
        }
        if cs.float != FloatSide::None || cs.writing.mode != WritingMode::HorizontalTb {
            return false;
        }
        if cs.position == Position::Absolute {
            if s.position != Position::Relative
                || grid && !row_basis_independent(tree.deps(c))
                || !(tree.has_measured_leaf(c)
                    || (tree.children(c).is_empty() && tree.text(c).is_empty()))
            {
                return false;
            }
            continue;
        }
        if !matches!(cs.position, Position::Static | Position::Relative) {
            return false;
        }
        if col_flex && cs.flex_basis != LengthValue::Auto {
            return false;
        }
        let child_ok = if tree.has_measured_leaf(c) {
            tree.leaf_source(c).flatten().is_some_and(|src| {
                cs.aspect_ratio.is_none()
                    && (cs.size[1] == LengthValue::Auto
                        || matches!(resolve_length(cs.size[1], None, calc), Ok(Some(v)) if v >= LayoutUnit::ZERO))
                    && min_block_is_zero_or_unresolved(cs, calc)
                    && cs.max_size[1] == LengthValue::Auto
                    && src.natural_block_is_final()
            })
        } else if tree.children(c).is_empty() && tree.text(c).is_empty() {
            let cdeps = tree.deps(c);
            row_basis_independent(cdeps)
                && (!grid || cdeps.available_block == 0)
                && non_scrolling_overflow(cs)
                && cs.columns.is_none()
                && matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
                && (cs.aspect_ratio.is_none()
                    || (col_flex
                        && cs.size[0] != LengthValue::Auto
                        && cs.size[1] == LengthValue::Auto
                        && min_block_is_zero_or_unresolved(cs, calc)))
        } else if grid
            && cs.aspect_ratio.is_none()
            && matches!(resolve_length(cs.size[1], None, calc), Ok(Some(v)) if v >= LayoutUnit::ZERO)
            && !cs.min_size[1].reads_basis(calc)
            && !cs.max_size[1].reads_basis(calc)
            && non_scrolling_overflow(cs)
            && cs.columns.is_none()
            && matches!(cs.display, Display::Block | Display::Flex | Display::Grid)
        {
            true
        } else if !automatic_height(cs, calc) {
            false
        } else if parent.cached(c) == Some(true) {
            true
        } else {
            let ok = natural_box(tree, parent, c, cs, depth - 1, budget);
            // A failed nested walk may only have run out of its parent's budget.
            if ok {
                parent.record(c, true);
            }
            ok
        };
        if !child_ok {
            return false;
        }
    }
    true
}
