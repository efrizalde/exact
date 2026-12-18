use super::*;

#[test]
fn walking_a_parent_preserves_a_fixed_width_childs_classification() {
    let mut tree = SimpleTree::default();
    let flex = BoxStyle {
        display: Display::Flex,
        ..BoxStyle::default()
    };
    let parent = tree.insert(None, flex.clone());
    let child = tree.insert(
        Some(parent),
        BoxStyle {
            size: [LengthValue::Px(17.), LengthValue::Auto],
            ..flex
        },
    );
    tree.insert(
        Some(child),
        BoxStyle {
            display: Display::Block,
            ..Default::default()
        },
    );
    let arena = FragmentArena::default();
    assert!(!natural_width_item(&tree, &arena, child, tree.style(child)));
    assert!(natural_width_item(
        &tree,
        &arena,
        parent,
        tree.style(parent)
    ));
    assert!(!natural_width_item(&tree, &arena, child, tree.style(child)));
}

#[test]
fn intrinsic_children_require_a_width_measurement() {
    let mut tree = SimpleTree::default();
    let column = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            ..Default::default()
        },
    );
    let block = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    let child = tree.insert(Some(column), block.clone());
    let arena = FragmentArena::default();
    let eligible = |tree: &SimpleTree| natural_width_item(tree, &arena, column, tree.style(column));
    assert!(eligible(&tree));
    let intrinsic = [
        LengthValue::Keyword(SizeKeyword::MinContent),
        LengthValue::Auto,
    ];
    for style in [
        BoxStyle {
            size: intrinsic,
            ..block.clone()
        },
        BoxStyle {
            min_size: intrinsic,
            ..block.clone()
        },
        BoxStyle {
            max_size: intrinsic,
            ..block
        },
    ] {
        tree.set_style(child, style);
        assert!(!eligible(&tree));
    }
}
