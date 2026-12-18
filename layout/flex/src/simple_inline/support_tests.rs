use super::*;

#[test]
fn a_stretch_size_or_content_minimum_excludes_the_subtree_before_flex_layout() {
    use LengthValue::{Auto, Keyword, Px};
    let stretch = Keyword(SizeKeyword::Stretch);
    let allowed = ALLOW_BLOCK | ALLOW_GRID | ALLOW_LEAF;
    for (width, min, max, simple) in [
        (Px(100.), Auto, Auto, true),
        (stretch, Auto, Auto, false),
        (Px(100.), stretch, Auto, false),
        (Px(100.), Keyword(SizeKeyword::MinContent), Auto, false),
        (Px(100.), Auto, stretch, false),
    ] {
        let mut tree = SimpleTree::default();
        let flex = BoxStyle {
            display: Display::Flex,
            size: [width, Px(40.)],
            ..Default::default()
        };
        let root = tree.insert(None, flex.clone());
        let inner = tree.insert(
            Some(root),
            BoxStyle {
                size: [Px(40.), Px(20.)],
                min_size: [Auto, min],
                ..flex
            },
        );
        tree.insert(
            Some(inner),
            BoxStyle {
                display: Display::Block,
                size: [Px(30.), Px(10.)],
                max_size: [max, Auto],
                ..Default::default()
            },
        );
        let arena = FragmentArena::default();
        let generation = tree.natural_gen().unwrap();
        let result = can_simple_flex_subtree(&tree, &arena, root, MAX_INLINE_DEPTH, allowed);
        assert_eq!(
            matches!(result, SubtreeCheck::Yes(_)),
            simple,
            "{width:?} {min:?} {max:?}"
        );
        assert_eq!(
            arena.natural_flag(root, generation, SIMPLE_FLEX_SLOT),
            Some(simple)
        );
        for node in [root, inner] {
            let validated = validate_flex_children(
                &tree,
                &arena,
                node,
                tree.style(node),
                0,
                tree.children(node),
                None,
                MAX_INLINE_DEPTH,
                allowed,
                true,
            );
            let limit = if node == root { min } else { max };
            assert_eq!(validated.is_some(), limit == Auto);
        }
    }
}
