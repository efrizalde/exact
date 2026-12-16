//! `WidgetRegion` runtime mounting decoded `X3WD` frames into a host `CoreSession` via
//! `SubArenaTable::run_turn`, write-ahead poison-pill quarantine, real `CoreSession` node
//! projection (`SemanticTag`/`Label`/`Value`/`Placeholder`/`Role`), diff-proportional
//! stage-then-commit updates, and atomic rollback (`LLP 1210.000` D2–D3, `LLP 1222.000` D2–D4).

use crate::chart::{lower_chart, ChartMark, ChartVectorLowering};
use crate::scene_project::{build_widget_nodes, commit_projected_scene, ProjectedScene};
use exact_core::sub_arena::{
    PoisonLedger, PoisonState, SubArenaId, SubArenaProfile, SubArenaQuota, SubArenaTable,
    MAX_POISON_ENTRIES,
};
use exact_core::{CoreFault, CoreSession, SlotId};
use exact_engine_wire::DecodeBudget;
use exact_sdui_wire::{
    decode_x3wd, encode_widget_event_json, Frame, NodeAction, NodeAttr, NumFmt, ScalarValue,
    StylePresetTable, WidgetCellGraph, WireError, WireNode, MAX_STRING_BYTES,
};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetRenderState {
    Streaming,
    Mounted { skeleton_id: u64, slots: usize },
    FallbackQuarantined { reason: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WidgetStepOutcome {
    pub rendered_texts: Vec<String>,
    pub projected: ProjectedScene,
    pub emitted_event: Option<(String, String)>,
}

/// File-backed, session-scoped write-ahead quarantine ledger (`LLP 1210.000` D2.3, `P12`).
///
/// Format: `[b"X3QP"][version: u8 = 1][count: u32 LE][entries...]`, where each 18-byte entry is
/// `[message_id: u64 LE][widget_hash: u64 LE][unblessed_attempts: u8][quarantined: u8]`.
/// Writes go to a sibling temporary file, fsync, atomic rename, and parent-directory fsync so
/// an unblessed attempt mark survives a fatal process crash before decode/mount.
pub struct FilePoisonLedger {
    path: PathBuf,
    write_seq: u64,
}

const POISON_LEDGER_MAGIC: [u8; 4] = *b"X3QP";
const POISON_LEDGER_VERSION: u8 = 1;
const POISON_LEDGER_HEADER: usize = 9;
const POISON_LEDGER_ENTRY: usize = 18;
const POISON_LEDGER_MAX_BYTES: usize =
    POISON_LEDGER_HEADER + MAX_POISON_ENTRIES * POISON_LEDGER_ENTRY;

impl FilePoisonLedger {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            write_seq: 0,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PoisonLedger for FilePoisonLedger {
    fn load(&self) -> Vec<((u64, u64), PoisonState)> {
        let Ok(bytes) = fs::read(&self.path) else {
            return Vec::new();
        };
        if bytes.len() < POISON_LEDGER_HEADER
            || bytes.len() > POISON_LEDGER_MAX_BYTES
            || bytes[..4] != POISON_LEDGER_MAGIC
            || bytes[4] != POISON_LEDGER_VERSION
        {
            return Vec::new();
        }
        let count = u32::from_le_bytes(bytes[5..9].try_into().unwrap()) as usize;
        if count > MAX_POISON_ENTRIES
            || bytes.len() != POISON_LEDGER_HEADER + count * POISON_LEDGER_ENTRY
        {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count);
        for chunk in bytes[POISON_LEDGER_HEADER..].chunks_exact(POISON_LEDGER_ENTRY) {
            let message_id = u64::from_le_bytes(chunk[0..8].try_into().unwrap());
            let widget_hash = u64::from_le_bytes(chunk[8..16].try_into().unwrap());
            let unblessed_attempts = chunk[16];
            let quarantined = chunk[17] != 0;
            out.push((
                (message_id, widget_hash),
                PoisonState {
                    unblessed_attempts,
                    quarantined,
                },
            ));
        }
        out
    }

    fn save(&mut self, entries: &[((u64, u64), PoisonState)]) -> Result<(), CoreFault> {
        let count = entries.len().min(MAX_POISON_ENTRIES);
        let mut buf = Vec::with_capacity(POISON_LEDGER_HEADER + count * POISON_LEDGER_ENTRY);
        buf.extend_from_slice(&POISON_LEDGER_MAGIC);
        buf.push(POISON_LEDGER_VERSION);
        buf.extend_from_slice(&(count as u32).to_le_bytes());
        for &((message_id, widget_hash), st) in entries.iter().take(count) {
            buf.extend_from_slice(&message_id.to_le_bytes());
            buf.extend_from_slice(&widget_hash.to_le_bytes());
            buf.push(st.unblessed_attempts);
            buf.push(u8::from(st.quarantined));
        }
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|_| CoreFault::AllocationRefused)?;
        self.write_seq = self.write_seq.wrapping_add(1);
        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("widget_quarantine");
        let tmp_path = parent.join(format!(
            ".{file_name}.tmp-{}-{:p}-{}",
            std::process::id(),
            self as *const Self,
            self.write_seq
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|_| CoreFault::AllocationRefused)?;
        if file.write_all(&buf).is_err() || file.sync_all().is_err() {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreFault::AllocationRefused);
        }
        drop(file);
        if fs::rename(&tmp_path, &self.path).is_err() {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreFault::AllocationRefused);
        }
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}

/// Host container anchoring multiple isolated `WidgetRegion`s and `RemoteRegion`s inside
/// one `CoreSession`, issuing host-wide monotonic nonzero projection revisions (`LLP 1222.000` D3).
pub struct WidgetHost {
    pub session: CoreSession,
    pub arenas: SubArenaTable,
    pub(crate) next_revision: u32,
}

pub(crate) fn bump_revision(counter: &mut u32) -> u32 {
    *counter = counter.wrapping_add(1);
    if *counter == 0 {
        *counter = 1;
    }
    *counter
}

impl WidgetHost {
    pub fn new(session_id: u64) -> Self {
        Self {
            session: CoreSession::new(session_id),
            arenas: SubArenaTable::default(),
            next_revision: 0,
        }
    }

    /// Construct a `WidgetHost` backed by a durable session-scoped [`PoisonLedger`]
    /// (`LLP 1210.000` D2.3, `P12`).
    pub fn with_poison_ledger(session_id: u64, ledger: Box<dyn PoisonLedger>) -> Self {
        Self {
            session: CoreSession::new(session_id),
            arenas: SubArenaTable::with_poison_ledger(ledger),
            next_revision: 0,
        }
    }

    /// Construct a `WidgetHost` whose write-ahead widget quarantine marks persist to `path`
    /// across process restarts (`LLP 1210.000` D2.3, `P12`).
    pub fn with_quarantine_path(session_id: u64, path: impl Into<PathBuf>) -> Self {
        Self::with_poison_ledger(session_id, Box::new(FilePoisonLedger::new(path)))
    }

    /// Apply a finite screen stream using the same revision sequence as the widgets.
    pub fn feed_screen(
        &mut self,
        screen: &mut crate::RemoteRegion,
        stream_id: u64,
        bytes: &[u8],
    ) -> Result<Vec<String>, WireError> {
        let counter = &mut self.next_revision;
        screen.feed_stream_bytes_with_rev(
            &mut self.session,
            &mut self.arenas,
            stream_id,
            bytes,
            || bump_revision(counter),
        )
    }

    /// Issue the next strictly monotonic nonzero projection revision (`1..=u32::MAX`, skipping `0`).
    pub fn next_revision(&mut self) -> u32 {
        bump_revision(&mut self.next_revision)
    }

    /// Take and acknowledge any pending `CoreSession` revision, releasing ack-quarantined slots
    /// and pruning settled journal outcomes only when `session.acknowledge(epoch)` succeeds
    /// (`LLP 1222.000` D1, D4).
    pub fn acknowledge_committed_revision(&mut self) -> Option<u64> {
        let rev = self.session.take_revision()?;
        if self.session.acknowledge(rev.epoch).is_ok() {
            self.arenas.advance_ack(rev.epoch);
            self.session.forget_settled_outcomes();
            Some(rev.epoch)
        } else {
            None
        }
    }

    pub fn acknowledge_and_bless(&mut self, message_id: u64, widget_hash: u64) -> Option<u64> {
        match self.session.take_revision() {
            Some(rev) => {
                if self.session.acknowledge(rev.epoch).is_ok() {
                    self.arenas.advance_ack(rev.epoch);
                    self.arenas.bless_widget(message_id, widget_hash);
                    self.session.forget_settled_outcomes();
                    Some(rev.epoch)
                } else {
                    None
                }
            }
            None => {
                // An identical healthy remount commits a quiet turn with no scene diff;
                // bless the widget so repeated healthy remounts never trip quarantine,
                // and prune settled journal outcomes so long sessions stay bounded.
                self.arenas.bless_widget(message_id, widget_hash);
                self.session.forget_settled_outcomes();
                None
            }
        }
    }
}

/// One isolated `Sandboxed` widget instance mounted inside a chat-list row sub-arena.
pub struct WidgetRegion {
    pub arena_id: SubArenaId,
    pub message_id: u64,
    pub widget_hash: u64,
    pub fallback_summary: String,
    pub state: WidgetRenderState,
    pub skeleton_id: u64,
    pub revision: u32,
    pub graph: Option<WidgetCellGraph>,
    pub nodes: Vec<WireNode>,
    pub style_presets: StylePresetTable,
    pub mounted_slots: BTreeMap<u16, SlotId>,
    pub projected: ProjectedScene,
    pub quota: SubArenaQuota,
}

impl WidgetRegion {
    pub fn new(
        arena_id: SubArenaId,
        message_id: u64,
        widget_hash: u64,
        fallback_summary: impl Into<String>,
    ) -> Self {
        Self {
            arena_id,
            message_id,
            widget_hash,
            fallback_summary: fallback_summary.into(),
            state: WidgetRenderState::Streaming,
            skeleton_id: 0,
            revision: 0,
            graph: None,
            nodes: Vec::new(),
            style_presets: StylePresetTable::new(),
            mounted_slots: BTreeMap::new(),
            projected: ProjectedScene {
                arena_id,
                profile: "sandboxed",
                skeleton_id: 0,
                revision: 0,
                nodes: Vec::new(),
            },
            quota: SubArenaQuota::SANDBOXED_DEFAULT,
        }
    }

    /// Decode and mount a sealed `X3WD` skeleton frame inside one atomic `CoreSession::turn()`.
    /// Validates arena profile before touching poison counters; any decode, quota, or
    /// poison-pill fault rolls back cleanly to the static fallback summary card.
    pub fn mount_skeleton_frame(
        &mut self,
        host: &mut WidgetHost,
        frame_bytes: &[u8],
        quota: SubArenaQuota,
    ) -> Result<WidgetStepOutcome, WireError> {
        if host
            .arenas
            .profile(self.arena_id)
            .is_some_and(|p| p != SubArenaProfile::Sandboxed)
        {
            return Err(WireError::ProfileMismatch);
        }
        if host
            .arenas
            .is_quarantined(self.message_id, self.widget_hash)
        {
            return self.enter_fallback(host, "poison-pill quarantined");
        }
        if host
            .arenas
            .begin_widget_attempt(self.message_id, self.widget_hash)
            .is_err()
        {
            return self.enter_fallback(host, "poison-pill quarantined");
        }
        let mut budget = DecodeBudget::sandboxed_widget().track();
        let frame = match decode_x3wd(frame_bytes, &mut budget) {
            Ok(f) => f,
            Err(e) => {
                host.arenas
                    .quarantine_widget(self.message_id, self.widget_hash);
                let _ = self.enter_fallback(host, &format!("decode refused: {e:?}"));
                return Err(e);
            }
        };
        let Frame::Skeleton {
            skeleton_id,
            cells,
            tables,
            calcs,
            series,
            nodes,
            style_ir,
            ..
        } = frame
        else {
            return Err(WireError::InvalidTag);
        };
        let style_presets = StylePresetTable::decode(&style_ir)?;
        let graph = match WidgetCellGraph::build(cells, tables, calcs, series) {
            Ok(g) => g,
            Err(e) => {
                host.arenas
                    .quarantine_widget(self.message_id, self.widget_hash);
                let _ = self.enter_fallback(host, &format!("graph refused: {e:?}"));
                return Err(e);
            }
        };
        let projected_nodes = build_widget_nodes(&nodes, &graph, &style_presets)?;
        let next_rev = host.next_revision();
        let prev_scene = (!self.mounted_slots.is_empty()).then_some(&self.projected);
        match commit_projected_scene(
            &mut host.session,
            &mut host.arenas,
            self.arena_id,
            SubArenaProfile::Sandboxed,
            quota,
            skeleton_id,
            next_rev,
            &self.mounted_slots,
            prev_scene,
            projected_nodes,
        ) {
            Ok((slots, projected)) => {
                let texts = projected.visible_texts();
                self.state = WidgetRenderState::Mounted {
                    skeleton_id,
                    slots: slots.len(),
                };
                self.skeleton_id = skeleton_id;
                self.revision = next_rev;
                self.graph = Some(graph);
                self.nodes = nodes;
                self.style_presets = style_presets;
                self.mounted_slots = slots;
                self.quota = quota;
                self.projected = projected.clone();
                Ok(WidgetStepOutcome {
                    rendered_texts: texts,
                    projected,
                    emitted_event: None,
                })
            }
            Err(_) => {
                host.arenas
                    .quarantine_widget(self.message_id, self.widget_hash);
                let _ = self.enter_fallback(host, "sub-arena quota exceeded");
                Err(WireError::BudgetExceeded)
            }
        }
    }

    /// Remount an updated `X3WD` skeleton onto an existing live `WidgetRegion`, reusing its
    /// `mounted_slots` and migrating matching `(name, kind)` live cells ONLY when `message_id`
    /// matches (`LLP 1222.000` D4). If decode, graph build, migration, or commit fails, the prior
    /// active region, slots, graph, and projection remain untouched.
    pub fn remount_preserving(
        &mut self,
        host: &mut WidgetHost,
        message_id: u64,
        widget_hash: u64,
        frame_bytes: &[u8],
        fallback: &str,
        quota: SubArenaQuota,
    ) -> Result<Result<WidgetStepOutcome, &'static str>, WireError> {
        if host
            .arenas
            .profile(self.arena_id)
            .is_some_and(|p| p != SubArenaProfile::Sandboxed)
        {
            return Err(WireError::ProfileMismatch);
        }
        if host.arenas.is_quarantined(message_id, widget_hash) {
            return Ok(Err("poison-pill quarantined"));
        }
        if host
            .arenas
            .begin_widget_attempt(message_id, widget_hash)
            .is_err()
        {
            return Ok(Err("poison-pill quarantined"));
        }
        let mut budget = DecodeBudget::sandboxed_widget().track();
        let frame = match decode_x3wd(frame_bytes, &mut budget) {
            Ok(f) => f,
            Err(e) => {
                host.arenas.quarantine_widget(message_id, widget_hash);
                return Err(e);
            }
        };
        let Frame::Skeleton {
            skeleton_id,
            cells,
            tables,
            calcs,
            series,
            nodes,
            style_ir,
            ..
        } = frame
        else {
            return Err(WireError::InvalidTag);
        };
        let style_presets = StylePresetTable::decode(&style_ir)?;
        let mut graph = match WidgetCellGraph::build(cells, tables, calcs, series) {
            Ok(g) => g,
            Err(e) => {
                host.arenas.quarantine_widget(message_id, widget_hash);
                return Err(e);
            }
        };
        // Scope live-cell migration strictly to the same logical widget (`message_id`).
        if self.message_id == message_id {
            if let Some(prev_graph) = &self.graph {
                let saved = prev_graph.snapshot();
                if let Err(e) = graph.migrate_from(&saved) {
                    host.arenas.quarantine_widget(message_id, widget_hash);
                    return Err(e);
                }
            }
        }
        let projected_nodes = build_widget_nodes(&nodes, &graph, &style_presets)?;
        let next_rev = host.next_revision();
        let prev_scene = (!self.mounted_slots.is_empty()).then_some(&self.projected);
        match commit_projected_scene(
            &mut host.session,
            &mut host.arenas,
            self.arena_id,
            SubArenaProfile::Sandboxed,
            quota,
            skeleton_id,
            next_rev,
            &self.mounted_slots,
            prev_scene,
            projected_nodes,
        ) {
            Ok((slots, projected)) => {
                let texts = projected.visible_texts();
                self.message_id = message_id;
                self.widget_hash = widget_hash;
                self.fallback_summary = fallback.to_owned();
                self.state = WidgetRenderState::Mounted {
                    skeleton_id,
                    slots: slots.len(),
                };
                self.skeleton_id = skeleton_id;
                self.revision = next_rev;
                self.graph = Some(graph);
                self.nodes = nodes;
                self.style_presets = style_presets;
                self.mounted_slots = slots;
                self.quota = quota;
                self.projected = projected.clone();
                Ok(Ok(WidgetStepOutcome {
                    rendered_texts: texts,
                    projected,
                    emitted_event: None,
                }))
            }
            Err(e) => {
                host.arenas.quarantine_widget(message_id, widget_hash);
                Err(e)
            }
        }
    }

    /// Update a scalar control cell (e.g. slider drag, switch toggle, text input) and re-project
    /// into `CoreSession`. No-op writes emit zero revision and zero `CoreSession` turn (`P1`);
    /// refused commits restore mutable graph state atomically (`P13`).
    pub fn set_cell(
        &mut self,
        host: &mut WidgetHost,
        cell_idx: u16,
        value: ScalarValue,
    ) -> Result<WidgetStepOutcome, WireError> {
        if let ScalarValue::Str(s) = &value {
            if s.len() > MAX_STRING_BYTES {
                return Err(WireError::BudgetExceeded);
            }
        }
        let graph = self.graph.as_mut().ok_or(WireError::InvalidTag)?;
        let prev_graph_state = graph.snapshot_mutable_state();
        let changed = graph.set_cell(cell_idx, value)?;
        if !changed {
            return Ok(WidgetStepOutcome {
                rendered_texts: self.projected.visible_texts(),
                projected: self.projected.clone(),
                emitted_event: None,
            });
        }
        let projected_nodes = match build_widget_nodes(&self.nodes, graph, &self.style_presets) {
            Ok(n) => n,
            Err(e) => {
                graph.restore_mutable_state(prev_graph_state);
                return Err(e);
            }
        };
        let next_rev = host.next_revision();
        let (slots, projected) = match commit_projected_scene(
            &mut host.session,
            &mut host.arenas,
            self.arena_id,
            SubArenaProfile::Sandboxed,
            self.quota,
            self.skeleton_id,
            next_rev,
            &self.mounted_slots,
            Some(&self.projected),
            projected_nodes,
        ) {
            Ok(ok) => ok,
            Err(e) => {
                graph.restore_mutable_state(prev_graph_state);
                return Err(e);
            }
        };
        self.revision = next_rev;
        self.mounted_slots = slots;
        self.projected = projected.clone();
        Ok(WidgetStepOutcome {
            rendered_texts: projected.visible_texts(),
            projected,
            emitted_event: None,
        })
    }

    /// Update a boolean control cell (native `switch`).
    pub fn set_bool_cell(
        &mut self,
        host: &mut WidgetHost,
        cell_idx: u16,
        value: bool,
    ) -> Result<WidgetStepOutcome, WireError> {
        self.set_cell(host, cell_idx, ScalarValue::Bool(value))
    }

    /// Update a bounded (`<= 1,024 B` UTF-8) string control cell (native `input`).
    pub fn set_string_cell(
        &mut self,
        host: &mut WidgetHost,
        cell_idx: u16,
        value: &str,
    ) -> Result<WidgetStepOutcome, WireError> {
        if value.len() > MAX_STRING_BYTES {
            return Err(WireError::BudgetExceeded);
        }
        self.set_cell(host, cell_idx, ScalarValue::Str(value.to_owned()))
    }

    /// Press a button node with pre-assignment user-activation check; runs simultaneous pure cell
    /// assignments, encodes canonical `<= 4 KiB` UTF-8 `WidgetEvent`, and commits atomically (`P13`).
    pub fn press_node(
        &mut self,
        host: &mut WidgetHost,
        node_idx: usize,
        user_gesture: bool,
    ) -> Result<WidgetStepOutcome, WireError> {
        let action = self
            .nodes
            .get(node_idx)
            .ok_or(WireError::InvalidTag)?
            .action
            .clone();
        if let NodeAction::Local { emit: Some(_), .. } = &action {
            if !user_gesture {
                return Err(WireError::ProfileMismatch);
            }
        }
        let graph = self.graph.as_mut().ok_or(WireError::InvalidTag)?;
        let prev_graph_state = graph.snapshot_mutable_state();
        let mut emitted = None;
        if let NodeAction::Local { assignments, emit } = action {
            if !assignments.is_empty() {
                if let Err(e) = graph.apply_assignments(&assignments) {
                    graph.restore_mutable_state(prev_graph_state);
                    return Err(e);
                }
            }
            if let Some((action_name, fields)) = emit {
                let mut evaluated: Vec<(String, ScalarValue)> = Vec::with_capacity(fields.len());
                for (k, expr) in fields {
                    match graph.eval(&expr) {
                        Ok(v) => evaluated.push((k, v)),
                        Err(e) => {
                            graph.restore_mutable_state(prev_graph_state);
                            return Err(e);
                        }
                    }
                }
                let refs: Vec<(&str, &ScalarValue)> =
                    evaluated.iter().map(|(k, v)| (k.as_str(), v)).collect();
                let payload = match encode_widget_event_json(&refs) {
                    Ok(p) => p,
                    Err(e) => {
                        graph.restore_mutable_state(prev_graph_state);
                        return Err(e);
                    }
                };
                emitted = Some((action_name, payload));
            }
        }
        // Event-only or no-op button presses emit zero revision and zero CoreSession turn (`P1`).
        if graph.cell_values() == prev_graph_state.cell_values() {
            return Ok(WidgetStepOutcome {
                rendered_texts: self.projected.visible_texts(),
                projected: self.projected.clone(),
                emitted_event: emitted,
            });
        }
        let projected_nodes = match build_widget_nodes(&self.nodes, graph, &self.style_presets) {
            Ok(n) => n,
            Err(e) => {
                graph.restore_mutable_state(prev_graph_state);
                return Err(e);
            }
        };
        let next_rev = host.next_revision();
        let (slots, projected) = match commit_projected_scene(
            &mut host.session,
            &mut host.arenas,
            self.arena_id,
            SubArenaProfile::Sandboxed,
            self.quota,
            self.skeleton_id,
            next_rev,
            &self.mounted_slots,
            Some(&self.projected),
            projected_nodes,
        ) {
            Ok(ok) => ok,
            Err(e) => {
                graph.restore_mutable_state(prev_graph_state);
                return Err(e);
            }
        };
        self.revision = next_rev;
        self.mounted_slots = slots;
        self.projected = projected.clone();
        Ok(WidgetStepOutcome {
            rendered_texts: projected.visible_texts(),
            projected,
            emitted_event: emitted,
        })
    }

    /// Lower every visible `<chart>` node in this widget into validated binary `VectorScene`
    /// records, sorted scrub hit-target tables, and native axis text labels (`LLP 1210.000` S3a).
    /// Cascades parent visibility identically to `build_widget_nodes` (`LLP 1222.000` D2).
    pub fn lower_charts(
        &self,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Result<Vec<ChartVectorLowering>, WireError> {
        let graph = self.graph.as_ref().ok_or(WireError::InvalidTag)?;
        let mut out = Vec::new();
        let mut visible_flags = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let parent_visible = if node.parent == u16::MAX {
                true
            } else {
                visible_flags
                    .get(usize::from(node.parent))
                    .copied()
                    .unwrap_or(false)
            };
            let mut own_visible = true;
            let mut spec = None;
            let mut fmt = NumFmt::Plain;
            if parent_visible {
                for attr in &node.attrs {
                    match attr {
                        NodeAttr::Visibility(expr) => own_visible = graph.eval(expr)?.as_bool(),
                        NodeAttr::ChartSpec { mark, series_idx } => {
                            spec = Some((*mark, *series_idx))
                        }
                        NodeAttr::FormatHint(f) => fmt = *f,
                        _ => {}
                    }
                }
            }
            let visible = parent_visible && own_visible;
            visible_flags.push(visible);
            if !visible {
                continue;
            }
            if let Some((mark_u8, series_idx)) = spec {
                let mark = ChartMark::from_u8(mark_u8).ok_or(WireError::InvalidTag)?;
                let pts = graph
                    .series_points(series_idx)
                    .ok_or(WireError::InvalidTag)?;
                let name = graph.series_name(series_idx).unwrap_or("series");
                let lowered = lower_chart(mark, series_idx, name, pts, fmt, viewport_w, viewport_h)
                    .map_err(|_| WireError::BudgetExceeded)?;
                out.push(lowered);
            }
        }
        Ok(out)
    }

    /// Evict offscreen widget slots and free `WidgetCellGraph` wholesale while keeping
    /// the tiny scalar snapshot (~100 B) for scroll-back restoration.
    pub fn evict_saving_snapshot(&mut self, host: &mut WidgetHost) -> Vec<(String, ScalarValue)> {
        let snap = self
            .graph
            .as_ref()
            .map(|g| g.snapshot())
            .unwrap_or_default();
        let _ =
            host.arenas
                .evict_checked(&mut host.session, self.arena_id, SubArenaProfile::Sandboxed);
        self.mounted_slots.clear();
        self.projected.nodes.clear();
        self.graph = None;
        snap
    }

    fn enter_fallback(
        &mut self,
        host: &mut WidgetHost,
        reason: &str,
    ) -> Result<WidgetStepOutcome, WireError> {
        self.state = WidgetRenderState::FallbackQuarantined {
            reason: reason.to_owned(),
        };
        let _ =
            host.arenas
                .evict_checked(&mut host.session, self.arena_id, SubArenaProfile::Sandboxed);
        self.mounted_slots.clear();
        self.projected.nodes.clear();
        self.graph = None;
        Ok(WidgetStepOutcome {
            rendered_texts: vec![self.fallback_summary.clone()],
            projected: ProjectedScene {
                arena_id: self.arena_id,
                profile: "sandboxed",
                skeleton_id: self.skeleton_id,
                revision: self.revision,
                nodes: Vec::new(),
            },
            emitted_event: None,
        })
    }
}
