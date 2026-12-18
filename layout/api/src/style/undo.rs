//! A node's fields and a removed node, captured for a turn's undo records.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use admission::BitmapEdit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StyleChangeKind {
    PlacementOnly,
    SelfOnly,
    AffectsParent,
}

/// True when `new_s` differs from `old_s` solely in interior container properties that
/// cannot alter the `ConstraintSpace` or placement inputs `parent` constructs for `k`.
fn self_only_style_change(
    old_s: &BoxStyle,
    new_s: &BoxStyle,
    parent_s: &BoxStyle,
    prev_size: Option<LayoutSize>,
    calc: &CalcTable,
) -> bool {
    if old_s.leaf_sizing == crate::LeafSizing::Button
        || old_s.aspect_ratio.is_some()
        || !matches!(
            old_s.display,
            Display::Block
                | Display::Flex
                | Display::InlineFlex
                | Display::Grid
                | Display::InlineGrid
                | Display::GridLanes
                | Display::InlineGridLanes
        )
        || old_s.display != new_s.display
        || old_s.writing != new_s.writing
        || old_s.text_orientation != new_s.text_orientation
        || old_s.box_sizing != new_s.box_sizing
        || old_s.leaf_sizing != new_s.leaf_sizing
        || old_s.position != new_s.position
        || old_s.hypothetical_inline != new_s.hypothetical_inline
        || old_s.rendered_legend != new_s.rendered_legend
        || old_s.size != new_s.size
        || old_s.min_size != new_s.min_size
        || old_s.max_size != new_s.max_size
        || old_s.margin != new_s.margin
        || old_s.trimmed_margins != new_s.trimmed_margins
        || old_s.inset != new_s.inset
        || old_s.float != new_s.float
        || old_s.clear != new_s.clear
        || old_s.overflow != new_s.overflow
        || old_s.scrollbar_gutter != new_s.scrollbar_gutter
        || !old_s.same_flex_factors(new_s)
        || old_s.flex_basis != new_s.flex_basis
        || old_s.flex_outset != new_s.flex_outset
        || old_s.flex_item_keywords != new_s.flex_item_keywords
        || old_s.align_self != new_s.align_self
        || old_s.order != new_s.order
        || old_s.aspect_ratio != new_s.aspect_ratio
        || old_s.aspect_ratio_content_box != new_s.aspect_ratio_content_box
        || old_s.grid_item != new_s.grid_item
        || old_s.columns != new_s.columns
        || old_s.absolute_clearance != new_s.absolute_clearance
        || old_s.inset_credit != new_s.inset_credit
        || old_s.resolved_deps != new_s.resolved_deps
    {
        return false;
    }
    if old_s.padding == new_s.padding && old_s.border == new_s.border {
        return true;
    }
    // Padding or border changed: only self-contained if `border-box`, non-collapsing
    // with parent, basis-independent px padding, and edges are strictly inside the
    // previous border box so `parent` could not have clamped `k`'s size to its edges.
    if old_s.box_sizing != BoxSizing::BorderBox {
        return false;
    }
    let non_collapsing = old_s.display != Display::Block
        || matches!(
            parent_s.display,
            Display::Flex
                | Display::InlineFlex
                | Display::Grid
                | Display::InlineGrid
                | Display::GridLanes
                | Display::InlineGridLanes
        )
        || old_s.overflow[0] != Overflow::Visible
        || old_s.overflow[1] != Overflow::Visible
        || old_s.position != Position::Static
        || old_s.float != FloatSide::None;
    if !non_collapsing {
        return false;
    }
    if !old_s.padding.iter().all(|l| l.is_nonneg_finite_px())
        || !new_s.padding.iter().all(|l| l.is_nonneg_finite_px())
    {
        return false;
    }
    let Some(sz) = prev_size else {
        return false;
    };
    let Ok(old_p) = resolve_nonneg_edges(&old_s.padding, None, calc) else {
        return false;
    };
    let Ok(new_p) = resolve_nonneg_edges(&new_s.padding, None, calc) else {
        return false;
    };
    let old_e = [
        old_p[3] + old_p[1] + old_s.border.left + old_s.border.right,
        old_p[0] + old_p[2] + old_s.border.top + old_s.border.bottom,
    ];
    let new_e = [
        new_p[3] + new_p[1] + new_s.border.left + new_s.border.right,
        new_p[0] + new_p[2] + new_s.border.top + new_s.border.bottom,
    ];
    let dims = [sz.width, sz.height];
    for a in 0..2 {
        if new_e[a] > dims[a] || old_e[a] >= dims[a] {
            return false;
        }
        if let Ok(Some(spec)) = resolve_length(old_s.size[a], None, calc) {
            if old_e[a] > spec || new_e[a] > spec {
                return false;
            }
        }
        if let Ok(Some(mn)) = resolve_length(old_s.min_size[a], None, calc) {
            if old_e[a] > mn || new_e[a] > mn {
                return false;
            }
        }
    }
    true
}

#[derive(Default)]
pub(crate) struct AncestorUndo {
    pub(super) bitmap: Option<(NodeKey, BitmapEdit)>,
    refusal: RefusalWalk,
    deps: DependencyWalk,
    keywords: KeywordWalk,
}

impl AncestorUndo {
    #[inline(never)]
    pub(crate) fn advance(&mut self, tree: &mut SimpleTree, left: &mut usize) -> bool {
        if let Some((parent, edit)) = &mut self.bitmap {
            if !tree.advance_bitmap(*parent, edit, left) {
                return false;
            }
            self.bitmap = None;
        }
        tree.advance_refusal(&mut self.refusal, left)
            && tree.advance_deps(&mut self.deps, left)
            && tree.advance_keywords(&mut self.keywords, left)
    }

    pub(crate) fn pending(&self) -> bool {
        self.bitmap.is_some()
            || self.refusal.next.is_some()
            || self.deps.next.is_some()
            || self.keywords.next.is_some()
    }

    #[inline(never)]
    fn record_child(&mut self, node: &TreeNode, parent: NodeKey, attaching: bool) {
        let refusal = if node.style.display == Display::None {
            0
        } else {
            node.unsupported_boxes
        };
        let keywords = node.keyword_uses();
        let next = Some(parent);
        let has_deps = node.deps != SubtreeDeps::default()
            || !node.hints.counts_equal(SubtreeHints::default());
        self.deps.next = next.filter(|_| has_deps);
        let (empty_d, counted_d, empty_h, counted_h) = if attaching {
            (
                &mut self.deps.old,
                &mut self.deps.new,
                &mut self.deps.old_h,
                &mut self.deps.new_h,
            )
        } else {
            (
                &mut self.deps.new,
                &mut self.deps.old,
                &mut self.deps.new_h,
                &mut self.deps.old_h,
            )
        };
        *empty_d = SubtreeDeps::default();
        *counted_d = node.deps;
        *empty_h = SubtreeHints::default();
        *counted_h = node.hints;
        if attaching {
            self.refusal = RefusalWalk::new(next, 0, refusal);
            self.keywords = KeywordWalk::new(next, KeywordUses::default(), keywords);
        } else {
            self.refusal = RefusalWalk::new(next, refusal, 0);
            self.keywords = KeywordWalk::new(next, keywords, KeywordUses::default());
        }
    }
}

impl SimpleTree {
    /// Update ancestor `SubtreeDeps` and `SubtreeHints` and record any ancestor whose zero/non-zero
    /// summary bitmask changed (the only condition that alters normalization).
    #[inline(never)]
    pub(crate) fn adjust_crossed(
        &mut self,
        mut next: Option<NodeKey>,
        old: SubtreeDeps,
        new: SubtreeDeps,
        old_h: SubtreeHints,
        new_h: SubtreeHints,
        crossed: &mut Vec<NodeKey>,
    ) {
        if old == new && old_h.counts_equal(new_h) {
            return;
        }
        let mask = |d: &SubtreeDeps, h: &SubtreeHints| -> u16 {
            u16::from(d.percentage[0] != 0)
                | (u16::from(d.percentage[1] != 0) << 1)
                | (u16::from(d.calc[0] != 0) << 2)
                | (u16::from(d.calc[1] != 0) << 3)
                | (u16::from(d.available_block != 0) << 4)
                | (u16::from(d.clearance != 0) << 5)
                | (u16::from(d.nan_lengths != 0) << 6)
                | (u16::from(h.unproven_natural_height != 0) << 7)
                | (u16::from(h.intrinsic_depends_on_block != 0) << 8)
        };
        while let Some(k) = next {
            let n = self.node_mut(k);
            let before = mask(&n.deps, &n.hints);
            n.deps.replace(old, new);
            n.hints.replace(old_h, new_h);
            if mask(&n.deps, &n.hints) != before {
                crossed.push(k);
            }
            next = n.parent;
        }
    }
    /// Insert a node at the end of `parent`'s children without walking ancestor epochs.
    /// Appends any ancestors whose normalized dependency mask changed to `crossed`.
    pub fn insert_local(
        &mut self,
        parent: Option<NodeKey>,
        style: BoxStyle,
        crossed: &mut Vec<NodeKey>,
    ) -> NodeKey {
        self.insert_shared(parent, alloc::rc::Rc::new(style), crossed)
    }
    /// As [`Self::insert_local`], the node sharing a style other nodes may hold.
    pub(crate) fn insert_shared(
        &mut self,
        parent: Option<NodeKey>,
        style: alloc::rc::Rc<BoxStyle>,
        crossed: &mut Vec<NodeKey>,
    ) -> NodeKey {
        self.insert_box(parent, computed(style), Some(crossed))
    }

    pub(crate) fn clear_shared_dependencies(&mut self) {
        self.shared_deps.clear();
    }

    // Only a scan that succeeded with an empty table can populate this cache.
    // Every calculated length reads its entry, so adding entries cannot change a hit.
    fn known_dimensions(&self, style: &alloc::rc::Rc<BoxStyle>) -> Option<SubtreeDeps> {
        self.shared_deps
            .iter()
            .rev()
            .find(|(key, _)| key.as_ptr() == alloc::rc::Rc::as_ptr(style))
            .map(|(_, deps)| *deps)
    }

    fn dimensions(&mut self, style: &alloc::rc::Rc<BoxStyle>) -> SubtreeDeps {
        use alloc::rc::Rc;
        if Rc::strong_count(style) == 1 || !self.calc.expressions.is_empty() {
            return style.dependencies(&self.calc);
        }
        if let Some(deps) = self.known_dimensions(style) {
            return deps;
        }
        let deps = style.dependencies(&self.calc);
        if self.shared_deps.len() == 8 {
            self.shared_deps.remove(0);
        }
        self.shared_deps.push((Rc::downgrade(style), deps));
        deps
    }

    pub(super) fn insert_box(
        &mut self,
        parent: Option<NodeKey>,
        style: alloc::rc::Rc<BoxStyle>,
        crossed: Option<&mut Vec<NodeKey>>,
    ) -> NodeKey {
        if let Some(p) = parent {
            self.node(p);
        }
        let deps = self.dimensions(&style);
        let mut hints = Self::style_hints(&style, &self.calc, &deps);
        hints.node_flags = Self::compute_node_flags(&style, &self.plain_text, &self.calc, &deps);
        let refusal = style.admission(&self.plain_text, None);
        let unsupported_boxes = u32::from(refusal.is_some());
        let n = TreeNode {
            unsupported_boxes,
            refusal: refusal.map(Box::new),
            refusing_children: Default::default(),
            parent,
            keyword_children: KeywordUses::default(),
            children: vec![],
            ordinal: Default::default(),
            anonymous: core::cell::OnceCell::new(),
            style,
            text_style: self.plain_text.clone(),
            text: None,
            paragraph_limit: None,
            epoch: self.turn,
            style_epoch: self.turn,
            deps,
            hints,
            has_leaf: false,
        };
        let index = self.free.pop().unwrap_or_else(|| {
            let i = self.slots.len().try_into().expect("node table exhausted");
            self.slots.push((0, None));
            i
        });
        let slot = &mut self.slots[index as usize];
        slot.1 = Some(Box::new(n));
        let key = NodeKey {
            index,
            generation: slot.0,
        };
        if let Some(p) = parent {
            self.append_child(p, key);
            self.adjust_unsupported(Some(p), 0, unsupported_boxes);
            self.adjust_keywords(
                Some(p),
                KeywordUses::default(),
                self.node(key).keyword_uses(),
            );
            if let Some(crossed) = crossed {
                self.adjust_crossed(
                    Some(p),
                    SubtreeDeps::default(),
                    deps,
                    SubtreeHints::default(),
                    hints,
                    crossed,
                );
                self.touch_local(p);
            } else {
                self.adjust(
                    Some(p),
                    SubtreeDeps::default(),
                    deps,
                    SubtreeHints::default(),
                    hints,
                );
                self.touch(p);
            }
        }
        self.bump_natural_gen();
        key
    }
    /// Update `k`'s `BoxStyle` without walking ancestor epochs; touches `k` and its
    /// direct parent (if any) because a parent reads its child's `BoxStyle` directly.
    pub fn set_style_local(&mut self, k: NodeKey, style: BoxStyle, crossed: &mut Vec<NodeKey>) {
        self.set_shared_style(k, alloc::rc::Rc::new(style), None, crossed);
    }
    /// As [`Self::set_style_local`], the node sharing a style other nodes may hold.
    /// Classifies whether the edit affects only parent-consumed placement (`PlacementOnly`),
    /// only `k`'s own interior layout (`SelfOnly`, so `parent` is not touched until `k`'s
    /// outer answer actually changes), or both `k` and its parent (`AffectsParent`).
    pub(crate) fn set_shared_style(
        &mut self,
        k: NodeKey,
        style: alloc::rc::Rc<BoxStyle>,
        prev_frag_size: Option<LayoutSize>,
        crossed: &mut Vec<NodeKey>,
    ) -> StyleChangeKind {
        let style = computed(style);
        let old = self.previous_box_deps(k);
        let new = self.dimensions(&style);
        if old == new {
            if let Some(p) = self.parent(k) {
                let old_s = self.style(k);
                let ps = self.style(p);
                let placement_only = !self.has_measured_leaf(k)
                    && old_s.leaf_sizing != crate::LeafSizing::Button
                    && matches!(
                        old_s.display,
                        Display::Block | Display::Flex | Display::Grid | Display::GridLanes
                    )
                    && old_s.position == style.position
                    && matches!(
                        ps.display,
                        Display::Block | Display::Flex | Display::Grid | Display::GridLanes
                    )
                    && match old_s.position {
                        Position::Relative => true,
                        Position::Absolute => {
                            ps.position != Position::Static
                                && old_s.aspect_ratio.is_none()
                                && old_s.size[0].is_nonneg_finite_px()
                                && old_s.size[1].is_nonneg_finite_px()
                        }
                        _ => false,
                    }
                    && {
                        let mut probe = old_s.clone();
                        probe.inset = style.inset;
                        probe == *style
                    };
                if placement_only {
                    let turn = self.turn;
                    let node = self.node_mut(k);
                    node.style = style;
                    node.style_epoch = turn;
                    self.touch_local(p);
                    self.bump_natural_gen();
                    return StyleChangeKind::PlacementOnly;
                }
            }
        }
        let old_h = Self::style_hints(self.style(k), &self.calc, &old);
        let new_h = Self::style_hints(&style, &self.calc, &new);
        let self_only = old == new
            && old_h.counts_equal(new_h)
            && !self.has_measured_leaf(k)
            && self.parent(k).is_some_and(|p| {
                self_only_style_change(
                    self.style(k),
                    &style,
                    self.style(p),
                    prev_frag_size,
                    &self.calc,
                )
            });
        let visible = self.unsupported_boxes(k);
        let keywords = self.node(k).keyword_uses();
        let turn = self.turn;
        let node = self.node_mut(k);
        let refusal = style.admission(&node.text_style, node.text_class());
        let (before, after) = node.replace_refusal(refusal);
        node.unsupported_boxes = node.unsupported_boxes - before + after;
        node.anonymous = core::cell::OnceCell::new();
        node.style = style;
        node.style_epoch = turn;
        let new_visible = self.unsupported_boxes(k);
        let new_keywords = self.node(k).keyword_uses();
        self.adjust_keywords(self.parent(k), keywords, new_keywords);
        if visible != new_visible {
            self.adjust_child_refusal(k, visible, new_visible);
            let mut a = self.parent(k);
            while let Some(anc) = a {
                crossed.push(anc);
                a = self.parent(anc);
            }
        }
        self.adjust_crossed(Some(k), old, new, old_h, new_h, crossed);
        self.refresh_node_flags(k, Some(new));
        self.touch_local(k);
        let stay_local = self_only && visible == new_visible && keywords == new_keywords;
        if !stay_local {
            if let Some(p) = self.parent(k) {
                self.touch_local(p);
            }
        }
        self.bump_natural_gen();
        if stay_local {
            StyleChangeKind::SelfOnly
        } else {
            StyleChangeKind::AffectsParent
        }
    }
    /// Update `k`'s text style without walking ancestor epochs.
    pub fn set_text_style_local(
        &mut self,
        k: NodeKey,
        mut style: TextStyle,
        crossed: &mut Vec<NodeKey>,
    ) {
        style.font.font = style.font.font.at_size(style.font.size);
        let old = self.text_style(k).dependencies(&self.calc);
        let old_h = self.own_hints(k);
        let new = style.dependencies(&self.calc);
        let restyled = *self.text_style(k) != style;
        if let Some(table) = self.leaves.as_mut().filter(|_| restyled) {
            if matches!(table.get(k), Some(Some(_))) {
                table.set(k, Some(None));
            }
        }
        let visible = self.unsupported_boxes(k);
        let n = self.node_mut(k);
        // The fieldset reads this alignment even when the legend keeps its size.
        if n.style.rendered_legend && n.text_style.text_align != style.text_align {
            crossed.extend(n.parent);
        }
        let (before, after) = n.replace_refusal(n.style.admission(&style, n.text_class()));
        n.unsupported_boxes = n.unsupported_boxes - before + after;
        n.text_style = alloc::rc::Rc::new(style);
        let new_visible = self.unsupported_boxes(k);
        if visible != new_visible {
            self.adjust_child_refusal(k, visible, new_visible);
            let mut a = self.parent(k);
            while let Some(anc) = a {
                crossed.push(anc);
                a = self.parent(anc);
            }
        }
        let new_h = self.own_hints(k);
        self.adjust_crossed(Some(k), old, new, old_h, new_h, crossed);
        self.refresh_node_flags(k, None);
        self.touch_local(k);
        self.bump_natural_gen();
    }
    /// Update `k`'s paragraph line-clamp limit without walking ancestor epochs.
    pub fn set_paragraph_limit_local(
        &mut self,
        key: NodeKey,
        limit: Option<core::num::NonZeroU32>,
    ) {
        let node = self.node_mut(key);
        if node.paragraph_limit != limit {
            node.paragraph_limit = limit;
            self.touch_local(key);
            self.bump_natural_gen();
        }
    }
    /// Update `k`'s text without walking ancestor epochs.
    pub fn set_text_local(&mut self, k: NodeKey, text: String, crossed: &mut Vec<NodeKey>) {
        let was_nonempty = !self.text(k).is_empty();
        let now_nonempty = !text.is_empty();
        self.replace_text(k, text);
        if was_nonempty != now_nonempty {
            let th = |on: bool| SubtreeHints {
                unproven_natural_height: u32::from(on),
                ..Default::default()
            };
            self.adjust_crossed(
                Some(k),
                SubtreeDeps::default(),
                SubtreeDeps::default(),
                th(was_nonempty),
                th(now_nonempty),
                crossed,
            );
        }
        let n = self.node_mut(k);
        let (old, new) = n.replace_refusal(n.style.admission(&n.text_style, n.text_class()));
        if old != new {
            self.adjust_unsupported(Some(k), old, new);
            let mut a = self.parent(k);
            while let Some(anc) = a {
                crossed.push(anc);
                a = self.parent(anc);
            }
        }
        self.touch_local(k);
        self.bump_natural_gen();
    }
    /// Move `k` to `index` among `p`'s children without walking ancestor epochs.
    pub fn reparent_local(
        &mut self,
        k: NodeKey,
        p: NodeKey,
        index: usize,
        crossed: &mut Vec<NodeKey>,
    ) {
        let mut ancestor = Some(p);
        while let Some(a) = ancestor {
            assert_ne!(a, k, "cycle in layout tree");
            ancestor = self.parent(a);
        }
        let same_parent = self.parent(k) == Some(p);
        assert!(index <= self.children(p).len() - usize::from(same_parent));
        if same_parent {
            self.move_at(p, k, index, None);
            self.touch_local(p);
            self.bump_natural_gen();
            return;
        }
        if let Some(old_p) = self.parent(k) {
            self.detach_at(old_p, k, None);
            self.adjust_unsupported(Some(old_p), self.unsupported_boxes(k), 0);
            self.adjust_keywords(
                Some(old_p),
                self.node(k).keyword_uses(),
                KeywordUses::default(),
            );
            self.adjust_crossed(
                Some(old_p),
                *self.deps(k),
                SubtreeDeps::default(),
                self.node(k).hints,
                SubtreeHints::default(),
                crossed,
            );
            self.touch_local(old_p);
        }
        self.node_mut(k).parent = Some(p);
        self.insert_at(p, index, k, None);
        self.adjust_unsupported(Some(p), 0, self.unsupported_boxes(k));
        self.adjust_keywords(Some(p), KeywordUses::default(), self.node(k).keyword_uses());
        self.adjust_crossed(
            Some(p),
            SubtreeDeps::default(),
            *self.deps(k),
            SubtreeHints::default(),
            self.node(k).hints,
            crossed,
        );
        self.touch_local(p);
        self.bump_natural_gen();
    }
    /// Detach `k` from its parent and promote its direct children to roots, without
    /// walking ancestor epochs. Returns the removed node's former children.
    pub fn remove_one_local(&mut self, k: NodeKey, crossed: &mut Vec<NodeKey>) -> Vec<NodeKey> {
        if let Some(p) = self.parent(k) {
            self.detach_at(p, k, None);
            self.adjust_unsupported(Some(p), self.unsupported_boxes(k), 0);
            self.adjust_keywords(Some(p), self.node(k).keyword_uses(), KeywordUses::default());
            self.adjust_crossed(
                Some(p),
                *self.deps(k),
                SubtreeDeps::default(),
                self.node(k).hints,
                SubtreeHints::default(),
                crossed,
            );
            self.touch_local(p);
            self.node_mut(k).parent = None;
        }
        if let Some(table) = &mut self.leaves {
            table.set(k, None);
        }
        let slot = &mut self.slots[k.index as usize];
        let children = slot.1.take().unwrap().children;
        slot.0 += 1;
        assert!(
            slot.0 < NodeKey::ANONYMOUS_TEXT,
            "node generation exhausted"
        );
        for &c in &children {
            self.node_mut(c).parent = None;
            self.touch_local(c);
        }
        self.free.push(k.index);
        if let Some(removed) = &mut self.removed {
            removed.push(k);
        }
        self.bump_natural_gen();
        children
    }
    /// O(1) snapshot of one node's own mutable fields for transactional rollback.
    pub(crate) fn snapshot_fields(&mut self, k: NodeKey) -> NodeFieldsSnapshot {
        let has_leaf = self.leaves.as_mut().is_some_and(|table| table.save(k));
        let n = self.node(k);
        NodeFieldsSnapshot {
            style: n.style.clone(),
            text_style: n.text_style.clone(),
            text: n.text.clone(),
            refusal: n.refusal.as_deref().copied(),
            paragraph_limit: n.paragraph_limit,
            epoch: n.epoch,
            style_epoch: n.style_epoch,
            has_leaf,
        }
    }
    /// Restore a node's fields and prepare the repair of its ancestor summaries.
    pub(crate) fn restore_fields(
        &mut self,
        k: NodeKey,
        snap: NodeFieldsSnapshot,
        walk: &mut AncestorUndo,
    ) {
        let old_vert = self.unsupported_boxes(k);
        let parent = self.parent(k);
        // What the node counts for now, read before its leaf is put back: a removed
        // leaf no longer counts, and the restored one must be counted again.
        let cur_own_deps = self.own_deps(k);
        let cur_own_hints = self.own_hints(k);
        let keywords = self.node(k).keyword_uses();
        if let Some(table) = &mut self.leaves {
            table.restore(k, snap.has_leaf);
        }
        let node = self.node_mut(k);
        let (before, after) = node.replace_refusal(snap.refusal);
        node.unsupported_boxes = node.unsupported_boxes - before + after;
        node.style = snap.style;
        node.anonymous = core::cell::OnceCell::new();
        node.text_style = snap.text_style;
        node.text = snap.text;
        node.paragraph_limit = snap.paragraph_limit;
        node.epoch = snap.epoch;
        node.style_epoch = snap.style_epoch;
        node.has_leaf = snap.has_leaf;
        self.refresh_node_flags(k, None);
        let new_own_deps = self.own_deps(k);
        let new_own_hints = self.own_hints(k);
        let new_vert = self.unsupported_boxes(k);
        walk.refusal = RefusalWalk::new(parent, old_vert, new_vert).with_child(k);
        walk.deps = DependencyWalk::new(
            Some(k),
            cur_own_deps,
            new_own_deps,
            cur_own_hints,
            new_own_hints,
        );
        walk.keywords = KeywordWalk::new(parent, keywords, self.node(k).keyword_uses());
        self.bump_natural_gen();
    }
    fn undo_detach(&mut self, k: NodeKey, walk: &mut AncestorUndo) {
        if let Some(p) = self.parent(k) {
            self.detach_at(p, k, Some(walk));
            self.node_mut(k).parent = None;
            walk.record_child(self.node(k), p, false);
        }
    }

    /// One step of putting a reparented node back; whether it is back. A node given
    /// another parent is detached by one step and attached to its former parent by
    /// the next: the detach's ancestor repairs read child indices in the former
    /// parent, so its children move only once those repairs have finished.
    pub(crate) fn undo_reparent(
        &mut self,
        key: NodeKey,
        former: Option<(NodeKey, usize)>,
        walk: &mut AncestorUndo,
    ) -> bool {
        let parent = self.parent(key);
        match former {
            Some((old, index)) if parent == Some(old) => self.move_at(old, key, index, Some(walk)),
            Some(place) if parent.is_none() => {
                self.node_mut(key).parent = Some(place.0);
                self.undo_attach(key, place, walk);
            }
            _ => {
                self.undo_detach(key, walk);
                self.bump_natural_gen();
                return former.is_none();
            }
        }
        self.bump_natural_gen();
        true
    }

    fn undo_attach(&mut self, key: NodeKey, place: (NodeKey, usize), walk: &mut AncestorUndo) {
        let (parent, index) = place;
        self.insert_at(parent, index, key, Some(walk));
        walk.record_child(self.node(key), parent, true);
    }
    pub(crate) fn compute_node_flags(
        s: &BoxStyle,
        text_style: &TextStyle,
        calc: &CalcTable,
        box_deps: &SubtreeDeps,
    ) -> u8 {
        let no_own_inline_basis =
            matches!(s.display, Display::Block | Display::Flex | Display::Grid)
                && s.position != Position::Sticky
                && s.writing.mode == WritingMode::HorizontalTb
                && !s.establishes_columns()
                && matches!(
                    s.leaf_sizing,
                    crate::LeafSizing::Intrinsic | crate::LeafSizing::BlockText
                )
                && box_deps.percentage[0] == 0
                && box_deps.calc[0] == 0
                && {
                    let td = text_style.dependencies(calc);
                    td.percentage[0] == 0 && td.calc[0] == 0
                };
        let fixed_px_inline = no_own_inline_basis
            && s.size[0].is_nonneg_finite_px()
            && !matches!(s.min_size[0], LengthValue::Keyword(_))
            && !matches!(s.max_size[0], LengthValue::Keyword(_))
            && s.flex_item_keywords == FlexItemKeywords::default()
            && s.aspect_ratio.is_none();
        (u8::from(no_own_inline_basis) * SubtreeHints::NODE_NO_OWN_INLINE_BASIS)
            | (u8::from(fixed_px_inline) * SubtreeHints::NODE_FIXED_PX_INLINE)
    }

    /// Read before a style edit, while the subtree totals still describe the old box.
    pub(super) fn previous_box_deps(&self, k: NodeKey) -> SubtreeDeps {
        let n = self.node(k);
        if n.children.is_empty() && alloc::rc::Rc::ptr_eq(&n.text_style, &self.plain_text) {
            // A measured leaf contributes one block read. Plain text contributes none.
            let mut deps = n.deps;
            deps.available_block -= u32::from(n.has_leaf);
            return deps;
        }
        self.known_dimensions(&n.style)
            .unwrap_or_else(|| n.style.dependencies(&self.calc))
    }

    pub(crate) fn refresh_node_flags(&mut self, k: NodeKey, known: Option<SubtreeDeps>) {
        let n = self.node(k);
        let flags = if n.has_leaf {
            0
        } else {
            let deps = known.unwrap_or_else(|| n.style.dependencies(&self.calc));
            Self::compute_node_flags(&n.style, &n.text_style, &self.calc, &deps)
        };
        self.node_mut(k).hints.node_flags = flags;
    }

    pub(crate) fn style_hints(s: &BoxStyle, calc: &CalcTable, deps: &SubtreeDeps) -> SubtreeHints {
        let natural_ok = matches!(s.display, Display::Block | Display::Flex)
            && !s.size[0].is_intrinsic_keyword()
            && !s.min_size[0].is_intrinsic_keyword()
            && !s.max_size[0].is_intrinsic_keyword()
            && !s.size[1].is_intrinsic_keyword()
            && !s.min_size[1].is_intrinsic_keyword()
            && !s.max_size[1].is_intrinsic_keyword()
            && (s.display != Display::Flex
                || s.flex_wrap == FlexWrap::Nowrap
                || matches!(
                    s.flex_direction,
                    FlexDirection::Row | FlexDirection::RowReverse
                ))
            && matches!(s.position, Position::Static | Position::Relative)
            && s.float == FloatSide::None
            && s.writing.mode == WritingMode::HorizontalTb
            && matches!(
                s.leaf_sizing,
                crate::LeafSizing::Intrinsic | crate::LeafSizing::BlockText
            )
            && s.aspect_ratio.is_none()
            && (s.size[1] == LengthValue::Auto || s.size[1].is_nonneg_finite_px())
            && (s.min_size[1] == LengthValue::Auto || s.min_size[1].is_zero_px())
            && s.max_size[1] == LengthValue::Auto
            && s.flex_basis == LengthValue::Auto
            && s.flex_item_keywords == FlexItemKeywords::default()
            && matches!(s.overflow[0], Overflow::Visible | Overflow::Clip)
            && matches!(s.overflow[1], Overflow::Visible | Overflow::Clip)
            && s.columns.is_none()
            && deps.percentage[1] == 0
            && deps.calc[1] == 0
            && !s.gap[1].reads_basis(calc);
        SubtreeHints {
            unproven_natural_height: u32::from(!natural_ok),
            intrinsic_depends_on_block: u32::from(
                s.aspect_ratio.is_some()
                    || s.writing.mode != WritingMode::HorizontalTb
                    || s.columns.is_some()
                    || (matches!(s.display, Display::Flex | Display::InlineFlex)
                        && matches!(
                            s.flex_direction,
                            FlexDirection::Column | FlexDirection::ColumnReverse
                        )
                        && s.flex_wrap != FlexWrap::Nowrap),
            ),
            node_flags: 0,
        }
    }

    fn own_deps(&self, k: NodeKey) -> SubtreeDeps {
        let n = self.node(k);
        let mut d = n.style.dependencies(&self.calc);
        d.replace(
            SubtreeDeps::default(),
            n.text_style.dependencies(&self.calc),
        );
        if self.has_measured_leaf(k) {
            d.available_block += 1;
        }
        d
    }

    pub(crate) fn own_hints(&self, k: NodeKey) -> SubtreeHints {
        let n = self.node(k);
        let bd = n.style.dependencies(&self.calc);
        let mut h = Self::style_hints(&n.style, &self.calc, &bd);
        if n.text_style.properties.is_some() {
            h.unproven_natural_height += 1;
        }
        if n.text.as_deref().is_some_and(|t| !t.bytes.is_empty()) {
            h.unproven_natural_height += 1;
        }
        if self.has_measured_leaf(k) {
            let leaf_final = self
                .leaves
                .as_ref()
                .and_then(|t| t.get(k))
                .and_then(|c| c.as_ref().map(|s| s.natural_block_is_final()));
            if leaf_final != Some(true) {
                h.unproven_natural_height += 1;
            }
        }
        h
    }
    /// Undo `insert_local` in O(depth + siblings), restoring exact slot/free-list state
    /// without advancing generation.
    pub(crate) fn undo_insert(&mut self, k: NodeKey, grew_slots: bool, walk: &mut AncestorUndo) {
        self.undo_detach(k, walk);
        if let Some(table) = &mut self.leaves {
            table.set(k, None);
        }
        self.slots[k.index as usize].1 = None;
        if grew_slots {
            debug_assert_eq!(k.index as usize + 1, self.slots.len());
            self.slots.pop();
        } else {
            self.free.push(k.index);
        }
        self.bump_natural_gen();
    }
    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }
    pub(crate) fn will_grow_slots(&self) -> bool {
        self.free.is_empty()
    }
    /// Remove a single node while capturing everything needed for exact O(1) rollback.
    /// Its children are orphaned after, by `orphan_children`.
    pub(crate) fn remove_one_capturing(
        &mut self,
        k: NodeKey,
        crossed: &mut Vec<NodeKey>,
        save_leaf: bool,
    ) -> RemovedNode {
        let parent = self.parent(k);
        let index = self.child_index(k);
        let parent_epoch = parent.map(|p| self.epoch(p));
        if let Some(p) = parent {
            self.detach_at(p, k, None);
            self.adjust_unsupported(Some(p), self.unsupported_boxes(k), 0);
            self.adjust_keywords(Some(p), self.node(k).keyword_uses(), KeywordUses::default());
            self.adjust_crossed(
                Some(p),
                *self.deps(k),
                SubtreeDeps::default(),
                self.node(k).hints,
                SubtreeHints::default(),
                crossed,
            );
            self.touch_local(p);
            self.node_mut(k).parent = None;
        }
        let has_leaf = save_leaf && self.leaves.as_mut().is_some_and(|table| table.save(k));
        if let Some(table) = &mut self.leaves {
            table.set(k, None);
        }
        let slot = &mut self.slots[k.index as usize];
        let mut node = slot.1.take().unwrap();
        slot.0 += 1;
        assert!(
            slot.0 < NodeKey::ANONYMOUS_TEXT,
            "node generation exhausted"
        );
        // Its children keep it for a parent until `orphan_children` has taken each.
        let child_epochs = Vec::with_capacity(node.children.len());
        node.parent = parent;
        self.free.push(k.index);
        if let Some(removed) = &mut self.removed {
            removed.push(k);
        }
        self.bump_natural_gen();
        RemovedNode {
            key: k,
            parent,
            parent_epoch,
            index,
            node,
            child_epochs,
            has_leaf,
        }
    }
    /// Leaves up to 64 more children of a removed box without a parent, each at the
    /// turn's epoch, and returns them.
    pub(crate) fn orphan_children<'a>(&mut self, removed: &'a mut RemovedNode) -> &'a [NodeKey] {
        let from = removed.child_epochs.len();
        let children = &removed.node.children[from..];
        let children = &children[..children.len().min(64)];
        for &c in children {
            let child = self.node(c);
            removed.child_epochs.push((c, child.epoch, child.ordinal));
            self.node_mut(c).parent = None;
            self.touch_local(c);
        }
        children
    }
    /// Gives up to 64 children of a removed box their parent, place and epoch back,
    /// before the box itself is restored; whether more remain.
    pub(crate) fn restore_children(&mut self, removed: &mut RemovedNode) -> bool {
        for _ in 0..64 {
            let Some((c, epoch, ordinal)) = removed.child_epochs.pop() else {
                return false;
            };
            let child = self.node_mut(c);
            child.ordinal = ordinal;
            child.parent = Some(removed.key);
            child.epoch = epoch;
        }
        !removed.child_epochs.is_empty()
    }
    /// Exact inverse of `remove_one_capturing`, once `restore_children` has restored
    /// every child.
    pub(crate) fn restore_removed(&mut self, removed: RemovedNode, walk: &mut AncestorUndo) {
        debug_assert!(removed.child_epochs.is_empty());
        let popped = self.free.pop();
        debug_assert_eq!(popped, Some(removed.key.index));
        let slot = &mut self.slots[removed.key.index as usize];
        slot.0 -= 1;
        debug_assert_eq!(slot.0, removed.key.generation);
        slot.1 = Some(removed.node);
        if let Some(table) = &mut self.leaves {
            table.restore(removed.key, removed.has_leaf);
        }
        slot.1.as_mut().unwrap().has_leaf = removed.has_leaf;
        if let (Some(p), Some(idx)) = (removed.parent, removed.index) {
            self.undo_attach(removed.key, (p, idx), walk);
            if let Some(ep) = removed.parent_epoch {
                self.node_mut(p).epoch = ep;
            }
        }
        self.bump_natural_gen();
    }
}

pub(crate) struct NodeFieldsSnapshot {
    style: alloc::rc::Rc<BoxStyle>,
    text_style: alloc::rc::Rc<TextStyle>,
    text: Option<alloc::rc::Rc<StoredText>>,
    refusal: Option<LayoutRefusal>,
    paragraph_limit: Option<core::num::NonZeroU32>,
    epoch: Epoch,
    style_epoch: Epoch,
    has_leaf: bool,
}

impl RemovedNode {
    /// Whether `orphan_children` has taken every child.
    pub(crate) fn orphaned(&self) -> bool {
        self.child_epochs.len() == self.node.children.len()
    }
}

pub(crate) struct RemovedNode {
    pub(crate) key: NodeKey,
    pub(crate) parent: Option<NodeKey>,
    parent_epoch: Option<Epoch>,
    pub(crate) index: Option<usize>,
    node: Box<TreeNode>,
    child_epochs: Vec<(NodeKey, Epoch, order::Ordinal)>,
    has_leaf: bool,
}
