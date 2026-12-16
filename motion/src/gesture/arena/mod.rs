//! Unified session-scoped contact table, composable gesture recognizers, and
//! scroll arbitration (`LLP 1215.000` D1–D3).

use crate::gesture::types::{
    EdgeYield, GestureError, GestureEvent, GestureEventKind, GestureId, GesturePayload,
    GestureSpec, PanAxes, PointerPhase, PointerSample, Relation, ScrollAxes, ScrollDecision,
    ScrollPolicy, SequenceMode, TouchAction, MAX_COMBINATOR_DEPTH, MAX_CONTACTS, MAX_RECOGNIZERS,
    MIN_PINCH_SPAN,
};
use crate::property::Value;
use crate::velocity::VelocityTracker;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ContactKey {
    pointer_id: u32,
    generation: u64,
}

#[derive(Debug, Clone)]
struct ActiveContact {
    key: ContactKey,
    x: f64,
    y: f64,
    hit_chain: Vec<u64>,
    candidates: Vec<GestureId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecState {
    Possible,
    PendingRecognition,
    Began,
    Changed,
    Ended,
    Cancelled,
    Failed,
}

impl RecState {
    fn is_active(self) -> bool {
        matches!(self, Self::Began | Self::Changed)
    }
    fn is_terminal(self) -> bool {
        matches!(self, Self::Ended | Self::Cancelled | Self::Failed)
    }
}

#[derive(Debug, Clone)]
enum SpecState {
    Tap {
        taps_completed: u8,
        first_down_pos: Option<[f64; 2]>,
        down_pos: Option<[f64; 2]>,
        down_time_s: Option<f64>,
        last_up_pos: Option<[f64; 2]>,
        last_up_time_s: Option<f64>,
        pending_payload: Option<GesturePayload>,
    },
    LongPress {
        down_pos: Option<[f64; 2]>,
        down_time_s: Option<f64>,
        cur_pos: [f64; 2],
    },
    Pan {
        down_centroid: Option<[f64; 2]>,
        anchor_centroid: [f64; 2],
        accumulated: [f64; 2],
        cur_centroid: [f64; 2],
        tracker: VelocityTracker,
        last_velocity: [f64; 2],
    },
    Pinch {
        pair: Option<[ContactKey; 2]>,
        anchor: Option<(f64, [f64; 2])>,
        scale: f64,
        focal: [f64; 2],
        tracker: VelocityTracker,
        last_velocity: f64,
    },
    Rotate {
        pair: Option<[ContactKey; 2]>,
        prev_angle: Option<f64>,
        unwrapped_total: f64,
        began_offset: f64,
        focal: [f64; 2],
        tracker: VelocityTracker,
        last_velocity: f64,
    },
}

impl SpecState {
    fn for_spec(spec: &GestureSpec) -> Self {
        match spec {
            GestureSpec::Tap { .. } => Self::Tap {
                taps_completed: 0,
                first_down_pos: None,
                down_pos: None,
                down_time_s: None,
                last_up_pos: None,
                last_up_time_s: None,
                pending_payload: None,
            },
            GestureSpec::LongPress { .. } => Self::LongPress {
                down_pos: None,
                down_time_s: None,
                cur_pos: [0.0, 0.0],
            },
            GestureSpec::Pan { .. } => Self::Pan {
                down_centroid: None,
                anchor_centroid: [0.0, 0.0],
                accumulated: [0.0, 0.0],
                cur_centroid: [0.0, 0.0],
                tracker: VelocityTracker::new(),
                last_velocity: [0.0, 0.0],
            },
            GestureSpec::Pinch { .. } => Self::Pinch {
                pair: None,
                anchor: None,
                scale: 1.0,
                focal: [0.0, 0.0],
                tracker: VelocityTracker::new(),
                last_velocity: 0.0,
            },
            GestureSpec::Rotate { .. } => Self::Rotate {
                pair: None,
                prev_angle: None,
                unwrapped_total: 0.0,
                began_offset: 0.0,
                focal: [0.0, 0.0],
                tracker: VelocityTracker::new(),
                last_velocity: 0.0,
            },
        }
    }
}

#[derive(Debug, Clone)]
struct Recognizer {
    id: GestureId,
    node: u64,
    spec: GestureSpec,
    scroll: ScrollPolicy,
    state: RecState,
    spec_state: SpecState,
    bound: BTreeSet<ContactKey>,
    retired: BTreeSet<ContactKey>,
    last_payload: Option<GesturePayload>,
    /// For `Pinch`/`Rotate`: allows 2-finger re-entry if pointer 2 lifted while pointer 1 stayed live.
    ended_with_survivor: bool,
    /// This recognizer belongs to a clipped photo handle.
    photo_handle: bool,
}

impl Recognizer {
    fn reset_cycle(&mut self) {
        self.state = RecState::Possible;
        self.spec_state = SpecState::for_spec(&self.spec);
        self.bound.clear();
        self.last_payload = None;
        self.ended_with_survivor = false;
    }

    fn current_payload(&self, now_s: f64) -> GesturePayload {
        match &self.spec_state {
            SpecState::Tap {
                last_up_pos,
                down_pos,
                taps_completed,
                pending_payload,
                ..
            } => {
                if let Some(p) = *pending_payload {
                    return p;
                }
                let p = last_up_pos.or(*down_pos).unwrap_or([0.0, 0.0]);
                GesturePayload::Tap {
                    x: p[0],
                    y: p[1],
                    taps: (*taps_completed).max(1),
                }
            }
            SpecState::LongPress {
                cur_pos,
                down_time_s,
                ..
            } => GesturePayload::LongPress {
                x: cur_pos[0],
                y: cur_pos[1],
                duration_s: (now_s - down_time_s.unwrap_or(now_s)).max(0.0),
            },
            SpecState::Pan {
                cur_centroid,
                anchor_centroid,
                accumulated,
                last_velocity,
                ..
            } => GesturePayload::Pan {
                x: cur_centroid[0],
                y: cur_centroid[1],
                translation: [
                    accumulated[0] + (cur_centroid[0] - anchor_centroid[0]),
                    accumulated[1] + (cur_centroid[1] - anchor_centroid[1]),
                ],
                velocity: *last_velocity,
                pointers: self.bound.len().min(u8::MAX as usize) as u8,
            },
            SpecState::Pinch {
                focal,
                scale,
                last_velocity,
                ..
            } => GesturePayload::Pinch {
                focal: *focal,
                scale: *scale,
                scale_velocity: *last_velocity,
            },
            SpecState::Rotate {
                focal,
                unwrapped_total,
                began_offset,
                last_velocity,
                ..
            } => GesturePayload::Rotate {
                focal: *focal,
                rotation_rad: unwrapped_total - began_offset,
                angular_velocity_rad_s: *last_velocity,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SequenceEdge {
    first: GestureId,
    second: GestureId,
    mode: SequenceMode,
    unlocked: bool,
    awaiting_deadline: Option<f64>,
}

/// Session-scoped gesture recognizer arena and unified contact table (`LLP 1215.000`).
#[derive(Debug, Clone, Default)]
pub struct GestureArena {
    pub(super) next_gesture_id: u32,
    next_generation: u64,
    last_time_s: f64,
    contacts: BTreeMap<u32, ActiveContact>,
    recognizers: BTreeMap<GestureId, Recognizer>,
    disabled_nodes: BTreeSet<u64>,
    simultaneous: BTreeSet<(GestureId, GestureId)>,
    exclusive: BTreeSet<(GestureId, GestureId)>,
    sequences: Vec<SequenceEdge>,
    require_failure: Vec<(GestureId, GestureId)>,
}

impl GestureArena {
    /// Creates an empty session-scoped gesture arena.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a recognizer on `node` with `spec` and `scroll` policy.
    pub fn register(
        &mut self,
        node: u64,
        spec: GestureSpec,
        scroll: ScrollPolicy,
    ) -> Result<GestureId, GestureError> {
        spec.validate()?;
        if self.recognizers.len() >= MAX_RECOGNIZERS {
            return Err(GestureError::RecognizerLimitExceeded);
        }
        let next = self
            .next_gesture_id
            .checked_add(1)
            .ok_or(GestureError::RecognizerLimitExceeded)?;
        self.next_gesture_id = next;
        let id = GestureId(next);
        let spec_state = SpecState::for_spec(&spec);
        self.recognizers.insert(
            id,
            Recognizer {
                id,
                node,
                spec,
                scroll,
                state: RecState::Possible,
                spec_state,
                bound: BTreeSet::new(),
                retired: BTreeSet::new(),
                last_payload: None,
                ended_with_survivor: false,
                photo_handle: false,
            },
        );
        Ok(id)
    }

    pub(super) fn pinch_anchor(&self, id: GestureId) -> Option<[f64; 2]> {
        match &self.recognizers.get(&id)?.spec_state {
            SpecState::Pinch { anchor, .. } => anchor.map(|(_, focal)| focal),
            _ => None,
        }
    }

    pub(super) fn register_photo_pair(
        &mut self,
        node: u64,
        pan: GestureSpec,
        scroll: ScrollPolicy,
        clipped: bool,
    ) -> Result<(GestureId, GestureId, Option<GestureId>), GestureError> {
        let mut ids = Vec::with_capacity(3);
        for spec in [
            Some(pan),
            Some(GestureSpec::pinch()),
            (!clipped).then(GestureSpec::rotate),
        ]
        .into_iter()
        .flatten()
        {
            let joined = self.register(node, spec, scroll).and_then(|id| {
                ids.push(id);
                for &other in &ids[..ids.len() - 1] {
                    self.add_relation(Relation::Simultaneous(other, id))?;
                }
                Ok(())
            });
            if let Err(e) = joined {
                for id in ids {
                    self.unregister(id, self.now());
                }
                return Err(e);
            }
        }
        for id in &ids {
            self.recognizers
                .get_mut(id)
                .expect("registered gesture")
                .photo_handle = clipped;
        }
        Ok((ids[0], ids[1], ids.get(2).copied()))
    }

    /// Removes one registered recognizer, cancelling it if active and failing any waiters.
    pub fn unregister(&mut self, id: GestureId, now_s: f64) -> Vec<GestureEvent> {
        let mut out = Vec::new();
        if let Some(rec) = self.recognizers.get_mut(&id) {
            if rec.state.is_active() {
                let payload = rec
                    .last_payload
                    .unwrap_or_else(|| rec.current_payload(now_s));
                out.push(GestureEvent {
                    gesture_id: id,
                    node: rec.node,
                    kind: GestureEventKind::Cancelled,
                    time_s: now_s,
                    payload,
                });
            }
        }
        self.recognizers.remove(&id);
        for c in self.contacts.values_mut() {
            c.candidates.retain(|g| *g != id);
        }
        self.simultaneous.retain(|(a, b)| *a != id && *b != id);
        self.exclusive.retain(|(a, b)| *a != id && *b != id);
        self.sequences.retain(|s| s.first != id && s.second != id);
        let waiters: Vec<GestureId> = self
            .require_failure
            .iter()
            .filter(|(_, dep)| *dep == id)
            .map(|(w, _)| *w)
            .collect();
        self.require_failure.retain(|(w, d)| *w != id && *d != id);
        for w in waiters {
            self.try_flush_pending(w, now_s, &mut out);
        }
        out
    }

    /// Adds a bounded combinator relation, validating acyclicity, depth, and consistency (`P13`).
    pub fn add_relation(&mut self, relation: Relation) -> Result<(), GestureError> {
        match relation {
            Relation::Simultaneous(a, b) => {
                self.require_live_pair(a, b)?;
                if self.exclusive.contains(&(a, b)) || self.exclusive.contains(&(b, a)) {
                    return Err(GestureError::ConflictingRelation(
                        "Simultaneous contradicts an existing Exclusive relation",
                    ));
                }
                self.simultaneous.insert(ordered_pair(a, b));
            }
            Relation::Exclusive { winner, loser } => {
                self.require_live_pair(winner, loser)?;
                if self.simultaneous.contains(&ordered_pair(winner, loser)) {
                    return Err(GestureError::ConflictingRelation(
                        "Exclusive contradicts an existing Simultaneous relation",
                    ));
                }
                if self.exclusive.contains(&(loser, winner)) {
                    return Err(GestureError::ConflictingRelation(
                        "opposite Exclusive relation already registered",
                    ));
                }
                self.exclusive.insert((winner, loser));
            }
            Relation::Sequence {
                first,
                second,
                mode,
            } => {
                self.require_live_pair(first, second)?;
                if let SequenceMode::OnFirstEnded { max_gap_s } = mode {
                    if !max_gap_s.is_finite() || max_gap_s <= 0.0 {
                        return Err(GestureError::InvalidSpec(
                            "Sequence OnFirstEnded max_gap_s must be finite > 0",
                        ));
                    }
                }
                if self
                    .require_failure
                    .iter()
                    .any(|&(w, d)| w == first && d == second)
                {
                    return Err(GestureError::CyclicRelation);
                }
                self.sequences.push(SequenceEdge {
                    first,
                    second,
                    mode,
                    unlocked: false,
                    awaiting_deadline: None,
                });
                if let Err(err) = self.validate_dependency_dag() {
                    self.sequences.pop();
                    return Err(err);
                }
            }
            Relation::RequireFailure { waiter, dependency } => {
                self.require_live_pair(waiter, dependency)?;
                if self
                    .sequences
                    .iter()
                    .any(|s| s.first == waiter && s.second == dependency)
                {
                    return Err(GestureError::CyclicRelation);
                }
                self.require_failure.push((waiter, dependency));
                if let Err(err) = self.validate_dependency_dag() {
                    self.require_failure.pop();
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    fn require_live_pair(&self, a: GestureId, b: GestureId) -> Result<(), GestureError> {
        if a == b {
            return Err(GestureError::ConflictingRelation(
                "self-referential relation is forbidden",
            ));
        }
        if !self.recognizers.contains_key(&a) || !self.recognizers.contains_key(&b) {
            return Err(GestureError::UnknownGesture);
        }
        Ok(())
    }

    fn validate_dependency_dag(&self) -> Result<(), GestureError> {
        // Unified directed dependency graph:
        // Sequence(first, second) -> edge first -> second
        // RequireFailure(waiter, dep) -> edge dep -> waiter
        let mut adj: BTreeMap<GestureId, Vec<GestureId>> = BTreeMap::new();
        for s in &self.sequences {
            adj.entry(s.first).or_default().push(s.second);
        }
        for &(waiter, dep) in &self.require_failure {
            adj.entry(dep).or_default().push(waiter);
        }
        let mut state: BTreeMap<GestureId, u8> = BTreeMap::new(); // 1=visiting, 2=done
        let mut memo_depth: BTreeMap<GestureId, usize> = BTreeMap::new();

        fn dfs(
            u: GestureId,
            adj: &BTreeMap<GestureId, Vec<GestureId>>,
            state: &mut BTreeMap<GestureId, u8>,
            memo: &mut BTreeMap<GestureId, usize>,
        ) -> Result<usize, GestureError> {
            match state.get(&u).copied() {
                Some(1) => return Err(GestureError::CyclicRelation),
                Some(2) => return Ok(*memo.get(&u).unwrap_or(&0)),
                _ => {}
            }
            state.insert(u, 1);
            let mut max_child = 0usize;
            if let Some(nexts) = adj.get(&u) {
                for &v in nexts {
                    let d = dfs(v, adj, state, memo)? + 1;
                    if d > MAX_COMBINATOR_DEPTH {
                        return Err(GestureError::DepthExceeded);
                    }
                    max_child = max_child.max(d);
                }
            }
            state.insert(u, 2);
            memo.insert(u, max_child);
            Ok(max_child)
        }

        for &id in self.recognizers.keys() {
            dfs(id, &adj, &mut state, &mut memo_depth)?;
        }
        Ok(())
    }

    /// Number of currently active pointer contacts.
    pub fn active_contact_count(&self) -> usize {
        self.contacts.len()
    }

    /// Whether recognizer `id` is currently active (`Began` or `Changed`).
    pub fn is_active(&self, id: GestureId) -> bool {
        self.recognizers
            .get(&id)
            .is_some_and(|r| r.state.is_active())
    }

    /// Current timestamp of the arena in seconds.
    pub fn now(&self) -> f64 {
        self.last_time_s
    }

    /// Minimum pending deadline across `LongPress`, `Tap`, and `Sequence::OnFirstEnded` (`P1`).
    pub fn next_deadline(&self) -> Option<f64> {
        let mut best: Option<f64> = None;
        let mut consider = |t: f64| {
            best = Some(best.map_or(t, |cur| cur.min(t)));
        };
        for rec in self.recognizers.values() {
            if self.disabled_nodes.contains(&rec.node) {
                continue;
            }
            match (&rec.spec, &rec.spec_state, rec.state) {
                (
                    GestureSpec::LongPress { min_duration_s, .. },
                    SpecState::LongPress {
                        down_time_s: Some(dt),
                        ..
                    },
                    RecState::Possible,
                ) => consider(dt + min_duration_s),
                (
                    GestureSpec::Tap {
                        max_duration_s,
                        required_taps,
                        max_tap_gap_s,
                        ..
                    },
                    SpecState::Tap {
                        down_time_s,
                        last_up_time_s,
                        taps_completed,
                        ..
                    },
                    RecState::Possible,
                ) => {
                    if let Some(dt) = *down_time_s {
                        consider(dt + max_duration_s);
                    } else if *taps_completed > 0 && *taps_completed < *required_taps {
                        if let Some(ut) = *last_up_time_s {
                            consider(ut + max_tap_gap_s);
                        }
                    }
                }
                _ => {}
            }
        }
        for seq in &self.sequences {
            if let Some(dl) = seq.awaiting_deadline {
                consider(dl);
            }
        }
        best
    }

    /// Computes the native delegate arbitration decision for `(gesture_id, scroller_axes)` (`E14`).
    pub fn scroll_arbitration(
        &self,
        gesture_id: GestureId,
        scroller_axes: ScrollAxes,
    ) -> Option<ScrollDecision> {
        let rec = self.recognizers.get(&gesture_id)?;
        if scroller_axes == ScrollAxes::None {
            return Some(ScrollDecision {
                allow_simultaneous: false,
                require_scroll_failure: false,
                block_scroll_intercept: false,
            });
        }
        let overlaps = match (&rec.spec, scroller_axes) {
            (GestureSpec::Pan { axes, .. }, ScrollAxes::Horizontal) => {
                matches!(axes, PanAxes::Horizontal | PanAxes::Any)
            }
            (GestureSpec::Pan { axes, .. }, ScrollAxes::Vertical) => {
                matches!(axes, PanAxes::Vertical | PanAxes::Any)
            }
            (GestureSpec::Pan { .. }, ScrollAxes::Both) => true,
            (GestureSpec::Pan { .. }, ScrollAxes::None) => false,
            (GestureSpec::Pinch { .. } | GestureSpec::Rotate { .. }, _) => true,
            (GestureSpec::Tap { .. } | GestureSpec::LongPress { .. }, _) => false,
        };
        let decision = match rec.scroll {
            ScrollPolicy::YieldToScroll => ScrollDecision {
                allow_simultaneous: false,
                require_scroll_failure: overlaps,
                block_scroll_intercept: false,
            },
            ScrollPolicy::BlockScroll => ScrollDecision {
                allow_simultaneous: false,
                require_scroll_failure: false,
                block_scroll_intercept: true,
            },
            ScrollPolicy::SimultaneousWithScroll => ScrollDecision {
                allow_simultaneous: true,
                require_scroll_failure: false,
                block_scroll_intercept: false,
            },
            ScrollPolicy::DirectionalLock => ScrollDecision {
                allow_simultaneous: false,
                require_scroll_failure: false,
                block_scroll_intercept: overlaps,
            },
            ScrollPolicy::HandoffScroll => ScrollDecision {
                allow_simultaneous: overlaps,
                require_scroll_failure: false,
                block_scroll_intercept: false,
            },
        };
        Some(decision)
    }

    /// Computes the intersected 6-bit CSS `TouchAction` mask for all enabled recognizers on `node` (`D3`).
    pub fn touch_action_for_node(&self, node: u64) -> TouchAction {
        if self.disabled_nodes.contains(&node) {
            return TouchAction::AUTO;
        }
        let mut mask = TouchAction::AUTO;
        for rec in self.recognizers.values() {
            if rec.node != node {
                continue;
            }
            mask = mask.intersect(touch_action_for_spec(&rec.spec, rec.scroll));
        }
        mask
    }

    /// Enables or disables all recognizers on `node`. Disabling cancels active recognizers exact-once.
    pub fn set_node_enabled(&mut self, node: u64, enabled: bool) -> Vec<GestureEvent> {
        if enabled {
            self.disabled_nodes.remove(&node);
            return Vec::new();
        }
        self.disabled_nodes.insert(node);
        let ids: Vec<GestureId> = self
            .recognizers
            .values()
            .filter(|r| r.node == node)
            .map(|r| r.id)
            .collect();
        let now_s = self.last_time_s;
        let mut out = Vec::new();
        for id in ids {
            self.cancel_or_fail_recognizer(id, now_s, &mut out);
        }
        out
    }

    /// Detaches `node`, cancelling active recognizers exact-once, failing waiters, and removing all recognizers on `node`.
    pub fn detach_node(&mut self, node: u64) -> Vec<GestureEvent> {
        self.disabled_nodes.remove(&node);
        let ids: Vec<GestureId> = self
            .recognizers
            .values()
            .filter(|r| r.node == node)
            .map(|r| r.id)
            .collect();
        let now_s = self.last_time_s;
        let mut out = Vec::new();
        for id in ids {
            out.extend(self.unregister(id, now_s));
        }
        out
    }

    /// Cancels every active recognizer and clears pending timed waits exact-once (`E6`).
    pub fn interrupt_all(&mut self, now_s: f64) -> Result<Vec<GestureEvent>, GestureError> {
        validate_time(now_s, self.last_time_s)?;
        self.last_time_s = now_s;
        let ids: Vec<GestureId> = self.recognizers.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            self.cancel_or_fail_recognizer(id, now_s, &mut out);
        }
        self.contacts.clear();
        for rec in self.recognizers.values_mut() {
            rec.retired.clear();
            rec.reset_cycle();
        }
        for seq in &mut self.sequences {
            seq.unlocked = false;
            seq.awaiting_deadline = None;
        }
        Ok(out)
    }

    /// Advances the arena clock to `now_s`, firing `LongPress` activations and `Tap`/`Sequence` deadlines (`P1`).
    pub fn advance(&mut self, now_s: f64) -> Result<Vec<GestureEvent>, GestureError> {
        validate_time(now_s, self.last_time_s)?;
        self.last_time_s = now_s;
        let mut out = Vec::new();
        if self.next_deadline().is_none_or(|dl| now_s < dl) {
            return Ok(out);
        }

        // 1. Expire Sequence OnFirstEnded windows.
        for seq in &mut self.sequences {
            if let Some(dl) = seq.awaiting_deadline {
                if now_s >= dl {
                    seq.unlocked = false;
                    seq.awaiting_deadline = None;
                }
            }
        }

        // 2. Expire Tap down-durations and inter-tap gaps -> Failed (unblocking RequireFailure waiters).
        let ids: Vec<GestureId> = self.recognizers.keys().copied().collect();
        let mut newly_failed = Vec::new();
        for id in &ids {
            let expired = match self.recognizers.get(id) {
                Some(rec) if rec.state == RecState::Possible => {
                    match (&rec.spec, &rec.spec_state) {
                        (
                            GestureSpec::Tap {
                                max_duration_s,
                                required_taps,
                                max_tap_gap_s,
                                ..
                            },
                            SpecState::Tap {
                                down_time_s,
                                last_up_time_s,
                                taps_completed,
                                ..
                            },
                        ) => {
                            down_time_s.is_some_and(|dt| now_s >= dt + max_duration_s)
                                || (*taps_completed > 0
                                    && *taps_completed < *required_taps
                                    && last_up_time_s.is_some_and(|ut| now_s >= ut + max_tap_gap_s))
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            if expired {
                self.fail_recognizer(*id, &mut newly_failed);
            }
        }
        self.flush_waiters_for_failed(&newly_failed, now_s, &mut out);

        // 3. Activate qualifying LongPress recognizers.
        let mut qualified = Vec::new();
        for id in &ids {
            let ready = match self.recognizers.get(id) {
                Some(rec)
                    if rec.state == RecState::Possible
                        && !self.disabled_nodes.contains(&rec.node) =>
                {
                    match (&rec.spec, &rec.spec_state) {
                        (
                            GestureSpec::LongPress { min_duration_s, .. },
                            SpecState::LongPress {
                                down_time_s: Some(dt),
                                ..
                            },
                        ) => now_s >= dt + min_duration_s && self.sequence_allows(*id),
                        _ => false,
                    }
                }
                _ => false,
            };
            if ready {
                qualified.push(*id);
            }
        }
        self.activate_qualified(&qualified, now_s, &mut out);
        self.reset_ready_recognizers();
        Ok(out)
    }
}

mod step;

fn touch_action_for_spec(spec: &GestureSpec, scroll: ScrollPolicy) -> TouchAction {
    match scroll {
        ScrollPolicy::YieldToScroll | ScrollPolicy::SimultaneousWithScroll => match spec {
            GestureSpec::Tap { required_taps, .. } if *required_taps >= 2 => {
                TouchAction::MANIPULATION
            }
            GestureSpec::Pinch { .. } | GestureSpec::Rotate { .. } => {
                TouchAction::from_bits(TouchAction::PAN_X | TouchAction::PAN_Y)
            }
            _ => TouchAction::AUTO,
        },
        ScrollPolicy::BlockScroll => match spec {
            GestureSpec::Pan {
                axes: PanAxes::Any, ..
            }
            | GestureSpec::Pinch { .. }
            | GestureSpec::Rotate { .. } => TouchAction::NONE,
            GestureSpec::Pan { .. } => TouchAction::from_bits(TouchAction::PINCH_ZOOM),
            GestureSpec::Tap { required_taps, .. } if *required_taps >= 2 => {
                TouchAction::MANIPULATION
            }
            _ => TouchAction::NONE,
        },
        ScrollPolicy::DirectionalLock | ScrollPolicy::HandoffScroll => match spec {
            GestureSpec::Pan {
                axes: PanAxes::Horizontal,
                ..
            } => TouchAction::from_bits(TouchAction::PAN_Y | TouchAction::PINCH_ZOOM),
            GestureSpec::Pan {
                axes: PanAxes::Vertical,
                ..
            } => TouchAction::from_bits(TouchAction::PAN_X | TouchAction::PINCH_ZOOM),
            GestureSpec::Pan {
                axes: PanAxes::Any, ..
            } => TouchAction::from_bits(TouchAction::PINCH_ZOOM),
            GestureSpec::Pinch { .. } | GestureSpec::Rotate { .. } => {
                TouchAction::from_bits(TouchAction::PAN_X | TouchAction::PAN_Y)
            }
            GestureSpec::Tap { required_taps, .. } if *required_taps >= 2 => {
                TouchAction::MANIPULATION
            }
            _ => TouchAction::AUTO,
        },
    }
}

fn ordered_pair(a: GestureId, b: GestureId) -> (GestureId, GestureId) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn validate_time(time_s: f64, last_time_s: f64) -> Result<(), GestureError> {
    if !time_s.is_finite() || time_s < 0.0 {
        return Err(GestureError::InvalidSample("time_s must be finite >= 0"));
    }
    if time_s < last_time_s {
        return Err(GestureError::InvalidSample(
            "time_s went backwards relative to arena clock",
        ));
    }
    Ok(())
}

fn validate_sample(sample: &PointerSample, last_time_s: f64) -> Result<(), GestureError> {
    validate_time(sample.time_s, last_time_s)?;
    if !sample.x.is_finite() || !sample.y.is_finite() {
        return Err(GestureError::InvalidSample(
            "pointer x/y must be finite coordinates",
        ));
    }
    if sample.edge.leading.is_nan()
        || sample.edge.trailing.is_nan()
        || sample.edge.leading < 0.0
        || sample.edge.trailing < 0.0
    {
        return Err(GestureError::InvalidSample(
            "edge distances must be non-NaN >= 0",
        ));
    }
    Ok(())
}

fn hypot(dx: f64, dy: f64) -> f64 {
    libm::hypot(dx, dy)
}

/// Principal-value angle wrapping into `(-π, π]`.
pub(crate) fn wrap_pi(delta: f64) -> f64 {
    let mut d =
        (delta + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    if d <= -std::f64::consts::PI {
        d += std::f64::consts::TAU;
    }
    d
}
