//! Local safe-area lengths settle against the same frames the host receives (LLP 1245.000 S3).
use super::*;
use exact_core::layout_seam::OwnerBlock;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct PaneQuery {
    pub size: [Option<i32>; 2],
    pub minimum_margins: Option<[i32; 2]>,
    pub bar: [i32; 2],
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

// An ancestor scroll port stops the walk. A path to the document keeps
// only its offset, since the reading slot determines which regions to use.
#[derive(Default)]
struct AllocationCache<'a> {
    ancestors: HashMap<SlotId, Option<(Option<&'a OwnerBlock>, i64, i64)>>,
    chain: Vec<(SlotId, LayoutPoint)>,
}

impl Observations {
    pub(crate) fn affects(&self, id: SlotId) -> bool {
        self.expansions.contains_key(&id)
            || self.queries.contains_key(&id)
            || self.readers.contains_key(&id)
            || self.views.contains_key(&id)
    }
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
        let Some(state) = self.observations.as_ref().filter(|s| !s.queries.is_empty()) else {
            return Ok(());
        };
        let mut changed = Vec::new();
        let mut cache: HashMap<SlotId, PaneQuery> = HashMap::default();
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
                        let owner = state.owners.get(&id);
                        query.minimum_margins = owner.and_then(|o| o.minimum_margins);
                        query.bar = owner.map_or([0; 2], |o| o.bar);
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
            self.restyle_slot(id)?;
        }
        Ok(())
    }

    pub(super) fn record_owner(
        &mut self,
        id: SlotId,
        owner: Option<OwnerBlock>,
        container: Option<(i32, Option<i32>)>,
    ) {
        if self
            .observations
            .as_ref()
            .map_or(owner.is_none() && container.is_none(), |s| {
                s.containers.get(&id).copied() == container && s.owners.get(&id).copied() == owner
            })
        {
            return;
        }
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if let Some(size) = container {
            state.containers.insert(id, size);
        } else {
            state.containers.remove(&id);
        }
        let changed_space = match owner {
            Some(r) => state.owners.insert(id, r).is_none(),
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
        if state
            .views
            .get(&id)
            .is_none_or(|c| c.generation == generation && c.measured.as_deref().copied() == bands)
        {
            return;
        }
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
        let Some(state) = self.observations.as_mut() else {
            return;
        };
        if !(state.affects(slot)
            || state.containers.contains_key(&slot)
            || state.owners.contains_key(&slot)
            || state.padding.contains_key(&slot))
        {
            return;
        }
        let state = Rc::make_mut(state);
        state.containers.remove(&slot);
        state.queries.remove(&slot);
        state.owners.remove(&slot);
        state.expansions.remove(&slot);
        state.padding.remove(&slot);
        state.readers.remove(&slot);
        state.views.remove(&slot);
    }

    fn changed_depth(
        &self,
        state: &Observations,
        slot: SlotId,
        alloc: Option<(OwnerBlock, i64, i64)>,
    ) -> Option<Depths> {
        let old = state.readers.get(&slot)?;
        let node = self.nodes.find(&slot_key(slot))?;
        if !node.participates {
            return None;
        }
        let w = i64::from(node.size.width.raw());
        let h = i64::from(node.size.height.raw());
        let mut local = [0; 5];
        let mut regions = [[0; 4]; 5];
        if let Some((owner, x, y)) = alloc {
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

    async fn allocation<'a>(
        &self,
        observations: &'a Observations,
        slot: SlotId,
        cache: &mut AllocationCache<'a>,
        slices: &LayoutCheckpoints,
    ) -> Option<(OwnerBlock, i64, i64)> {
        let mut id = slot;
        let mut acc = loop {
            if id != slot {
                if let Some(&known) = cache.ancestors.get(&id) {
                    break known;
                }
                slices.charge().await;
            }
            let Some(meta) = self.nodes.find(&slot_key(id)) else {
                break None;
            };
            if id != slot && matches!(meta.interior.as_deref(), Some(LayoutInterior::Scroll(_))) {
                cache.ancestors.insert(id, None);
                break None;
            }
            cache.chain.push((id, self.placed_box_offset(id, meta)));
            if let Some(owner) = observations.owners.get(&id) {
                break Some((Some(owner), 0i64, 0i64));
            }
            let Some(parent) = meta.parent else {
                break Some((None, 0, 0));
            };
            id = parent;
        };
        while let Some((node, off)) = cache.chain.pop() {
            acc = acc.map(|(owner, x, y)| {
                (
                    owner,
                    x + i64::from(off.x.raw()),
                    y + i64::from(off.y.raw()),
                )
            });
            if node != slot {
                slices.charge().await;
                cache.ancestors.insert(node, acc);
            }
        }
        let (owner, x, y) = acc?;
        let owner = owner.copied().unwrap_or_else(|| OwnerBlock {
            size: self.viewport_space,
            band: self.safe_area,
            cover: true,
            keyboard: None,
            bar: [0; 2],
            reserved: 0,
            minimum_margins: None,
            regions: observations
                .readers
                .get(&slot)
                .filter(|r| r.regions.is_some())
                .and_then(|_| self.env.as_ref()?.regions.units()),
        });
        Some((owner, x, y))
    }

    pub(super) async fn refresh_observations(
        &mut self,
        slices: &LayoutCheckpoints,
        dirty_emit: &mut Vec<SlotId>,
        released: &mut BTreeMap<SlotId, u8>,
    ) -> Result<bool, CoreFault> {
        let Some(state) = self
            .observations
            .as_ref()
            .filter(|s| !s.expansions.is_empty() || !s.readers.is_empty())
        else {
            return Ok(false);
        };
        let mut changed = Vec::new();
        let mut cache = AllocationCache::default();
        for (&id, &old) in &state.expansions {
            slices.charge().await;
            let alloc = self.allocation(state, id, &mut cache, slices).await;
            let mut new = self.expansion_at(state, id, old, alloc)?;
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
            let depth = self.changed_depth(state, id, alloc);
            if old != new || depth.is_some() {
                changed.push((id, Some(new), depth));
            }
        }
        for &id in state.readers.keys() {
            slices.charge().await;
            if !state.expansions.contains_key(&id) {
                let alloc = self.allocation(state, id, &mut cache, slices).await;
                if let Some(depth) = self.changed_depth(state, id, alloc) {
                    changed.push((id, None, Some(depth)));
                }
            }
        }
        drop(cache);
        let mut dirty = false;
        for (id, expansion, depth) in changed {
            slices.charge().await;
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
            dirty |= self.restyle_slot(id)?;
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
        alloc: Option<(OwnerBlock, i64, i64)>,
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
        let Some((owner, x, y)) = alloc else {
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
                let raw_px = |len, table: &CalcTable| -> Result<i32, CoreFault> {
                    Ok(resolve_length(len, expansion.basis, table)
                        .map_err(|_| CoreFault::OutOfBounds)?
                        .unwrap_or_default()
                        .raw()
                        .max(0))
                };
                let credit = raw_px(style.padding[i], self.job.tree().calc_table())?;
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
                        let previous = raw_px(original, self.job.tree().calc_table())?;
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
                    expansion
                        .main
                        .map_or(axis == 1, |_| main || !expansion.stretch)
                };
                if intrinsic {
                    style.padding[end] = self.add_px(style.padding[end], extra);
                }
            }
        }
        Ok(())
    }
}
