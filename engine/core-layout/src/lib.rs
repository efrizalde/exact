//! Persistent LLP 1186 layout driver for `exact-core`.
//!
//! Each `CoreSession` owns one `CoreLayoutDriver` backed by a persistent
//! `exact_layout::LayoutJob`. Style, text and structural edits apply locally
//! inside the driver's transaction; `flush` revalidates only up to the lowest
//! unchanged relayout boundary and emits `LayoutDelta`s only for changed boxes.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
use alloc::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use core::cell::{Cell, RefCell};
use exact_core::{
    layout_seam::{
        font_size, Constraints, DriverStats, LayoutDelta, LayoutDriver, LayoutFlush,
        LayoutInterior, LayoutKind, LayoutRefusalKey, OwnedTextRun, Rect, ScrollBounds, TextSource,
    },
    style_ir::ComputedStyle,
    CoreFault, SlotId,
};
use exact_layout::no_std_collections::HashMap;
use exact_layout::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;

mod convert;
mod inline;
mod leaf;
pub mod math;
mod modal;
mod state;
mod table;
pub mod templates;
mod text_edit;
mod undo;
mod unmount;
pub use inline::{
    attach_shaper, attach_shaper_with_label_breaks, driver_all_tier2, driver_all_with_inline,
    driver_block_buttons_tier2, driver_block_tier2, driver_block_with_inline,
    driver_flex_buttons_tier2, driver_flex_tier2, driver_grid_buttons_tier2,
    driver_grid_flex_tier2, driver_grid_rows_buttons_tier2, driver_grid_rows_tier2,
    driver_grid_tier2, driver_rows_buttons_tier2, driver_rows_tier2,
};
pub use leaf::with_typography;
#[cfg(test)]
use leaf::CoreLeaf;
pub use math::{with_math, MathResolver};
use modal::{refused, viewport_style};
use state::{FlushMarks, Receipts, RootMeta};
pub use terminal::driver_terminal;
use text_edit::{DriverText, TextEdit};
use undo::{DriverUndo, UndoLog};

fn slot_key(slot: SlotId) -> NodeKey {
    NodeKey {
        index: slot.slot,
        generation: slot.generation,
    }
}

type ButtonMap = Rc<RefCell<HashMap<NodeKey, (bool, Solver)>>>;

/// Block-only driver without inline text shaping (links `exact-layout` + `exact-layout-block`
/// block flow only; zero `exact-text`, zero `flex`, zero `grid`, zero `ButtonFrame`).
pub fn driver_block_without_inline() -> Box<dyn LayoutDriver> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    reg.register_measured_leaves();
    Box::new(CoreLayoutDriver::new(reg, None))
}

/// Block + flex driver without inline text shaping and without `ButtonFrame`.
pub fn driver_flex_without_inline() -> Box<dyn LayoutDriver> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    reg.flex = exact_layout_flex::measured_flex_factory;
    reg.register_measured_leaves();
    Box::new(CoreLayoutDriver::new(reg, None))
}

/// Block + `ButtonFrame` driver without inline text shaping or flex/grid.
pub fn driver_block_buttons_without_inline() -> Box<dyn LayoutDriver> {
    let buttons: ButtonMap = Rc::new(RefCell::new(HashMap::new()));
    let reg = with_buttons(
        exact_layout_block::block_factory_with_measured_leaves,
        None,
        false,
        buttons.clone(),
    );
    Box::new(CoreLayoutDriver::new(reg, Some(buttons)))
}

/// Block + flex + `ButtonFrame` driver without inline text shaping.
pub fn driver_flex_buttons_without_inline() -> Box<dyn LayoutDriver> {
    let buttons: ButtonMap = Rc::new(RefCell::new(HashMap::new()));
    let reg = with_buttons(
        exact_layout_block::block_factory_with_measured_leaves,
        Some(exact_layout_flex::measured_flex_factory),
        false,
        buttons.clone(),
    );
    Box::new(CoreLayoutDriver::new(reg, Some(buttons)))
}

/// Block + grid driver without inline text shaping, flex or `ButtonFrame`.
pub fn driver_grid_without_inline() -> Box<dyn LayoutDriver> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    table::register_grid_and_table(&mut reg);
    reg.register_measured_leaves();
    Box::new(CoreLayoutDriver::new(reg, None))
}

/// Block + grid + flex driver without inline text shaping or `ButtonFrame`.
pub fn driver_grid_flex_without_inline() -> Box<dyn LayoutDriver> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    reg.flex = exact_layout_flex::measured_flex_factory;
    table::register_grid_and_table(&mut reg);
    reg.register_measured_leaves();
    Box::new(CoreLayoutDriver::new(reg, None))
}

/// Block + grid + `ButtonFrame` driver without inline text shaping or flex.
pub fn driver_grid_buttons_without_inline() -> Box<dyn LayoutDriver> {
    let buttons: ButtonMap = Rc::new(RefCell::new(HashMap::new()));
    let reg = with_buttons(
        exact_layout_block::block_factory_with_measured_leaves,
        None,
        true,
        buttons.clone(),
    );
    Box::new(CoreLayoutDriver::new(reg, Some(buttons)))
}

/// Full solver set (block + flex + grid + `ButtonFrame`) without inline text shaping.
pub fn driver_all_without_inline() -> Box<dyn LayoutDriver> {
    Box::new(inspectable_driver())
}

/// The full solver set's driver as its own type, for a check that reads its tables.
pub fn inspectable_driver() -> CoreLayoutDriver {
    let buttons: ButtonMap = Rc::new(RefCell::new(HashMap::new()));
    let reg = with_buttons(
        exact_layout_block::block_factory_with_measured_leaves,
        Some(exact_layout_flex::measured_flex_factory),
        true,
        buttons.clone(),
    );
    CoreLayoutDriver::new(reg, Some(buttons))
}

fn with_buttons(
    block: SolverFactory,
    flex: Option<SolverFactory>,
    grid: bool,
    buttons: ButtonMap,
) -> SolverRegistry {
    let mut reg = SolverRegistry::new(block);
    if let Some(flex) = flex {
        reg.flex = flex;
    }
    if grid {
        table::register_grid_and_table(&mut reg);
    }
    let flex_factory = reg.flex;
    let grid_factory = reg.grid;
    let buttons_active = buttons.clone();
    reg = reg.with_guarded_configured_factory(
        move || !buttons_active.borrow().is_empty(),
        move |q| {
            let &(fits, inner) = buttons.borrow().get(&q.node)?;
            let node = q.node;
            let factory: SolverFactory = match inner {
                Solver::Flex => flex_factory,
                Solver::Grid => grid_factory,
                _ => block,
            };
            Some(Ok(Box::new(exact_layout_block::ButtonFrame::new(
                &q.kind,
                fits,
                move |k| factory(node, k),
            ))))
        },
    );
    reg.register_measured_leaves();
    reg
}

#[derive(Clone)]
struct NodeMeta {
    key: Option<NodeKey>,
    parent: Option<SlotId>,
    kind: LayoutKind,
    /// Shared with every box styled alike (`CoreLayoutDriver::styled`).
    style: Rc<ComputedStyle>,
    text: DriverText,
    /// Held only by a root or a box told its space: most boxes are neither.
    root: Option<Box<RootMeta>>,
    is_caption: bool,
    markdown: bool,
    /// Children without solver boxes, in display order. Shared with the undo record.
    captions: Option<Rc<Vec<SlotId>>>,
    placed_parent: Option<NodeKey>,
    placed_offset: LayoutPoint,
    size: LayoutSize,
    baseline: LayoutUnit,
    interior: Option<Box<LayoutInterior>>,
    participates: bool,
    /// The cell its measured leaf writes its first line's baseline to at each
    /// measurement, kept or not.
    first_line: Option<Rc<Cell<i32>>>,
    /// That baseline as of the last layout of this box a flush read: a measurement of
    /// a turn that is rolled back moves the cell and not this.
    first_baseline: i32,
    leaf_stale: bool,
    last_delta: Option<LayoutDelta>,
}

/// A box made for a slot: its key, a root's viewport, its shared style and the cell
/// its measured leaf writes its first line to.
type NewBox = (
    NodeKey,
    Option<NodeKey>,
    Rc<ComputedStyle>,
    Option<Rc<Cell<i32>>>,
);

struct DriverJob(Option<LayoutSession>);
impl core::ops::Deref for DriverJob {
    type Target = LayoutSession;
    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("open layout session")
    }
}
impl core::ops::DerefMut for DriverJob {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0.as_mut().expect("open layout session")
    }
}
pub struct CoreLayoutDriver {
    job: DriverJob,
    key_to_slot: Pages<SlotId>,
    /// A record is held apart from the table, whose spare room is then a pointer wide.
    nodes: Pages<Box<NodeMeta>>,
    roots: Vec<SlotId>,
    /// The boxes whose containing block is not their parent: the frame of each is
    /// re-read when a box moves, because a box between the two may have.
    abs_nodes: BTreeSet<SlotId>,
    buttons: Option<ButtonMap>,
    measurer: Rc<RefCell<TextSource>>,
    asked: Rc<Cell<u64>>,
    txn_active: bool,
    rollback_count: Option<usize>,
    /// Leaves replaced since the last flush, published again whatever the receipts
    /// name: a first line can move while its box does not.
    releafed: Vec<SlotId>,
    undo: UndoLog,
    text_edit: Option<TextEdit>,
    meta_saved: NodeMarks,
    /// The styles of the boxes most recently styled, most recent last.
    styled: Vec<(LayoutKind, Rc<ComputedStyle>, Rc<BoxStyle>)>,
    /// Those styles as the turn found them, once it first changed them: a style the
    /// turn converted may name a calculation its rollback takes back.
    styled_before: Option<Vec<(LayoutKind, Rc<ComputedStyle>, Rc<BoxStyle>)>>,
    /// Host-reported natural sizes of replaced image boxes, in points.
    intrinsic: BTreeMap<SlotId, (f32, f32)>,
    /// Those natural sizes as the turn found them, once it first changed them.
    intrinsic_before: Option<BTreeMap<SlotId, (f32, f32)>>,
    /// Measurement candidates for live times and fallback titles for native pop-ups.
    reservations: BTreeMap<SlotId, Rc<str>>,
    reservations_before: Option<BTreeMap<SlotId, Rc<str>>>,
    /// Optional multi-run styled spans attached to Tier-1 text leaves (LLP 1186.005 D1).
    text_runs: BTreeMap<SlotId, Rc<[OwnedTextRun]>>,
    text_runs_before: Option<BTreeMap<SlotId, Rc<[OwnedTextRun]>>>,
    /// The document root viewport, mirrored into out-of-flow modal dialog blocks.
    viewport_space: Constraints,
    viewport_space_before: Option<Constraints>,
    safe_area: [i32; 4],
    safe_area_before: Option<[i32; 4]>,
    env: Option<Box<exact_core::layout_seam::LayoutEnv>>,
    env_before: Option<Option<Box<exact_core::layout_seam::LayoutEnv>>>,
    covered: BTreeSet<SlotId>,
    covered_before: Option<BTreeSet<SlotId>>,
    math: Option<Box<math::BoxMath>>,
    math_slot: Option<SlotId>,
    observations: Option<Rc<observations::Observations>>,
    observations_before: Option<Rc<observations::Observations>>,
    /// HTML table grids, allocated lazily only when a session mounts table parts.
    tables: Option<Box<table::Tables>>,
    tables_before: Option<Option<Box<table::Tables>>>,
    terminal_tables: bool,
    /// Opt-in native button caption sizing policy (`LLP 1258.003` D1).
    native_button_sizing: bool,
    /// Button owners whose caption subtree or style changed and need one coalesced leaf rebuild
    /// inside `flush_at` after `TextSource` is installed.
    dirty_buttons: BTreeSet<SlotId>,
    dirty_buttons_before: Option<BTreeSet<SlotId>>,
    /// An unmount some of whose box's children are still to be made roots.
    unmounting: Option<Box<unmount::Unmounting>>,
    columns: Option<templates::Columns>,
    typography: Option<leaf::Typography>,
    late_shaper: Option<inline::LateShaperSlot>,
    inline: Option<Box<inline::InlineState>>,
}

/// Asserts that the driver has no unmount unfinished (LLP 1186 §3.1).
macro_rules! unmounted {
    ($driver:expr, $call:literal) => {
        debug_assert!(
            $driver.unmounting.is_none(),
            concat!("`", $call, "` before the unmount is finished")
        );
        text_edit_call!($driver, $call)
    };
}

macro_rules! text_edit_call {
    ($driver:expr, $call:literal) => {
        #[cfg(debug_assertions)]
        if let Some(edit) = &$driver.text_edit {
            assert!(
                edit.call == $call,
                "`{}` before the {} is finished",
                $call,
                edit.call
            );
        }
    };
}

impl CoreLayoutDriver {
    /// Return the job and its driver records to a queue the closing host can poll.
    pub fn retire(mut self) -> LayoutReleases {
        self.detach().unwrap()
    }

    fn detach(&mut self) -> Option<LayoutReleases> {
        let job = self.job.0.take()?;
        let arena = job.arena();
        core::mem::take(&mut self.nodes).retire(arena);
        core::mem::take(&mut self.key_to_slot).retire(arena);
        core::mem::take(&mut self.undo).retire(arena);
        arena.retire_values(core::mem::take(&mut self.abs_nodes));
        self.meta_saved.reclaim(arena);
        if let Some(edit) = self.text_edit.take() {
            edit.retire(arena);
        }
        Some(job.retire())
    }

    /// Complete one part of a turn's commit without issuing another turn. The records
    /// that undo the turn are discarded once the job has kept it, 32 a charge.
    pub fn commit_step(&mut self, budget: &mut Budget) -> bool {
        unmounted!(self, "commit");
        debug_assert!(self.txn_active, "`commit` with no turn open");
        if !self.job.commit_txn(budget) {
            return false;
        }
        while !self.undo.is_empty() {
            if !budget.charge(1) {
                return false;
            }
            for _ in 0..32 {
                let Some(item) = self.undo.pop() else { break };
                drop(item);
            }
        }
        self.txn_active = false;
        self.observations_before = None;
        self.styled_before = None;
        self.intrinsic_before = None;
        self.reservations_before = None;
        self.text_runs_before = None;
        self.viewport_space_before = None;
        self.safe_area_before = None;
        self.env_before = None;
        self.commit_math();
        self.covered_before = None;
        self.tables_before = None;
        self.dirty_buttons_before = None;
        self.commit_inline();
        self.meta_saved.reclaim(self.job.arena());
        self.undo.settle();
        self.poll_releases();
        true
    }

    pub fn rollback_step(&mut self, budget: &mut Budget) -> Option<u64> {
        unmounted!(self, "rollback");
        debug_assert!(self.txn_active, "`rollback` with no turn open");
        if self.rollback_count.is_none() {
            self.rollback_count = Some(self.job.rollback_txn(budget)? + self.undo.len());
        }
        while !self.undo.is_empty() {
            if !budget.charge(1) {
                return None;
            }
            for _ in 0..32 {
                let Some(item) = self.undo.pop() else { break };
                self.undo_one(item);
            }
        }
        self.txn_active = false;
        self.observations = self.observations_before.take();
        self.meta_saved.reclaim(self.job.arena());
        // A leaf the turn replaced is put back: nothing is to be published again.
        self.releafed.clear();
        if let Some(styled) = self.styled_before.take() {
            self.styled = styled;
        }
        if let Some(intrinsic) = self.intrinsic_before.take() {
            self.intrinsic = intrinsic;
        }
        if let Some(reservations) = self.reservations_before.take() {
            self.reservations = reservations;
        }
        if let Some(runs) = self.text_runs_before.take() {
            self.text_runs = runs;
        }
        if let Some(space) = self.viewport_space_before.take() {
            self.viewport_space = space;
        }
        if let Some(safe) = self.safe_area_before.take() {
            self.safe_area = safe;
        }
        self.rollback_math();
        if let Some(env) = self.env_before.take() {
            self.env = env;
        }
        if let Some(covered) = self.covered_before.take() {
            self.covered = covered;
        }
        if let Some(tables) = self.tables_before.take() {
            self.tables = tables;
        }
        if let Some(dirty_buttons) = self.dirty_buttons_before.take() {
            self.dirty_buttons = dirty_buttons;
        }
        self.rollback_inline();
        self.undo.settle();
        self.poll_releases();
        self.rollback_count.take().map(|n| n as u64)
    }

    fn undo_one(&mut self, item: DriverUndo) {
        match item {
            DriverUndo::Insert {
                slot,
                key,
                was_root,
                was_abs,
            } => {
                self.nodes.remove(&slot_key(slot));
                if let Some(k) = key {
                    self.key_to_slot.remove(&k);
                }
                if was_root {
                    self.roots.retain(|&r| r != slot);
                }
                if was_abs {
                    self.abs_nodes.remove(&slot);
                }
            }
            DriverUndo::Meta { slot, old } => {
                self.nodes.insert(slot_key(slot), old);
            }
            DriverUndo::Remove {
                slot,
                old,
                root_at,
                was_abs,
                old_button,
            } => {
                if let Some(k) = old.key {
                    self.key_to_slot.insert(k, slot);
                    if let (Some(b), Some(entry)) = (&self.buttons, old_button) {
                        b.borrow_mut().insert(k, entry);
                    }
                }
                self.nodes.insert(slot_key(slot), old);
                if let Some(at) = root_at.filter(|_| !self.roots.contains(&slot)) {
                    self.roots.insert(at.min(self.roots.len()), slot);
                }
                if was_abs {
                    self.abs_nodes.insert(slot);
                }
            }
            DriverUndo::RootAdded(slot) => {
                self.roots.retain(|&r| r != slot);
            }
            DriverUndo::RootRemoved { slot, at } => {
                if !self.roots.contains(&slot) {
                    self.roots.insert(at.min(self.roots.len()), slot);
                }
            }
            DriverUndo::AbsAdded(slot) => {
                self.abs_nodes.remove(&slot);
            }
            DriverUndo::AbsRemoved(slot) => {
                self.abs_nodes.insert(slot);
            }
            DriverUndo::Keyed(key) => {
                self.key_to_slot.remove(&key);
            }
            DriverUndo::ButtonChanged { key, old } => {
                if let Some(b) = &self.buttons {
                    let mut m = b.borrow_mut();
                    match old {
                        Some(v) => {
                            m.insert(key, v);
                        }
                        None => {
                            m.remove(&key);
                        }
                    }
                }
            }
        }
    }

    /// Each checkpoint can reclaim one batch. Any remainder stays with the session.
    fn poll_releases(&mut self) {
        self.job.releases().step(&mut Budget::new(1));
        self.job.drain_releases(32);
    }

    fn new(registry: SolverRegistry, buttons: Option<ButtonMap>) -> Self {
        Self {
            job: DriverJob(Some(LayoutReleases::default().into_job(
                1,
                1,
                SimpleTree::default(),
                registry,
            ))),
            key_to_slot: Pages::default(),
            nodes: Pages::default(),
            roots: Vec::new(),
            abs_nodes: BTreeSet::new(),
            buttons,
            measurer: Rc::new(RefCell::new(TextSource::default())),
            asked: Rc::new(Cell::new(0)),
            txn_active: false,
            rollback_count: None,
            releafed: Vec::new(),
            undo: UndoLog::default(),
            text_edit: None,
            meta_saved: NodeMarks::default(),
            styled: Vec::new(),
            styled_before: None,
            intrinsic: BTreeMap::new(),
            intrinsic_before: None,
            reservations: BTreeMap::new(),
            reservations_before: None,
            text_runs: BTreeMap::new(),
            text_runs_before: None,
            viewport_space: Constraints::default(),
            viewport_space_before: None,
            safe_area: [0; 4],
            safe_area_before: None,
            env: None,
            env_before: None,
            covered: BTreeSet::new(),
            covered_before: None,
            math: None,
            math_slot: None,
            observations: None,
            observations_before: None,
            tables: None,
            tables_before: None,
            terminal_tables: false,
            native_button_sizing: false,
            dirty_buttons: BTreeSet::new(),
            dirty_buttons_before: None,
            unmounting: None,
            columns: None,
            typography: None,
            late_shaper: None,
            inline: None,
        }
    }

    /// Find the native button or pop-up whose size depends on this caption.
    fn owning_button_slot(&self, mut slot: SlotId) -> Option<SlotId> {
        for _ in 0..=exact_core::layout_seam::MAX_LAYOUT_DEPTH {
            let meta = self.nodes.find(&slot_key(slot))?;
            if meta.owns_caption() && !meta.is_caption {
                return Some(slot);
            }
            slot = meta.parent?;
        }
        None
    }

    /// Record a native button owner whose caption text or style changed (`LLP 1258.003` D1).
    fn mark_button_dirty(&mut self, slot: SlotId) {
        if !self.native_button_sizing {
            return;
        }
        let Some(button) = self.owning_button_slot(slot) else {
            return;
        };
        if self.txn_active && self.dirty_buttons_before.is_none() {
            self.dirty_buttons_before = Some(self.dirty_buttons.clone());
        }
        self.dirty_buttons.insert(button);
    }

    fn collect_button_caption(
        &self,
        owner: &NodeMeta,
        label: &mut String,
        first_caption_font: &mut Option<exact_core::layout_seam::FontSize>,
        symbol: &mut Option<SlotId>,
    ) {
        let Some(children) = &owner.captions else {
            return;
        };
        for &child in children.iter() {
            let Some(meta) = self.nodes.find(&slot_key(child)) else {
                continue;
            };
            if meta.style.display == exact_core::style_ir::Display::None {
                continue;
            }
            if matches!(meta.kind, LayoutKind::Text | LayoutKind::AbsentText) {
                let text = meta.text.trim();
                if !text.is_empty() {
                    if first_caption_font.is_none() {
                        *first_caption_font = Some(font_size(meta.kind, &meta.style));
                    }
                    if !label.is_empty() {
                        label.push(' ');
                    }
                    label.push_str(text);
                }
            }
            if meta.kind == LayoutKind::Image && symbol.is_none() {
                *symbol = Some(child);
            }
            self.collect_button_caption(meta, label, first_caption_font, symbol);
        }
    }

    fn captions_mut(&mut self, holder: SlotId) -> Result<&mut Vec<SlotId>, CoreFault> {
        self.save_meta(holder);
        let parent = self
            .nodes
            .find_mut(&slot_key(holder))
            .ok_or(CoreFault::StaleSlot)?;
        Ok(Rc::make_mut(
            parent.captions.get_or_insert_with(Default::default),
        ))
    }

    /// A box of the solvers for a slot: under `parent`, or a root in a viewport of its
    /// own, with its measured leaf and its button rule.
    fn new_box(
        &mut self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &DriverText,
        markdown: bool,
        parent: Option<NodeKey>,
        space: Constraints,
    ) -> Result<NewBox, CoreFault> {
        let modal = kind.is_top_layer() && parent.is_some();
        let (shared, box_style) = self.styled(id, kind, style, space)?;
        let viewport =
            (parent.is_none() || modal).then(|| self.job.txn_insert(None, viewport_style(space)));
        let host = if modal { viewport } else { parent.or(viewport) };
        let key = self.job.txn_insert_shared(host, box_style.clone());
        let mut first_line = None;
        if self.uses_measured_leaf(kind, style) {
            let (leaf, cell) = self.make_leaf(id, kind, style, text, markdown);
            self.job.txn_set_leaf(key, Some(leaf));
            first_line = Some(cell);
        } else {
            self.sync_inline_text(key, kind, style, text);
        }
        if kind == LayoutKind::ButtonBox {
            self.update_button_registration(key, kind, &box_style);
        }
        Ok((key, viewport, shared, first_line))
    }

    /// A caption that leaves its button becomes a box of the solvers: a root in a
    /// viewport of its own, or a child of `parent`. Its own captions follow it unless
    /// it is itself a native button.
    fn uncaption(&mut self, slot: SlotId, parent: Option<NodeKey>) -> Result<(), CoreFault> {
        let Some(meta) = self
            .nodes
            .get(&slot_key(slot))
            .filter(|meta| meta.is_caption)
        else {
            return Ok(());
        };
        let (kind, style, text) = (meta.kind, meta.style.clone(), meta.text.clone());
        let space = meta.root_space().unwrap_or_default();
        let markdown = meta.markdown;
        self.save_meta(slot);
        let (key, viewport, shared, first_line) =
            self.new_box(slot, kind, &style, &text, markdown, parent, space)?;
        self.key_to_slot.insert(key, slot);
        if self.txn_active {
            self.undo.push(DriverUndo::Keyed(key));
        }
        let is_leaf = self.uses_measured_leaf(kind, &style);
        let meta = self.nodes.find_mut(&slot_key(slot)).unwrap();
        (meta.key, meta.is_caption, meta.style) = (Some(key), false, shared);
        meta.first_line = first_line;
        if is_leaf {
            self.releafed.push(slot);
        }
        if parent.is_none() {
            meta.parent = None;
        }
        if viewport.is_some() {
            meta.root_mut().viewport = viewport;
            if !self.roots.contains(&slot) {
                self.roots.push(slot);
                if self.txn_active {
                    self.undo.push(DriverUndo::RootAdded(slot));
                }
            }
        }
        let owner = meta.parent;
        if !matches!(
            kind,
            LayoutKind::Button
                | LayoutKind::Svg
                | LayoutKind::WebView
                | LayoutKind::Video
                | LayoutKind::NativeView
                | LayoutKind::Text
                | LayoutKind::AbsentText
        ) && !kind.is_form_control()
        {
            if let Some(children) = meta.captions.take() {
                for &caption in children.iter() {
                    self.uncaption(caption, Some(key))?;
                }
            }
        }
        self.table_on_mount(slot, owner, kind);
        Ok(())
    }

    /// Keep a box's record as it stood before the turn first changed it. A box the turn
    /// inserted keeps none: undoing the insertion drops it.
    fn save_meta(&mut self, slot: SlotId) {
        if !self.txn_active || !self.meta_saved.insert(slot_key(slot)) {
            return;
        }
        if let Some(old) = self.nodes.find(&slot_key(slot)).cloned() {
            self.undo.push(DriverUndo::Meta { slot, old });
        }
    }

    /// The solvers' key of a slot's box; a caption has none.
    fn key_of(&self, slot: SlotId) -> Option<NodeKey> {
        self.nodes.find(&slot_key(slot)).and_then(|meta| meta.key)
    }

    /// Record where the solver placed a box, and whether that is in its parent.
    fn place(&mut self, slot: SlotId, placed_parent: Option<NodeKey>, offset: LayoutPoint) {
        let Some(meta) = self.nodes.find_mut(&slot_key(slot)) else {
            return;
        };
        meta.placed_parent = placed_parent;
        meta.placed_offset = offset;
        let parent = meta.parent;
        let in_parent = parent.and_then(|p| self.key_of(p));
        self.set_abs(slot, parent.is_some() && placed_parent != in_parent);
    }

    fn set_abs(&mut self, slot: SlotId, is_abs: bool) {
        if is_abs {
            if self.abs_nodes.insert(slot) && self.txn_active {
                self.undo.push(DriverUndo::AbsAdded(slot));
            }
        } else if self.abs_nodes.remove(&slot) && self.txn_active {
            self.undo.push(DriverUndo::AbsRemoved(slot));
        }
    }

    fn set_button_entry(&mut self, key: NodeKey, entry: Option<(bool, Solver)>) {
        let Some(map) = &self.buttons else { return };
        let old = {
            let mut m = map.borrow_mut();
            match entry {
                Some(v) => m.insert(key, v),
                None => m.remove(&key),
            }
        };
        if old != entry && self.txn_active {
            self.undo.push(DriverUndo::ButtonChanged { key, old });
        }
    }

    /// A box's computed style and the solvers' style of it, each shared with the boxes
    /// of its kind styled alike among the last few styled: the rows of a list hold one
    /// of each between them, and a style is converted once.
    fn styled(
        &mut self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
        space: Constraints,
    ) -> Result<(Rc<ComputedStyle>, Rc<BoxStyle>), CoreFault> {
        self.math_slot = Some(id);
        if self.covered.contains(&id) {
            return Ok((
                Rc::new(style.clone()),
                Rc::new(BoxStyle {
                    display: Display::None,
                    ..Default::default()
                }),
            ));
        }
        let expansion = self.observe_expansion(id, style);
        if kind.is_top_layer()
            || expansion.is_some()
            || style.reads_controller_margins()
            || (self.math.is_some() && math::has_math(style))
        {
            let mut solved = self.box_style(kind, style)?;
            if kind.is_top_layer() {
                Self::fit_top_layer(&mut solved, kind, space);
            } else if let Some(expansion) = expansion {
                self.expand_box(&mut solved, style, expansion)?;
            }
            solved.overflow = Overflow::computed_pair(solved.overflow);
            return Ok((Rc::new(style.clone()), Rc::new(solved)));
        }
        if kind == LayoutKind::Container && style.position == 2 {
            if let Some(pair) = self.repositioned(id, style)? {
                return Ok(pair);
            }
        }
        const KEPT: usize = 8;
        let same = |(k, computed, _): &(LayoutKind, Rc<ComputedStyle>, _)| {
            *k == kind && **computed == *style
        };
        if self.txn_active && self.styled_before.is_none() {
            self.styled_before = Some(self.styled.clone());
        }
        if let Some(at) = self.styled.iter().rposition(same) {
            if at + 1 != self.styled.len() {
                let found = self.styled.remove(at);
                self.styled.push(found);
            }
        } else {
            let mut solved = self.box_style(kind, style)?;
            solved.overflow = Overflow::computed_pair(solved.overflow);
            if self.styled.len() == KEPT {
                self.styled.remove(0);
            }
            self.styled
                .push((kind, Rc::new(style.clone()), Rc::new(solved)));
        }
        let (_, computed, solved) = self.styled.last().unwrap();
        Ok((computed.clone(), solved.clone()))
    }

    /// A button box's rule, read from the box its solver places it in: its parent, or
    /// a root's viewport, a block.
    fn update_button_registration(&mut self, key: NodeKey, kind: LayoutKind, box_style: &BoxStyle) {
        if self.buttons.is_none() {
            return;
        }
        if kind == LayoutKind::ButtonBox {
            let tree = self.job.tree();
            let parent_disp = tree.parent(key).map(|pk| tree.style(pk).display);
            let fits = exact_layout_block::button_fits(box_style, parent_disp);
            let inner = match box_style.display {
                Display::Flex => Solver::Flex,
                Display::Grid => Solver::Grid,
                _ => Solver::Block,
            };
            self.set_button_entry(key, Some((fits, inner)));
        } else {
            self.set_button_entry(key, None);
        }
    }
}

impl LayoutDriver for CoreLayoutDriver {
    fn retire(self: Box<Self>) -> exact_core::layout_seam::LayoutRetirement {
        let owner = (*self).retire();
        Box::new(move || owner.step(&mut Budget::new(1)))
    }

    fn set_text_source(&mut self, source: &TextSource) {
        unmounted!(self, "set_text_source");
        debug_assert!(!self.txn_active, "install the text source before the turn");
        *self.measurer.borrow_mut() = source.clone();
    }

    fn begin(&mut self) {
        unmounted!(self, "begin");
        // The job's own turn can have ended while the driver still holds its records.
        debug_assert!(!self.txn_active, "`begin` before the turn is finished");
        self.observations_before = self.observations.clone();
        self.job.begin_txn();
        self.txn_active = true;
        self.releafed.clear();
        debug_assert!(self.undo.is_empty());
        debug_assert!(self.meta_saved.is_empty());
    }

    fn commit(&mut self) -> bool {
        self.commit_step(&mut Budget::new(1))
    }

    fn rollback(&mut self) -> Option<u64> {
        self.rollback_step(&mut Budget::new(1))
    }

    fn mount(
        &mut self,
        id: SlotId,
        parent: Option<SlotId>,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &str,
        root_space: Option<Constraints>,
    ) -> Result<bool, CoreFault> {
        unmounted!(self, "mount");
        #[cfg(debug_assertions)]
        if let Some(edit) = &self.text_edit {
            let held = edit.mount.as_ref().unwrap();
            assert!(
                (held.parent, held.kind, &held.style, held.space)
                    == (parent, kind, style, root_space),
                "pending mount arguments changed"
            );
        }
        let is_caption = kind == LayoutKind::Metadata
            || parent
                .and_then(|p| self.nodes.find(&slot_key(p)))
                .is_some_and(|p| {
                    matches!(
                        p.kind,
                        LayoutKind::Button
                            | LayoutKind::Svg
                            | LayoutKind::WebView
                            | LayoutKind::Video
                            | LayoutKind::NativeView
                    ) || p.kind.is_form_control()
                        || (matches!(p.kind, LayoutKind::Text | LayoutKind::AbsentText)
                            && matches!(kind, LayoutKind::Text | LayoutKind::AbsentText))
                        || p.is_caption
                });
        let grid = !is_caption && self.keeps_line_lengths(kind, style);
        let core::task::Poll::Ready(text) =
            TextEdit::poll(&mut self.text_edit, "mount", id, text, None, grid)?
        else {
            #[cfg(debug_assertions)]
            self.text_edit
                .as_mut()
                .unwrap()
                .mount
                .get_or_insert_with(|| {
                    Box::new(text_edit::MountIdentity {
                        parent,
                        kind,
                        style: style.clone(),
                        space: root_space,
                    })
                });
            return Ok(false);
        };
        let text = text.expect("a mount has no previous text");
        if is_caption {
            let meta = NodeMeta {
                key: None,
                parent,
                kind,
                style: Rc::new(style.clone()),
                text,
                root: NodeMeta::root(root_space, None),
                is_caption: true,
                markdown: false,
                captions: None,
                placed_parent: None,
                placed_offset: LayoutPoint::default(),
                size: LayoutSize::default(),
                baseline: LayoutUnit::ZERO,
                interior: None,
                participates: false,
                first_line: None,
                first_baseline: 0,
                leaf_stale: false,
                last_delta: None,
            };
            self.nodes.insert(slot_key(id), Box::new(meta));
            if self.txn_active {
                self.meta_saved.insert(slot_key(id));
                self.undo.push(DriverUndo::Insert {
                    slot: id,
                    key: None,
                    was_root: false,
                    was_abs: false,
                });
            }
            if let Some(p) = parent {
                self.captions_mut(p)?.push(id);
                self.mark_button_dirty(p);
            }
            return Ok(true);
        }
        let parent_key = parent
            .map(|p| self.key_of(p).ok_or(CoreFault::StaleSlot))
            .transpose()?;
        let meta_space = match parent {
            Some(p) if kind.is_top_layer() => Some(self.document(p).ok_or(CoreFault::StaleSlot)?.1),
            _ => root_space,
        };
        let space = meta_space.unwrap_or_default();
        if parent.is_none() {
            self.set_viewport_space(space);
        }
        let (key, viewport, shared, first_line) =
            self.new_box(id, kind, style, &text, false, parent_key, space)?;
        let was_root = viewport.is_some();
        if was_root {
            self.roots.push(id);
        }
        self.key_to_slot.insert(key, id);
        self.nodes.insert(
            slot_key(id),
            Box::new(NodeMeta {
                key: Some(key),
                parent,
                kind,
                style: shared,
                text,
                root: NodeMeta::root(meta_space, viewport),
                is_caption: false,
                markdown: false,
                captions: None,
                placed_parent: None,
                placed_offset: LayoutPoint::default(),
                size: LayoutSize::default(),
                baseline: LayoutUnit::ZERO,
                interior: None,
                participates: false,
                first_line,
                first_baseline: 0,
                leaf_stale: false,
                last_delta: None,
            }),
        );
        if self.txn_active {
            self.meta_saved.insert(slot_key(id));
            self.undo.push(DriverUndo::Insert {
                slot: id,
                key: Some(key),
                was_root,
                was_abs: false,
            });
        }
        if kind == LayoutKind::Button {
            self.mark_button_dirty(id);
        }
        self.table_on_mount(id, parent, kind);
        Ok(true)
    }

    fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault> {
        text_edit_call!(self, "unmount");
        self.unmount_step(id)
    }

    fn place_before(
        &mut self,
        id: SlotId,
        parent: SlotId,
        before: Option<SlotId>,
    ) -> Result<(), CoreFault> {
        unmounted!(self, "place_before");
        let Some(key) = self.key_of(id) else {
            // A caption keeps its place in its button's list, which orders it when it
            // leaves the button.
            if self
                .nodes
                .find(&slot_key(id))
                .is_some_and(|m| m.parent == Some(parent))
            {
                let list = self.captions_mut(parent)?;
                list.retain(|&child| child != id);
                let at = before.and_then(|b| list.iter().position(|&child| child == b));
                list.insert(at.unwrap_or(list.len()), id);
                self.mark_button_dirty(parent);
            }
            return Ok(());
        };
        if self
            .nodes
            .find(&slot_key(id))
            .is_some_and(|m| m.viewport().is_some())
        {
            return Ok(());
        }
        if self.table_place_before(id, parent, before) {
            return Ok(());
        }
        let Some(parent_key) = self.key_of(parent) else {
            return Err(CoreFault::StaleSlot);
        };
        let children = self.job.tree().children(parent_key);
        let index = |key| {
            self.job
                .tree()
                .child_index(key)
                .filter(|&i| children.get(i) == Some(&key))
                .ok_or(CoreFault::StaleBase)
        };
        let old_idx = index(key)?;
        let post_removal_idx = match before {
            None => children.len() - 1,
            Some(b) => {
                let b_key = self.key_of(b).ok_or(CoreFault::StaleBase)?;
                let b_idx = index(b_key)?;
                if b_idx > old_idx {
                    b_idx - 1
                } else {
                    b_idx
                }
            }
        };
        if post_removal_idx != old_idx {
            self.job.txn_reparent(key, parent_key, post_removal_idx);
        }
        Ok(())
    }

    fn set_style(&mut self, id: SlotId, style: &ComputedStyle) -> Result<(), CoreFault> {
        self.set_and_retain_style(id, style).map(drop)
    }

    fn set_and_retain_style(
        &mut self,
        id: SlotId,
        style: &ComputedStyle,
    ) -> Result<Option<Rc<ComputedStyle>>, CoreFault> {
        unmounted!(self, "set_style");
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(None);
        };
        if meta.is_caption {
            self.mark_button_dirty(id);
            self.save_meta(id);
            self.nodes.find_mut(&slot_key(id)).unwrap().style = Rc::new(style.clone());
            return Ok(None);
        }
        let key = meta.key.ok_or(CoreFault::StaleSlot)?;
        let kind = meta.kind;
        let was_baseline = meta.style.align == exact_core::style_ir::Align::Baseline;
        let switched = self.is_tier2_text(kind, &meta.style) != self.is_tier2_text(kind, style);
        let remeasure = self.uses_measured_leaf(kind, style)
            && (meta.leaf_stale
                || meta.style.content_sized_field() != style.content_sized_field()
                || font_size(kind, &meta.style) != font_size(kind, style)
                || if self.typography.is_some() {
                    meta.style.measurement_typography() != style.measurement_typography()
                } else {
                    matches!(kind, LayoutKind::Text | LayoutKind::AbsentText)
                        && meta.style.text_transform() != style.text_transform()
                });
        self.save_meta(id);
        let (shared, box_style) = self.styled_for(id, kind, style)?;
        self.nodes.find_mut(&slot_key(id)).unwrap().style = shared.clone();
        self.update_button_registration(key, kind, &box_style);
        let display = self.job.tree().style(key).display;
        let redisplayed = display != box_style.display;
        self.job.txn_set_shared_style(key, box_style);
        if !was_baseline && style.align == exact_core::style_ir::Align::Baseline {
            self.releaf_stale_children(key);
        }
        if redisplayed && self.buttons.is_some() {
            // A button box is sized by a rule its parent's display selects.
            for child in self.job.tree().children(key).to_vec() {
                let slot = self.key_to_slot.find(&child);
                let button = slot.and_then(|slot| self.nodes.find(&slot_key(*slot)));
                if button.is_some_and(|meta| meta.kind == LayoutKind::ButtonBox) {
                    let style = self.job.tree().style(child).clone();
                    self.update_button_registration(child, LayoutKind::ButtonBox, &style);
                    self.job.mark_dirty(child);
                }
            }
        }
        if switched {
            self.switch_paragraph(id, key, kind, style)?;
        } else if remeasure {
            self.refresh_leaf(id, key);
        } else {
            self.sync_inline_style(id, key, kind, style);
        }
        if kind == LayoutKind::Button {
            self.mark_button_dirty(id);
        }
        self.table_on_style(id, kind);
        Ok(Some(shared))
    }

    #[cfg(exact_button_metrics)]
    fn set_button_symbol(&mut self, id: SlotId, source: &str) -> Result<bool, CoreFault> {
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(false);
        };
        if !meta.is_caption || meta.kind != LayoutKind::Image || &*meta.text == source {
            return Ok(false);
        }
        self.save_meta(id);
        self.nodes.find_mut(&slot_key(id)).unwrap().text = DriverText::from_owned(source.into());
        self.mark_button_dirty(id);
        Ok(true)
    }

    fn set_text(&mut self, id: SlotId, text: &str) -> Result<bool, CoreFault> {
        unmounted!(self, "set_text");
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(true);
        };
        let grid = !meta.is_caption && self.keeps_line_lengths(meta.kind, &meta.style);
        let result = TextEdit::poll(
            &mut self.text_edit,
            "set_text",
            id,
            text,
            Some(&meta.text),
            grid,
        )?;
        let changed = match result {
            core::task::Poll::Pending => return Ok(false),
            core::task::Poll::Ready(None) => return Ok(true),
            core::task::Poll::Ready(Some(text)) => text,
        };
        let had_runs = self.text_runs.contains_key(&id);
        self.clear_text_runs(id);
        self.apply_text_leaf(id, changed, had_runs)?;
        Ok(true)
    }

    fn set_kind(&mut self, id: SlotId, kind: LayoutKind) -> Result<(), CoreFault> {
        unmounted!(self, "set_kind");
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(());
        };
        if meta.kind == kind {
            return Ok(());
        }
        if meta.is_caption {
            self.save_meta(id);
            self.nodes.find_mut(&slot_key(id)).unwrap().kind = kind;
            return Ok(());
        }
        let key = meta.key.ok_or(CoreFault::StaleSlot)?;
        let old_kind = meta.kind;
        let markdown = meta.markdown;
        let style = meta.style.clone();
        let text = meta.text.clone();
        self.save_meta(id);
        self.nodes.find_mut(&slot_key(id)).unwrap().kind = kind;
        if old_kind.is_top_layer() || kind.is_top_layer() {
            self.reparent_modal(id, key, old_kind, kind)?;
        }
        let (_, box_style) = self.styled_for(id, kind, &style)?;
        self.update_button_registration(key, kind, &box_style);
        self.job.txn_set_shared_style(key, box_style);
        self.clear_inline_on_kind(id, key, kind, &style);
        let first_line = if self.uses_measured_leaf(kind, &style) {
            let (leaf, cell) = self.make_leaf(id, kind, &style, &text, markdown);
            self.job.txn_set_leaf(key, Some(leaf));
            Some(cell)
        } else {
            self.job.txn_set_leaf(key, None);
            self.sync_slot_inline_text(id)?;
            None
        };
        let meta = self.nodes.find_mut(&slot_key(id)).unwrap();
        meta.first_line = first_line;
        meta.leaf_stale = false;
        self.releafed.push(id);
        self.table_on_kind(id, old_kind, kind);
        Ok(())
    }

    fn set_markdown(&mut self, id: SlotId, enabled: bool) -> Result<bool, CoreFault> {
        unmounted!(self, "set_markdown");
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(false);
        };
        if meta.markdown == enabled
            || !matches!(meta.kind, LayoutKind::Text | LayoutKind::AbsentText)
        {
            return Ok(false);
        }
        let key = meta
            .key
            .filter(|_| self.uses_measured_leaf(meta.kind, &meta.style));
        self.save_meta(id);
        self.nodes.find_mut(&slot_key(id)).unwrap().markdown = enabled;
        if let Some(key) = key {
            self.refresh_leaf(id, key);
        }
        Ok(key.is_some())
    }

    fn set_text_runs(
        &mut self,
        id: SlotId,
        runs: Option<alloc::boxed::Box<[OwnedTextRun]>>,
    ) -> Result<(), CoreFault> {
        unmounted!(self, "set_text_runs");
        self.set_slot_text_runs(id, runs)
    }

    fn set_intrinsic_size(
        &mut self,
        id: SlotId,
        size: Option<(f32, f32)>,
    ) -> Result<(), CoreFault> {
        unmounted!(self, "set_intrinsic_size");
        self.set_image_intrinsic(id, size)
    }

    fn set_text_reservation(
        &mut self,
        id: SlotId,
        reservation: Option<&str>,
    ) -> Result<(), CoreFault> {
        unmounted!(self, "set_text_reservation");
        self.set_leaf_reservation(id, reservation)
    }

    fn set_table_span(
        &mut self,
        id: SlotId,
        row: bool,
        span: Option<u32>,
    ) -> Result<(), CoreFault> {
        unmounted!(self, "set_table_span");
        self.table_set_span(id, row, span);
        Ok(())
    }

    fn set_insets(&mut self, values: [i32; 4]) -> Result<(), CoreFault> {
        unmounted!(self, "set_insets");
        self.update_safe_area(values)
    }

    fn set_root_font(&mut self, body: exact_core::style_ir::BodyFont) -> Result<bool, CoreFault> {
        unmounted!(self, "set_root_font");
        self.update_root_font(body)
    }
    fn set_env(&mut self, env: &exact_core::layout_seam::LayoutEnv) -> Result<(), CoreFault> {
        unmounted!(self, "set_env");
        self.update_env(env)
    }

    fn scroll_padding(&self, id: SlotId) -> ([i32; 4], [Option<i32>; 4]) {
        self.settled_padding(id).unwrap_or_default()
    }

    fn set_owner(
        &mut self,
        id: SlotId,
        owner: Option<exact_core::layout_seam::OwnerBlock>,
        container: Option<(i32, Option<i32>)>,
    ) {
        let state = Rc::make_mut(self.observations.get_or_insert_with(Default::default));
        if let Some(size) = container {
            state.containers.insert(id, size);
        } else {
            state.containers.remove(&id);
        }
        if let Some(report) = owner {
            state.owners.insert(id, report);
        } else {
            state.owners.remove(&id);
        }
    }

    fn set_covered(&mut self, id: SlotId, covered: bool) -> Result<(), CoreFault> {
        unmounted!(self, "set_covered");
        self.apply_covered(id, covered)
    }

    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    fn remeasure_text(&mut self) {
        self.refresh_text_leaves();
    }

    fn set_native_button_sizing(&mut self, enabled: bool) {
        self.native_button_sizing = enabled;
    }

    fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        unmounted!(self, "constrain_root");
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(());
        };
        if meta.parent.is_some() {
            // A promoted top-layer child already had its own solver viewport.
            self.save_meta(id);
            self.nodes.find_mut(&slot_key(id)).unwrap().parent = None;
        } else if meta.root_space() == Some(space) {
            return Ok(());
        }
        self.set_viewport_space(space);
        self.resize_root(id, space)?;
        for i in 0..self.roots.len() {
            let slot = self.roots[i];
            if slot != id && self.document(slot).is_some_and(|(root, _)| root == id) {
                self.resize_root(slot, space)?;
            }
        }
        self.restyle_math_nodes()?;
        Ok(())
    }

    fn flush<'a>(
        &'a mut self,
        text: &'a TextSource,
        emit: &'a mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> LayoutFlush<'a> {
        Box::pin(async move {
            let slices = LayoutCheckpoints::default();
            let mut work = core::pin::pin!(self.flush_at(text, emit, &slices));
            core::future::poll_fn(|cx| {
                let poll = slices.poll(work.as_mut(), &mut Budget::new(1));
                if poll.is_pending() {
                    cx.waker().wake_by_ref();
                }
                poll
            })
            .await
        })
    }

    fn flush_sync(
        &mut self,
        text: &TextSource,
        emit: &mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> Result<DriverStats, CoreFault> {
        let slices = LayoutCheckpoints::default();
        let mut work = core::pin::pin!(self.flush_at(text, emit, &slices));
        slices.run_to_completion(work.as_mut(), &mut Budget::new(u32::MAX))
    }

    fn glyph_lines(&self, id: SlotId) -> Option<String> {
        self.encode_slot_glyph_lines(id, 0)
    }

    fn glyph_lines_styled(&self, id: SlotId, default_decorations: u8) -> Option<String> {
        self.encode_slot_glyph_lines(id, default_decorations)
    }

    fn set_env_revision(&mut self, rev: u64) {
        self.set_inline_env_revision(rev);
    }

    fn tight_text_width(&mut self, id: SlotId, max_width: i32, precision: i32) -> Option<i32> {
        self.compute_tight_text_width(id, max_width, precision)
    }
}

mod flush;
mod observations;

impl Drop for CoreLayoutDriver {
    fn drop(&mut self) {
        drop(self.detach());
    }
}

pub use modal::{
    driver_grid_rows_buttons_without_inline, driver_grid_rows_without_inline,
    driver_rows_buttons_without_inline, driver_rows_without_inline,
};

pub mod terminal;
