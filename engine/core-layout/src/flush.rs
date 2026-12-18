//! Root revalidation and delta emission (`flush_at`) for `CoreLayoutDriver` (split from `lib.rs`
//! to stay under the 1,500-line source cap).
use super::*;

// The box already adds authored padding. A UIKit title needs the fallback
// allowance only along axes whose insets the button still owns.
#[derive(Clone, Copy)]
pub(super) struct ButtonChrome {
    pub(super) standard: bool,
    horizontal: bool,
    vertical: bool,
}

impl ButtonChrome {
    fn for_title(style: &ComputedStyle) -> Self {
        use exact_core::style_ir::StylePropId as P;
        let owns = |a, b| {
            !cfg!(target_os = "ios")
                || !(style.written(P::PADDING) || (style.written(a) && style.written(b)))
        };
        Self {
            standard: style.appearance != 2,
            horizontal: owns(P::PAD_LEFT, P::PAD_RIGHT),
            vertical: owns(P::PAD_TOP, P::PAD_BOTTOM),
        }
    }

    pub(super) fn dimensions(self, height: i32) -> [i32; 3] {
        // AppKit's push cell adds 24 points to the rounded title width.
        [
            if self.standard && self.horizontal {
                24 * 64
            } else {
                0
            },
            if self.standard && self.vertical {
                12 * 64
            } else {
                0
            },
            if self.vertical { height } else { 0 },
        ]
    }
}

impl CoreLayoutDriver {
    /// Rebuild dirty native buttons and pop-ups once per flush after installing
    /// the session's `TextSource` (`LLP 1258.003` D1).
    fn flush_dirty_buttons(&mut self) {
        if !self.native_button_sizing || self.dirty_buttons.is_empty() {
            return;
        }
        for id in core::mem::take(&mut self.dirty_buttons) {
            let Some(button) = self.nodes.find(&slot_key(id)) else {
                continue;
            };
            let Some(key) = button.key.filter(|_| button.owns_caption()) else {
                continue;
            };
            #[cfg(exact_select_control)]
            if button.kind == LayoutKind::Select {
                self.refresh_select(id, key);
                continue;
            }
            let style = &button.style;
            let mut joined = String::new();
            let mut caption_font = None;
            let mut symbol = None;
            self.collect_button_caption(button, &mut joined, &mut caption_font, &mut symbol);
            let face = symbol.and_then(|child| self.intrinsic.get(&child).copied());
            let effective_font =
                caption_font.unwrap_or_else(|| font_size(LayoutKind::Button, style));
            #[cfg(exact_button_metrics)]
            let measured = leaf::button::configured(style, &self.measurer.borrow());
            #[cfg(exact_button_metrics)]
            if let Some((configuration, metrics)) = measured {
                let face = symbol
                    .and_then(|id| {
                        let child = self.nodes.find(&slot_key(id))?;
                        metrics.symbol_size(&child.text)
                    })
                    .or(face);
                let leaf = leaf::button::ButtonLeaf::new(configuration, metrics, joined, face);
                let cell = leaf.first_line.clone();
                self.install_button_leaf(id, key, Rc::new(leaf), cell);
                // A new face can change only the cross size of a column child.
                if let Some(parent) = self.job.tree().parent(key) {
                    self.job.mark_dirty(parent);
                }
                continue;
            }
            let leaf = leaf::CoreLeaf::with_natural(
                LayoutKind::Button,
                DriverText::from_owned(joined),
                None,
                effective_font,
                face,
                Some(ButtonChrome::for_title(style)),
                self.measurer.clone(),
                self.asked.clone(),
            );
            let cell = leaf.first_line.clone();
            let leaf: Rc<dyn MeasureLeaf> = match self.typography {
                Some(attach) => attach(leaf, style),
                None => Rc::new(leaf),
            };
            self.install_button_leaf(id, key, leaf, cell);
        }
    }

    #[inline(always)]
    fn install_button_leaf(
        &mut self,
        id: SlotId,
        key: NodeKey,
        leaf: Rc<dyn MeasureLeaf>,
        cell: Rc<Cell<i32>>,
    ) {
        self.save_meta(id);
        self.job.txn_set_leaf(key, Some(leaf));
        if let Some(meta) = self.nodes.find_mut(&slot_key(id)) {
            meta.first_line = Some(cell);
            meta.leaf_stale = false;
        }
        self.releafed.push(id);
    }

    pub async fn flush_at(
        &mut self,
        text: &TextSource,
        emit: &mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
        slices: &LayoutCheckpoints,
    ) -> Result<DriverStats, CoreFault> {
        unmounted!(self, "flush");
        self.poll_releases();
        self.refresh_queries(slices).await?;
        self.refresh_tables()?;
        *self.measurer.borrow_mut() = text.clone();
        self.flush_dirty_buttons();
        self.summarize_measured_text(slices).await?;
        self.asked.set(0);
        let mut root_specs = Vec::with_capacity(self.roots.len());
        for &slot in &self.roots {
            slices.charge().await;
            let Some(meta) = self.nodes.find(&slot_key(slot)) else {
                continue;
            };
            let Some(viewport) = meta.viewport() else {
                continue;
            };
            let space = meta.root_space().unwrap_or_default();
            let w = LayoutUnit::from_raw(space.width);
            let h = LayoutUnit::from_raw(space.height);
            let cs = ConstraintSpace {
                available: [Available::Definite(w), Available::Definite(h)],
                percent_basis: [Some(w), Some(h)],
                writing: self.job.tree().style(viewport).writing,
                env: self.inline_env_revision(),
                ..Default::default()
            };
            root_specs.push((viewport, cs, Solver::Block));
        }
        let mut dirty_emit: Vec<SlotId> = core::mem::take(&mut self.releafed);
        let mut saved = dirty_emit.len()..dirty_emit.len();
        let mut dirty_seen = FlushMarks(NodeMarks::default(), self.job.arena().clone());
        let mut stats = DriverStats::default();
        const MAX_PASSES: usize = 8;
        let mut remaining = MAX_PASSES;
        let mut released = BTreeMap::new();
        loop {
            let mut res = self
                .job
                .txn_revalidate_roots(&root_specs, slices)
                .await
                .map_err(refused)?;
            let receipts = Receipts(core::mem::take(&mut res.receipts), self.job.arena().clone());

            for index in 0..dirty_emit.len() {
                if index % 32 == 0 {
                    slices.charge().await;
                }
                let slot = dirty_emit[index];
                dirty_seen.0.insert(slot_key(slot));
                let first = self
                    .nodes
                    .get(&slot_key(slot))
                    .and_then(|meta| meta.first_line.as_ref());
                if let Some(first) = first.map(|cell| cell.get()) {
                    if self.nodes.find(&slot_key(slot)).unwrap().first_baseline != first {
                        self.save_meta(slot);
                        self.nodes.find_mut(&slot_key(slot)).unwrap().first_baseline = first;
                    }
                }
            }
            let mut any_moved = false;
            let removals = receipts.0.iter().flat_map(|(_, _, receipt)| &receipt.ops);
            let removals = removals.map(|op| match *op {
                ReceiptOp::Remove { key } => Some(key),
                _ => None,
            });
            for (i, key) in res
                .retired
                .iter()
                .copied()
                .map(Some)
                .chain(removals)
                .enumerate()
            {
                if i % 32 == 0 {
                    slices.charge().await;
                }
                let Some(key) = key else { continue };
                let Some(slot) = self.scene_slot(key) else {
                    continue;
                };
                self.save_meta(slot);
                if let Some(meta) = self.nodes.find_mut(&slot_key(slot)) {
                    meta.participates = false;
                    meta.size = LayoutSize::default();
                    meta.placed_offset = LayoutPoint::default();
                    meta.placed_parent = None;
                    meta.baseline = LayoutUnit::ZERO;
                    meta.interior = None;
                }
                self.clear_inline_lines(slot);
                self.set_abs(slot, false);
                if dirty_seen.0.insert(slot_key(slot)) {
                    dirty_emit.push(slot);
                }
            }
            for (receipt_root, is_layout_root, receipt) in &receipts.0 {
                let (receipt_root, is_layout_root) = (*receipt_root, *is_layout_root);
                for (i, op) in receipt.ops.iter().enumerate() {
                    if i % 32 == 0 {
                        slices.charge().await;
                    }
                    let (slot, moved) = self.apply_geometry_op(op, receipt_root, is_layout_root);
                    any_moved |= moved;
                    if let Some(slot) = slot {
                        if dirty_seen.0.insert(slot_key(slot)) {
                            dirty_emit.push(slot);
                        }
                    }
                }
            }
            // The first pass's removals and geometry edits already saved each box.
            // Absolute boxes and observations can queue other slots after this point.
            if remaining == MAX_PASSES {
                saved.end = dirty_emit.len();
            }
            if any_moved {
                for (i, &slot) in self.abs_nodes.iter().enumerate() {
                    if i % 32 == 0 {
                        slices.charge().await;
                    }
                    if dirty_seen.0.insert(slot_key(slot)) {
                        dirty_emit.push(slot);
                    }
                }
            }

            stats.solver_work += u64::from(res.spent);
            stats.nodes_revalidated += u64::from(res.nodes_revalidated);
            stats.full_roots += u64::from(res.full_roots);
            stats.short_circuits += u64::from(res.short_circuits);
            stats.child_questions += u64::from(res.child_questions);
            #[cfg(debug_assertions)]
            {
                stats.measured_leaf_questions += u64::from(res.measured_leaf_questions);
            }
            if !self
                .refresh_observations(slices, &mut dirty_emit, &mut released)
                .await?
            {
                break;
            }
            // A self-moving inset can oscillate. Refuse the entire turn before emitting any frames.
            remaining -= 1;
            if remaining == 0 {
                return Err(CoreFault::InvalidPlan);
            }
        }
        for (i, slot) in dirty_emit.into_iter().enumerate() {
            if i % 32 == 0 {
                slices.charge().await;
            }
            let Some(meta) = self.nodes.find(&slot_key(slot)) else {
                continue;
            };
            let delta = if meta.participates {
                let offset = self.placed_box_offset(slot, meta);
                LayoutDelta {
                    id: slot,
                    rect: Rect {
                        x: offset.x.raw(),
                        y: offset.y.raw(),
                        width: meta.size.width.raw(),
                        height: meta.size.height.raw(),
                    },
                    baseline: meta.baseline.raw().clamp(0, meta.size.height.raw()),
                    first_line: meta.first_baseline,
                    participates: true,
                    interior: meta.interior.as_deref().copied(),
                }
            } else {
                LayoutDelta {
                    id: slot,
                    rect: Rect::default(),
                    baseline: 0,
                    first_line: 0,
                    participates: false,
                    interior: None,
                }
            };
            if !meta
                .last_delta
                .as_ref()
                .is_some_and(|last| last.matches(&delta))
            {
                let interior = meta.interior.clone();
                if !saved.contains(&i) {
                    self.save_meta(slot);
                }
                self.nodes.find_mut(&slot_key(slot)).unwrap().last_delta =
                    Some(PublishedDelta::from_delta(&delta, interior));
                emit(delta)?;
            }
        }
        stats.host_measurements = self.asked.get();
        Ok(stats)
    }
}
