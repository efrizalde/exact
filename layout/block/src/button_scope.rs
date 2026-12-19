//! The offers for which a compound button's anonymous label can be laid out.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

/// Refuse label contexts whose intrinsic or fragmentation offer cannot be resolved.
pub fn check_button_contents(tree: &dyn LayoutTree, owner: NodeKey) -> Result<(), LayoutRefusal> {
    check(tree, owner, false, |node| tree.style(node))
}

/// Variant of [`check_button_contents`] for Tier-2 inline text drivers that admit
/// `paragraph_limit` (`line-clamp`) on text labels inside compound card buttons.
pub(crate) fn check_button_contents_with_clamped_labels(
    tree: &dyn LayoutTree,
    owner: NodeKey,
) -> Result<(), LayoutRefusal> {
    check(tree, owner, true, |node| tree.style(node))
}

fn check<'a>(
    tree: &'a dyn LayoutTree,
    owner: NodeKey,
    tier2_labels: bool,
    mut read: impl FnMut(NodeKey) -> &'a BoxStyle,
) -> Result<(), LayoutRefusal> {
    let button = read(owner);
    let items = |s: &BoxStyle| matches!(s.display, Display::Flex | Display::Grid);
    let children = tree.children(owner);
    if children.is_empty() && !button.establishes_columns() {
        return Ok(());
    }
    let shifted_control = !children.is_empty()
        && button.display == Display::Flex
        && button.is_scroll_container()
        && button.position == Position::Relative
        && matches!(button.inset[0], LengthValue::Px(offset) if offset != 0.);
    // An atomic non-inline child without layout text has no label context to resolve.
    let mut sole = None;
    if let &[node] = children {
        if !shifted_control
            && !button.establishes_columns()
            && tree.children(node).is_empty()
            && tree.text(node).is_empty()
        {
            let style = read(node);
            if !crate::is_inline(style) {
                return Ok(());
            }
            sole = Some(style);
        }
    }
    let parent = tree.parent(owner);
    let mut columns = false;
    let mut parent_item = false;
    let mut scrolling_item = false;
    let mut outer_button = None;
    let mut baseline_item = None;
    for node in core::iter::successors(parent, |&n| tree.parent(n)) {
        let s = read(node);
        if shifted_control {
            if Some(node) == parent
                && s.display == Display::Block
                && !crate::positioned(s)
                && tree.children(node).first() == Some(&owner)
                && tree.text(node).is_empty()
            {
                baseline_item = tree.parent(node).map(|outer| (outer, s.align_self));
            }
            if baseline_item.is_some_and(|(outer, align)| {
                outer == node
                    && s.display == Display::Flex
                    && matches!(
                        s.flex_direction,
                        FlexDirection::Row | FlexDirection::RowReverse
                    )
                    && (align == AlignSelf::Baseline
                        || align == AlignSelf::Auto && s.align_items == AlignItems::Baseline)
            }) {
                return Err(LayoutRefusal::UnsupportedFragmentation(
                    "relative compound control supplying a flex item baseline",
                ));
            }
        }
        columns |= s.establishes_columns();
        if Some(node) == parent {
            parent_item = items(s);
            scrolling_item = parent_item
                && s.is_scroll_container()
                && s.size[1].is_percentage()
                && button.size == [LengthValue::Auto; 2];
        }
        if s.leaf_sizing == LeafSizing::Button && outer_button.is_none() {
            outer_button = Some(
                s.size[1].is_percentage()
                    || matches!(s.position, Position::Absolute | Position::Fixed),
            );
        }
    }
    if button.establishes_columns() && (columns || parent_item) {
        return Err(LayoutRefusal::UnsupportedFragmentation(
            "column button in a flex, grid or fragmented flow",
        ));
    }
    if children.is_empty() {
        return Ok(());
    }
    let in_flow = |s: &BoxStyle| matches!(s.position, Position::Static | Position::Relative);
    let flow_button = in_flow(button) && !button.is_scroll_container();
    let fixed = flow_button && matches!(button.size, [LengthValue::Px(_), LengthValue::Px(_)]);
    let mut stack = Vec::new();
    let mut root = (
        owner,
        0,
        !outer_button.unwrap_or(false) && !scrolling_item,
        columns || button.establishes_columns(),
    );
    loop {
        let (parent, index, compound, fragmented) = stack.last_mut().unwrap_or(&mut root);
        let Some(&node) = tree.children(*parent).get(*index) else {
            if stack.pop().is_none() {
                break;
            }
            continue;
        };
        *index += 1;
        let style = sole.take().unwrap_or_else(|| read(node));
        if style.display == Display::None || style.leaf_sizing == LeafSizing::Button {
            continue;
        }
        let direct = *parent == owner;
        let auto = style.size == [LengthValue::Auto; 2];
        let has_text = !tree.text(node).is_empty();
        // A pixel width contributes to the button's intrinsic size. Percentages
        // need its final width, and absolute offsets need the button itself
        // to establish the containing block.
        if tier2_labels
            && has_text
            && flow_button
            && *compound
            && !*fragmented
            && style.display == Display::Block
            && style.size[1] == LengthValue::Auto
            && !style.is_scroll_container()
        {
            let fixed_parent = direct && fixed && button.display == Display::Block;
            let pixels = matches!(style.size[0], LengthValue::Px(_));
            let percent = style.size[0].is_percentage();
            let sized_label = in_flow(style) && (pixels || fixed_parent && percent);
            let inset_label = fixed_parent
                && style.position == Position::Absolute
                && button.position == Position::Relative
                && (auto || percent || pixels)
                && matches!(style.inset[0], LengthValue::Px(_))
                && matches!(style.inset[3], LengthValue::Px(_));
            if (sized_label || inset_label) && tree.children(node).is_empty() {
                continue;
            }
        }
        if (has_text || crate::is_inline(style))
            && (*fragmented
                || !*compound && !(direct && style.display == Display::Block && auto)
                || !(style.display == Display::Block
                    || (tier2_labels
                        && style.display == Display::Inline
                        && !direct
                        && read(*parent).display == Display::Block)
                    || items(style)
                        && !button.is_scroll_container()
                        && !(direct && button.size[1].is_percentage()))
                || !in_flow(style)
                || !(auto
                    || fixed
                        && style
                            .size
                            .iter()
                            .all(|s| matches!(s, LengthValue::Px(_) | LengthValue::Auto)))
                || (!tier2_labels && tree.paragraph_limit(node).is_some()))
        {
            return Err(LayoutRefusal::UnsupportedFragmentation(
                "button label in a nested formatting context",
            ));
        }
        if tree.children(node).is_empty() {
            continue;
        }
        let next = (
            node,
            0,
            *compound && !style.is_scroll_container(),
            *fragmented || style.establishes_columns(),
        );
        stack.push(next);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn label_scope_reads_each_ancestor_and_descendant_once() {
        for n in [8, 64] {
            let mut tree = SimpleTree::default();
            let style = BoxStyle {
                display: Display::Block,
                ..Default::default()
            };
            let mut parent = None;
            for _ in 0..n {
                parent = Some(tree.insert(parent, style.clone()));
            }
            let mut button = style.clone();
            crate::configure_button_content(&mut button).unwrap();
            let owner = tree.insert(parent, button);
            let mut read_count = 0;
            let mut validate = |tree: &SimpleTree, repeated: bool| {
                read_count = 0;
                let started = std::time::Instant::now();
                for _ in 0..=usize::from(repeated) {
                    check(tree, owner, false, |node| {
                        read_count += 1;
                        tree.style(node)
                    })
                    .unwrap();
                }
                eprintln!(
                    "{n} ancestors, {} children: {read_count} style reads in {:?}",
                    tree.children(owner).len(),
                    started.elapsed()
                );
                read_count
            };
            assert_eq!(validate(&tree, false), 1);
            let label = tree.insert(Some(owner), style.clone());
            assert_eq!(validate(&tree, false), 2);
            tree.set_text(label, "caption".into());
            assert_eq!(validate(&tree, false), n + 2);
            for _ in 1..n {
                tree.insert(Some(owner), style.clone());
            }
            let bound = 1 + 2 * n;
            assert_eq!(validate(&tree, false), bound);
            assert!(validate(&tree, true) > bound);
        }
    }
}
