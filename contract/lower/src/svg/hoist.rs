//! Hoisting non-constant `if`/`elif`/`else` conditionals out of `<svg>` (`LLP 1254.001` D2).

use super::{constant_children, plain_svg};
use crate::keyframes::Limit;
use contract_syntax::{Expr, Node};
use std::collections::BTreeSet;

/// Maximum number of `<svg>` arms produced by hoisting a non-constant conditional
/// out of `<svg>` (`LLP 1254.001` D2).
const MAX_HOISTED_SVG_ARMS: usize = 32;

/// Distribute an `<svg>` element over a direct non-constant `Node::When` child
/// (`LLP 1254.001` D2) when all arms contain only plain SVG geometry and no
/// arm-owned component state, up to [`MAX_HOISTED_SVG_ARMS`] arms.
pub(crate) fn hoist_conditional_svg(
    node: &Node,
    decide: &mut impl FnMut(&Expr) -> Result<Option<bool>, Limit>,
    arm_owners: &BTreeSet<u32>,
) -> Option<Node> {
    let Node::Element {
        tag,
        positional,
        attrs,
        children,
        span,
        instance,
    } = node
    else {
        return None;
    };
    if tag != "svg"
        || !children
            .iter()
            .any(|node| matches!(node, Node::When { .. }))
    {
        return None;
    }

    let folded = constant_children(children, decide, arm_owners);
    if !folded
        .iter()
        .any(|(node, _)| matches!(node, Node::When { .. }))
        || !plain_svg(children, arm_owners)
    {
        return None;
    }

    // Each split replaces one leaf with two, including an empty drawing.
    let mut remaining_splits = MAX_HOISTED_SVG_ARMS - 1;
    let wrap_svg = |children| Node::Element {
        tag: tag.clone(),
        positional: positional.clone(),
        attrs: attrs.clone(),
        children,
        span: *span,
        instance: *instance,
    };
    distribute(folded, decide, arm_owners, &wrap_svg, &mut remaining_splits)
}

fn distribute(
    folded: Vec<(&Node, Option<Limit>)>,
    decide: &mut impl FnMut(&Expr) -> Result<Option<bool>, Limit>,
    arm_owners: &BTreeSet<u32>,
    wrap_svg: &impl Fn(Vec<Node>) -> Node,
    remaining_splits: &mut usize,
) -> Option<Node> {
    let mut choices = folded
        .iter()
        .enumerate()
        .filter(|(_, (node, _))| matches!(node, Node::When { .. }));
    let Some((index, (when, limit))) = choices.next() else {
        return Some(wrap_svg(
            folded.into_iter().map(|(node, _)| node.clone()).collect(),
        ));
    };
    // Independent conditions would multiply the number of drawings.
    if limit.is_some() || choices.next().is_some() {
        return None;
    }
    let Node::When {
        tag,
        cond,
        then,
        otherwise,
        span,
    } = when
    else {
        return None;
    };
    *remaining_splits = remaining_splits.checked_sub(1)?;
    let mut arm = |children: &[Node]| {
        // Substitute at the original paint position. Clone shapes only at the leaves.
        let mut branch = folded.clone();
        branch.splice(
            index..=index,
            constant_children(children, decide, arm_owners),
        );
        let selected = distribute(branch, decide, arm_owners, wrap_svg, remaining_splits)?;
        Some(vec![selected])
    };
    Some(Node::When {
        tag: *tag,
        cond: cond.clone(),
        then: arm(then)?,
        otherwise: arm(otherwise)?,
        span: *span,
    })
}
