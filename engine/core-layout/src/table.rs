//! HTML table layout as one CSS Grid (LLP 1153 D7.3), mirroring `kernel/src/style/table.rs`
//! and `kernel/src/layout/table.rs` inside `CoreLayoutDriver`.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{slot_key, CoreLayoutDriver};
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    vec::Vec,
};
use exact_core::{
    layout_seam::LayoutKind,
    style_ir::{ComputedStyle, Display as CoreDisplay, StylePropId, StyleValue},
    CoreFault, SlotId,
};
use exact_layout::*;

/// HTML UA default `border-spacing: 2px`.
const SPACING: f32 = 2.0;
/// HTML UA default padding on `th` and `td`: `1px` on each unsaid side.
const CELL_PADDING: f32 = 1.0;
/// Maximum explicit column tracks generated for a formed HTML table grid,
/// matching `exact_layout_grid::MAX_GRID_TRACKS`.
const MAX_TABLE_COLUMNS: u32 = exact_layout_grid::MAX_GRID_TRACKS as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Table,
    Caption,
    Group,
    Row,
    Cell,
}

impl Part {
    pub(crate) fn of(kind: LayoutKind) -> Option<Self> {
        Some(match kind {
            LayoutKind::Table => Self::Table,
            LayoutKind::TableCaption => Self::Caption,
            LayoutKind::TableHead | LayoutKind::TableBody | LayoutKind::TableFoot => Self::Group,
            LayoutKind::TableRow => Self::Row,
            LayoutKind::TableCell => Self::Cell,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    Table,
    Block,
    Items,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Area {
    row: u32,
    rows: u32,
    column: u32,
    columns: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Placed {
    table: SlotId,
    area: Area,
    spans: (u32, u32),
    flat: bool,
    grid: usize,
}

#[derive(Clone, Debug)]
struct Anonymous {
    columns: u32,
    parts: Vec<SlotId>,
    node: Option<NodeKey>,
}

#[derive(Clone, Debug, Default)]
struct Formed {
    columns: u32,
    context: Option<Context>,
    parts: Vec<SlotId>,
    anon: Vec<Anonymous>,
    padding: Option<[LengthValue; 4]>,
}

struct Item {
    slot: SlotId,
    area: Area,
    spans: (u32, u32),
    grid: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Tables {
    stale: BTreeSet<SlotId>,
    dirty_parts: BTreeSet<SlotId>,
    dom_children: BTreeMap<SlotId, Vec<SlotId>>,
    formed: BTreeMap<SlotId, Formed>,
    placed: BTreeMap<SlotId, Placed>,
    spans: BTreeMap<SlotId, (Option<u32>, Option<u32>)>,
    anon_owner: BTreeMap<NodeKey, SlotId>,
    anon_offsets: BTreeMap<NodeKey, LayoutPoint>,
}

/// Register the measured grid solver together with the shrink-to-fit HTML table solver.
pub(crate) fn register_grid_and_table(reg: &mut SolverRegistry) {
    exact_layout_grid::register_measured_grid(reg);
    reg.table = table_solver_factory;
}

/// Register the inline-capable grid solver together with an inline-capable HTML table solver.
pub(crate) fn register_inline_grid_and_table(reg: &mut SolverRegistry) {
    exact_layout_grid::register_grid(reg);
    reg.table = inline_table_solver_factory;
}

fn measured_grid_frame(
    node: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    exact_layout_grid::register_measured_grid(&mut reg);
    (reg.grid)(node, kind)
}

fn inline_grid_frame(
    node: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_grid::register_grid(&mut reg);
    (reg.grid)(node, kind)
}

fn table_solver_factory(
    _node: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(TableFrame {
        kind: kind.clone(),
        grid: measured_grid_frame,
        inner: None,
        measuring: false,
    }))
}

fn inline_table_solver_factory(
    _node: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(TableFrame {
        kind: kind.clone(),
        grid: inline_grid_frame,
        inner: None,
        measuring: false,
    }))
}

/// Wraps `GridFrame` with shrink-to-fit sizing for auto-width tables in block flow,
/// matching `item_is_table` in `kernel/src/style/table.rs`.
struct TableFrame {
    kind: QuestionKind,
    grid: SolverFactory,
    inner: Option<Box<dyn SolverFrame>>,
    measuring: bool,
}

impl SolverFrame for TableFrame {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if self.inner.is_none() {
            let style = ctx.tree.style(ctx.node);
            let shrink = match &self.kind {
                QuestionKind::Layout(space) | QuestionKind::Measure(space)
                    if space.fixed[0].is_none()
                        && matches!(space.available[0], Available::Definite(_))
                        && style.size[0] == LengthValue::Auto =>
                {
                    Some(space.clone())
                }
                _ => None,
            };
            let first = if let Some(space) = shrink {
                self.measuring = true;
                QuestionKind::Intrinsic(IntrinsicInput {
                    writing: space.writing,
                    epoch: ctx.tree.epoch(ctx.node),
                    env: space.env,
                    percent_basis: space.percent_basis,
                    definite_block: space.fixed[1].filter(|v| v.1 .0).map(|v| v.0),
                    ignore_preferred_inline_size: false,
                    ignore_inline_bounds: false,
                })
            } else {
                self.kind.clone()
            };
            match (self.grid)(ctx.node, &first) {
                Ok(frame) => self.inner = Some(frame),
                Err(refusal) => return FrameStep::Refuse(refusal),
            }
        }
        let step = self.inner.as_mut().unwrap().step(ctx, budget);
        if self.measuring {
            if let FrameStep::Finish(FrameAnswer::Intrinsic(sizes)) = step {
                let mut final_kind = self.kind.clone();
                if let QuestionKind::Layout(space) | QuestionKind::Measure(space) = &mut final_kind
                {
                    if let Available::Definite(offer) = space.available[0] {
                        let width = offer.max(sizes.min_content).min(sizes.max_content);
                        space.fixed[0] = Some((width, Definite(true)));
                    }
                }
                self.measuring = false;
                match (self.grid)(ctx.node, &final_kind) {
                    Ok(frame) => {
                        self.inner = Some(frame);
                        return FrameStep::Continue;
                    }
                    Err(refusal) => return FrameStep::Refuse(refusal),
                }
            }
        }
        step
    }
}

/// Apply HTML UA `1px` cell padding on any side the author left unsaid (0 in terminal mode).
pub(crate) fn apply_cell_padding(style: &ComputedStyle, terminal: bool, out: &mut BoxStyle) {
    if terminal {
        return;
    }
    const PADS: [StylePropId; 4] = [
        StylePropId::PAD_TOP,
        StylePropId::PAD_RIGHT,
        StylePropId::PAD_BOTTOM,
        StylePropId::PAD_LEFT,
    ];
    for (i, prop) in PADS.into_iter().enumerate() {
        if !style.written(prop) {
            out.padding[i] = LengthValue::Px(CELL_PADDING);
        }
    }
}

impl CoreLayoutDriver {
    pub(crate) fn set_terminal_tables(&mut self) {
        self.terminal_tables = true;
    }

    fn tables_mut(&mut self) -> &mut Tables {
        if self.txn_active && self.tables_before.is_none() {
            self.tables_before = Some(self.tables.clone());
        }
        self.tables
            .get_or_insert_with(|| Box::new(Tables::default()))
    }

    fn spacing(&self) -> (f32, f32) {
        if self.terminal_tables {
            (0.0, 0.0)
        } else {
            (SPACING, SPACING)
        }
    }

    fn part_of(&self, slot: SlotId) -> Option<Part> {
        let meta = self.nodes.find(&slot_key(slot))?;
        Part::of(meta.kind)
    }

    fn table_context(&self, slot: SlotId) -> Option<Context> {
        let meta = self.nodes.find(&slot_key(slot))?;
        let own = || {
            if matches!(meta.style.display, CoreDisplay::Flex | CoreDisplay::Grid) {
                Context::Items
            } else {
                Context::Block
            }
        };
        match Part::of(meta.kind)? {
            Part::Table if !meta.style.written(StylePropId::DISPLAY) => Some(Context::Table),
            Part::Table => Some(own()),
            Part::Group | Part::Row => match self.table_context(meta.parent?)? {
                Context::Items => Some(own()),
                Context::Block
                    if meta.style.written(StylePropId::DISPLAY)
                        && meta.style.display != CoreDisplay::None =>
                {
                    Some(own())
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn table_of(&self, slot: SlotId) -> Option<SlotId> {
        if self.table_context(slot).is_some() {
            return None;
        }
        let parent = self.nodes.find(&slot_key(slot))?.parent?;
        let table = match (self.part_of(slot)?, self.part_of(parent)?) {
            (Part::Caption | Part::Group | Part::Row, Part::Table) => {
                (self.table_context(parent) != Some(Context::Items)).then_some(parent)?
            }
            (Part::Row, Part::Group) if self.table_context(parent) == Some(Context::Block) => {
                parent
            }
            (Part::Row, Part::Group) if self.table_context(parent) == Some(Context::Items) => {
                return None;
            }
            (Part::Row, Part::Group) => {
                let table = self.nodes.find(&slot_key(parent))?.parent?;
                (self.part_of(table) == Some(Part::Table)).then_some(table)?
            }
            (Part::Cell, Part::Row) if self.table_context(parent) == Some(Context::Block) => parent,
            (Part::Cell, Part::Row) => return self.table_of(parent),
            _ => return None,
        };
        Some(table)
    }

    fn nearest_table_owner(&self, slot: SlotId) -> Option<SlotId> {
        let mut cur = Some(slot);
        while let Some(s) = cur {
            if self.table_context(s).is_some() {
                return Some(s);
            }
            if let Some(t) = self.tables.as_deref().and_then(|t| t.placed.get(&s)) {
                return Some(t.table);
            }
            cur = self.nodes.find(&slot_key(s)).and_then(|m| m.parent);
        }
        None
    }

    fn mark_table_stale_for(&mut self, slot: SlotId) {
        let owner = self.nearest_table_owner(slot);
        let placed = self
            .tables
            .as_deref()
            .and_then(|t| t.placed.get(&slot).map(|p| p.table));
        let formed = self
            .tables
            .as_deref()
            .is_some_and(|t| t.formed.contains_key(&slot));
        if owner.is_none() && placed.is_none() && !formed {
            return;
        }
        let tables = self.tables_mut();
        if let Some(t) = owner {
            tables.stale.insert(t);
        }
        if let Some(t) = placed {
            tables.stale.insert(t);
        }
        if formed {
            tables.stale.insert(slot);
        }
    }

    pub(crate) fn table_on_mount(&mut self, id: SlotId, parent: Option<SlotId>, kind: LayoutKind) {
        let parent_tracks = parent.is_some_and(|p| {
            self.nodes
                .find(&slot_key(p))
                .is_some_and(|m| tracks_dom_children(m.kind))
        });
        if !kind.is_table_part() && !parent_tracks {
            return;
        }
        {
            let tables = self.tables_mut();
            if tracks_dom_children(kind) {
                tables.dom_children.entry(id).or_default();
            }
            if let Some(p) = parent.filter(|_| parent_tracks) {
                let list = tables.dom_children.entry(p).or_default();
                if !list.contains(&id) {
                    list.push(id);
                }
            }
        }
        self.mark_table_stale_for(id);
        if let Some(p) = parent {
            self.mark_table_stale_for(p);
        }
    }

    /// Handle `place_before` when `parent` is a table container whose solver children
    /// are managed by table formation; returns `true` if handled here.
    pub(crate) fn table_place_before(
        &mut self,
        id: SlotId,
        parent: SlotId,
        before: Option<SlotId>,
    ) -> bool {
        let tracks = self
            .nodes
            .find(&slot_key(parent))
            .is_some_and(|m| tracks_dom_children(m.kind));
        if !tracks {
            return false;
        }
        {
            let tables = self.tables_mut();
            let list = tables.dom_children.entry(parent).or_default();
            list.retain(|&c| c != id);
            let at = before.and_then(|b| list.iter().position(|&c| c == b));
            list.insert(at.unwrap_or(list.len()), id);
        }
        self.mark_table_stale_for(parent);
        true
    }

    pub(crate) fn table_on_style(&mut self, id: SlotId, kind: LayoutKind) {
        if self.tables.is_none() && !kind.is_table_part() {
            return;
        }
        let parent = self.nodes.find(&slot_key(id)).and_then(|m| m.parent);
        let involved = kind.is_table_part()
            || self.tables.as_deref().is_some_and(|t| {
                t.formed.contains_key(&id)
                    || t.placed.contains_key(&id)
                    || parent.is_some_and(|p| t.formed.contains_key(&p))
            });
        if !involved {
            return;
        }
        self.tables_mut().dirty_parts.insert(id);
        self.mark_table_stale_for(id);
        if let Some(p) = parent {
            self.mark_table_stale_for(p);
        }
    }

    pub(crate) fn table_on_kind(&mut self, id: SlotId, old_kind: LayoutKind, new_kind: LayoutKind) {
        if !old_kind.is_table_part() && !new_kind.is_table_part() {
            return;
        }
        if tracks_dom_children(new_kind) {
            let children: Vec<SlotId> = self
                .key_of(id)
                .map(|k| {
                    self.job
                        .tree()
                        .children(k)
                        .iter()
                        .filter_map(|ck| self.key_to_slot.find(ck).copied())
                        .collect()
                })
                .unwrap_or_default();
            self.tables_mut().dom_children.entry(id).or_insert(children);
        }
        self.tables_mut().dirty_parts.insert(id);
        self.mark_table_stale_for(id);
        if let Some(p) = self.nodes.find(&slot_key(id)).and_then(|m| m.parent) {
            self.mark_table_stale_for(p);
        }
    }

    pub(crate) fn table_set_span(&mut self, id: SlotId, row: bool, span: Option<u32>) {
        let changed = {
            let tables = self.tables_mut();
            let entry = tables.spans.entry(id).or_default();
            let field = if row { &mut entry.1 } else { &mut entry.0 };
            let changed = *field != span;
            *field = span;
            changed
        };
        if changed {
            self.mark_table_stale_for(id);
        }
    }

    pub(crate) fn table_before_unmount(
        &mut self,
        id: SlotId,
        parent: Option<SlotId>,
    ) -> Vec<SlotId> {
        if self.tables.is_none() {
            return Vec::new();
        }
        if let Some(p) = parent {
            self.mark_table_stale_for(p);
            if let Some(list) = self.tables_mut().dom_children.get_mut(&p) {
                list.retain(|&c| c != id);
            }
        }
        self.mark_table_stale_for(id);
        let (parts, anon_nodes) = {
            let tables = self.tables_mut();
            tables.stale.remove(&id);
            tables.dirty_parts.remove(&id);
            tables.dom_children.remove(&id);
            tables.placed.remove(&id);
            tables.spans.remove(&id);
            tables.placed.retain(|_, p| p.table != id);
            let removed = tables.formed.remove(&id).unwrap_or_default();
            let mut nodes = Vec::new();
            for node in removed.anon.into_iter().filter_map(|g| g.node) {
                tables.anon_owner.remove(&node);
                tables.anon_offsets.remove(&node);
                nodes.push(node);
            }
            (removed.parts, nodes)
        };
        for anon in anon_nodes {
            if let Some(table_key) = self.key_of(id) {
                let kids = self.job.tree().children(anon).to_vec();
                let mut at = self.job.tree().children(table_key).len();
                for k in kids {
                    self.job.txn_reparent(k, table_key, at);
                    at += 1;
                }
            }
            self.remove_anon_grid(anon);
        }
        parts
    }

    /// Unflatten rows and groups before their parent's solver children become roots.
    pub(super) fn restore_table_parts(
        &mut self,
        parts: impl Iterator<Item = SlotId>,
    ) -> Result<(), CoreFault> {
        for slot in parts {
            if self
                .tables
                .as_deref()
                .is_some_and(|t| t.placed.contains_key(&slot))
            {
                continue;
            }
            let Some(key) = self.key_of(slot) else {
                continue;
            };
            let kids: Vec<NodeKey> = self
                .dom_children_of(slot)
                .into_iter()
                .filter_map(|c| self.key_of(c))
                .collect();
            self.set_solver_children(key, &kids);
            let meta = self.nodes.find(&slot_key(slot)).unwrap();
            let (k, s) = (meta.kind, meta.style.clone());
            let (_, box_style) = self.styled_for(slot, k, &s)?;
            self.job.txn_set_shared_style(key, box_style);
        }
        Ok(())
    }

    fn remove_anon_grid(&mut self, anon: NodeKey) {
        self.job.txn_remove_begin(anon);
        while !self.job.txn_remove_step() {}
    }

    pub(crate) fn table_record_anon_placement(
        &mut self,
        key: NodeKey,
        offset: Option<LayoutPoint>,
    ) -> bool {
        let Some(tables) = self.tables.as_deref() else {
            return false;
        };
        if !tables.anon_owner.contains_key(&key) {
            return false;
        }
        if let Some(offset) = offset {
            self.tables_mut().anon_offsets.insert(key, offset);
        }
        true
    }

    pub(crate) fn table_anon_offset(
        &self,
        placed_parent: Option<NodeKey>,
        dom_parent: SlotId,
    ) -> Option<LayoutPoint> {
        let key = placed_parent?;
        let tables = self.tables.as_deref()?;
        if tables.anon_owner.get(&key) == Some(&dom_parent) {
            Some(tables.anon_offsets.get(&key).copied().unwrap_or_default())
        } else {
            None
        }
    }

    fn cell_spans(&self, slot: SlotId) -> (u32, u32) {
        let Some((col, row)) = self
            .tables
            .as_deref()
            .and_then(|t| t.spans.get(&slot).copied())
        else {
            return (1, 1);
        };
        (col.unwrap_or(1), row.unwrap_or(1))
    }

    fn dom_children_of(&self, slot: SlotId) -> Vec<SlotId> {
        self.tables
            .as_deref()
            .and_then(|t| t.dom_children.get(&slot))
            .cloned()
            .unwrap_or_default()
    }

    fn is_shown(&self, slot: SlotId) -> bool {
        self.nodes
            .find(&slot_key(slot))
            .is_some_and(|m| m.style.display != CoreDisplay::None && !m.is_caption)
    }

    fn form(&self, table: SlotId) -> (Formed, Vec<Item>) {
        let ctx = self.table_context(table);
        if ctx.is_none() || ctx == Some(Context::Items) {
            return (
                Formed {
                    context: ctx,
                    ..Formed::default()
                },
                Vec::new(),
            );
        }
        let children = self.dom_children_of(table);
        if ctx == Some(Context::Table) {
            return self.form_grid(table, &children, ctx);
        }
        let mut formed = Formed {
            context: ctx,
            ..Formed::default()
        };
        let mut placed = Vec::new();
        let shown: Vec<SlotId> = children.into_iter().filter(|&c| self.is_shown(c)).collect();
        let mut i = 0;
        while i < shown.len() {
            if self.table_of(shown[i]) != Some(table) {
                i += 1;
                continue;
            }
            let start = i;
            while i < shown.len() && self.table_of(shown[i]) == Some(table) {
                i += 1;
            }
            let (grid, mut items) = self.form_grid(table, &shown[start..i], ctx);
            if grid.parts.is_empty() {
                continue;
            }
            let grid_idx = formed.anon.len();
            for item in &mut items {
                item.grid = grid_idx;
            }
            formed.parts.extend(&grid.parts);
            formed.anon.push(Anonymous {
                columns: grid.columns,
                parts: grid.parts,
                node: None,
            });
            placed.extend(items);
        }
        (formed, placed)
    }

    fn form_grid(
        &self,
        table: SlotId,
        children: &[SlotId],
        ctx: Option<Context>,
    ) -> (Formed, Vec<Item>) {
        let of = |s: SlotId, part: Part| self.part_of(s) == Some(part) && self.is_shown(s);
        let mut out: Vec<Item> = Vec::new();
        let whole = |row, rows| Area {
            row,
            rows,
            column: 0,
            columns: 0,
        };
        let mut y = 0u32;
        for &c in children.iter().filter(|&&c| of(c, Part::Caption)) {
            out.push(Item {
                slot: c,
                area: whole(y, 1),
                spans: (1, 1),
                grid: 0,
            });
            y += 1;
        }
        let mut groups: Vec<(Option<SlotId>, Vec<SlotId>)> = Vec::new();
        let (mut head, mut foot) = (None, None);
        let mut run = Vec::new();
        if self.part_of(table) == Some(Part::Table) {
            for &c in children {
                if of(c, Part::Row) {
                    run.push(c);
                    continue;
                }
                if !run.is_empty() {
                    groups.push((None, core::mem::take(&mut run)));
                }
                if of(c, Part::Group) {
                    let rows: Vec<SlotId> = self
                        .dom_children_of(c)
                        .into_iter()
                        .filter(|&r| of(r, Part::Row))
                        .collect();
                    let kind = self.nodes.find(&slot_key(c)).map(|m| m.kind);
                    let group = (Some(c), rows);
                    match kind {
                        Some(LayoutKind::TableHead) if head.is_none() => head = Some(group),
                        Some(LayoutKind::TableFoot) if foot.is_none() => foot = Some(group),
                        _ => groups.push(group),
                    }
                }
            }
            if !run.is_empty() {
                groups.push((None, run));
            }
        }
        match self.part_of(table) {
            Some(Part::Group) => groups.push((
                None,
                children
                    .iter()
                    .copied()
                    .filter(|&s| of(s, Part::Row))
                    .collect(),
            )),
            Some(Part::Row) => groups.push((None, alloc::vec![table])),
            _ => {}
        }
        let mut columns = 0u32;
        for (group, rows) in head.into_iter().chain(groups).chain(foot) {
            if let Some(g) = group {
                out.push(Item {
                    slot: g,
                    area: whole(y, rows.len() as u32),
                    spans: (1, 1),
                    grid: 0,
                });
            }
            // Active downward-growing cells from earlier rows: `(start_col, end_col, end_row)`,
            // sorted by `start_col`.
            let mut downward: Vec<(u32, u32, usize)> = Vec::new();
            let mut min_end_row = usize::MAX;
            let mut next: Vec<(u32, u32, usize)> = Vec::new();
            for (r, &row) in rows.iter().enumerate() {
                if row != table {
                    out.push(Item {
                        slot: row,
                        area: whole(y, 1),
                        spans: (1, 1),
                        grid: 0,
                    });
                }
                if r >= min_end_row {
                    downward.retain(|span| span.2 > r);
                    min_end_row = downward
                        .iter()
                        .map(|span| span.2)
                        .min()
                        .unwrap_or(usize::MAX);
                }
                let mut x = 0u32;
                let mut cursor = 0usize;
                let cells = if row == table {
                    children.to_vec()
                } else {
                    self.dom_children_of(row)
                };
                for cell in cells.into_iter().filter(|&c| of(c, Part::Cell)) {
                    while cursor < downward.len() && downward[cursor].0 <= x {
                        x = x.max(downward[cursor].1);
                        cursor += 1;
                    }
                    let (colspan, rowspan) = self.cell_spans(cell);
                    let left = (rows.len() - r) as u32;
                    let covers = if rowspan == 0 {
                        left
                    } else {
                        rowspan.min(left)
                    };
                    let end = x.saturating_add(colspan);
                    if covers > 1 {
                        next.push((x, end, r + covers as usize));
                    }
                    out.push(Item {
                        slot: cell,
                        area: Area {
                            row: y,
                            rows: covers,
                            column: x,
                            columns: colspan,
                        },
                        spans: (colspan, rowspan),
                        grid: 0,
                    });
                    x = end;
                    columns = columns.max(x).min(MAX_TABLE_COLUMNS);
                }
                if !next.is_empty() {
                    for &span in &next {
                        min_end_row = min_end_row.min(span.2);
                    }
                    downward.append(&mut next);
                    downward.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
                    let mut write = 0usize;
                    for read in 0..downward.len() {
                        let cur = downward[read];
                        if write > 0 {
                            let prev = &mut downward[write - 1];
                            if prev.1 >= cur.1 && prev.2 >= cur.2 {
                                continue;
                            }
                            if prev.2 == cur.2 && prev.1 >= cur.0 {
                                prev.1 = prev.1.max(cur.1);
                                continue;
                            }
                        }
                        downward[write] = cur;
                        write += 1;
                    }
                    downward.truncate(write);
                }
                y += 1;
            }
        }
        let parts = out.iter().map(|i| i.slot).collect();
        (
            Formed {
                columns,
                context: ctx,
                parts,
                anon: Vec::new(),
                padding: None,
            },
            out,
        )
    }

    /// Rebuild all stale table grids before the next layout pass.
    pub(crate) fn refresh_tables(&mut self) -> Result<(), CoreFault> {
        for _ in 0..4 {
            let stale: Vec<SlotId> = {
                let Some(tables) = self.tables.as_deref() else {
                    return Ok(());
                };
                if tables.stale.is_empty() {
                    return Ok(());
                }
                tables.stale.iter().copied().collect()
            };
            self.tables_mut().stale.clear();
            for table in stale {
                self.make_table(table)?;
            }
        }
        Ok(())
    }

    fn set_solver_children(&mut self, parent_key: NodeKey, desired: &[NodeKey]) {
        for (idx, &child_key) in desired.iter().enumerate() {
            let tree = self.job.tree();
            if tree.parent(child_key) != Some(parent_key)
                || tree.child_index(child_key) != Some(idx)
            {
                self.job.txn_reparent(child_key, parent_key, idx);
            }
        }
    }

    fn make_table(&mut self, table: SlotId) -> Result<(), CoreFault> {
        let Some(table_key) = self.key_of(table) else {
            return Ok(());
        };
        let (mut formed, placed) = self.form(table);
        let laid = formed.context == Some(Context::Table);
        let table_meta = self.nodes.find(&slot_key(table)).unwrap();
        let table_kind = table_meta.kind;
        let table_style = table_meta.style.clone();
        let table_base = self.box_style(table_kind, &table_style)?;
        let (across, down) = self.spacing();
        let table_pad = if laid {
            Some([
                self.add_px(table_base.padding[0], down),
                self.add_px(table_base.padding[1], across),
                self.add_px(table_base.padding[2], down),
                self.add_px(table_base.padding[3], across),
            ])
        } else {
            None
        };
        formed.padding = table_pad;

        let prior_anon: Vec<NodeKey> = self
            .tables
            .as_deref()
            .and_then(|t| t.formed.get(&table))
            .map(|f| f.anon.iter().filter_map(|g| g.node).collect())
            .unwrap_or_default();
        for (i, grid) in formed.anon.iter_mut().enumerate() {
            let anon_style = anonymous_style(grid.columns, table_base.writing, (across, down));
            let node = if let Some(&existing) = prior_anon.get(i) {
                self.job.txn_set_shared_style(existing, Rc::new(anon_style));
                existing
            } else {
                let node = self
                    .job
                    .txn_insert_shared(Some(table_key), Rc::new(anon_style));
                self.tables_mut().anon_owner.insert(node, table);
                node
            };
            grid.node = Some(node);
        }

        let tables = self.tables_mut();
        let before = tables.formed.remove(&table).unwrap_or_default();
        let mut was = BTreeMap::new();
        tables.placed.retain(|&slot, p| {
            if p.table == table {
                was.insert(slot, *p);
                false
            } else {
                true
            }
        });
        for item in placed {
            let flat = matches!(self.part_of(item.slot), Some(Part::Group | Part::Row));
            let placement = Placed {
                table,
                area: item.area,
                spans: item.spans,
                flat,
                grid: item.grid,
            };
            self.tables_mut().placed.insert(item.slot, placement);
        }
        self.restore_table_parts(before.parts.into_iter())?;

        if !formed.anon.is_empty() {
            for grid in &formed.anon {
                let items: Vec<NodeKey> =
                    grid.parts.iter().filter_map(|&s| self.key_of(s)).collect();
                self.set_solver_children(grid.node.unwrap(), &items);
            }
            let mut ids = Vec::new();
            let mut last_grid = None;
            for child in self.dom_children_of(table) {
                if !self.is_shown(child) {
                    continue;
                }
                if let Some(p) = self
                    .tables
                    .as_deref()
                    .and_then(|t| t.placed.get(&child))
                    .filter(|p| p.table == table)
                {
                    let grid_node = formed.anon[p.grid].node;
                    if last_grid != grid_node {
                        ids.push(grid_node.unwrap());
                        last_grid = grid_node;
                    }
                } else if let Some(child_key) = self.key_of(child) {
                    ids.push(child_key);
                    last_grid = None;
                }
            }
            self.set_solver_children(table_key, &ids);
        } else if laid {
            let items: Vec<NodeKey> = formed
                .parts
                .iter()
                .filter_map(|&s| self.key_of(s))
                .collect();
            self.set_solver_children(table_key, &items);
        } else {
            let is_flat = self
                .tables
                .as_deref()
                .and_then(|t| t.placed.get(&table))
                .is_some_and(|p| p.flat);
            if !is_flat {
                let kids: Vec<NodeKey> = self
                    .dom_children_of(table)
                    .into_iter()
                    .filter_map(|c| self.key_of(c))
                    .collect();
                self.set_solver_children(table_key, &kids);
            }
        }

        for anon in prior_anon {
            if !formed.anon.iter().any(|g| g.node == Some(anon)) {
                self.tables_mut().anon_owner.remove(&anon);
                self.tables_mut().anon_offsets.remove(&anon);
                self.remove_anon_grid(anon);
            }
        }

        // Restyle child contexts if formatting context changed.
        let child_contexts: Vec<SlotId> = self
            .dom_children_of(table)
            .into_iter()
            .filter(|&c| {
                let ctx = self.table_context(c);
                let prev = self.tables.as_deref().and_then(|t| t.formed.get(&c));
                (ctx.is_some() || prev.is_some())
                    && (before.context != formed.context || prev.is_none_or(|f| f.context != ctx))
            })
            .collect();
        if !child_contexts.is_empty() {
            self.tables_mut().stale.extend(child_contexts);
        }

        let padded = before.padding != formed.padding;
        let columns = formed.columns;
        let parts = formed.parts.clone();
        let anon_cols: Vec<u32> = formed.anon.iter().map(|g| g.columns).collect();
        if formed.context.is_some() {
            self.tables_mut().formed.insert(table, formed);
        }

        // Write the table owner's own style.
        let mut table_out = table_base;
        if laid {
            self.apply_table_owner_style(&table_style, columns, &mut table_out);
        }
        table_out.overflow = Overflow::computed_pair(table_out.overflow);
        self.job.txn_set_shared_style(table_key, Rc::new(table_out));

        // Write each placed part's style when newly placed, moved, dirtied, or caption on pad change.
        for slot in parts {
            let cur_placed = self
                .tables
                .as_deref()
                .and_then(|t| t.placed.get(&slot).copied());
            let Some(p) = cur_placed else { continue };
            let moved = was.get(&slot) != Some(&p);
            let is_caption = self.part_of(slot) == Some(Part::Caption);
            let dirtied = self.tables_mut().dirty_parts.remove(&slot);
            let needs_restyle =
                moved || dirtied || (padded && is_caption) || before.columns != columns;
            if !needs_restyle {
                continue;
            }
            let Some(key) = self.key_of(slot) else {
                continue;
            };
            let meta = self.nodes.find(&slot_key(slot)).unwrap();
            let (kind, style) = (meta.kind, meta.style.clone());
            let mut out = self.box_style(kind, &style)?;
            let grid_cols = if laid {
                columns
            } else {
                anon_cols.get(p.grid).copied().unwrap_or(0)
            };
            self.apply_part_style(slot, kind, &style, table, laid, p.area, grid_cols, &mut out);
            out.overflow = Overflow::computed_pair(out.overflow);
            self.job.txn_set_shared_style(key, Rc::new(out));
        }

        Ok(())
    }

    fn apply_table_owner_style(&mut self, style: &ComputedStyle, columns: u32, out: &mut BoxStyle) {
        let (across, down) = self.spacing();
        out.display = Display::Table;
        if !style.written(StylePropId::BOX_SIZING) {
            out.box_sizing = BoxSizing::BorderBox;
        }
        out.padding = [
            self.add_px(out.padding[0], down),
            self.add_px(out.padding[1], across),
            self.add_px(out.padding[2], down),
            self.add_px(out.padding[3], across),
        ];
        out.gap = [LengthValue::Px(across), LengthValue::Px(down)];
        let count = columns.min(MAX_TABLE_COLUMNS) as usize;
        out.grid.columns = alloc::vec![GridTrackSize::Auto; count];
        if let Some(floor) = self.floor_length(out.size[1], out.min_size[1]) {
            out.min_size[1] = floor;
            out.size[1] = LengthValue::Auto;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_part_style(
        &mut self,
        _slot: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
        table: SlotId,
        table_laid: bool,
        area: Area,
        grid_cols: u32,
        out: &mut BoxStyle,
    ) {
        let Some(part) = Part::of(kind) else { return };
        match part {
            Part::Caption => {
                let (across, down) = self.spacing();
                let t_style = self.nodes.find(&slot_key(table)).map(|m| m.style.clone());
                let inset = |v: Option<StyleValue>, spacing: f32| match v {
                    Some(StyleValue::Length(raw)) if table_laid => {
                        (raw as f32 / 64.).max(0.) + spacing
                    }
                    Some(StyleValue::Points(bits)) if table_laid => {
                        f32::from_bits(bits).max(0.) + spacing
                    }
                    _ => spacing,
                };
                let left = inset(t_style.as_ref().map(|s| s.padding[3]), across);
                let right = inset(t_style.as_ref().map(|s| s.padding[1]), across);
                let top = inset(t_style.as_ref().map(|s| s.padding[0]), down);
                let said = |prop: StylePropId, v: LengthValue| -> Option<(f64, f64)> {
                    if !style.written(prop) {
                        return Some((0., 0.));
                    }
                    match v {
                        LengthValue::Px(px) => Some((0., f64::from(px))),
                        LengthValue::AuthoredPercent(p) => Some((p.fraction() * 100., 0.)),
                        LengthValue::Percent(p) => Some((f64::from(p) * 100., 0.)),
                        LengthValue::Calc(id) => {
                            let e = *self.job.tree().calc_table().get(id);
                            Some((e.percent.fraction() * 100. + e.fraction * 100., e.px))
                        }
                        _ => None,
                    }
                };
                let start = said(StylePropId::MARGIN_LEFT, out.margin[3]);
                let end = said(StylePropId::MARGIN_RIGHT, out.margin[1]);
                let above = said(StylePropId::MARGIN_TOP, out.margin[0]);
                let below = said(StylePropId::MARGIN_BOTTOM, out.margin[2]);
                let mut from = |(p, v): (f64, f64), at: f32| -> LengthValue {
                    let px = v + p / 100. * f64::from(left + right) - f64::from(at);
                    if p == 0. {
                        LengthValue::Px(px as f32)
                    } else {
                        LengthValue::Calc(self.job.intern_calc(CalcExpression {
                            px,
                            fraction: p / 100.,
                            percent: AuthoredPercentage::default(),
                        }))
                    }
                };
                if let Some(m) = start {
                    out.margin[3] = from(m, left);
                }
                if let Some(m) = end {
                    out.margin[1] = from(m, right);
                }
                if let Some(m) = above {
                    out.margin[0] = from(m, top);
                }
                if let Some(m) = below {
                    out.margin[2] = from(m, 0.);
                }
                let sized = style.written(StylePropId::WIDTH)
                    || style.written(StylePropId::MIN_WIDTH)
                    || style.written(StylePropId::MAX_WIDTH);
                if !sized {
                    let (sp, sv) = start.unwrap_or_default();
                    let (ep, ev) = end.unwrap_or_default();
                    let share = 100. - sp - ep;
                    let wider = f64::from(left + right) * share / 100. - sv - ev;
                    out.size[0] = LengthValue::Px(0.);
                    out.min_size[0] = LengthValue::Calc(self.job.intern_calc(CalcExpression {
                        px: wider,
                        fraction: share / 100.,
                        percent: AuthoredPercentage::default(),
                    }));
                }
            }
            Part::Group | Part::Row => {
                out.padding = [LengthValue::Px(0.); 4];
                out.margin = [LengthValue::Px(0.); 4];
                out.border = LayoutSides::default();
                out.overflow = [Overflow::Visible, Overflow::Visible];
                self.apply_least(out);
            }
            Part::Cell => {
                out.margin = [LengthValue::Px(0.); 4];
                self.apply_least(out);
                if out.display == Display::Block {
                    out.align_content = AlignContent::Center;
                }
            }
            Part::Table => return,
        }
        place(area, grid_cols, out);
    }

    fn apply_least(&mut self, out: &mut BoxStyle) {
        if let Some(floor) = self.floor_length(out.size[0], out.min_size[0]) {
            out.min_size[0] = floor;
            out.size[0] = LengthValue::Auto;
        }
        if let Some(floor) = self.floor_length(out.size[1], out.min_size[1]) {
            out.min_size[1] = floor;
            out.size[1] = LengthValue::Auto;
        }
        out.align_self = AlignSelf::Auto;
        out.grid_item.align_self = GridAlignment::default();
        out.grid_item.justify_self = GridAlignment::default();
    }

    fn floor_length(&mut self, size: LengthValue, least: LengthValue) -> Option<LengthValue> {
        match (size, least) {
            (LengthValue::Auto, _) => None,
            (s, LengthValue::Auto) => Some(s),
            (LengthValue::Px(a), LengthValue::Px(b)) => Some(LengthValue::Px(a.max(b))),
            (s, _) => Some(s),
        }
    }

    pub(super) fn add_px(&mut self, value: LengthValue, added: f32) -> LengthValue {
        if added == 0. {
            return value;
        }
        match value {
            LengthValue::Auto => LengthValue::Px(added),
            LengthValue::Px(v) => LengthValue::Px(v.max(0.) + added),
            LengthValue::AuthoredPercent(p) => {
                LengthValue::Calc(self.job.intern_calc(CalcExpression {
                    px: f64::from(added),
                    fraction: 0.,
                    percent: p,
                }))
            }
            LengthValue::Percent(p) => LengthValue::Calc(self.job.intern_calc(CalcExpression {
                px: f64::from(added),
                fraction: f64::from(p),
                percent: AuthoredPercentage::default(),
            })),
            LengthValue::Calc(id) => {
                let mut e = *self.job.tree().calc_table().get(id);
                e.px += f64::from(added);
                LengthValue::Calc(self.job.intern_calc(e))
            }
            other => other,
        }
    }
}

fn tracks_dom_children(kind: LayoutKind) -> bool {
    matches!(
        kind,
        LayoutKind::Table
            | LayoutKind::TableHead
            | LayoutKind::TableBody
            | LayoutKind::TableFoot
            | LayoutKind::TableRow
    )
}

fn place(area: Area, grid_cols: u32, out: &mut BoxStyle) {
    let at = |n: u32| GridLine::Line(i32::try_from(n.saturating_add(1)).unwrap_or(i16::MAX as i32));
    let cover = |n: u32| GridLine::Span(n.max(1));
    let row = [at(area.row), cover(area.rows)];
    let col = if area.columns == 0 {
        if grid_cols == 0 {
            [GridLine::Line(1), GridLine::Span(1)]
        } else {
            [GridLine::Line(1), GridLine::Line(-1)]
        }
    } else {
        let cap = MAX_TABLE_COLUMNS;
        let start = area.column.min(cap.saturating_sub(1));
        let span = area.columns.max(1).min(cap - start);
        [at(start), cover(span)]
    };
    out.grid_item.placement = [col, row];
    if area.rows == 0 {
        out.display = Display::None;
    }
}

fn anonymous_style(columns: u32, writing: Writing, (across, down): (f32, f32)) -> BoxStyle {
    BoxStyle {
        display: Display::Table,
        writing,
        padding: [
            LengthValue::Px(down),
            LengthValue::Px(across),
            LengthValue::Px(down),
            LengthValue::Px(across),
        ],
        gap: [LengthValue::Px(across), LengthValue::Px(down)],
        grid: GridStyle {
            columns: alloc::vec![GridTrackSize::Auto; columns.min(MAX_TABLE_COLUMNS) as usize],
            rows: Vec::new(),
        },
        ..Default::default()
    }
}
