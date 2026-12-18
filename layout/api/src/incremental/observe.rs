//! Parent-observed answers and per-node observation recording for incremental revalidation.
use super::*;
use crate::fragment::CompactIntrinsicKey;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

const NO_NODE: NodeKey = NodeKey {
    index: u32::MAX,
    generation: u32::MAX,
};
const NO_FRAGMENT: FragmentId = FragmentId(u32::MAX);

/// One question a parent solver asked a child during the parent's most recent run,
/// together with the answer the parent observed. Packs `Solver` into the variant so
/// each entry stays 16 bytes on 64-bit targets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ObservedEntry {
    Box(CacheKind, Solver, SpaceId, FragmentId),
    Intrinsic(Solver, alloc::rc::Rc<IntrinsicAnswer>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IntrinsicAnswer {
    pub(super) input: CompactIntrinsicKey,
    pub(super) sizes: MinMaxSizes,
}

impl IntrinsicAnswer {
    #[inline(always)]
    pub(crate) fn new(solver: Solver, input: IntrinsicInput, sizes: MinMaxSizes) -> Self {
        Self {
            input: CompactIntrinsicKey::pack(solver, input),
            sizes,
        }
    }
    #[inline(always)]
    pub(crate) fn input(&self) -> IntrinsicInput {
        self.input.unpack_input()
    }
}

const _: () = assert!(core::mem::size_of::<ObservedEntry>() <= 16);
const _: () = assert!(core::mem::size_of::<IntrinsicAnswer>() <= 40);

impl ObservedEntry {
    #[inline(always)]
    pub(crate) fn solver(&self) -> Solver {
        match *self {
            Self::Box(_, solver, _, _) | Self::Intrinsic(solver, _) => solver,
        }
    }
    pub(crate) fn retain(&self, arena: &FragmentArena) {
        if let Self::Box(_, _, space, fragment) = *self {
            arena.retain_space(space);
            arena.retain(fragment);
        }
    }
    pub(crate) fn release(&self, arena: &FragmentArena) {
        if let Self::Box(_, _, space, fragment) = *self {
            arena.release_space(space);
            arena.release(fragment);
        }
    }
}

/// Inline-2 question list: single- and two-question nodes pay zero heap allocations
/// before spilling to `Vec`.
#[derive(Clone, Default)]
pub(crate) enum ObservedQuestions {
    #[default]
    Empty,
    One(ObservedEntry),
    Two([ObservedEntry; 2]),
    Many(Vec<ObservedEntry>),
}

const _: () = assert!(core::mem::size_of::<ObservedQuestions>() <= 32);

impl ObservedQuestions {
    fn from_vec(mut list: Vec<ObservedEntry>) -> Self {
        match list.len() {
            0 => Self::Empty,
            1 => Self::One(list.pop().unwrap()),
            2 => {
                let b = list.pop().unwrap();
                let a = list.pop().unwrap();
                Self::Two([a, b])
            }
            _ => Self::Many(list),
        }
    }
    #[inline(always)]
    pub(crate) fn as_slice(&self) -> &[ObservedEntry] {
        match self {
            Self::Empty => &[],
            Self::One(entry) => core::slice::from_ref(entry),
            Self::Two(pair) => pair.as_slice(),
            Self::Many(list) => list.as_slice(),
        }
    }
    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        self.as_slice().len()
    }
    #[inline(always)]
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
    #[inline(always)]
    pub(crate) fn iter(&self) -> core::slice::Iter<'_, ObservedEntry> {
        self.as_slice().iter()
    }
    pub(crate) fn replace_at(&mut self, index: usize, entry: ObservedEntry) -> ObservedEntry {
        match self {
            Self::One(slot) => core::mem::replace(slot, entry),
            Self::Two(pair) => core::mem::replace(&mut pair[index], entry),
            Self::Many(list) => core::mem::replace(&mut list[index], entry),
            Self::Empty => unreachable!("replace_at on empty questions"),
        }
    }
    pub(crate) fn push(&mut self, entry: ObservedEntry) {
        *self = match core::mem::take(self) {
            Self::Empty => Self::One(entry),
            Self::One(first) => Self::Two([first, entry]),
            Self::Two([a, b]) => {
                let mut list = Vec::with_capacity(3);
                list.push(a);
                list.push(b);
                list.push(entry);
                Self::Many(list)
            }
            Self::Many(mut list) => {
                list.reserve_exact(1);
                list.push(entry);
                Self::Many(list)
            }
        };
    }
    pub(crate) fn move_to(&mut self, from: usize, to: usize) {
        match self {
            Self::Two(pair) if from != to => pair.swap(from, to),
            Self::Many(list) => {
                let item = list.remove(from);
                list.insert(to, item);
            }
            _ => {}
        }
    }
    pub(crate) fn drain_from(&mut self, start: usize, arena: &FragmentArena) {
        match core::mem::take(self) {
            Self::Empty => {}
            Self::One(entry) => {
                if start == 0 {
                    entry.release(arena);
                } else {
                    *self = Self::One(entry);
                }
            }
            Self::Two([a, b]) => match start {
                0 => {
                    a.release(arena);
                    b.release(arena);
                }
                1 => {
                    b.release(arena);
                    *self = Self::One(a);
                }
                _ => *self = Self::Two([a, b]),
            },
            Self::Many(mut list) => {
                for entry in list.drain(start..) {
                    entry.release(arena);
                }
                *self = Self::from_vec(list);
            }
        }
    }
    pub(crate) fn set_from_vec(&mut self, list: Vec<ObservedEntry>) -> Vec<ObservedEntry> {
        let old = match core::mem::take(self) {
            Self::Many(v) => v,
            Self::Empty | Self::One(_) | Self::Two(_) => Vec::new(),
        };
        *self = Self::from_vec(list);
        old
    }
}

#[derive(Clone)]
pub(crate) struct ObservedNode {
    parent_raw: NodeKey,
    pub(crate) parent_epoch: Epoch,
    pub(crate) parent_run: u64,
    pub(crate) run_serial: u64,
    /// What the parent asked at its epoch: first the `standing` questions of its
    /// measuring frames, whose answers it holds across layout runs, then those of
    /// its last layout run.
    pub(crate) questions: ObservedQuestions,
    accepted_raw: FragmentId,
    pub(crate) standing: u8,
    pub(crate) ineligible: bool,
    pub(crate) has_patched_descendant: bool,
    /// A standing question went unrecorded, so the list never becomes complete.
    pub(crate) lost: bool,
}

const _: () = assert!(core::mem::size_of::<ObservedNode>() <= 72);

impl Default for ObservedNode {
    #[inline]
    fn default() -> Self {
        Self {
            parent_raw: NO_NODE,
            parent_epoch: Epoch(0),
            parent_run: 0,
            run_serial: 0,
            questions: ObservedQuestions::Empty,
            accepted_raw: NO_FRAGMENT,
            standing: 0,
            ineligible: false,
            has_patched_descendant: false,
            lost: false,
        }
    }
}

impl ObservedNode {
    #[inline(always)]
    pub(crate) fn parent(&self) -> Option<NodeKey> {
        (self.parent_raw != NO_NODE).then_some(self.parent_raw)
    }
    #[inline(always)]
    pub(crate) fn set_parent(&mut self, parent: Option<NodeKey>) {
        self.parent_raw = parent.unwrap_or(NO_NODE);
    }
    #[inline(always)]
    pub(crate) fn accepted(&self) -> Option<FragmentId> {
        (self.accepted_raw != NO_FRAGMENT).then_some(self.accepted_raw)
    }
    #[inline(always)]
    pub(crate) fn replace_accepted(&mut self, next: Option<FragmentId>) -> Option<FragmentId> {
        let old = self.accepted();
        self.accepted_raw = next.unwrap_or(NO_FRAGMENT);
        old
    }
    pub(super) fn clone_retaining(&self, arena: &FragmentArena) -> Self {
        for entry in self.questions.iter() {
            entry.retain(arena);
        }
        if let Some(id) = self.accepted() {
            arena.retain(id);
        }
        self.clone()
    }
    pub(crate) fn clear_questions(&mut self, arena: &FragmentArena) {
        self.end_run(arena);
        self.questions.drain_from(0, arena);
        self.standing = 0;
    }
    /// Drop the questions of the parent's last layout run and keep the standing ones.
    pub(super) fn end_run(&mut self, arena: &FragmentArena) {
        self.questions.drain_from(usize::from(self.standing), arena);
    }
    pub(crate) fn release_all(&mut self, arena: &FragmentArena) {
        self.clear_questions(arena);
        if let Some(id) = self.replace_accepted(None) {
            arena.release(id);
        }
    }
}

/// Every fragment field a parent solver can observe from a child's layout or measure answer.
pub(crate) fn parent_summary_eq(style: &BoxStyle, a: &Fragment, b: &Fragment) -> bool {
    let edges_observable = style.leaf_sizing == LeafSizing::Button
        || (style.display == Display::Block
            && style.overflow[0] == Overflow::Visible
            && style.overflow[1] == Overflow::Visible)
        || a.break_token.is_some()
        || b.break_token.is_some();
    a.index == b.index
        && a.size == b.size
        && a.overflow_for_parent(style) == b.overflow_for_parent(style)
        && a.baselines == b.baselines
        && (!edges_observable || (a.padding == b.padding && a.border == b.border))
        && a.bfc_block_offset == b.bfc_block_offset
        && a.self_collapsing == b.self_collapsing
        && a.end_margin_strut == b.end_margin_strut
        && a.exclusions_out == b.exclusions_out
        && a.break_token == b.break_token
        && a.out_of_flow == b.out_of_flow
        && a.proof == b.proof
        && a.provisional == b.provisional
}

impl<T: LayoutTree> LayoutJob<T> {
    /// Record an answer observed by `caller` (or layout root when `None`) for `node`.
    #[inline(never)]
    pub(crate) fn record_observation(
        &mut self,
        caller: Option<(NodeKey, Solver, Epoch, u64)>,
        node: NodeKey,
        solver: Solver,
        kind: CacheInput,
        answer: FrameAnswer,
        node_run: Option<u64>,
    ) {
        self.record_observation_inner(caller, node, solver, kind, answer, node_run, false);
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_observation_inner(
        &mut self,
        caller: Option<(NodeKey, Solver, Epoch, u64)>,
        node: NodeKey,
        solver: Solver,
        kind: CacheInput,
        answer: FrameAnswer,
        node_run: Option<u64>,
        force_ineligible: bool,
    ) {
        if node.is_anonymous_text() || caller.is_some_and(|(parent, _, _, _)| parent == node) {
            return;
        }
        let style_ineligible = |ps: Solver, s: &BoxStyle| {
            s.display == Display::Contents
                || (s.display == Display::Inline
                    && !matches!(s.position, Position::Absolute | Position::Fixed)
                    && !matches!(ps, Solver::Flex | Solver::Grid))
        };
        // Fast path for unchanged siblings during a parent re-run: match questions in order
        // and advance `(parent_epoch, parent_run)` via `TxnUndo::ObservedHeader` once all
        // match, avoiding `ObservedNode` cloning and arena refcount churn.
        if node_run.is_none() && !force_ineligible {
            if let Some((parent, parent_solver, parent_epoch, parent_run)) = caller {
                if parent_run != 0
                    && parent_solver != Solver::Columns
                    && !style_ineligible(parent_solver, self.tree.style(node))
                {
                    let serial_unchanged = match (kind, answer) {
                        (CacheInput::Box(CacheKind::Layout, _, _), FrameAnswer::Layout(frag)) => {
                            !self
                                .state
                                .bookmarks
                                .get(&node)
                                .is_some_and(|m| m.fragment == frag)
                                && !self
                                    .state
                                    .txn
                                    .isolated
                                    .get(&node)
                                    .is_some_and(|&(id, _)| id == frag)
                        }
                        _ => true,
                    };
                    if serial_unchanged {
                        let matches_entry =
                            |accepted: Option<FragmentId>, entry: &ObservedEntry| {
                                entry.solver() == solver
                                    && match (kind, answer, entry) {
                                        (
                                            CacheInput::Box(ck, space, _),
                                            FrameAnswer::Layout(frag),
                                            ObservedEntry::Box(ok, _, os, of),
                                        ) => {
                                            *ok == ck
                                                && *os == space
                                                && *of == frag
                                                && (ck != CacheKind::Layout
                                                    || accepted == Some(frag))
                                        }
                                        (
                                            CacheInput::Intrinsic(input),
                                            FrameAnswer::Intrinsic(sizes),
                                            ObservedEntry::Intrinsic(_, ia),
                                        ) => {
                                            ia.input == CompactIntrinsicKey::pack(solver, input)
                                                && ia.sizes == sizes
                                        }
                                        _ => false,
                                    }
                            };
                        if let Some(obs) = self.state.caches.observation_mut(&node) {
                            let qs = obs.questions.as_slice();
                            if obs.parent() == Some(parent)
                                && !obs.ineligible
                                && !obs.lost
                                && obs.standing == 0
                                && !qs.is_empty()
                            {
                                let accepted = obs.accepted();
                                if obs.parent_epoch == parent_epoch && obs.parent_run == parent_run
                                {
                                    if qs.iter().any(|e| matches_entry(accepted, e)) {
                                        return;
                                    }
                                } else {
                                    let matched = if self.state.txn.pending_obs.is_empty() {
                                        0
                                    } else {
                                        self.state
                                            .txn
                                            .pending_obs
                                            .get(&node)
                                            .filter(|&&(pe, pr, _)| {
                                                pe == parent_epoch && pr == parent_run
                                            })
                                            .map_or(0, |&(_, _, m)| usize::from(m))
                                    };
                                    if matched < qs.len() && matches_entry(accepted, &qs[matched]) {
                                        let next = matched + 1;
                                        if next == qs.len() {
                                            let old_epoch = obs.parent_epoch;
                                            let old_run = obs.parent_run;
                                            obs.parent_epoch = parent_epoch;
                                            obs.parent_run = parent_run;
                                            if matched > 0 {
                                                self.state.txn.pending_obs.remove(&node);
                                            }
                                            if self.state.txn.active
                                                && !self.state.txn.inserted(node)
                                                && !self.state.txn.observed_saved.contains(&node)
                                            {
                                                self.state.txn.undo.push(TxnUndo::ObservedHeader {
                                                    key: node,
                                                    parent_epoch: old_epoch,
                                                    parent_run: old_run,
                                                });
                                            }
                                        } else {
                                            self.state.txn.pending_obs.insert(
                                                node,
                                                (parent_epoch, parent_run, next as u8),
                                            );
                                        }
                                        return;
                                    } else if matched > 0
                                        && qs[..matched].iter().any(|e| matches_entry(accepted, e))
                                    {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.save_observed_for_txn(node);
        let switched_serial = if node_run.is_none() {
            if let FrameAnswer::Layout(frag) = answer {
                let prev = self
                    .state
                    .caches
                    .observation(&node)
                    .and_then(ObservedNode::accepted);
                if let Some(mark) = self
                    .state
                    .bookmarks
                    .get(&node)
                    .filter(|m| m.fragment == frag)
                {
                    Some(mark.serial)
                } else if let Some(&(_, serial)) = self
                    .state
                    .txn
                    .isolated
                    .get(&node)
                    .filter(|(id, _)| *id == frag)
                {
                    Some(serial)
                } else if prev != Some(frag) {
                    self.state.pass_serial = self.state.pass_serial.wrapping_add(1).max(1);
                    Some(self.state.pass_serial)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            node_run
        };
        let arena = &self.state.arena;
        let tree = &self.tree;
        let pending_entry = (!self.state.txn.pending_obs.is_empty())
            .then(|| self.state.txn.pending_obs.remove(&node))
            .flatten();
        let obs = self
            .state
            .caches
            .cache_for(&self.state.arena, node)
            .observed
            .get_or_insert_with(Box::default);
        if let Some(serial) = switched_serial {
            if matches!(kind, CacheInput::Box(CacheKind::Layout, _, _)) {
                obs.run_serial = serial;
            }
        }
        match caller {
            None => {
                obs.set_parent(None);
                obs.parent_epoch = Epoch(0);
                obs.parent_run = 0;
                obs.clear_questions(arena);
                obs.ineligible = false;
                if let FrameAnswer::Layout(frag) = answer {
                    if obs.accepted() != Some(frag) {
                        arena.retain(frag);
                        if let Some(old) = obs.replace_accepted(Some(frag)) {
                            arena.release(old);
                        }
                    }
                }
            }
            Some((parent, parent_solver, parent_epoch, parent_run)) => {
                if let Some((_, _, pm)) = pending_entry.filter(|&(pe, pr, pm)| {
                    obs.parent() == Some(parent) && pm > 0 && pe == parent_epoch && pr == parent_run
                }) {
                    let keep = usize::from(pm).min(obs.questions.len());
                    obs.questions.drain_from(keep, arena);
                    obs.standing = obs.standing.min(keep as u8);
                    obs.parent_epoch = parent_epoch;
                    obs.parent_run = parent_run;
                    obs.ineligible = false;
                    obs.lost = false;
                } else if obs.parent() != Some(parent) || obs.parent_epoch != parent_epoch {
                    obs.clear_questions(arena);
                    obs.set_parent(Some(parent));
                    obs.parent_epoch = parent_epoch;
                    obs.parent_run = parent_run;
                    obs.ineligible = false;
                    obs.lost = false;
                } else if parent_run != 0 && obs.parent_run != parent_run {
                    // Another layout run of the same parent at the same epoch. What its
                    // measuring frames asked still stands: the answers they gave the
                    // boxes above are held there, and a changed one moves them.
                    obs.end_run(arena);
                    obs.parent_run = parent_run;
                    obs.ineligible = obs.lost;
                }
                let style = tree.style(node);
                if force_ineligible
                    || parent_solver == Solver::Columns
                    || style_ineligible(parent_solver, style)
                {
                    obs.ineligible = true;
                }
                let entry = match (kind, answer) {
                    (CacheInput::Box(ck, space, _), FrameAnswer::Layout(frag)) => {
                        if ck == CacheKind::Layout && obs.accepted() != Some(frag) {
                            arena.retain(frag);
                            if let Some(old) = obs.replace_accepted(Some(frag)) {
                                arena.release(old);
                            }
                        }
                        ObservedEntry::Box(ck, solver, space, frag)
                    }
                    (CacheInput::Intrinsic(input), FrameAnswer::Intrinsic(sizes)) => {
                        ObservedEntry::Intrinsic(
                            solver,
                            alloc::rc::Rc::new(IntrinsicAnswer::new(solver, input, sizes)),
                        )
                    }
                    _ => return,
                };
                let stands = parent_run == 0;
                if obs.ineligible {
                    obs.lost |= stands;
                } else {
                    let already = obs.questions.iter().position(|a| {
                        a.solver() == solver
                            && match (a, &entry) {
                                (
                                    ObservedEntry::Box(ak, _, a_sp, _),
                                    ObservedEntry::Box(bk, _, b_sp, _),
                                ) => ak == bk && a_sp == b_sp,
                                (
                                    ObservedEntry::Intrinsic(_, a),
                                    ObservedEntry::Intrinsic(_, b),
                                ) => a.input == b.input,
                                _ => false,
                            }
                    });
                    if already.is_none() && obs.questions.len() >= 6 {
                        obs.ineligible = true;
                        obs.lost |= stands;
                        return;
                    }
                    entry.retain(arena);
                    let at = already.unwrap_or(obs.questions.len());
                    if let Some(idx) = already {
                        let old = obs.questions.replace_at(idx, entry);
                        old.release(arena);
                    } else {
                        obs.questions.push(entry);
                    }
                    if stands && at >= usize::from(obs.standing) {
                        obs.questions.move_to(at, usize::from(obs.standing));
                        obs.standing += 1;
                    }
                }
            }
        }
    }
}
