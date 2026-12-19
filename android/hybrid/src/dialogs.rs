//! Native `<dialog>` / `role="alertdialog"` presentation and closed-state tracking for
//! `android/hybrid` (`P1`, `P9`, `P12`).
//!
//! Compiled only under `#[cfg(all(exact_native, exact_dialogs))]`, matching `apple/swift/Dialogs.swift`:
//! - Commanded `<dialog>` nodes (`commanded == 1`) carry `FLAG_DIALOG_ROOT` so the main page
//!   canvas never paints them inline at `(0, 0)`, hits them, or exposes them while closed.
//! - Declarative `commandfor="..." command="show-modal" | "close" | "request-close"` invokers,
//!   native alert actions (`kind == 0 || kind == 2`, `DialogPart::part == 4`), and imperative
//!   `showModal(id)` / `close(id)` commands (`exact_engine_api::DialogCommands`) open and close
//!   dialogs modally.
//! - Ordinary buttons and invokers inside custom `<dialog>` sheets (`kind == 1`) preserve their
//!   normal press / invoker semantics instead of auto-closing the owning sheet.
//! - Open dialogs render in `ExactDialogHost` (native Android `AlertDialog` for alerts/action
//!   sheets and a dedicated modal sheet `Dialog` with its own `ExactCanvasView` and
//!   `ExactFieldHost` for custom `<dialog>` sheets).

use exact_engine_api::{DialogAction, DialogCommand};
use exact_scene::{
    Dialog, DialogPart, Invocation, Kind, NativeEvent, Revision, Snapshot, Table, Text,
};
use std::collections::BTreeSet;

/// 4-byte magic (`"EXDG"`, little-endian) identifying the trailing dialog table in a delta frame.
pub const DIALOG_TAIL_MAGIC: u32 = 0x4558_4447;

/// Pending declarative `commandfor` / `command` transition queued by `try_press_dialog` when the
/// activating press produced a new engine revision that must advance `Session.snapshot` before
/// opening/toggling the target dialog (so handlers that unmount, make inert, or imperatively close
/// the target take precedence over the stale pre-turn snapshot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingInvokerTransition {
    pub(crate) target: u32,
    pub(crate) command: u32,
}

/// Per-session dialog presentation state owned by [`crate::Session`] (`P12`).
#[derive(Default)]
pub struct DialogHostState {
    pub(crate) dialog_commands_enabled: bool,
    /// Ordered open dialog stack (bottom -> top): `(node, generation)`.
    pub(crate) open: Vec<(u32, u32)>,
    /// Live commanded dialog root IDs currently marked `FLAG_DIALOG_ROOT` on the wire (`P1`).
    pub(crate) hidden_roots: BTreeSet<u32>,
    /// Cache only nonempty `EXDG` tables so removing the last dialog sends one clear.
    pub(crate) last_tail: Option<DialogTail>,
    /// Whether local dialog state changed and requires emitting a lightweight tail-only delta.
    pub(crate) pending_tail_sync: bool,
    /// Declarative invoker commands waiting for the press turn's revision to advance `snapshot`.
    pub(crate) deferred_invokers: Vec<PendingInvokerTransition>,
    /// Dialogs whose imperative `close()` arrived on the same press turn as a deferred invoker,
    /// suppressing a stale declarative `show-modal` for that target in the same turn.
    pub(crate) closed_in_pending_turn: BTreeSet<u32>,
    /// Monotonic request counter for `NativeEvent::RequestClose` (`cancel` event negotiation).
    pub(crate) next_request: u64,
    /// Last monotonic host timestamp passed into any session method (`now_ms`), reused when
    /// imperative `close()` triggers `NativeEvent::Close` during delta acknowledgement.
    pub(crate) last_now_ms: u64,
    /// Dirty flag set when a revision touched any dialog, dialog part, or text/node inside a
    /// mounted alert subtree, so unrelated edits skip rebuilding `DialogTail` (`P1`).
    pub(crate) projection_dirty: bool,
}

/// Decoded dialog action row carried inside an `EXDG` tail (for hostless tests and wire checks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogTailAction {
    pub node: u32,
    pub generation: u32,
    pub style: u8,
    pub enabled: bool,
    pub title: String,
    pub test_id: String,
}

/// Decoded dialog row carried inside an `EXDG` tail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogTailRow {
    pub node: u32,
    pub generation: u32,
    pub kind: u8,
    pub commanded: bool,
    pub closedby: u8,
    pub open: bool,
    pub grabber: u8,
    pub title: String,
    pub detents: String,
    pub message: String,
    pub actions: Vec<DialogTailAction>,
}

/// Decoded `EXDG` dialog tail payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogTail {
    pub dialogs: Vec<DialogTailRow>,
    pub open_stack: Vec<u32>,
}

impl DialogHostState {
    pub fn is_open(&self, node: u32) -> bool {
        self.open.iter().any(|&(id, _)| id == node)
    }

    /// True when any deferred declarative invoker is queued to open a dialog (`show-modal`,
    /// `show-popover`, or `toggle-popover` on a currently closed target).
    pub(crate) fn has_pending_open(&self) -> bool {
        self.deferred_invokers.iter().any(|item| {
            matches!(item.command, 1 | 4) || (item.command == 6 && !self.is_open(item.target))
        })
    }

    pub fn open_ids(&self) -> Vec<u32> {
        self.open.iter().map(|&(id, _)| id).collect()
    }

    /// True when `node` is inside a closed/non-top commanded `<dialog>`, or outside the topmost
    /// open modal `<dialog>` while any modal dialog is open.
    #[cfg(exact_hrefs)]
    pub(crate) fn blocks_background_node(&self, snapshot: &Snapshot, node: u32) -> bool {
        let top_open = self.open.last().map(|&(top, _)| top);
        let mut cur = node;
        for _ in 0..crate::MAX_SCENE_DEPTH {
            if self.hidden_roots.contains(&cur) {
                return top_open != Some(cur);
            }
            if top_open == Some(cur) {
                return false;
            }
            let Some(parent) = snapshot.parent(cur) else {
                break;
            };
            if parent == 0 {
                break;
            }
            cur = parent;
        }
        top_open.is_some()
    }

    pub fn clear_cache(&mut self) {
        self.hidden_roots.clear();
        self.last_tail = None;
        self.projection_dirty = true;
    }

    /// True when `id` is a commanded native `<dialog>` root (`commanded != 0`), matching
    /// `DialogHost.row(_:)` in `apple/swift/Dialogs.swift`. Uncommanded `role="alertdialog"`
    /// boxes stay inline in the page layout.
    pub fn is_commanded_dialog(snapshot: &Snapshot, id: u32) -> bool {
        snapshot
            .row::<Dialog>(id)
            .is_some_and(|(dlg, _)| dlg.commanded != 0)
    }

    /// Incrementally update `hidden_roots` from `rev` (or rebuild on `whole`) and return the
    /// nodes whose `FLAG_DIALOG_ROOT` bit flipped so only those nodes re-encode `MASK_GEOM` (`P1`).
    pub(crate) fn update_hidden_roots(
        &mut self,
        snapshot: &Snapshot,
        rev: Option<&Revision>,
        whole: bool,
    ) -> Vec<u32> {
        if whole || rev.is_none() {
            self.hidden_roots.clear();
            for id in snapshot.all_reading_order() {
                if Self::is_commanded_dialog(snapshot, id) {
                    self.hidden_roots.insert(id);
                }
            }
            self.projection_dirty = true;
            return Vec::new();
        }
        let rev = rev.unwrap();
        let mut flipped = Vec::new();
        if !rev.dialogs.is_empty() || !rev.dialogparts.is_empty() {
            self.projection_dirty = true;
        }
        for row in &rev.dialogs {
            let now = Self::is_commanded_dialog(snapshot, row.node);
            let had = self.hidden_roots.contains(&row.node);
            if now && !had {
                self.hidden_roots.insert(row.node);
                flipped.push(row.node);
            } else if !now && had {
                self.hidden_roots.remove(&row.node);
                flipped.push(row.node);
            }
        }
        for rem in &rev.removals {
            if rem.table == Table::Dialog as u32
                || rem.table == Table::DialogPart as u32
                || rem.table == Table::Node as u32
            {
                let id = rem.key as u32;
                if rem.table == Table::Dialog as u32 || rem.table == Table::DialogPart as u32 {
                    self.projection_dirty = true;
                }
                if self.hidden_roots.contains(&id) && !Self::is_commanded_dialog(snapshot, id) {
                    self.hidden_roots.remove(&id);
                    self.projection_dirty = true;
                    if rem.table != Table::Node as u32 {
                        flipped.push(id);
                    }
                }
            }
        }
        if !self.projection_dirty && !self.hidden_roots.is_empty() {
            // Check whether any mutated node/text/label lives inside a mounted commanded dialog
            // (e.g., an alert message text or action disabled/label toggle).
            let inside_dialog = |mut id: u32| -> bool {
                for _ in 0..crate::MAX_SCENE_DEPTH {
                    if self.hidden_roots.contains(&id) {
                        return true;
                    }
                    let Some(parent) = snapshot.parent(id) else {
                        break;
                    };
                    id = parent;
                }
                false
            };
            if rev.nodes.iter().any(|n| inside_dialog(n.node))
                || rev.texts.iter().any(|t| inside_dialog(t.node))
                || rev.labels.iter().any(|l| inside_dialog(l.node))
            {
                self.projection_dirty = true;
            }
        }
        flipped
    }

    /// Reconcile `open` stack against the current `snapshot`, removing dialogs that disappeared,
    /// changed generation, lost their commanded `Dialog` row, or became inert.
    /// Returns retired `(node, generation)` pairs from topmost down and whether `open` changed.
    pub fn reconcile(&mut self, snapshot: &Snapshot) -> (Vec<(u32, u32)>, bool) {
        let mut changed = false;
        let mut retired = Vec::new();
        self.open.retain(|&(id, gen)| {
            let live = snapshot.item(id).is_some_and(|i| i.node.generation == gen)
                && Self::is_commanded_dialog(snapshot, id)
                && !snapshot.inert(id);
            if !live {
                changed = true;
                retired.push((id, gen));
            }
            live
        });
        retired.reverse();
        if changed {
            self.projection_dirty = true;
        }
        (retired, changed)
    }

    pub fn open_dialog(&mut self, snapshot: &Snapshot, target: u32) -> bool {
        if !Self::is_commanded_dialog(snapshot, target) || snapshot.inert(target) {
            return false;
        }
        let Some(item) = snapshot.item(target) else {
            return false;
        };
        if let Some(pos) = self.open.iter().position(|&(id, _)| id == target) {
            if self.open[pos].1 == item.node.generation {
                return false;
            }
            self.open.remove(pos);
        }
        self.open.push((target, item.node.generation));
        self.projection_dirty = true;
        true
    }

    /// Close `target` (and any dialogs stacked above it, matching UIKit's modal chain semantics).
    /// Returns closed `(node, generation)` pairs from topmost down.
    pub fn close_dialog(&mut self, target: u32) -> Option<Vec<(u32, u32)>> {
        let pos = self.open.iter().position(|&(id, _)| id == target)?;
        let mut closed: Vec<(u32, u32)> = self.open.drain(pos..).collect();
        closed.reverse();
        self.projection_dirty = true;
        Some(closed)
    }
}

/// Classify how pressing `node` interacts with native dialogs and declarative invokers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogPressAction {
    /// Ordinary button (including ordinary interactive buttons inside a custom `<dialog>` sheet).
    Ordinary,
    /// Native alert/action-sheet action button (`DialogPart::part == 4` on `kind == 0 || kind == 2`).
    AlertAction { owner: u32 },
    /// Declarative invoker (`commandfor` / `command`) targeting a commanded dialog.
    Invoker { target: u32, command: u32 },
}

pub fn classify_press(snapshot: &Snapshot, node: u32) -> DialogPressAction {
    // Native alert actions (`kind == 0 || kind == 2`) dismiss their owning alert on activation.
    if let Some((p, _)) = snapshot.row::<DialogPart>(node) {
        if p.part == 4 {
            if let Some((owner_row, _)) = snapshot.row::<Dialog>(p.owner) {
                if owner_row.commanded != 0 && (owner_row.kind == 0 || owner_row.kind == 2) {
                    return DialogPressAction::AlertAction { owner: p.owner };
                }
            }
        }
    }
    // Declarative invokers (`commandfor` / `command`) work both outside and inside custom sheets
    // (including opening a nested dialog or closing the enclosing sheet via `command="close"`).
    if let Some((inv, _)) = snapshot.row::<Invocation>(node) {
        if DialogHostState::is_commanded_dialog(snapshot, inv.target) {
            return DialogPressAction::Invoker {
                target: inv.target,
                command: inv.command,
            };
        }
    }
    DialogPressAction::Ordinary
}

fn collect_dialog_message_and_actions(
    snapshot: &Snapshot,
    dialog_id: u32,
    test_ids: &std::collections::HashMap<u32, String>,
) -> (String, Vec<DialogTailAction>) {
    let mut messages = Vec::new();
    let mut actions = Vec::new();
    let mut stack = vec![dialog_id];
    let mut visited = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        if id != dialog_id && snapshot.row::<Dialog>(id).is_some() {
            continue;
        }
        if let Some((part, _)) = snapshot.row::<DialogPart>(id) {
            if part.owner == dialog_id {
                if part.part == 2 {
                    if let Some(item) = snapshot.item(id) {
                        if item.node.kind == Kind::Text as u32 {
                            if let Some((_, text)) = snapshot.row::<Text>(id) {
                                if !text.is_empty() {
                                    messages.push(text.as_str());
                                }
                            }
                        }
                    }
                } else if part.part == 4 {
                    if let Some(item) = snapshot.item(id) {
                        let enabled = item.node.flags & exact_scene::flag::DISABLED == 0
                            && !snapshot.inert(id);
                        let title = snapshot.name(id).unwrap_or_default();
                        let test_id = test_ids.get(&id).cloned().unwrap_or_default();
                        actions.push(DialogTailAction {
                            node: id,
                            generation: item.node.generation,
                            style: part.style.min(2) as u8,
                            enabled,
                            title,
                            test_id,
                        });
                    }
                    continue;
                }
            }
        }
        if let Some(item) = snapshot.item(id) {
            for &c in item.children.iter().rev() {
                stack.push(c);
            }
        }
    }
    (messages.join("\n"), actions)
}

fn build_dialog_tail(
    snapshot: &Snapshot,
    state: &DialogHostState,
    test_ids: &std::collections::HashMap<u32, String>,
) -> DialogTail {
    let mut rows: Vec<DialogTailRow> = Vec::with_capacity(state.hidden_roots.len());
    for &id in &state.hidden_roots {
        let Some((dlg, text)) = snapshot.row::<Dialog>(id) else {
            continue;
        };
        if dlg.commanded == 0 {
            continue;
        }
        let Some(item) = snapshot.item(id) else {
            continue;
        };
        let (title, detents) = if dlg.kind == 1 && dlg.has_detents != 0 {
            (String::new(), text.clone())
        } else {
            (text.clone(), String::new())
        };
        let (message, actions) = if dlg.kind == 0 || dlg.kind == 2 {
            collect_dialog_message_and_actions(snapshot, id, test_ids)
        } else {
            (String::new(), Vec::new())
        };
        rows.push(DialogTailRow {
            node: id,
            generation: item.node.generation,
            kind: dlg.kind.min(u32::from(u8::MAX)) as u8,
            commanded: true,
            closedby: dlg.closedby.min(u32::from(u8::MAX)) as u8,
            open: state.is_open(id),
            grabber: dlg.grabber.min(2) as u8,
            title,
            detents,
            message,
            actions,
        });
    }
    // The session keeps stack order. Rows follow the node order of hidden_roots.
    let mut open_stack = state.open_ids();
    open_stack.retain(|id| rows.binary_search_by_key(id, |row| row.node).is_ok());
    DialogTail {
        dialogs: rows,
        open_stack,
    }
}

/// Append the optional `EXDG` dialog table tail when the dialog state changed or on a whole frame
/// carrying dialogs. Emits zero bytes on unchanged incremental edits (`P1`) and on plans with no
/// dialogs (`P9`).
pub(crate) fn encode_dialog_tail(
    buf: &mut Vec<u8>,
    whole: bool,
    snapshot: &Snapshot,
    test_ids: &std::collections::HashMap<u32, String>,
    state: &mut DialogHostState,
) {
    let force_emit = std::mem::take(&mut state.pending_tail_sync) || whole;
    if state.hidden_roots.is_empty() && state.open.is_empty() && state.last_tail.is_none() {
        state.projection_dirty = false;
        return;
    }
    if !force_emit && !state.projection_dirty && state.last_tail.is_some() {
        return;
    }
    let tail = build_dialog_tail(snapshot, state, test_ids);
    state.projection_dirty = false;
    if !force_emit && state.last_tail.as_ref() == Some(&tail) {
        return;
    }
    let is_empty_tail = tail.dialogs.is_empty() && tail.open_stack.is_empty();
    buf.extend_from_slice(&DIALOG_TAIL_MAGIC.to_le_bytes());
    buf.extend_from_slice(&(tail.dialogs.len() as u32).to_le_bytes());
    for row in &tail.dialogs {
        buf.extend_from_slice(&row.node.to_le_bytes());
        buf.extend_from_slice(&row.generation.to_le_bytes());
        buf.push(row.kind);
        buf.push(u8::from(row.commanded));
        buf.push(row.closedby);
        buf.push(u8::from(row.open));
        buf.push(row.grabber);
        push_str(buf, &row.title);
        push_str(buf, &row.detents);
        push_str(buf, &row.message);
        buf.extend_from_slice(&(row.actions.len() as u32).to_le_bytes());
        for act in &row.actions {
            buf.extend_from_slice(&act.node.to_le_bytes());
            buf.extend_from_slice(&act.generation.to_le_bytes());
            buf.push(act.style);
            buf.push(u8::from(act.enabled));
            push_str(buf, &act.title);
            push_str(buf, &act.test_id);
        }
    }
    buf.extend_from_slice(&(tail.open_stack.len() as u32).to_le_bytes());
    for &id in &tail.open_stack {
        buf.extend_from_slice(&id.to_le_bytes());
    }
    state.last_tail = if is_empty_tail { None } else { Some(tail) };
}

fn push_str(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
}

/// Decode an `EXDG` tail block starting at `slice[0..]` (for hostless tests and wire checks).
pub fn decode_dialog_tail(slice: &[u8]) -> Option<DialogTail> {
    let (tail, consumed) = decode_dialog_tail_prefix(slice)?;
    if consumed != slice.len() {
        return None;
    }
    Some(tail)
}

/// Decode a framed `EXDG` dialog tail from the start of `slice`, returning the parsed tail and
/// the exact byte count consumed so callers can parse trailing blocks after `EXDG`.
pub fn decode_dialog_tail_prefix(slice: &[u8]) -> Option<(DialogTail, usize)> {
    let mut off = 0usize;
    let take_u8 = |off: &mut usize| -> Option<u8> {
        let v = *slice.get(*off)?;
        *off += 1;
        Some(v)
    };
    let take_u32 = |off: &mut usize| -> Option<u32> {
        let end = off.checked_add(4)?;
        let v = u32::from_le_bytes(slice.get(*off..end)?.try_into().ok()?);
        *off = end;
        Some(v)
    };
    let take_str = |off: &mut usize| -> Option<String> {
        let len = take_u32(off)? as usize;
        let end = off.checked_add(len)?;
        let s = std::str::from_utf8(slice.get(*off..end)?).ok()?.to_owned();
        *off = end;
        Some(s)
    };
    if take_u32(&mut off)? != DIALOG_TAIL_MAGIC {
        return None;
    }
    let count = take_u32(&mut off)? as usize;
    if count > slice.len().saturating_sub(off) / 13 {
        return None;
    }
    let mut dialogs = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        let node = take_u32(&mut off)?;
        let generation = take_u32(&mut off)?;
        let kind = take_u8(&mut off)?;
        let commanded = take_u8(&mut off)? != 0;
        let closedby = take_u8(&mut off)?;
        let open = take_u8(&mut off)? != 0;
        let grabber = take_u8(&mut off).filter(|&value| value <= 2)?;
        let title = take_str(&mut off)?;
        let detents = take_str(&mut off)?;
        let message = take_str(&mut off)?;
        let act_count = take_u32(&mut off)? as usize;
        if act_count > slice.len().saturating_sub(off) / 10 {
            return None;
        }
        let mut actions = Vec::with_capacity(act_count.min(64));
        for _ in 0..act_count {
            let act_node = take_u32(&mut off)?;
            let act_gen = take_u32(&mut off)?;
            let style = take_u8(&mut off)?;
            let enabled = take_u8(&mut off)? != 0;
            let act_title = take_str(&mut off)?;
            let act_test_id = take_str(&mut off)?;
            actions.push(DialogTailAction {
                node: act_node,
                generation: act_gen,
                style,
                enabled,
                title: act_title,
                test_id: act_test_id,
            });
        }
        dialogs.push(DialogTailRow {
            node,
            generation,
            kind,
            commanded,
            closedby,
            open,
            grabber,
            title,
            detents,
            message,
            actions,
        });
    }
    let open_count = take_u32(&mut off)? as usize;
    if open_count > slice.len().saturating_sub(off) / 4 {
        return None;
    }
    let mut open_stack = Vec::with_capacity(open_count.min(64));
    for _ in 0..open_count {
        open_stack.push(take_u32(&mut off)?);
    }
    Some((
        DialogTail {
            dialogs,
            open_stack,
        },
        off,
    ))
}

impl crate::Session {
    pub(crate) fn sync_presented_dialogs_to_engine(&mut self) {
        if self.dialogs.dialog_commands_enabled {
            let ids = self.dialogs.open_ids();
            exact_engine_api::DialogCommands::set_presented_dialogs(&mut self.engine, &ids);
        }
    }

    pub(crate) fn apply_dialog_commands(&mut self, commands: &[DialogCommand]) -> bool {
        let mut changed = false;
        let mut closed_targets: Vec<(u32, u32)> = Vec::new();
        for cmd in commands {
            match cmd.action {
                DialogAction::ShowModal | DialogAction::Show => {
                    self.dialogs.closed_in_pending_turn.remove(&cmd.target);
                    if self.dialogs.open_dialog(&self.snapshot, cmd.target) {
                        changed = true;
                    }
                }
                DialogAction::Close | DialogAction::Hide => {
                    self.dialogs.closed_in_pending_turn.insert(cmd.target);
                    if let Some(closed) = self.dialogs.close_dialog(cmd.target) {
                        changed = true;
                        closed_targets.extend(closed);
                    }
                }
                DialogAction::Toggle => {
                    if self.dialogs.is_open(cmd.target) {
                        self.dialogs.closed_in_pending_turn.insert(cmd.target);
                        if let Some(closed) = self.dialogs.close_dialog(cmd.target) {
                            changed = true;
                            closed_targets.extend(closed);
                        }
                    } else if self.dialogs.open_dialog(&self.snapshot, cmd.target) {
                        self.dialogs.closed_in_pending_turn.remove(&cmd.target);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.sync_presented_dialogs_to_engine();
            self.dialogs.pending_tail_sync = true;
            let rev = self.snapshot.header.revision;
            let now_ms = self.dialogs.last_now_ms;
            for (id, gen) in closed_targets {
                self.deliver_dialog_close_event(rev, id, gen, now_ms);
            }
        }
        changed
    }

    pub(crate) fn flush_deferred_invokers(&mut self, now_ms: u64) {
        if self.dialogs.deferred_invokers.is_empty() {
            self.dialogs.closed_in_pending_turn.clear();
            return;
        }
        if !self.dialogs.dialog_commands_enabled {
            self.dialogs.closed_in_pending_turn.clear();
        }
        let deferred = std::mem::take(&mut self.dialogs.deferred_invokers);
        let closed_by_handler = std::mem::take(&mut self.dialogs.closed_in_pending_turn);
        let mut any_changed = false;
        for item in deferred {
            match item.command {
                1 | 4 => {
                    if !closed_by_handler.contains(&item.target)
                        && self.dialogs.open_dialog(&self.snapshot, item.target)
                    {
                        self.sync_presented_dialogs_to_engine();
                        any_changed = true;
                    }
                }
                2 | 5 => {
                    if self.close_dialog_and_notify(item.target, now_ms) {
                        any_changed = true;
                    }
                }
                3 => {
                    if self.request_close_dialog(item.target, None, false, now_ms) {
                        any_changed = true;
                    }
                }
                6 => {
                    if self.dialogs.is_open(item.target) {
                        if self.close_dialog_and_notify(item.target, now_ms) {
                            any_changed = true;
                        }
                    } else if !closed_by_handler.contains(&item.target)
                        && self.dialogs.open_dialog(&self.snapshot, item.target)
                    {
                        self.sync_presented_dialogs_to_engine();
                        any_changed = true;
                    }
                }
                _ => {}
            }
        }
        if any_changed {
            self.dialogs.pending_tail_sync = true;
        }
    }

    pub(crate) fn deliver_dialog_close_event(
        &mut self,
        revision: u64,
        id: u32,
        gen: u32,
        now_ms: u64,
    ) {
        if self
            .snapshot
            .item(id)
            .is_some_and(|i| i.node.generation == gen)
            && !self.snapshot.inert(id)
        {
            let _ = self.post_native_dialog_event(
                exact_scene::Target::new(revision, id, gen),
                NativeEvent::Close,
                0,
                false,
                now_ms,
            );
        }
    }

    pub(crate) fn post_native_dialog_event(
        &mut self,
        target: exact_scene::Target,
        kind: exact_scene::NativeEvent,
        request: u64,
        fence_pending_dialog: bool,
        now_ms: u64,
    ) -> bool {
        let ev = exact_engine_api::Event::Native {
            target,
            kind,
            request,
            value: String::new(),
        };
        let identity = self.shown_identity;
        if exact_engine_api::ShownInputs::post_shown(
            &mut self.engine,
            identity,
            target.revision,
            target.generation,
            exact_engine_api::ShownInput::from(ev),
        ) != exact_engine_api::Verdict::Queued
        {
            return false;
        }
        if fence_pending_dialog {
            self.engine.fence_last_queued_for_dialog();
        }
        let _ = self.drain_engine();
        let accepted = self.engine.last_dispatch_verdict() == exact_engine_api::Verdict::Accepted;
        self.pump_loader(now_ms);
        accepted
    }

    pub(crate) fn try_press_dialog(
        &mut self,
        revision: u64,
        node: u32,
        generation: u32,
        now_ms: u64,
    ) -> Option<bool> {
        match classify_press(&self.snapshot, node) {
            DialogPressAction::Ordinary => None,
            DialogPressAction::AlertAction { owner } => {
                let ok = self.post_native_dialog_event(
                    exact_scene::Target::new(revision, node, generation),
                    NativeEvent::Activate,
                    0,
                    false,
                    now_ms,
                );
                if ok {
                    self.close_dialog_and_notify(owner, now_ms);
                } else {
                    self.dialogs.pending_tail_sync = true;
                }
                Some(ok)
            }
            DialogPressAction::Invoker { target, command } => {
                let ok = self.post_native_dialog_event(
                    exact_scene::Target::new(revision, node, generation),
                    NativeEvent::Activate,
                    0,
                    false,
                    now_ms,
                );
                if !ok {
                    return Some(false);
                }
                // Defer declarative transitions until `take_delta` / `acknowledge_delta` advances
                // `self.snapshot` to the post-turn state (or runs on the tail-only branch if the
                // press produced no scene revision) so press handlers that unmount, make inert,
                // or imperatively close the target dialog take precedence over a stale snapshot.
                self.dialogs
                    .deferred_invokers
                    .push(PendingInvokerTransition { target, command });
                Some(true)
            }
        }
    }

    /// Close an open dialog (and any dialogs stacked above it) and deliver `NativeEvent::Close`.
    pub fn close_dialog_and_notify(&mut self, dialog_node: u32, now_ms: u64) -> bool {
        let Some(closed) = self.dialogs.close_dialog(dialog_node) else {
            return false;
        };
        self.sync_presented_dialogs_to_engine();
        self.dialogs.pending_tail_sync = true;
        let rev = self.snapshot.header.revision;
        for (id, gen) in closed {
            self.deliver_dialog_close_event(rev, id, gen, now_ms);
        }
        true
    }

    /// Request closing an open dialog via backdrop tap / system Back (`closedby` + `cancel` event),
    /// matching `DialogHost.requestClose` in `apple/swift/Dialogs.swift`.
    pub fn request_close_dialog(
        &mut self,
        dialog_node: u32,
        expected_gen: Option<u32>,
        fence_pending_dialog: bool,
        now_ms: u64,
    ) -> bool {
        let Some(&(id, gen)) = self.dialogs.open.iter().find(|&&(id, _)| id == dialog_node) else {
            return false;
        };
        if let Some(want) = expected_gen {
            if want != gen {
                return false;
            }
        }
        let Some((row, _)) = self.snapshot.row::<Dialog>(id) else {
            return false;
        };
        if row.closedby == 0 {
            self.dialogs.pending_tail_sync = true;
            return false;
        }
        self.dialogs.next_request += 1;
        let req_id = self.dialogs.next_request;
        let rev = self.snapshot.header.revision;
        let _ = self.post_native_dialog_event(
            exact_scene::Target::new(rev, id, gen),
            NativeEvent::RequestClose,
            req_id,
            fence_pending_dialog,
            now_ms,
        );
        let decision = self.engine.native_decision();
        if decision.request == req_id
            && decision.node == id
            && decision.generation == gen
            && decision.allowed != 0
        {
            self.close_dialog_and_notify(id, now_ms)
        } else {
            self.dialogs.pending_tail_sync = true;
            false
        }
    }

    /// Activate a native alert button (`DialogPart::part == 4`) from Android's `AlertDialog`.
    /// Validates both scene target identity and that the owning alert is currently topmost open
    /// so duplicate/stale taps queued after a tail-only close cannot re-fire handlers (`P12`/`P13`).
    pub fn activate_dialog_action(
        &mut self,
        revision: u64,
        action_node: u32,
        generation: u32,
        now_ms: u64,
    ) -> bool {
        self.dialogs.last_now_ms = self.dialogs.last_now_ms.max(now_ms);
        let Some((part, _)) = self.snapshot.row::<DialogPart>(action_node) else {
            return false;
        };
        if part.part != 4 {
            return false;
        }
        let owner = part.owner;
        if self.dialogs.open.last().map(|&(id, _)| id) != Some(owner) {
            return false;
        }
        if !self.snapshot.accepts_target(&exact_scene::Target::new(
            revision,
            action_node,
            generation,
        )) {
            self.dialogs.pending_tail_sync = true;
            return false;
        }
        let ok = self.post_native_dialog_event(
            exact_scene::Target::new(revision, action_node, generation),
            exact_scene::NativeEvent::Activate,
            0,
            false,
            now_ms,
        );
        if ok {
            self.close_dialog_and_notify(owner, now_ms);
        } else {
            self.dialogs.pending_tail_sync = true;
        }
        ok
    }

    /// Dismiss an open dialog from Android's native `Dialog` / `AlertDialog` callback, fenced
    /// by the presented dialog's `generation` (`P13`).
    pub fn dismiss_dialog(
        &mut self,
        dialog_node: u32,
        generation: u32,
        light_dismiss: bool,
        now_ms: u64,
    ) -> bool {
        self.dialogs.last_now_ms = self.dialogs.last_now_ms.max(now_ms);
        if light_dismiss {
            // Light-dismiss (system Back / backdrop tap) only targets the topmost open dialog when
            // no newer dialog is pending presentation, so a stale gesture on a lower sheet never
            // cascades underneath a newer or pending stacked dialog.
            let not_top = self
                .dialogs
                .open
                .last()
                .is_none_or(|&(id, _)| id != dialog_node);
            if not_top || self.dialogs.has_pending_open() || self.engine.has_pending_dialog_show() {
                return false;
            }
            self.request_close_dialog(dialog_node, Some(generation), true, now_ms)
        } else {
            let matches = self
                .dialogs
                .open
                .iter()
                .any(|&(id, gen)| id == dialog_node && gen == generation);
            if !matches {
                return false;
            }
            self.close_dialog_and_notify(dialog_node, now_ms)
        }
    }
}
