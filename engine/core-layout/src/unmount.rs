//! Unmounting a box a bounded part a call: its children stay, each a root.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// The children made roots in one call.
const ORPHANS_A_CALL: usize = 8;

pub(super) enum Unmounting {
    Restoring(SlotId, alloc::vec::IntoIter<SlotId>),
    Removing(Removing),
}

/// A box out of the driver's tables whose removal is not complete.
pub(super) struct Removing {
    slot: SlotId,
    old: Box<NodeMeta>,
    root_at: Option<usize>,
    was_abs: bool,
    old_button: Option<(bool, Solver)>,
    /// The job has taken the box and orphaned every child.
    removed: bool,
    /// Its children that are not yet roots, in order.
    orphans: alloc::vec::IntoIter<NodeKey>,
}

impl CoreLayoutDriver {
    /// Restore eight table parts a call before removing the box, then orphan 64 children
    /// in the job, then eight made roots. Whether the unmount is complete; until it
    /// is, the driver takes no other call.
    pub(super) fn unmount_step(&mut self, id: SlotId) -> Result<bool, CoreFault> {
        let mut unmounting = match self.unmounting.take() {
            Some(Unmounting::Removing(u)) => u,
            prior => {
                let mut parts = if let Some(Unmounting::Restoring(slot, parts)) = prior {
                    debug_assert_eq!(id, slot);
                    parts
                } else {
                    let parent = self.nodes.find(&slot_key(id)).and_then(|m| m.parent);
                    self.table_before_unmount(id, parent).into_iter()
                };
                self.restore_table_parts(parts.by_ref().take(ORPHANS_A_CALL))?;
                if parts.len() != 0 {
                    self.unmounting = Some(Unmounting::Restoring(id, parts));
                    return Ok(false);
                }
                self.forget_observations(id);
                let Some(old) = self.nodes.remove(&slot_key(id)) else {
                    return Ok(true);
                };
                self.set_math_tracked(id, false);
                let root_at = old
                    .viewport()
                    .and_then(|_| self.roots.iter().position(|&r| r == id));
                if let Some(at) = root_at {
                    self.roots.remove(at);
                }
                let was_abs = !self.abs_nodes.is_empty() && self.abs_nodes.remove(&id);
                self.clear_inline_lines(id);
                self.clear_inline_run_children(id);
                let (mut old_button, mut orphans) = (None, Vec::new());
                if let Some(key) = old.key {
                    self.key_to_slot.remove(&key);
                    if let Some(b) = &self.buttons {
                        if !b.borrow().is_empty() {
                            old_button = b.borrow_mut().remove(&key);
                        }
                    }
                    orphans = self.job.tree().children(key).to_vec();
                    self.job.txn_remove_begin(key);
                }
                Removing {
                    slot: id,
                    old,
                    root_at,
                    was_abs,
                    old_button,
                    removed: false,
                    orphans: orphans.into_iter(),
                }
            }
        };
        debug_assert!(
            unmounting.slot == id,
            "an unmount is completed before another"
        );
        if !unmounting.removed {
            if unmounting.old.key.is_some() {
                if !self.job.txn_remove_step() {
                    self.unmounting = Some(Unmounting::Removing(unmounting));
                    return Ok(false);
                }
                if let Some(viewport) = unmounting.old.viewport() {
                    // A viewport's one child is the root just removed, so it has no
                    // child to orphan and its removal is complete in its first step.
                    self.job.txn_remove_begin(viewport);
                    let removed = self.job.txn_remove_step();
                    debug_assert!(removed, "a viewport holds one box");
                }
            }
            unmounting.removed = true;
        }
        for child_key in unmounting.orphans.by_ref().take(ORPHANS_A_CALL) {
            let Some(&child_slot) = self.key_to_slot.find(&child_key) else {
                continue;
            };
            self.save_meta(child_slot);
            // A box left without a parent is a root in a viewport of its own.
            let mut kind = LayoutKind::Container;
            let mut space = Constraints::default();
            // A root is the box that has a viewport: the list of roots is not searched.
            let mut was_root = false;
            if let Some(cm) = self.nodes.find(&slot_key(child_slot)) {
                (kind, space) = (cm.kind, cm.root_space().unwrap_or_default());
                was_root = cm.viewport().is_some();
            }
            debug_assert_eq!(was_root, self.roots.contains(&child_slot));
            let vp = self.viewport_box_style(space);
            let viewport = self.job.txn_insert_shared(None, vp);
            self.job.txn_reparent(child_key, viewport, 0);
            if let Some(cm) = self.nodes.find_mut(&slot_key(child_slot)) {
                cm.parent = None;
                cm.root_mut().viewport = Some(viewport);
            }
            if self.buttons.is_some() {
                if kind == LayoutKind::ButtonBox {
                    let style = self.job.tree().style(child_key).clone();
                    self.update_button_registration(child_key, kind, &style);
                } else {
                    self.set_button_entry(child_key, None);
                }
            }
            if !was_root {
                self.roots.push(child_slot);
                if self.txn_active {
                    self.undo.push(DriverUndo::RootAdded(child_slot));
                }
            }
        }
        if unmounting.orphans.len() != 0 {
            self.unmounting = Some(Unmounting::Removing(unmounting));
            return Ok(false);
        }
        let Removing {
            old,
            root_at,
            was_abs,
            old_button,
            ..
        } = unmounting;
        // A caption leaves its button's list; the captions of a box removed become
        // roots, as the core makes them.
        if old.is_caption {
            if let Some(p) = old.parent {
                self.mark_button_dirty(p);
                self.captions_mut(p)?.retain(|&c| c != id);
            }
        }
        self.clear_intrinsic(id);
        self.clear_reservation(id);
        self.clear_text_runs(id);
        if !self.covered.is_empty() && self.covered.contains(&id) {
            if self.txn_active && self.covered_before.is_none() {
                self.covered_before = Some(self.covered.clone());
            }
            self.covered.remove(&id);
        }
        let captions = old.captions.clone();
        if self.txn_active {
            self.undo.push(DriverUndo::Remove {
                slot: id,
                old,
                root_at,
                was_abs,
                old_button,
            });
        }
        if let Some(children) = captions {
            for &caption in children.iter() {
                self.uncaption(caption, None)?;
            }
        }
        Ok(true)
    }
}
