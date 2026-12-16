//! Session-scoped [`GestureRuntime`] driving [`GestureProgram`] bindings over [`Engine`] (`LLP 1215.001`).

use crate::engine::{Change, Engine, HoldEnd, HoldToken, TransformHold};
use crate::gesture::arena::GestureArena;
use crate::gesture::commit::{GestureCommit, GestureCommitKind};
use crate::gesture::dsl::{add_relations, parse_gesture_dsl, GestureClause, GestureDsl};
use crate::gesture::program::{
    clamp_velocity, domain_floors, eval_scalar_bounds, mask_and_clamp_velocity, rubber_band_inv,
    scale_rubber_band, scale_rubber_band_inv, select_detent, CommitDirection, CrossingDirection,
    GestureProgram, GestureProgramEvent, HapticCue, HapticThreshold, InputChannel, ReleaseRule,
    SingleProgram, TransferBounds, TransformProgram,
};
use crate::gesture::types::{
    GestureError, GestureEvent, GestureEventKind, GestureId, GesturePayload, GestureSpec, PanAxes,
    PlatformFeel, PointerSample, ProgramId, ScrollPolicy, TouchAction,
};
use crate::property::{Property, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HapticSide {
    Below,
    Neutral,
    Above,
}

#[derive(Debug, Clone)]
struct SchmittTracker {
    thresholds: Vec<HapticThreshold>,
    sides: Vec<HapticSide>,
}

impl SchmittTracker {
    fn new(thresholds: &[HapticThreshold], start: f64) -> Self {
        let sides = thresholds
            .iter()
            .map(|t| {
                if start < t.value - t.hysteresis {
                    HapticSide::Below
                } else if start > t.value + t.hysteresis {
                    HapticSide::Above
                } else {
                    HapticSide::Neutral
                }
            })
            .collect();
        Self {
            thresholds: thresholds.to_vec(),
            sides,
        }
    }

    fn update(&mut self, prev: f64, x: f64, node: u64) -> Vec<HapticCue> {
        let mut crossed: Vec<(f64, HapticCue)> = Vec::new();
        for (t, side) in self.thresholds.iter().zip(self.sides.iter_mut()) {
            let h = t.hysteresis;
            match *side {
                HapticSide::Below => {
                    if x >= t.value {
                        if matches!(
                            t.direction,
                            CrossingDirection::Rising | CrossingDirection::Both
                        ) {
                            crossed
                                .push(((t.value - prev).abs(), HapticCue { node, kind: t.kind }));
                        }
                        *side = if x > t.value + h {
                            HapticSide::Above
                        } else {
                            HapticSide::Neutral
                        };
                    }
                }
                HapticSide::Above => {
                    if x <= t.value {
                        if matches!(
                            t.direction,
                            CrossingDirection::Falling | CrossingDirection::Both
                        ) {
                            crossed
                                .push(((t.value - prev).abs(), HapticCue { node, kind: t.kind }));
                        }
                        *side = if x < t.value - h {
                            HapticSide::Below
                        } else {
                            HapticSide::Neutral
                        };
                    }
                }
                HapticSide::Neutral => {
                    if x < t.value - h {
                        *side = HapticSide::Below;
                    } else if x > t.value + h {
                        *side = HapticSide::Above;
                    }
                }
            }
        }
        crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
        crossed.into_iter().map(|(_, cue)| cue).collect()
    }
}

#[derive(Debug, Clone)]
struct ActiveSingle {
    token: HoldToken,
    caught_value: Value,
    caught_scalar: f64,
    origin_scalar: f64,
    began_input: [f64; 2],
    last_presented_scalar: f64,
    dyn_clamp_min: f64,
    dyn_clamp_max: f64,
    haptics: SchmittTracker,
}

#[derive(Debug, Clone)]
struct ActiveTransform {
    pair: TransformHold,
    rotate_token: Option<HoldToken>,
    caught_translate: Value,
    caught_scale: f64,
    anchor_translate: [f64; 2],
    anchor_scale: f64,
    anchor_focal: [f64; 2],
    last_pan_tr: [f64; 2],
    last_pinch_scale: f64,
    last_rotate_rad: f64,
    pan_active: bool,
    pinch_active: bool,
    rotate_active: bool,
    cur_translate: [f64; 2],
    cur_scale: f64,
    cur_rotate_deg: f64,
}

#[derive(Debug, Clone)]
enum RegisteredProgram {
    Single {
        id: ProgramId,
        gesture_id: GestureId,
        program: SingleProgram,
        active: Option<ActiveSingle>,
    },
    TransformPair {
        id: ProgramId,
        pan_id: GestureId,
        pinch_id: GestureId,
        rotate_id: Option<GestureId>,
        program: TransformProgram,
        active: Option<ActiveTransform>,
    },
    Recognizer {
        id: ProgramId,
        gesture_id: GestureId,
        node: u64,
        active: Option<HoldToken>,
    },
}

/// Session-scoped runtime combining [`GestureArena`] and [`GestureProgram`] sessions
/// over an [`Engine`] (`LLP 1215.001`).
#[derive(Debug, Clone, Default)]
pub struct GestureRuntime {
    arena: GestureArena,
    next_program_id: u32,
    programs: BTreeMap<ProgramId, RegisteredProgram>,
    by_gesture: BTreeMap<GestureId, ProgramId>,
    feel: Option<PlatformFeel>,
    reorder: super::reorder::ReorderSession,
}

impl GestureRuntime {
    /// Creates an empty session-scoped gesture runtime.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configures per-platform default touch feel (slop, spring, deceleration horizon).
    pub fn set_platform_feel(&mut self, feel: PlatformFeel) {
        self.feel = Some(feel);
    }

    /// Returns the active platform feel profile, if configured.
    pub fn platform_feel(&self) -> Option<PlatformFeel> {
        self.feel
    }

    /// Returns the primary [`GestureId`] backing `pid`, if registered.
    pub fn primary_gesture_id(&self, pid: ProgramId) -> Option<GestureId> {
        match self.programs.get(&pid)? {
            RegisteredProgram::Single { gesture_id, .. }
            | RegisteredProgram::Recognizer { gesture_id, .. } => Some(*gesture_id),
            RegisteredProgram::TransformPair { pan_id, .. } => Some(*pan_id),
        }
    }

    /// Returns `(min_detent, max_detent)` when `node` declares a vertical detent sheet with
    /// `ScrollPolicy::HandoffScroll` (`LLP 1215.002` D2).
    pub fn handoff_detent_bounds(&self, node: u64) -> Option<(f64, f64)> {
        self.programs.values().find_map(|reg| match reg {
            RegisteredProgram::Single { program, .. }
                if program.node == node
                    && program.channel == InputChannel::PanY
                    && program.scroll == ScrollPolicy::HandoffScroll =>
            {
                match &program.release {
                    ReleaseRule::SnapDetents { detents, .. } if !detents.is_empty() => {
                        Some((detents[0], *detents.last().unwrap()))
                    }
                    _ => None,
                }
            }
            _ => None,
        })
    }

    /// Borrows the underlying [`GestureArena`].
    pub fn arena(&self) -> &GestureArena {
        &self.arena
    }

    /// Mutably borrows the underlying [`GestureArena`].
    pub fn arena_mut(&mut self) -> &mut GestureArena {
        &mut self.arena
    }

    /// Parses a declarative `gesture="..."` DSL string (`LLP 1215.002` D1) and registers
    /// all contained programs, standalone recognizers, and combinators on `node`.
    ///
    /// Returns the registered [`ProgramId`]s in declaration order. Fails closed without
    /// mutating the runtime if parsing or validation fails.
    pub fn register_dsl(&mut self, node: u64, dsl: &str) -> Result<Vec<ProgramId>, GestureError> {
        let parsed = parse_gesture_dsl(dsl)?;
        let program = self.next_program_id;
        let gesture = self.arena.next_gesture_id;
        self.register_clauses(node, parsed).inspect_err(|_| {
            // New IDs have no contacts or holds until registration returns.
            while self.next_program_id > program {
                self.programs.remove(&ProgramId(self.next_program_id));
                self.next_program_id -= 1;
            }
            while self.arena.next_gesture_id > gesture {
                let id = GestureId(self.arena.next_gesture_id);
                self.by_gesture.remove(&id);
                self.arena.unregister(id, self.arena.now());
                self.arena.next_gesture_id -= 1;
            }
        })
    }

    fn register_clauses(
        &mut self,
        node: u64,
        parsed: GestureDsl,
    ) -> Result<Vec<ProgramId>, GestureError> {
        let mut program_ids = Vec::with_capacity(parsed.clauses.len());
        let mut clause_gids = Vec::with_capacity(parsed.clauses.len());

        for clause in parsed.clauses {
            let (pid, gid) = match clause {
                GestureClause::Program(prog) => {
                    let pid = self.register(prog.with_node(node))?;
                    let gid = self.primary_gesture_id(pid).expect("registered program");
                    (pid, gid)
                }
                GestureClause::Recognizer { mut spec, scroll } => {
                    if let Some(feel) = self.feel {
                        match &mut spec {
                            GestureSpec::Pan { min_distance, .. } => {
                                *min_distance = min_distance.max(feel.slop);
                            }
                            GestureSpec::Tap { max_slop, .. } => {
                                *max_slop = max_slop.max(feel.slop);
                            }
                            _ => {}
                        }
                    }
                    let next = self
                        .next_program_id
                        .checked_add(1)
                        .ok_or(GestureError::RecognizerLimitExceeded)?;
                    let gid = self.arena.register(node, spec, scroll)?;
                    self.next_program_id = next;
                    let pid = ProgramId(next);
                    self.by_gesture.insert(gid, pid);
                    self.programs.insert(
                        pid,
                        RegisteredProgram::Recognizer {
                            id: pid,
                            gesture_id: gid,
                            node,
                            active: None,
                        },
                    );
                    (pid, gid)
                }
            };
            program_ids.push(pid);
            clause_gids.push(gid);
        }

        add_relations(&mut self.arena, &parsed.relations, &clause_gids)?;
        Ok(program_ids)
    }

    /// Registers a validated [`GestureProgram`] and creates its backing recognizer(s) in `GestureArena`.
    pub fn register(&mut self, program: GestureProgram) -> Result<ProgramId, GestureError> {
        self.register_program(program, false)
    }

    /// A photo handle owns translation and scale. Its samples are relative to the untransformed photo centre.
    pub fn register_photo_drag(&mut self, node: u64) -> Result<ProgramId, GestureError> {
        self.register_program(
            GestureProgram::photo_transform(
                node,
                [0.0; 2],
                f32::from_bits(1) as f64,
                f32::MAX as f64,
            ),
            true,
        )
    }

    fn register_program(
        &mut self,
        program: GestureProgram,
        clipped_photo: bool,
    ) -> Result<ProgramId, GestureError> {
        program.validate()?;
        let next = self
            .next_program_id
            .checked_add(1)
            .ok_or(GestureError::RecognizerLimitExceeded)?;
        let pid = ProgramId(next);
        match program {
            GestureProgram::Single(mut p) => {
                let mut spec = match p.channel {
                    InputChannel::PanX => GestureSpec::pan(PanAxes::Horizontal),
                    InputChannel::PanY => GestureSpec::pan(PanAxes::Vertical),
                    InputChannel::PanXY => GestureSpec::pan(PanAxes::Any),
                    InputChannel::PinchScale => GestureSpec::pinch(),
                    InputChannel::RotateRadians => GestureSpec::rotate(),
                };
                if let Some(feel) = self.feel {
                    if let GestureSpec::Pan { min_distance, .. } = &mut spec {
                        *min_distance = feel.slop;
                    }
                    if p.spring.is_none() {
                        p.spring = Some(feel.spring);
                    }
                    if let ReleaseRule::SnapDetents {
                        projection_tau_s, ..
                    } = &mut p.release
                    {
                        *projection_tau_s = feel.deceleration_tau_s;
                    }
                }
                let gid = self.arena.register(p.node, spec, p.scroll)?;
                self.next_program_id = next;
                self.by_gesture.insert(gid, pid);
                self.programs.insert(
                    pid,
                    RegisteredProgram::Single {
                        id: pid,
                        gesture_id: gid,
                        program: p,
                        active: None,
                    },
                );
            }
            GestureProgram::TransformPair(mut p) => {
                let mut pan_spec = GestureSpec::pan(PanAxes::Any);
                if let GestureSpec::Pan {
                    min_distance,
                    max_pointers,
                    ..
                } = &mut pan_spec
                {
                    *max_pointers = 2;
                    if let Some(feel) = self.feel {
                        *min_distance = feel.slop;
                    }
                }
                if clipped_photo {
                    // The handle's release action owns the settled transform.
                    p.spring = None;
                } else if let Some(feel) = self.feel {
                    p.spring = p.spring.or(Some(feel.spring));
                }
                let (pan_id, pinch_id, rotate_id) =
                    self.arena
                        .register_photo_pair(p.node, pan_spec, p.scroll, clipped_photo)?;
                self.next_program_id = next;
                for id in [Some(pan_id), Some(pinch_id), rotate_id]
                    .into_iter()
                    .flatten()
                {
                    self.by_gesture.insert(id, pid);
                }
                self.programs.insert(
                    pid,
                    RegisteredProgram::TransformPair {
                        id: pid,
                        pan_id,
                        pinch_id,
                        rotate_id,
                        program: p,
                        active: None,
                    },
                );
            }
        }
        Ok(pid)
    }

    /// Unregisters one program, cancelling any active hold cleanly.
    pub fn unregister(&mut self, id: ProgramId, engine: &mut Engine) -> Vec<GestureProgramEvent> {
        let mut out = Vec::new();
        let now_s = self.arena.now().max(engine.now());
        let Some(reg) = self.programs.remove(&id) else {
            return out;
        };
        match reg {
            RegisteredProgram::Single {
                gesture_id,
                program,
                active,
                ..
            } => {
                self.by_gesture.remove(&gesture_id);
                let _ = self.arena.unregister(gesture_id, now_s);
                if let Some(a) = active {
                    let _ = engine.end_hold(a.token, now_s, HoldEnd::Cancel);
                    out.push(GestureProgramEvent::Lifecycle {
                        program_id: id,
                        node: program.node,
                        property: program.property,
                        kind: GestureEventKind::Cancelled,
                        committed_target: None,
                        committed: false,
                        velocity: [0.0, 0.0],
                    });
                }
            }
            RegisteredProgram::TransformPair {
                pan_id,
                pinch_id,
                rotate_id,
                program,
                active,
                ..
            } => {
                for id in [Some(pan_id), Some(pinch_id), rotate_id]
                    .into_iter()
                    .flatten()
                {
                    self.by_gesture.remove(&id);
                    let _ = self.arena.unregister(id, now_s);
                }
                if let Some(a) = active {
                    cancel_transform_pair(engine, a.pair, a.rotate_token, now_s);
                    out.push(GestureProgramEvent::Lifecycle {
                        program_id: id,
                        node: program.node,
                        property: Property::Translate,
                        kind: GestureEventKind::Cancelled,
                        committed_target: None,
                        committed: false,
                        velocity: [0.0, 0.0],
                    });
                }
            }
            RegisteredProgram::Recognizer {
                gesture_id,
                node,
                active,
                ..
            } => {
                self.by_gesture.remove(&gesture_id);
                let _ = self.arena.unregister(gesture_id, now_s);
                if let Some(tok) = active {
                    let _ = engine.end_hold(tok, now_s, HoldEnd::Cancel);
                    out.push(GestureProgramEvent::Lifecycle {
                        program_id: id,
                        node,
                        property: Property::Translate,
                        kind: GestureEventKind::Cancelled,
                        committed_target: None,
                        committed: false,
                        velocity: [0.0, 0.0],
                    });
                }
            }
        }
        out
    }

    /// Cancels and removes every program registered on `node` (`E6`).
    pub fn detach_node(&mut self, node: u64, engine: &mut Engine) -> Vec<GestureProgramEvent> {
        let pids: Vec<ProgramId> = self
            .programs
            .iter()
            .filter(|(_, p)| match p {
                RegisteredProgram::Single { program, .. } => program.node == node,
                RegisteredProgram::TransformPair { program, .. } => program.node == node,
                RegisteredProgram::Recognizer { node: n, .. } => *n == node,
            })
            .map(|(id, _)| *id)
            .collect();
        let mut out = Vec::new();
        for pid in pids {
            out.extend(self.unregister(pid, engine));
        }
        let _ = self.arena.detach_node(node);
        out
    }

    /// Cancels active sessions on `node` without removing registrations.
    pub fn cancel_node(&mut self, node: u64, engine: &mut Engine) -> Vec<GestureProgramEvent> {
        let events = self.arena.set_node_enabled(node, false);
        let _ = self.arena.set_node_enabled(node, true);
        let mut out = Vec::new();
        for ev in events {
            let _ = self.apply_arena_event(ev, engine, &mut out);
        }
        out
    }

    /// Returns the intersected CSS `TouchAction` for `node`.
    pub fn touch_action_for_node(&self, node: u64) -> TouchAction {
        self.arena.touch_action_for_node(node)
    }

    /// Borrows the session-scoped drag-to-reorder engine (`LLP 1215.004`).
    pub fn reorder(&self) -> &super::reorder::ReorderSession {
        &self.reorder
    }

    /// Mutably borrows the session-scoped drag-to-reorder engine (`LLP 1215.004`).
    pub fn reorder_mut(&mut self) -> &mut super::reorder::ReorderSession {
        &mut self.reorder
    }

    /// Returns the minimum pending arena or reorder deadline, or `None` at rest (`P1`).
    pub fn next_deadline(&self) -> Option<f64> {
        match (self.arena.next_deadline(), self.reorder.next_deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Steps a `Down` sample with `hit_chain` and drives matching Gesture Programs against `engine`.
    pub fn step_down(
        &mut self,
        sample: PointerSample,
        hit_chain: &[u64],
        engine: &mut Engine,
    ) -> Result<Vec<GestureProgramEvent>, GestureError> {
        let arena_events = self.arena.step_down(sample, hit_chain)?;
        let mut out = Vec::new();
        for ev in arena_events {
            self.apply_arena_event(ev, engine, &mut out)?;
        }
        Ok(out)
    }

    /// Steps a `Move`/`Up`/`Cancel`/`LostCapture` sample against `engine`.
    pub fn step(
        &mut self,
        sample: PointerSample,
        engine: &mut Engine,
    ) -> Result<Vec<GestureProgramEvent>, GestureError> {
        let arena_events = self.arena.step(sample)?;
        let mut out = Vec::new();
        for ev in arena_events {
            self.apply_arena_event(ev, engine, &mut out)?;
        }
        Ok(out)
    }

    /// Advances the arena clock and processes any triggered timer gestures against `engine`.
    pub fn advance(
        &mut self,
        now_s: f64,
        engine: &mut Engine,
    ) -> Result<Vec<GestureProgramEvent>, GestureError> {
        let arena_events = self.arena.advance(now_s)?;
        let mut out = Vec::new();
        for ev in arena_events {
            self.apply_arena_event(ev, engine, &mut out)?;
        }
        out.extend(self.reorder.advance(now_s, engine));
        Ok(out)
    }

    /// Returns all nodes currently registered with a `Property::Height` `GestureProgram`.
    pub fn height_program_nodes(&self) -> Vec<u64> {
        self.programs
            .values()
            .filter_map(|p| match p {
                RegisteredProgram::Single { program, .. }
                    if program.property == Property::Height =>
                {
                    Some(program.node)
                }
                _ => None,
            })
            .collect()
    }

    fn apply_arena_event(
        &mut self,
        ev: GestureEvent,
        engine: &mut Engine,
        out: &mut Vec<GestureProgramEvent>,
    ) -> Result<(), GestureError> {
        let Some(&pid) = self.by_gesture.get(&ev.gesture_id) else {
            return Ok(());
        };
        let now_s = ev.time_s.max(engine.now());
        let reg = self.programs.get_mut(&pid).expect("indexed program");
        match reg {
            RegisteredProgram::Single {
                id,
                program,
                active,
                ..
            } => apply_single_event(*id, program, active, ev, now_s, engine, out),
            RegisteredProgram::TransformPair {
                id,
                pan_id,
                pinch_id,
                rotate_id,
                program,
                active,
            } => apply_transform_event(
                *id,
                *pan_id,
                *pinch_id,
                *rotate_id,
                program,
                active,
                ev,
                now_s,
                &self.arena,
                engine,
                out,
            ),
            RegisteredProgram::Recognizer {
                id, node, active, ..
            } => super::commit::apply_recognizer_event(*id, *node, active, ev, now_s, engine, out),
        }
    }
}

fn apply_single_event(
    pid: ProgramId,
    program: &SingleProgram,
    active: &mut Option<ActiveSingle>,
    ev: GestureEvent,
    now_s: f64,
    engine: &mut Engine,
    out: &mut Vec<GestureProgramEvent>,
) -> Result<(), GestureError> {
    let raw_input = extract_channel_input(program.channel, program.property, ev.payload);
    match ev.kind {
        GestureEventKind::Began => {
            if engine.value(program.node, program.property).is_none() {
                if let Some(seed) = program.initial_value {
                    engine.advance(now_s)?;
                    engine.observe(Change {
                        node: program.node,
                        property: program.property,
                        value: seed,
                        velocity: None,
                    })?;
                } else {
                    return Err(GestureError::UnobservedSlot {
                        node: program.node,
                        property: program.property,
                    });
                }
            }
            let Some(start) = engine.begin_hold(program.node, program.property, now_s, None)?
            else {
                return Err(GestureError::UnobservedSlot {
                    node: program.node,
                    property: program.property,
                });
            };
            let caught_scalar = read_bound_scalar(program.property, program.channel, start.value);
            let committed_rest = matches!(
                program.release,
                ReleaseRule::CommitThreshold {
                    committed_target: Some(_),
                    threshold,
                    ..
                } if caught_scalar.abs() >= threshold
            );
            let (dyn_clamp_min, dyn_clamp_max) = match program.bounds {
                TransferBounds::Clamp { min, max } => {
                    (min.min(caught_scalar), max.max(caught_scalar))
                }
                TransferBounds::RubberBand { min, max, .. } if committed_rest => {
                    (min.min(caught_scalar), max.max(caught_scalar))
                }
                TransferBounds::RubberBand { min, max, .. } => (min, max),
                TransferBounds::Unbounded => (f64::NEG_INFINITY, f64::INFINITY),
            };
            let origin_scalar = match program.bounds {
                TransferBounds::RubberBand { resistance, .. } => {
                    rubber_band_inv(caught_scalar, dyn_clamp_min, dyn_clamp_max, resistance)
                }
                _ => caught_scalar,
            };
            let haptics = SchmittTracker::new(&program.haptics, caught_scalar);
            *active = Some(ActiveSingle {
                token: start.token,
                caught_value: start.value,
                caught_scalar,
                origin_scalar,
                began_input: raw_input,
                last_presented_scalar: caught_scalar,
                dyn_clamp_min,
                dyn_clamp_max,
                haptics,
            });
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: program.property,
                kind: GestureEventKind::Began,
                committed_target: None,
                committed: false,
                velocity: [0.0, 0.0],
            });
            out.push(GestureProgramEvent::Present {
                program_id: pid,
                node: program.node,
                property: program.property,
                value: start.value,
            });
            emit_companions(pid, program, caught_scalar, now_s, engine, out);
        }
        GestureEventKind::Changed => {
            let Some(a) = active.as_mut() else {
                return Ok(());
            };
            let dx = (raw_input[0] - a.began_input[0]) * program.input_scale;
            let dy = (raw_input[1] - a.began_input[1]) * program.input_scale;
            let next_val = if program.channel == InputChannel::PanXY {
                Value::four(
                    a.caught_value.x + dx,
                    a.caught_value.y + dy,
                    a.caught_value.z,
                    a.caught_value.w,
                )
            } else {
                let presented = eval_scalar_bounds(
                    a.caught_scalar,
                    a.origin_scalar,
                    dx,
                    program.bounds,
                    program.property,
                    &mut a.dyn_clamp_min,
                    &mut a.dyn_clamp_max,
                );
                let cues = a
                    .haptics
                    .update(a.last_presented_scalar, presented, program.node);
                a.last_presented_scalar = presented;
                for cue in cues {
                    out.push(GestureProgramEvent::Haptic(cue));
                }
                patch_bound_scalar(program.property, program.channel, a.caught_value, presented)
            };
            let _ = engine.update_hold(a.token, now_s, next_val)?;
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: program.property,
                kind: GestureEventKind::Changed,
                committed_target: None,
                committed: false,
                velocity: [0.0, 0.0],
            });
            out.push(GestureProgramEvent::Present {
                program_id: pid,
                node: program.node,
                property: program.property,
                value: next_val,
            });
            if program.channel != InputChannel::PanXY {
                emit_companions(pid, program, a.last_presented_scalar, now_s, engine, out);
            }
        }
        GestureEventKind::Ended => {
            let Some(a) = active.take() else {
                return Ok(());
            };
            // Measure post-transfer presented velocity directly from Engine's hold tracker!
            let held_v = engine.hold_velocity(a.token, now_s).unwrap_or(Value::ZERO);
            let vel_value = mask_and_clamp_velocity(program.property, program.channel, held_v);
            let scalar_v = read_bound_scalar(program.property, program.channel, vel_value);

            let (new_scalar_target, committed, commit_kind) = match &program.release {
                ReleaseRule::ReturnToRest => {
                    let commit = if program.property == Property::Height {
                        Some(GestureCommitKind::HeightRelease {
                            height: a.last_presented_scalar.clamp(0.0, f32::MAX as f64),
                            velocity: scalar_v,
                        })
                    } else {
                        None
                    };
                    (None, false, commit)
                }
                ReleaseRule::SnapDetents {
                    detents,
                    projection_tau_s,
                } => {
                    let chosen = select_detent(
                        a.last_presented_scalar,
                        scalar_v,
                        *projection_tau_s,
                        detents,
                    );
                    let commit = if program.property == Property::Height {
                        Some(GestureCommitKind::HeightRelease {
                            height: chosen.clamp(0.0, f32::MAX as f64),
                            velocity: scalar_v,
                        })
                    } else {
                        Some(GestureCommitKind::DetentRelease {
                            target: chosen,
                            velocity: scalar_v,
                        })
                    };
                    (Some(chosen), true, commit)
                }
                ReleaseRule::CommitThreshold {
                    threshold,
                    direction,
                    projection_tau_s,
                    committed_target,
                    rest_target,
                } => {
                    let projected = a.last_presented_scalar + scalar_v * *projection_tau_s;
                    let did_commit = match direction {
                        CommitDirection::Positive => projected >= *threshold,
                        CommitDirection::Negative => projected <= -*threshold,
                        CommitDirection::Either => projected.abs() >= *threshold,
                    };
                    if did_commit {
                        let signed_target = match direction {
                            CommitDirection::Either => {
                                committed_target.map(|t| projected.signum() * t.abs())
                            }
                            CommitDirection::Negative => {
                                committed_target.map(|t| if t > 0.0 { -t } else { t })
                            }
                            CommitDirection::Positive => *committed_target,
                        };
                        let commit = if program.property == Property::Translate {
                            let is_right = match direction {
                                CommitDirection::Positive => true,
                                CommitDirection::Negative => false,
                                CommitDirection::Either => projected >= 0.0,
                            };
                            Some(if is_right {
                                GestureCommitKind::SwipeRight
                            } else {
                                GestureCommitKind::SwipeLeft
                            })
                        } else {
                            None
                        };
                        (signed_target, true, commit)
                    } else {
                        (*rest_target, false, None)
                    }
                }
            };

            // Preflight before updating Engine target atomically!
            let committed_val = if let Some(target_scalar) = new_scalar_target {
                let base_target = engine
                    .target(program.node, program.property)
                    .unwrap_or(a.caught_value);
                let target_val = patch_bound_scalar(
                    program.property,
                    program.channel,
                    base_target,
                    target_scalar,
                );
                if engine.has_hold(a.token)
                    && now_s >= engine.now()
                    && target_val.fits(program.property)
                {
                    engine.advance(now_s)?;
                    engine.observe(Change {
                        node: program.node,
                        property: program.property,
                        value: target_val,
                        velocity: None,
                    })?;
                    Some(target_val)
                } else {
                    None
                }
            } else {
                None
            };

            let _ = engine.end_hold_with_fallback(
                a.token,
                now_s,
                HoldEnd::Release {
                    velocity: vel_value,
                },
                program.spring,
            )?;
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: program.property,
                kind: GestureEventKind::Ended,
                committed_target: committed_val,
                committed,
                velocity: [vel_value.x, vel_value.y],
            });
            if let Some(kind) = commit_kind {
                let commit = GestureCommit {
                    node: program.node,
                    kind,
                };
                if commit.is_valid() {
                    out.push(GestureProgramEvent::Commit(commit));
                }
            }
        }
        GestureEventKind::Cancelled => {
            let Some(a) = active.take() else {
                return Ok(());
            };
            let _ = engine.end_hold(a.token, now_s, HoldEnd::Cancel)?;
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: program.property,
                kind: GestureEventKind::Cancelled,
                committed_target: None,
                committed: false,
                velocity: [0.0, 0.0],
            });
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_transform_event(
    pid: ProgramId,
    pan_id: GestureId,
    pinch_id: GestureId,
    rotate_id: Option<GestureId>,
    program: &TransformProgram,
    active: &mut Option<ActiveTransform>,
    ev: GestureEvent,
    now_s: f64,
    arena: &GestureArena,
    engine: &mut Engine,
    out: &mut Vec<GestureProgramEvent>,
) -> Result<(), GestureError> {
    let is_pan = ev.gesture_id == pan_id;
    let is_pinch = ev.gesture_id == pinch_id;
    let is_rotate = Some(ev.gesture_id) == rotate_id;
    if !is_pan && !is_pinch && !is_rotate {
        return Ok(());
    }
    match ev.kind {
        GestureEventKind::Began => {
            if active.is_none() {
                if engine.value(program.node, Property::Translate).is_none() {
                    return Err(GestureError::UnobservedSlot {
                        node: program.node,
                        property: Property::Translate,
                    });
                }
                if engine.value(program.node, Property::Scale).is_none() {
                    return Err(GestureError::UnobservedSlot {
                        node: program.node,
                        property: Property::Scale,
                    });
                }
                let Some(pair) = engine.begin_transform_hold(program.node, now_s, None)? else {
                    return Err(GestureError::UnobservedSlot {
                        node: program.node,
                        property: Property::Translate,
                    });
                };
                let (rotate_token, r_deg) = if rotate_id.is_some()
                    && engine.value(program.node, Property::Rotate).is_some()
                {
                    engine
                        .begin_hold(program.node, Property::Rotate, now_s, None)?
                        .map_or((None, 0.0), |h| (Some(h.token), h.value.x))
                } else {
                    (None, 0.0)
                };
                let t = pair.translate().value;
                let s = pair.scale().value.x;
                let s = if rotate_id.is_some() { s.max(1e-4) } else { s };
                let focal = match ev.payload {
                    GesturePayload::Pan { x, y, .. } => [x, y],
                    // The first move past slop already changes both span and midpoint.
                    GesturePayload::Pinch { focal, .. } => {
                        arena.pinch_anchor(pinch_id).unwrap_or(focal)
                    }
                    GesturePayload::Rotate { focal, .. } => focal,
                    _ => program.center,
                };
                let last_rotate_rad = match ev.payload {
                    GesturePayload::Rotate { rotation_rad, .. } => rotation_rad,
                    _ => 0.0,
                };
                *active = Some(ActiveTransform {
                    pair,
                    rotate_token,
                    caught_translate: t,
                    caught_scale: s,
                    anchor_translate: [t.x, t.y],
                    anchor_scale: s,
                    anchor_focal: focal,
                    last_pan_tr: [0.0, 0.0],
                    last_pinch_scale: 1.0,
                    last_rotate_rad,
                    pan_active: is_pan,
                    pinch_active: is_pinch,
                    rotate_active: is_rotate,
                    cur_translate: [t.x, t.y],
                    cur_scale: s,
                    cur_rotate_deg: r_deg,
                });
                out.push(GestureProgramEvent::Lifecycle {
                    program_id: pid,
                    node: program.node,
                    property: Property::Translate,
                    kind: GestureEventKind::Began,
                    committed_target: None,
                    committed: false,
                    velocity: [0.0, 0.0],
                });
                out.push(GestureProgramEvent::Present {
                    program_id: pid,
                    node: program.node,
                    property: Property::Translate,
                    value: t,
                });
                out.push(GestureProgramEvent::Present {
                    program_id: pid,
                    node: program.node,
                    property: Property::Scale,
                    value: Value::scalar(s),
                });
            } else if let Some(a) = active.as_mut() {
                // Additional recognizer joined: re-anchor focal/translate/scale/rotate cleanly.
                a.anchor_translate = a.cur_translate;
                a.anchor_scale = a.cur_scale;
                if is_pan {
                    a.pan_active = true;
                    if let GesturePayload::Pan {
                        x, y, translation, ..
                    } = ev.payload
                    {
                        a.anchor_focal = [x, y];
                        a.last_pan_tr = translation;
                    }
                }
                if is_pinch {
                    a.pinch_active = true;
                    if let GesturePayload::Pinch { focal, scale, .. } = ev.payload {
                        a.anchor_focal = focal;
                        a.last_pinch_scale = scale;
                    }
                }
                if is_rotate {
                    a.rotate_active = true;
                    if let GesturePayload::Rotate {
                        focal,
                        rotation_rad,
                        ..
                    } = ev.payload
                    {
                        a.anchor_focal = focal;
                        a.last_rotate_rad = rotation_rad;
                    }
                }
            }
        }
        GestureEventKind::Changed => {
            let Some(a) = active.as_mut() else {
                return Ok(());
            };
            match ev.payload {
                GesturePayload::Pan { translation, .. } => {
                    let dx = translation[0] - a.last_pan_tr[0];
                    let dy = translation[1] - a.last_pan_tr[1];
                    a.last_pan_tr = translation;
                    a.cur_translate[0] += dx;
                    a.cur_translate[1] += dy;
                    a.anchor_translate = a.cur_translate;
                    a.anchor_focal[0] += dx;
                    a.anchor_focal[1] += dy;
                }
                GesturePayload::Pinch { focal, scale, .. } => {
                    let ratio = (scale / a.last_pinch_scale.max(1e-6)).max(1e-6);
                    a.last_pinch_scale = scale;
                    let (next_scale, k) = if rotate_id.is_none() {
                        let next =
                            (a.cur_scale * ratio).clamp(program.min_scale, program.max_scale);
                        (next, next / a.cur_scale)
                    } else {
                        let next = scale_rubber_band(
                            scale_rubber_band_inv(
                                a.cur_scale,
                                program.min_scale,
                                program.max_scale,
                                program.scale_resistance,
                            ) * ratio,
                            program.min_scale,
                            program.max_scale,
                            program.scale_resistance,
                        );
                        (next, next / a.cur_scale.max(1e-6))
                    };
                    // Focal-point coupling using post-rubber-band scale ratio k.
                    let fx = focal[0] - program.center[0];
                    let fy = focal[1] - program.center[1];
                    let afx = a.anchor_focal[0] - program.center[0];
                    let afy = a.anchor_focal[1] - program.center[1];
                    a.cur_translate = [
                        fx - k * (afx - a.cur_translate[0]),
                        fy - k * (afy - a.cur_translate[1]),
                    ];
                    a.cur_scale = next_scale;
                    a.anchor_focal = focal;
                }
                GesturePayload::Rotate {
                    focal,
                    rotation_rad,
                    ..
                } => {
                    let d_rad = rotation_rad - a.last_rotate_rad;
                    a.last_rotate_rad = rotation_rad;
                    a.cur_rotate_deg += d_rad.to_degrees();
                    let fx = focal[0] - program.center[0];
                    let fy = focal[1] - program.center[1];
                    let (sin_r, cos_r) = d_rad.sin_cos();
                    let vx = a.cur_translate[0] - fx;
                    let vy = a.cur_translate[1] - fy;
                    a.cur_translate = [fx + vx * cos_r - vy * sin_r, fy + vx * sin_r + vy * cos_r];
                    if let Some(r_tok) = a.rotate_token {
                        let r_val = Value::scalar(a.cur_rotate_deg);
                        let _ = engine.update_hold(r_tok, now_s, r_val)?;
                        out.push(GestureProgramEvent::Present {
                            program_id: pid,
                            node: program.node,
                            property: Property::Rotate,
                            value: r_val,
                        });
                    }
                }
                _ => {}
            }
            let t_val = Value::four(
                a.cur_translate[0],
                a.cur_translate[1],
                a.caught_translate.z,
                a.caught_translate.w,
            );
            let s_val = Value::scalar(a.cur_scale);
            let _ = engine.update_transform_hold(a.pair, now_s, [t_val, s_val])?;
            out.push(GestureProgramEvent::Present {
                program_id: pid,
                node: program.node,
                property: Property::Translate,
                value: t_val,
            });
            out.push(GestureProgramEvent::Present {
                program_id: pid,
                node: program.node,
                property: Property::Scale,
                value: s_val,
            });
        }
        GestureEventKind::Ended => {
            let Some(a) = active.as_mut() else {
                return Ok(());
            };
            if is_pan {
                a.pan_active = false;
            }
            if is_pinch {
                a.pinch_active = false;
            }
            if is_rotate {
                a.rotate_active = false;
            }
            if a.pan_active || a.pinch_active || a.rotate_active {
                // Surviving gesture continues smoothly; re-anchor.
                a.anchor_translate = a.cur_translate;
                a.anchor_scale = a.cur_scale;
                return Ok(());
            }
            let a = active.take().unwrap();
            let t_tok = a.pair.translate().token;
            let s_tok = a.pair.scale().token;
            let tv = clamp_velocity(engine.hold_velocity(t_tok, now_s).unwrap_or(Value::ZERO));
            let sv = clamp_velocity(engine.hold_velocity(s_tok, now_s).unwrap_or(Value::ZERO));
            let clamped_scale = a.cur_scale.clamp(program.min_scale, program.max_scale);
            let (tx, ty) = match program.pan_bounds {
                Some([x0, x1, y0, y1]) => (
                    a.cur_translate[0].clamp(x0, x1),
                    a.cur_translate[1].clamp(y0, y1),
                ),
                None => (a.cur_translate[0], a.cur_translate[1]),
            };
            let base_t = engine
                .target(program.node, Property::Translate)
                .unwrap_or(a.caught_translate);
            let target_t = Value::four(tx, ty, base_t.z, base_t.w);
            let target_s = Value::scalar(clamped_scale);
            engine.advance(now_s)?;
            if engine.has_hold(t_tok) {
                engine.observe(Change {
                    node: program.node,
                    property: Property::Translate,
                    value: target_t,
                    velocity: None,
                })?;
                let _ = engine.end_hold_with_fallback(
                    t_tok,
                    now_s,
                    HoldEnd::Release {
                        velocity: Value::new(tv.x, tv.y),
                    },
                    program.spring,
                )?;
            }
            if engine.has_hold(s_tok) {
                engine.observe(Change {
                    node: program.node,
                    property: Property::Scale,
                    value: target_s,
                    velocity: None,
                })?;
                let _ = engine.end_hold_with_fallback(
                    s_tok,
                    now_s,
                    HoldEnd::Release {
                        velocity: Value::scalar(sv.x),
                    },
                    program.spring,
                )?;
            }
            if let Some(r_tok) = a.rotate_token.filter(|t| engine.has_hold(*t)) {
                let rv = clamp_velocity(engine.hold_velocity(r_tok, now_s).unwrap_or(Value::ZERO));
                engine.observe(Change {
                    node: program.node,
                    property: Property::Rotate,
                    value: Value::scalar(a.cur_rotate_deg),
                    velocity: None,
                })?;
                let _ = engine.end_hold_with_fallback(
                    r_tok,
                    now_s,
                    HoldEnd::Release {
                        velocity: Value::scalar(rv.x),
                    },
                    program.spring,
                )?;
            }
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: Property::Translate,
                kind: GestureEventKind::Ended,
                committed_target: Some(target_t),
                committed: true,
                velocity: [tv.x, tv.y],
            });
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: Property::Scale,
                kind: GestureEventKind::Ended,
                committed_target: Some(target_s),
                committed: true,
                velocity: [sv.x, 0.0],
            });
            let commit = GestureCommit {
                node: program.node,
                kind: GestureCommitKind::TransformRelease {
                    x: tx,
                    y: ty,
                    scale: clamped_scale,
                    vx: tv.x,
                    vy: tv.y,
                    vscale: sv.x,
                },
            };
            if commit.is_valid() {
                out.push(GestureProgramEvent::Commit(commit));
            }
        }
        GestureEventKind::Cancelled => {
            let Some(a) = active.take() else {
                return Ok(());
            };
            cancel_transform_pair(engine, a.pair, a.rotate_token, now_s);
            let _ = a.caught_scale;
            out.push(GestureProgramEvent::Lifecycle {
                program_id: pid,
                node: program.node,
                property: Property::Translate,
                kind: GestureEventKind::Cancelled,
                committed_target: None,
                committed: false,
                velocity: [0.0, 0.0],
            });
        }
    }
    Ok(())
}

fn cancel_transform_pair(
    engine: &mut Engine,
    pair: TransformHold,
    rotate_token: Option<HoldToken>,
    now_s: f64,
) {
    let t_tok = pair.translate().token;
    let s_tok = pair.scale().token;
    if engine.has_hold(t_tok) {
        let _ = engine.end_hold(t_tok, now_s, HoldEnd::Cancel);
    }
    if engine.has_hold(s_tok) {
        let _ = engine.end_hold(s_tok, now_s, HoldEnd::Cancel);
    }
    if let Some(r_tok) = rotate_token.filter(|t| engine.has_hold(*t)) {
        let _ = engine.end_hold(r_tok, now_s, HoldEnd::Cancel);
    }
}

fn emit_companions(
    pid: ProgramId,
    program: &SingleProgram,
    primary_scalar: f64,
    now_s: f64,
    engine: &mut Engine,
    out: &mut Vec<GestureProgramEvent>,
) {
    for c in &program.companions {
        let mut mapped = c.map.eval(primary_scalar);
        let (hmin, hmax) = domain_floors(c.property);
        if let Some(lo) = hmin {
            mapped = mapped.max(lo);
        }
        if let Some(hi) = hmax {
            mapped = mapped.min(hi);
        }
        let val = Value::scalar(mapped);
        if engine.value(c.node, c.property).is_some() {
            let _ = engine.advance(now_s);
            let _ = engine.observe(Change {
                node: c.node,
                property: c.property,
                value: val,
                velocity: None,
            });
        }
        out.push(GestureProgramEvent::Present {
            program_id: pid,
            node: c.node,
            property: c.property,
            value: val,
        });
    }
}

fn extract_channel_input(
    channel: InputChannel,
    property: Property,
    payload: GesturePayload,
) -> [f64; 2] {
    match (channel, payload) {
        (InputChannel::PanX, GesturePayload::Pan { translation, .. }) => [translation[0], 0.0],
        (InputChannel::PanY, GesturePayload::Pan { translation, .. }) => [translation[1], 0.0],
        (InputChannel::PanXY, GesturePayload::Pan { translation, .. }) => translation,
        (InputChannel::PinchScale, GesturePayload::Pinch { scale, .. }) => [scale - 1.0, 0.0],
        (InputChannel::RotateRadians, GesturePayload::Rotate { rotation_rad, .. }) => {
            let v = if property == Property::Rotate {
                rotation_rad * (180.0 / std::f64::consts::PI)
            } else {
                rotation_rad
            };
            [v, 0.0]
        }
        _ => [0.0, 0.0],
    }
}

fn read_bound_scalar(property: Property, channel: InputChannel, value: Value) -> f64 {
    if property == Property::Translate && channel == InputChannel::PanY {
        value.y
    } else {
        value.x
    }
}

fn patch_bound_scalar(
    property: Property,
    channel: InputChannel,
    base: Value,
    scalar: f64,
) -> Value {
    match (property, channel) {
        (Property::Translate, InputChannel::PanY) => Value::four(base.x, scalar, base.z, base.w),
        (Property::Translate, _) => Value::four(scalar, base.y, base.z, base.w),
        _ => Value::scalar(scalar),
    }
}
