//! The driver's tables and its job written out whole, for a check that compares them
//! before and after a turn that is rolled back (LLP 1190 C5).
use super::CoreLayoutDriver;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::fmt::Write;

impl CoreLayoutDriver {
    /// The solver box for a mounted slot, for comparing its accepted layout with a fresh job.
    pub fn solver_box(
        &self,
        slot: exact_core::SlotId,
    ) -> Option<(&exact_layout::LayoutJob, exact_layout::NodeKey)> {
        Some((&self.job, self.key_of(slot)?))
    }

    /// Every member of the driver, each named here so that a member added later is
    /// written or stated before this compiles: every box's record, the roots in order,
    /// the boxes placed outside their parent, the button rules, the slots by key, the
    /// shared styles and the turn's own state; then the job. Not written: the text
    /// source and the count of host questions, each set anew by every flush.
    pub fn state_text(&self) -> String {
        let CoreLayoutDriver {
            job,
            key_to_slot,
            nodes,
            roots,
            abs_nodes,
            buttons,
            measurer: _,
            asked: _,
            txn_active,
            rollback_count: _,
            releafed,
            undo,
            meta_saved,
            text_saved,
            styled,
            styled_before,
            default_viewport: _,
            intrinsic,
            intrinsic_before,
            reservations,
            reservations_before,
            viewport_space,
            viewport_space_before,
            safe_area: _,
            safe_area_before: _,
            env: _,
            env_before: _,
            covered: _,
            covered_before: _,
            math,
            math_slot: _,
            observations: _,
            observations_before: _,
            tables,
            tables_before,
            terminal_tables: _,
            native_button_sizing: _,
            dirty_buttons: _,
            dirty_buttons_before: _,
            unmounting: _, // Complete before any other call.
            columns: _,
            typography: _,
            text_edit: _,
            text_runs,
            text_runs_before,
            late_shaper: _,
            inline,
        } = self;
        let mut out = String::new();
        let slot = |bits: u128| exact_core::SlotId {
            slot: bits as u32,
            generation: (bits >> 32) as u32,
        };
        let mut nodes: Vec<_> = nodes
            .iter()
            .map(|(bits, value)| (slot(bits), value))
            .collect();
        nodes.sort_by_key(|(slot, _)| *slot);
        for (slot, n) in nodes {
            // The leaf's own cell holds its last measurement, kept or not: the box's
            // record holds the one a flush read.
            let first_line = n
                .key
                .and_then(|key| job.tree().measured_leaf(key))
                .map(|leaf| alloc::rc::Rc::as_ptr(leaf).cast::<()>());
            let first_line = (first_line, n.first_baseline);
            let _ = writeln!(
                out,
                "box {slot:?} key {:?} parent {:?} kind {:?} text {:?} space {:?} viewport {:?} caption {} children {:?} placed in {:?} at {:?} size {:?} baseline {:?} interior {:?} participates {} first line {first_line:?} published {:?}\n  {:?}",
                n.key,
                n.parent,
                n.kind,
                n.text,
                n.root_space(),
                n.viewport(),
                n.is_caption,
                n.captions,
                n.placed_parent,
                n.placed_offset,
                n.size,
                n.baseline,
                n.interior,
                n.participates,
                n.last_delta.as_ref().map(|d| d.to_delta(slot)),
                n.style,
            );
        }
        let mut slots: Vec<_> = key_to_slot
            .iter()
            .map(|(bits, slot)| {
                (
                    exact_layout::NodeKey {
                        index: bits as u32,
                        generation: (bits >> 32) as u32,
                    },
                    slot,
                )
            })
            .collect();
        slots.sort();
        let mut rules = Vec::new();
        if let Some(map) = buttons {
            rules.extend(map.borrow().iter().map(|(key, rule)| (*key, *rule)));
        }
        rules.sort_by_key(|(key, _)| *key);
        let _ = writeln!(
            out,
            "roots {roots:?}\noutside parent {abs_nodes:?}\nbuttons {rules:?}\nslots {slots:?}\nturn {txn_active} releafed {releafed:?} undo {} saved {} labels {}",
            undo.len(),
            meta_saved.len(),
            text_saved.len(),
        );
        let _ = writeln!(
            out,
            "intrinsic {intrinsic:?} kept {} reservations {reservations:?} kept {} viewport {viewport_space:?} kept {} tables {tables:?} kept {} text_runs {} kept {} styles kept {}",
            intrinsic_before.is_some(),
            reservations_before.is_some(),
            viewport_space_before.is_some(),
            tables_before.is_some(),
            text_runs.len(),
            text_runs_before.is_some(),
            styled_before.is_some()
        );
        if let Some(math) = math {
            let _ = writeln!(
                out,
                "box math root {:?} kept {:?} readers {:?}",
                math.root, math.before, math.nodes
            );
        }
        if let Some(inline) = inline {
            let _ = writeln!(
                out,
                "lines {:?} runs {:?}",
                inline.lines, inline.run_children
            );
        }
        for (kind, computed, solved) in styled {
            let _ = writeln!(out, "styled {kind:?} {computed:?}\n  {solved:?}");
        }
        out.push_str(&job.state_text());
        out
    }
}

pub(crate) struct FlushMarks(
    pub(crate) exact_layout::NodeMarks,
    pub(crate) exact_layout::FragmentArena,
);
impl Drop for FlushMarks {
    fn drop(&mut self) {
        self.0.reclaim(&self.1);
    }
}

pub(crate) struct Receipts(
    pub(crate) alloc::vec::Vec<(exact_layout::NodeKey, bool, exact_layout::LayoutReceipt)>,
    pub(crate) exact_layout::FragmentArena,
);
impl Drop for Receipts {
    fn drop(&mut self) {
        self.1.retire_values(core::mem::take(&mut self.0));
    }
}

#[derive(Clone)]
pub(crate) struct PublishedDelta {
    rect: exact_core::layout_seam::Rect,
    baseline: i32,
    first_line: i32,
    interior: Option<alloc::rc::Rc<exact_core::layout_seam::LayoutInterior>>,
    participates: bool,
}

const _: () = assert!(core::mem::size_of::<Option<PublishedDelta>>() <= 40);

impl PublishedDelta {
    #[inline]
    pub(crate) fn matches(&self, delta: &exact_core::layout_seam::LayoutDelta) -> bool {
        self.participates == delta.participates
            && self.rect == delta.rect
            && self.baseline == delta.baseline
            && self.first_line == delta.first_line
            && self.interior.as_deref().copied() == delta.interior
    }

    #[inline]
    pub(crate) fn from_delta(
        delta: &exact_core::layout_seam::LayoutDelta,
        interior: Option<alloc::rc::Rc<exact_core::layout_seam::LayoutInterior>>,
    ) -> Self {
        Self {
            rect: delta.rect,
            baseline: delta.baseline,
            first_line: delta.first_line,
            interior: delta.interior.and_then(|_| interior),
            participates: delta.participates,
        }
    }

    pub(crate) fn to_delta(&self, id: exact_core::SlotId) -> exact_core::layout_seam::LayoutDelta {
        exact_core::layout_seam::LayoutDelta {
            id,
            rect: self.rect,
            baseline: self.baseline,
            first_line: self.first_line,
            participates: self.participates,
            interior: self.interior.as_deref().copied(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RootMeta {
    pub(crate) space: Option<exact_core::layout_seam::Constraints>,
    /// A root's viewport: the box the solvers place it in, which no slot names.
    pub(crate) viewport: Option<exact_layout::NodeKey>,
}

impl super::NodeMeta {
    pub(crate) fn root(
        space: Option<exact_core::layout_seam::Constraints>,
        viewport: Option<exact_layout::NodeKey>,
    ) -> Option<alloc::boxed::Box<RootMeta>> {
        (space.is_some() || viewport.is_some())
            .then(|| alloc::boxed::Box::new(RootMeta { space, viewport }))
    }
    pub(crate) fn root_space(&self) -> Option<exact_core::layout_seam::Constraints> {
        self.root.as_ref().and_then(|root| root.space)
    }
    pub(crate) fn viewport(&self) -> Option<exact_layout::NodeKey> {
        self.root.as_ref().and_then(|root| root.viewport)
    }
    pub(crate) fn root_mut(&mut self) -> &mut RootMeta {
        self.root.get_or_insert_with(|| {
            alloc::boxed::Box::new(RootMeta {
                space: None,
                viewport: None,
            })
        })
    }
}
