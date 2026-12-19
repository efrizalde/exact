//! Local safe-area lengths settle against the same frames the host receives (LLP 1245.000 S3).
use super::*;
use exact_core::layout_seam::OwnerBlock;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct PaneQuery {
    pub size: [Option<i32>; 2],
    pub minimum_margins: Option<[i32; 2]>,
}

#[derive(Clone, Default)]
pub(super) struct Depths {
    pub insets: [i32; 5],
    pub regions: Option<Rc<[[i32; 4]; 5]>>,
}

#[derive(Clone, Default)]
pub(super) struct Observations {
    expansions: BTreeMap<SlotId, Expansion>,
    padding: BTreeMap<SlotId, [Option<i32>; 4]>,
    pub(super) containers: BTreeMap<SlotId, (i32, Option<i32>)>,
    pub(super) queries: BTreeMap<SlotId, PaneQuery>,
    pub(super) owners: BTreeMap<SlotId, OwnerBlock>,
    pub(super) readers: BTreeMap<SlotId, Depths>,
    pub(super) views: BTreeMap<SlotId, exact_core::layout_seam::driver::ViewRegions>,
}

impl CoreLayoutDriver {
    pub(super) fn record_padding(&mut self, slot: SlotId, limits: [Option<i32>; 4]) {
        let previous = self
            .observations
            .as_ref()
            .and_then(|s| s.padding.get(&slot))
            .copied();
        if previous.unwrap_or_default() == limits {
            return;
        }
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if limits == [None; 4] {
            state.padding.remove(&slot);
        } else {
            state.padding.insert(slot, limits);
        }
    }

    pub(super) fn settled_padding(&self, slot: SlotId) -> Option<([i32; 4], [Option<i32>; 4])> {
        let key = self.nodes.find(&slot_key(slot))?.key?;
        let fragment = self.job.accepted_fragment(key)?;
        let p = self.job.arena().with(fragment, |f| f.padding);
        let used = [p.top, p.right, p.bottom, p.left].map(|v| v.raw().max(0));
        let limits = self
            .observations
            .as_ref()
            .and_then(|s| s.padding.get(&slot))
            .copied()
            .unwrap_or_default();
        Some((used, limits))
    }

    pub(super) fn observe_query(&mut self, slot: SlotId) {
        let state = self.observations.get_or_insert_with(Default::default);
        if !state.queries.contains_key(&slot) {
            Rc::make_mut(state)
                .queries
                .insert(slot, PaneQuery::default());
        }
    }

    // Pane constraints are fixed before layout. A fitted axis reads the
    // next fixed ancestor, even through an intervening scroll view.
    pub(super) async fn refresh_queries(
        &mut self,
        slices: &LayoutCheckpoints,
    ) -> Result<(), CoreFault> {
        let Some(state) = self.observations.as_ref() else {
            return Ok(());
        };
        let mut changed = Vec::new();
        let mut cache = BTreeMap::new();
        let mut chain = Vec::new();
        for (&slot, &old) in &state.queries {
            slices.charge().await;
            let mut query = PaneQuery::default();
            if !state.containers.is_empty() {
                let mut at = Some(slot);
                while let Some(id) = at {
                    slices.charge().await;
                    if let Some(&known) = cache.get(&id) {
                        query = known;
                        break;
                    }
                    let declared = state.containers.get(&id).copied();
                    chain.push((id, declared));
                    if matches!(declared, Some((_, Some(_)))) {
                        break;
                    }
                    at = self.nodes.find(&slot_key(id)).and_then(|m| m.parent);
                }
                // Cache only this pass. Reparenting and withdrawal need no invalidation.
                while let Some((id, declared)) = chain.pop() {
                    slices.charge().await;
                    if let Some((w, h)) = declared {
                        query.size = [Some(w), h.or(query.size[1])];
                        // Only a fitted height can inherit through a nearer pane.
                        query.minimum_margins =
                            state.owners.get(&id).and_then(|o| o.minimum_margins);
                    }
                    cache.insert(id, query);
                }
            }
            if query != old {
                changed.push((slot, query));
            }
        }
        for (id, query) in changed {
            slices.charge().await;
            Rc::make_mut(self.observations.as_mut().unwrap())
                .queries
                .insert(id, query);
            let Some(meta) = self.nodes.find(&slot_key(id)) else {
                continue;
            };
            let Some(key) = meta.key else { continue };
            let (kind, style) = (meta.kind, meta.style.clone());
            let (_, next) = self.styled_for(id, kind, &style)?;
            if self.job.tree().style(key) != &*next {
                self.job.txn_set_shared_style(key, next);
            }
        }
        Ok(())
    }

    pub(super) fn record_owner(
        &mut self,
        id: SlotId,
        owner: Option<OwnerBlock>,
        container: Option<(i32, Option<i32>)>,
    ) {
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if let Some(size) = container {
            state.containers.insert(id, size);
        } else {
            state.containers.remove(&id);
        }
        let changed_space = match owner {
            Some(report) => state.owners.insert(id, report).is_none(),
            None => state.owners.remove(&id).is_some(),
        };
        if changed_space {
            self.releafed.push(id);
        }
    }

    pub(super) fn restyle_reader(
        &mut self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) -> Result<(Rc<ComputedStyle>, Rc<BoxStyle>), CoreFault> {
        let Some(state) = self
            .observations
            .as_mut()
            .filter(|s| s.views.contains_key(&id))
        else {
            return self.styled_for(id, kind, style);
        };
        let views = &mut Rc::make_mut(state).views;
        let old = core::mem::take(&mut views.get_mut(&id).unwrap().edges);
        let result = self.styled_for(id, kind, style)?;
        let views = &mut Rc::make_mut(self.observations.as_mut().unwrap()).views;
        let reader = views.get_mut(&id).unwrap();
        if reader.edges == 0 {
            views.remove(&id);
        } else if reader.edges & !old != 0 {
            // UIKit may have changed an edge we previously ignored.
            reader.measured = None;
        }
        Ok(result)
    }

    pub(super) fn record_view_regions(
        &mut self,
        id: SlotId,
        generation: u32,
        bands: Option<[[i32; 4]; 4]>,
    ) {
        let Some(state) = self.observations.as_mut() else {
            return;
        };
        if let Some(reader) = Rc::make_mut(state).views.get_mut(&id) {
            reader.generation = generation;
            reader.measured = bands.map(Rc::new);
        }
    }

    pub(super) fn observe_reader(&mut self, slot: SlotId, regional: bool, view_edges: u16) {
        let state = self.observations.get_or_insert_with(Default::default);
        if view_edges != 0
            && !state
                .views
                .get(&slot)
                .is_some_and(|v| v.edges & view_edges == view_edges)
        {
            Rc::make_mut(state).views.entry(slot).or_default().edges |= view_edges;
        }
        if state
            .readers
            .get(&slot)
            .is_some_and(|r| !regional || r.regions.is_some())
        {
            return;
        }
        let reader = Rc::make_mut(state).readers.entry(slot).or_default();
        if regional {
            reader.regions = Some(Default::default());
        }
    }

    pub(super) fn forget_observations(&mut self, slot: SlotId) {
        if let Some(state) = self.observations.as_mut() {
            if state.queries.contains_key(&slot)
                || state.containers.contains_key(&slot)
                || state.readers.contains_key(&slot)
                || state.owners.contains_key(&slot)
                || state.expansions.contains_key(&slot)
                || state.padding.contains_key(&slot)
            {
                let state = Rc::make_mut(state);
                state.containers.remove(&slot);
                state.queries.remove(&slot);
                state.owners.remove(&slot);
                state.expansions.remove(&slot);
                state.padding.remove(&slot);
                state.readers.remove(&slot);
                state.views.remove(&slot);
            }
        }
    }

    fn changed_depth(&self, state: &Observations, slot: SlotId) -> Option<Depths> {
        let old = state.readers.get(&slot)?;
        let node = self.nodes.find(&slot_key(slot))?;
        if !node.participates {
            return None;
        }
        let w = i64::from(node.size.width.raw());
        let h = i64::from(node.size.height.raw());
        let mut local = [0; 5];
        let mut regions = [[0; 4]; 5];
        if let Some((owner, x, y)) = self.allocation(state, slot) {
            if old.regions.is_some() {
                regions = owner
                    .regions
                    .unwrap_or([owner.band; 5])
                    .map(|band| owner.overlap_with(band, x, y, w, h));
            }
            local[..4].copy_from_slice(&owner.overlap(x, y, w, h));
            let gap = (i64::from(owner.size.height) - y - h).max(0);
            let keyboard = self
                .env
                .as_ref()
                .map_or(0., |env| (env.keyboard_height - env.keyboard_gap).max(0.));
            let units = owner
                .keyboard
                .unwrap_or_else(|| (f64::from(keyboard) * 64. + 0.5) as i32);
            local[4] = (i64::from(units) - gap).max(0) as i32;
        }
        // A scroll view consumes its owner's overlap. Its children still have
        // their own UIKit margins, already in each child's coordinate space.
        if let Some(view) = state.views.get(&slot).filter(|v| v.edges != 0) {
            if let Some(measured) = view.measured.as_deref() {
                regions[1..].copy_from_slice(measured);
            }
        }
        let changed = old
            .regions
            .as_deref()
            .is_some_and(|previous| *previous != regions);
        (changed || old.insets != local).then(|| Depths {
            insets: local,
            regions: if changed {
                Some(Rc::new(regions))
            } else {
                old.regions.clone()
            },
        })
    }

    pub(super) fn placed_box_offset(&self, slot: SlotId, meta: &NodeMeta) -> LayoutPoint {
        let mut pos = self.dom_offset(slot, meta);
        if let Some(e) = self
            .observations
            .as_ref()
            .and_then(|s| s.expansions.get(&slot))
        {
            pos.y = pos.y + LayoutUnit::from_raw(e.shift());
        }
        pos
    }

    fn allocation(
        &self,
        observations: &Observations,
        slot: SlotId,
    ) -> Option<(OwnerBlock, i64, i64)> {
        let (mut x, mut y) = (0i64, 0i64);
        let mut id = slot;
        loop {
            let meta = self.nodes.find(&slot_key(id))?;
            if id != slot && matches!(meta.interior.as_deref(), Some(LayoutInterior::Scroll(_))) {
                return None;
            }
            let offset = self.placed_box_offset(id, meta);
            x += i64::from(offset.x.raw());
            y += i64::from(offset.y.raw());
            if let Some(owner) = observations.owners.get(&id) {
                return Some((*owner, x, y));
            }
            let Some(parent) = meta.parent else {
                let document = OwnerBlock {
                    size: self.viewport_space,
                    band: self.safe_area,
                    cover: true,
                    keyboard: None,
                    reserved: 0,
                    minimum_margins: None,
                    regions: observations.readers.get(&slot).and_then(|r| {
                        r.regions.as_ref()?;
                        self.env.as_ref()?.regions.units()
                    }),
                };
                return Some((document, x, y));
            };
            id = parent;
        }
    }

    pub(super) async fn refresh_observations(
        &mut self,
        slices: &LayoutCheckpoints,
        dirty_emit: &mut Vec<SlotId>,
        released: &mut BTreeMap<SlotId, u8>,
    ) -> Result<bool, CoreFault> {
        let Some(state) = self.observations.as_ref() else {
            return Ok(false);
        };
        let mut changed = Vec::new();
        for (&id, &old) in &state.expansions {
            slices.charge().await;
            let mut new = self.expansion_at(state, id, old)?;
            // If crediting padding moves the edge clear and releasing it
            // restores contact, keep that padding in flow. The retry belongs
            // to this flush only. Preserve the decision while contact lasts.
            if old.by != new.by || old.whole != 0 {
                for i in 0..4 {
                    let bit = 1 << i;
                    if new.by[i] > 0 {
                        new.whole |=
                            bit & (old.whole | released.get(&id).copied().unwrap_or_default());
                    } else if old.by[i] > 0 {
                        *released.entry(id).or_default() |= bit;
                    }
                }
            }
            let depth = self.changed_depth(state, id);
            if old != new || depth.is_some() {
                changed.push((id, Some(new), depth));
            }
        }
        for &id in state.readers.keys() {
            slices.charge().await;
            if !state.expansions.contains_key(&id) {
                if let Some(depth) = self.changed_depth(state, id) {
                    changed.push((id, None, Some(depth)));
                }
            }
        }
        let mut dirty = false;
        for (id, expansion, depth) in changed {
            let state = Rc::make_mut(self.observations.as_mut().unwrap());
            if let Some(new) = expansion {
                let old = state.expansions.insert(id, new).unwrap();
                // An aligned box moves after flex sizing. Recheck observations
                // in its subtree without invalidating the solver's sizes.
                if old.shift() != new.shift() {
                    dirty_emit.push(id);
                    dirty = true;
                    if depth.is_none() {
                        continue;
                    }
                }
            }
            if let Some(new) = depth {
                state.readers.insert(id, new);
            }
            let Some(meta) = self.nodes.find(&slot_key(id)) else {
                continue;
            };
            let Some(key) = meta.key else {
                continue;
            };
            let (kind, style) = (meta.kind, meta.style.clone());
            let (_, next) = self.styled_for(id, kind, &style)?;
            if self.job.tree().style(key) != &*next {
                self.job.txn_set_shared_style(key, next);
                dirty = true;
            }
        }
        Ok(dirty)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Expansion {
    policy: u16,
    by: [i32; 4],
    whole: u8,
    basis: Option<LayoutUnit>,
    main: Option<usize>,
    stretch: bool,
}

impl Expansion {
    fn shift(self) -> i32 {
        if self.policy & 32 != 0 {
            self.by[2]
        } else {
            0
        }
    }
}
impl CoreLayoutDriver {
    pub(super) fn observe_expansion(
        &mut self,
        id: SlotId,
        style: &ComputedStyle,
    ) -> Option<Expansion> {
        use exact_core::style_ir::{StylePropId, StyleValue};
        let old = self
            .observations
            .as_ref()
            .and_then(|s| s.expansions.get(&id))
            .copied();
        match style.extension(StylePropId::SAFE_AREA) {
            Some(StyleValue::Keyword(policy)) if policy != 0 => {
                if old.is_some_and(|v| v.policy == policy) {
                    return old;
                }
                let entry = Expansion {
                    policy,
                    ..Default::default()
                };
                Rc::make_mut(self.observations.get_or_insert_with(Default::default))
                    .expansions
                    .insert(id, entry);
                Some(entry)
            }
            _ => {
                if old.is_some() {
                    Rc::make_mut(self.observations.as_mut().unwrap())
                        .expansions
                        .remove(&id);
                }
                None
            }
        }
    }

    // Measure from the margin edge, which stays in flow even as the border
    // reaches into the band. Only the nearest mounted controller contributes.
    fn expansion_at(
        &self,
        state: &Observations,
        id: SlotId,
        old: Expansion,
    ) -> Result<Expansion, CoreFault> {
        let mut result = Expansion {
            policy: old.policy,
            ..Default::default()
        };
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(result);
        };
        if !meta.participates || state.owners.contains_key(&id) {
            return Ok(result);
        }
        let Some((owner, x, y)) = self.allocation(state, id) else {
            return Ok(result);
        };
        if owner.reserved == 0 {
            return Ok(result);
        }
        let Some(key) = meta.key else {
            return Ok(result);
        };
        let tree = self.job.tree();
        let y = y - i64::from(old.shift());
        let basis = self.job.accepted_fragment(key).and_then(|fragment| {
            let arena = self.job.arena();
            let space = arena.with(fragment, |f| f.key.0);
            arena.space(space).percent_basis[0]
        });
        let margins = resolve_lengths(tree.style(key).margin, [basis; 4], tree.calc_table())
            .map_err(|_| CoreFault::OutOfBounds)?;
        let gaps = [
            y,
            i64::from(owner.size.width) - x - i64::from(meta.size.width.raw()),
            i64::from(owner.size.height) - y - i64::from(meta.size.height.raw()),
            x,
        ];
        let depths = |bits: u16, i: usize| {
            let container = if bits & (1 << i) != 0 {
                owner.band[i]
            } else {
                0
            };
            let keys = if i == 2 && bits & 16 != 0 {
                owner.keyboard.unwrap_or_default()
            } else {
                0
            };
            container.max(keys)
        };
        let reserved = u16::from(owner.reserved);
        let across = [i64::from(owner.size.width), i64::from(owner.size.height)];
        result.by = core::array::from_fn(|i| {
            let span = across[i % 2];
            if gaps[(i + 1) % 4] >= span || gaps[(i + 3) % 4] >= span {
                return 0;
            }
            let by = tree
                .style(key)
                .flex_outset
                .as_ref()
                .map_or(0, |e| e.by[i].raw());
            let gap = gaps[i] + i64::from(by) - i64::from(margins[i].unwrap_or_default().raw());
            if gap <= 0 || gap > i64::from(depths(reserved, i)) || (old.policy & 32 != 0 && i != 2)
            {
                return 0;
            }
            (gap as i32 - depths(reserved & !old.policy, i)).max(0)
        });
        if result.by != [0; 4] && old.policy & 32 == 0 {
            result.basis = basis;
            if let Some(parent) = meta
                .parent
                .and_then(|p| self.key_of(p))
                .map(|p| tree.style(p))
            {
                if parent.display == Display::Flex {
                    let main = usize::from(matches!(
                        parent.flex_direction,
                        FlexDirection::Column | FlexDirection::ColumnReverse
                    ));
                    result.main = Some(main);
                    result.stretch = tree.style(key).cross_alignment(parent, 1 - main).1;
                }
            }
        }
        Ok(result)
    }

    pub(super) fn expand_box(
        &mut self,
        style: &mut BoxStyle,
        authored: &ComputedStyle,
        expansion: Expansion,
    ) -> Result<(), CoreFault> {
        let by = expansion.by;
        if by == [0; 4] || expansion.policy & 32 != 0 {
            return Ok(());
        }
        if expansion.main.is_some() && style.position != Position::Absolute {
            style.flex_outset = Some(Box::new(FlexOutset {
                by: by.map(LayoutUnit::from_raw),
                fixed: LayoutUnit::ZERO,
            }));
        } else {
            for (i, amount) in by.into_iter().enumerate() {
                if amount == 0 {
                    continue;
                }
                let delta = -(amount as f32) / 64.;
                style.margin[i] = match style.margin[i] {
                    LengthValue::Px(n) => LengthValue::Px(n + delta),
                    v => self.add_px(v, delta),
                };
            }
        }
        for (axis, indices) in [[3, 1], [0, 2]].into_iter().enumerate() {
            let size = style.size[axis];
            let full = by[indices[0]] + by[indices[1]];
            if full == 0 {
                continue;
            }
            let border = style.box_sizing == BoxSizing::BorderBox;
            let main = expansion.main == Some(axis) && style.position != Position::Absolute;
            let based = main && !style.flex_basis.is_auto_or_intrinsic();
            let mut fixed = full;
            let mut uncovered = 0;
            for i in indices {
                let credit = resolve_length(
                    style.padding[i],
                    expansion.basis,
                    self.job.tree().calc_table(),
                )
                .map_err(|_| CoreFault::OutOfBounds)?
                .unwrap_or_default()
                .raw()
                .max(0);
                // Only padding gained from this extension has already
                // reduced the original border-box shrink weight.
                if main && border && credit > 0 && by[i] > 0 {
                    if let exact_core::style_ir::StyleValue::Math(id) = authored.padding[i] {
                        let original = self
                            .resolve_before_extension(
                                (id, 0.),
                                false,
                                LengthValue::Px(0.),
                                None,
                                by,
                            )?
                            .0;
                        let previous =
                            resolve_length(original, expansion.basis, self.job.tree().calc_table())
                                .map_err(|_| CoreFault::OutOfBounds)?
                                .unwrap_or_default()
                                .raw()
                                .max(0);
                        fixed -= (credit - previous).clamp(0, by[i]);
                    }
                }
                uncovered += if expansion.whole & (1 << i) != 0 {
                    by[i]
                } else {
                    (by[i] - credit).max(0)
                };
            }
            // Definite border-box constraints include padding even when the
            // preferred size is automatic. Only content lengths get credit.
            let extra = if border { full } else { uncovered } as f32 / 64.;
            for length in [
                &mut style.size[axis],
                &mut style.min_size[axis],
                &mut style.max_size[axis],
            ] {
                if !length.is_auto_or_intrinsic() {
                    *length = self.add_px(*length, extra);
                }
            }
            if main && (based || !size.is_auto_or_intrinsic()) {
                if let Some(outset) = &mut style.flex_outset {
                    outset.fixed = LayoutUnit::from_raw(if border { fixed } else { uncovered });
                }
                if based && border {
                    style.flex_basis = self.add_px(style.flex_basis, extra);
                }
            } else if size.is_auto_or_intrinsic() && uncovered > 0 {
                let extra = uncovered as f32 / 64.;
                // Stretch already fills the released space. In an intrinsic
                // direction reserve the unused part after the content.
                let end = indices[1];
                let intrinsic = if style.position == Position::Absolute {
                    indices.iter().any(|&i| style.inset[i] == LengthValue::Auto)
                } else {
                    match expansion.main {
                        Some(_) => main || !expansion.stretch,
                        None => axis == 1,
                    }
                };
                if intrinsic {
                    style.padding[end] = self.add_px(style.padding[end], extra);
                }
            }
        }
        Ok(())
    }
}
