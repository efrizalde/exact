//! Frame playback, enabled only by an animated model producer.

use crate::producer::models::Waiting;
use crate::{ModelAssets, Solids};
use exact_game_asset::animation::OwnedAnimatedModel;
use exact_game_asset::skeleton::{compose, Matrix};
use exact_game_asset::{Arrival, Missed, Refused};
use exact_game_clips::FrameClips;
use exact_game_clips_indexed::{sample_nodes, InPlay};
use exact_game_core::components;
use exact_game_core::math::Pose;
use exact_game_core::{Owner, Tick, ViewId};
use exact_game_render_core::{
    Changes, FrameAt, FrameData, PayloadId, Pipeline, PipelineId, Placed, Posed, Records,
    Registrar, Reported, ViewMath,
};
use std::cell::RefCell;
use std::rc::Rc;

#[path = "palette_bytes.rs"]
mod bytes;

#[path = "animate_draw.rs"]
mod draw;
#[path = "animate_upload.rs"]
mod upload;

#[path = "animate_clock.rs"]
mod clock;
use clock::ClockPair;
#[path = "socket_motion.rs"]
mod socket_motion;

#[inline(always)]
pub(crate) fn socket_models<A: Into<ModelAssets>>(
    solids: Solids,
    assets: A,
    instances: u32,
    rows: u32,
) -> Result<(Solids<crate::Animated>, AnimationState), &'static str> {
    if solids.lamps.is_some() {
        return Err("A-socket-lamps-order: call socket_models(...), then socket_lamps()");
    }
    solids.build_models(assets.into(), instances, rows, |p| {
        Rc::new(RefCell::new(socket_motion::Sockets::<true>::new(p)))
    })
}

/// The playback state left by a tick. Frames sample between the last two ticks
/// with the named sampler's loop, direction, blend remainder and fade rules.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animate(pub FrameClips);

impl From<&FrameClips> for Animate {
    fn from(clips: &FrameClips) -> Self {
        Self(*clips)
    }
}
components! { looks: [Animate] }
pub use list as animation_list;

/// The animation producer's retained state and development work readings.
#[derive(Clone)]
pub struct AnimationState(Rc<RefCell<Palettes>>, crate::ModelAssets<crate::Animated>);

/// Counts since the last reset; a row is one complete three-by-four matrix.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnimationWork {
    pub composed: u64,
    pub nodes: u64,
    pub written: u64,
    pub bytes: u64,
    pub socket_composed: u64,
    pub socket_candidates: u64,
    pub socket_pending: u64,
    pub socket_visited: u64,
    pub socket_resolved: u64,
    pub socket_written: u64,
}

struct Model {
    handle: u64,
    record: Option<OwnedAnimatedModel>,
    arrived: bool,
    rest: Vec<Matrix>,
    nodes: Vec<u32>,
    weights: u32,
}
struct Instance {
    scope: Option<ViewId>,
    owner: Owner,
    model: usize,
    clips: Option<ClockPair>,
    paired: [[u32; 3]; 2],
    error: [Option<&'static str>; 2],
    rows: Vec<Matrix>,
    revision: u64,
    sampled: Option<(u64, u32)>,
}
struct View {
    id: ViewId,
    dirty: Vec<usize>,
    marked: Vec<bool>,
    weights: u64,
    drawn: Vec<Option<(u64, u32)>>,
}
struct Palettes {
    models: Vec<Model>,
    instances: Vec<Option<Instance>>,
    keys: Vec<((Option<ViewId>, Owner), usize)>,
    free: Vec<usize>,
    playback: Vec<((Option<ViewId>, Owner), ClockPair)>,
    refused: std::collections::BTreeMap<(Option<ViewId>, Owner), (crate::ModelLook, PayloadId)>,
    playing: Vec<usize>,
    deadlines: Vec<(Option<ViewId>, usize)>,
    views: Vec<View>,
    weights: Vec<u8>,
    weight_revision: u64,
    capacity: u32,
    stride: u32,
    draw_stride: u32,
    staged: Vec<u8>,
    runs: Vec<(u64, u64)>,
    scratch: Vec<Pose>,
    pipelines: Vec<(PipelineId, PipelineId)>,
    #[cfg(debug_assertions)]
    work: AnimationWork,
    #[cfg(debug_assertions)]
    socket_retained: [usize; 2],
}

impl AnimationState {
    /// The animated catalogue's arrival and readiness handle.
    pub fn assets(&self) -> &crate::ModelAssets<crate::Animated> {
        &self.1
    }

    /// A node's model-space matrix at the frame's tick and phase, before inverse binding.
    /// Samples without writing device bytes; absent owners or nodes return none.
    pub fn node(
        &self,
        scope: Option<ViewId>,
        owner: &Owner,
        time: (Tick, f32),
        node: u32,
    ) -> Option<Matrix> {
        let mut p = self.0.borrow_mut();
        let i = p.find(scope, owner)?;
        p.evaluate(i, time);
        let instance = p.instances[i].as_ref()?;
        let model = p.models[instance.model].record.as_ref()?.view();
        (node < model.node_count()).then(|| instance.rows[node as usize])
    }
    #[cfg(debug_assertions)]
    pub fn work(&self) -> AnimationWork {
        self.0.borrow().work
    }
    #[cfg(debug_assertions)]
    pub fn socket_retained(&self) -> [usize; 2] {
        self.0.borrow().socket_retained
    }
    #[cfg(debug_assertions)]
    pub fn clear_work(&self) {
        self.0.borrow_mut().work = AnimationWork::default();
    }
}

impl Solids {
    /// Enables animated models with explicit instance and matrix-row capacities.
    /// Refuses records or instances beyond those capacities before drawing them.
    pub fn animated_models<A: Into<ModelAssets>>(
        self,
        assets: A,
        instances: u32,
        rows: u32,
    ) -> Result<(Solids<crate::Animated>, AnimationState), &'static str> {
        self.build_models(assets.into(), instances, rows, |p| p)
    }
    fn build_models(
        self,
        assets: ModelAssets,
        instances: u32,
        rows: u32,
        extension: impl FnOnce(
            Rc<RefCell<Palettes>>,
        ) -> Rc<RefCell<dyn crate::producer::models::Motion>>,
    ) -> Result<(Solids<crate::Animated>, AnimationState), &'static str> {
        self.unregistered("animated models", 0);
        let (models_count, vertices) = assets.animation_counts().ok_or("A-animate-capacity")?;
        let matrix_bytes = instances
            .checked_add(models_count)
            .and_then(|n| n.checked_mul(rows))
            .and_then(|n| n.checked_mul(48));
        let weights_bytes = vertices.checked_mul(20).and_then(|n| n.checked_add(4));
        if instances == 0
            || rows == 0
            || matrix_bytes.is_none_or(|n| n > 128 << 20)
            || weights_bytes.is_none_or(|n| n > 128 << 20)
        {
            return Err("A-animate-capacity");
        }
        let mut first = 0;
        let models = assets
            .entries()
            .into_iter()
            .map(|(handle, vertices)| {
                let weights = first;
                first += vertices;
                Model {
                    handle,
                    record: None,
                    arrived: false,
                    rest: Vec::new(),
                    nodes: Vec::new(),
                    weights,
                }
            })
            .collect();
        let palettes = Rc::new(RefCell::new(Palettes {
            models,
            instances: Vec::new(),
            keys: Vec::new(),
            free: Vec::new(),
            playback: Vec::new(),
            refused: Default::default(),
            playing: Vec::new(),
            deadlines: Vec::new(),
            views: Vec::new(),
            weights: vec![0; 4 + first as usize * 20],
            weight_revision: 1,
            capacity: instances,
            stride: rows,
            draw_stride: 0,
            staged: Vec::new(),
            runs: Vec::new(),
            scratch: Vec::new(),
            pipelines: Vec::new(),
            #[cfg(debug_assertions)]
            work: AnimationWork::default(),
            #[cfg(debug_assertions)]
            socket_retained: [0; 2],
        }));
        let assets = assets.animated(crate::Animated(extension(palettes.clone())));
        let state = AnimationState(palettes, assets.clone());
        Ok((self.moving_models(assets), state))
    }
}

impl Palettes {
    fn active(&mut self, i: usize, playing: bool) {
        let scope = self.instances[i].as_ref().expect("live instance").scope;
        let delta = match (self.playing.binary_search(&i), playing) {
            (Err(at), true) => {
                self.playing.insert(at, i);
                true
            }
            (Ok(at), false) => {
                self.playing.remove(at);
                false
            }
            _ => return,
        };
        match self.deadlines.binary_search_by_key(&scope, |s| s.0) {
            Ok(at) if delta => self.deadlines[at].1 += 1,
            Ok(at) if self.deadlines[at].1 > 1 => self.deadlines[at].1 -= 1,
            Ok(at) => {
                self.deadlines.remove(at);
            }
            Err(at) => self.deadlines.insert(at, (scope, 1)),
        }
    }
    fn find(&self, scope: Option<ViewId>, owner: &Owner) -> Option<usize> {
        self.keys
            .binary_search_by(|(k, _)| (k.0, &k.1).cmp(&(scope, owner)))
            .ok()
            .map(|i| self.keys[i].1)
    }
    fn dirty(&mut self, i: usize) {
        let Some(instance) = &self.instances[i] else {
            return;
        };
        for view in &mut self.views {
            if instance.scope.is_some_and(|id| id != view.id) {
                continue;
            }
            view.marked.resize(self.instances.len(), false);
            if !view.marked[i] {
                view.marked[i] = true;
                let at = view.dirty.binary_search(&i).unwrap_err();
                view.dirty.insert(at, i);
            }
        }
    }
    fn pair(&mut self, i: usize) {
        let instance = self.instances[i].as_mut().expect("live instance");
        instance.revision = instance.revision.wrapping_add(1);
        instance.sampled = None;
        instance.error = [None; 2];
        if instance.clips.is_some()
            && self.models[instance.model].arrived
            && self.models[instance.model].record.is_none()
        {
            instance.error = [Some("A-animate-motion"); 2];
        }
        if let Some(record) = &self.models[instance.model].record {
            let model = record.view();
            instance.rows.clone_from(&self.models[instance.model].rest);
            if let Some(clips) = instance.clips {
                if model.clip_count() == 0 {
                    instance.error = [Some("A-animate-motion"); 2];
                }
                for (side, clocks) in clips.states().into_iter().enumerate() {
                    for (n, clip) in clocks.at(0.0f32).enumerate() {
                        let index = (0..model.clip_count())
                            .find(|&i| model.clip(i).is_some_and(|c| c.id == clip.id));
                        match index {
                            None => {
                                instance.error[side].get_or_insert("A-animate-clip");
                            }
                            Some(index)
                                if model.clip(index).expect("paired clip").length
                                    != clip.length =>
                            {
                                instance.error[side] = Some("A-animate-length");
                            }
                            Some(index) => instance.paired[side][n] = index,
                        }
                    }
                }
            }
        }
        let playing = instance.error.iter().any(Option::is_none)
            && instance.clips.is_some_and(|c| c.active());
        let playing = playing && self.models[instance.model].record.is_some();
        self.active(i, playing);
        self.dirty(i);
    }
    fn evaluate(&mut self, i: usize, (tick, phase): (Tick, f32)) {
        let instance = self.instances[i].as_mut().expect("live instance");
        if instance.clips.as_mut().is_some_and(|c| c.turn(tick)) {
            instance.paired[0] = instance.paired[1];
            instance.error[0] = instance.error[1];
            instance.revision = instance.revision.wrapping_add(1);
            instance.sampled = None;
        }
        let playing = instance.error.iter().any(Option::is_none)
            && instance.clips.is_some_and(|c| c.active())
            && self.models[instance.model].record.is_some();
        self.active(i, playing);
        let instance = self.instances[i].as_mut().expect("live instance");
        let Some(clips) = instance.clips else {
            return;
        };
        let (mut clocks, mut fraction, mut side) = clips.at(phase);
        if instance.error[side].is_some() {
            (clocks, fraction, side) = clips.at(1.0);
        }
        let key = (
            instance.revision,
            clips.phase_key(if side == 1 { 1.0 } else { phase }),
        );
        if instance.sampled == Some(key) {
            return;
        }
        let Some(record) = &self.models[instance.model].record else {
            return;
        };
        let model = record.view();
        if instance.error[side].is_some() {
            instance.rows.clone_from(&self.models[instance.model].rest);
            instance.sampled = Some(key);
            self.dirty(i);
            return;
        }
        let mut entries = [None; 3];
        let mut len = 0;
        for (n, entry) in clocks.at(fraction).enumerate() {
            entries[n] = Some(InPlay {
                clip: model.clip(instance.paired[side][n]).expect("paired clip"),
                position: entry.position,
                weight: entry.weight,
            });
            len += 1;
        }
        let mut playing = [entries[0].expect("playback has a clip"); 3];
        for i in 0..len {
            playing[i] = entries[i].expect("resolved clip");
        }
        self.scratch
            .resize(model.node_count() as usize, Pose::IDENTITY);
        let (worlds, palette) = instance.rows.split_at_mut(model.node_count() as usize);
        let result = sample_nodes(model, &playing[..len], 0, &mut self.scratch)
            .and_then(|_| compose(model, &self.scratch, worlds, palette));
        if result.is_err() {
            instance.error[side] = Some("A-animate-values");
            instance.rows.clone_from(&self.models[instance.model].rest);
        }
        instance.sampled = Some(key);
        #[cfg(debug_assertions)]
        {
            self.work.composed += u64::from(model.joint_count());
            self.work.nodes += u64::from(model.node_count());
        }
        self.dirty(i);
    }
}

impl crate::producer::models::Motion for Palettes {
    fn sockets(&self) -> bool {
        false
    }
    fn admit(&self, a: &mut Arrival, digest: u64, bytes: Vec<u8>) -> Result<(), Missed> {
        a.animated_record(digest, bytes)
    }
    fn open(&mut self, handle: u64, bytes: Vec<u8>) -> Result<Vec<u8>, Refused> {
        let i = self
            .models
            .binary_search_by_key(&handle, |m| m.handle)
            .map_err(|_| Refused::Absent)?;
        if bytes[5] == 1 {
            self.models[i].arrived = true;
            for n in 0..self.instances.len() {
                if self.instances[n].as_ref().is_some_and(|s| s.model == i) {
                    self.pair(n);
                }
            }
            return Ok(bytes);
        }
        let owner = OwnedAnimatedModel::read(bytes)?;
        let model = owner.view();
        let rows = model.node_count() + model.joint_count();
        if rows > self.stride {
            return Err(Refused::AnimationRows);
        }
        let mut rest = vec![Matrix::IDENTITY; rows as usize];
        self.scratch
            .resize(model.node_count() as usize, Pose::IDENTITY);
        sample_nodes(model, &[], 0, &mut self.scratch)?;
        let (worlds, palette) = rest.split_at_mut(model.node_count() as usize);
        compose(model, &self.scratch, worlds, palette)?;
        for p in 0..model.geometry.counts()[2] {
            let binding = model.binding(p).ok_or(Refused::Index)?;
            if binding.weights == u32::MAX {
                continue;
            }
            let part = model.geometry.part(p).ok_or(Refused::Index)?;
            for v in 0..part.vertices[1] {
                let weight = model.weights(binding.weights + v).ok_or(Refused::Index)?;
                let at = 4 + (self.models[i].weights + part.vertices[0] + v) as usize * 20;
                self.weights[at..at + 4].copy_from_slice(&weight.joints);
                for (n, value) in weight.weights.into_iter().enumerate() {
                    self.weights[at + 4 + n * 4..at + 8 + n * 4]
                        .copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        self.models[i].nodes = (0..model.node_count())
            .filter(|&node| {
                (0..model.geometry.counts()[2]).any(|part| {
                    let binding = model.binding(part).expect("checked binding");
                    binding.weights == u32::MAX && binding.node == node
                })
            })
            .collect();
        self.draw_stride = self
            .draw_stride
            .max(self.models[i].nodes.len() as u32 + model.joint_count());
        self.weights[..4].copy_from_slice(&self.draw_stride.to_le_bytes());
        self.staged.resize(
            (self.capacity as usize + self.models.len()) * self.draw_stride as usize * 48,
            0,
        );
        let geometry =
            u32::from_le_bytes(owner.bytes()[8..12].try_into().expect("checked header")) as usize;
        let bytes = owner.bytes()[40..40 + geometry].to_vec();
        self.models[i].record = Some(owner);
        self.models[i].arrived = true;
        self.models[i].rest = rest;
        self.weight_revision = self.weight_revision.wrapping_add(1);
        for n in 0..self.instances.len() {
            if self.instances[n].as_ref().is_some_and(|s| s.model == i) {
                self.pair(n);
            }
        }
        Ok(bytes)
    }
    fn material(&self, handle: u64, part: usize, bytes: &mut [u8]) {
        let i = self
            .models
            .binary_search_by_key(&handle, |m| m.handle)
            .expect("catalogued model");
        let Some(owner) = &self.models[i].record else {
            return;
        };
        let model = owner.view();
        let binding = model.binding(part as u32).expect("checked binding");
        let values = [
            self.models[i]
                .nodes
                .iter()
                .position(|&node| node == binding.node)
                .unwrap_or(0) as f32,
            self.models[i].nodes.len() as f32,
            if binding.weights == u32::MAX {
                -1.0
            } else {
                self.models[i].weights as f32
            },
            0.0,
        ];
        for (i, value) in values.into_iter().enumerate() {
            bytes[64 + i * 4..68 + i * 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.look::<Animate>();
        r.report_rejections();
        r.deadline();
        r.frame_buffer(
            12,
            (u64::from(self.capacity) + self.models.len() as u64) * u64::from(self.stride) * 48,
            exact_gpu_device::Stages::Vertex,
        );
        r.frame_buffer(
            13,
            self.weights.len().max(20) as u64,
            exact_gpu_device::Stages::Vertex,
        );
    }
    fn pipeline(&mut self, r: &mut Registrar<'_>, mut p: Pipeline) -> PipelineId {
        let original = r.pipeline(p.clone());
        if p.vertex == "model_vertex" {
            p.vertex = "animated_vertex".into();
            p.fragment = Some(
                draw::fragment(p.fragment.as_deref().unwrap_or("lit_depth"), p.cull_back).into(),
            );
            p.cull_back = false;
            self.pipelines.push((original, r.pipeline(p)));
        }
        original
    }
    fn pick(&self, original: PipelineId, handle: u64) -> PipelineId {
        if self
            .models
            .binary_search_by_key(&handle, |m| m.handle)
            .is_ok_and(|i| self.models[i].record.is_some())
        {
            self.pipelines
                .iter()
                .find(|p| p.0 == original)
                .map_or(original, |p| p.1)
        } else {
            original
        }
    }
    #[cfg(not(exact_baked_shaders))]
    fn text(&self, text: &mut String) {
        draw::text(text);
    }
    fn defer(
        &mut self,
        slot: u32,
        scope: Option<ViewId>,
        owner: &Owner,
        look: &crate::ModelLook,
        payload: PayloadId,
    ) {
        if slot >= self.capacity {
            self.refused
                .insert((scope, owner.clone()), (look.clone(), payload));
        }
    }
    fn retry(&mut self) -> Option<Waiting> {
        self.free.last()?;
        self.refused.pop_first()
    }
    fn row(&mut self, scope: Option<ViewId>, owner: &Owner, model: Option<u64>) -> Option<u32> {
        let key = (scope, owner.clone());
        let at = self.keys.binary_search_by(|(k, _)| k.cmp(&key));
        self.refused.remove(&key);
        let Some(handle) = model else {
            if let Ok(at) = at {
                let i = self.keys.remove(at).1;
                self.active(i, false);
                self.instances[i] = None;
                self.free.push(i);
                for view in &mut self.views {
                    view.dirty.retain(|&queued| queued != i);
                    if let Some(drawn) = view.drawn.get_mut(i) {
                        *drawn = None;
                    }
                    if let Some(marked) = view.marked.get_mut(i) {
                        *marked = false;
                    }
                }
            }
            return None;
        };
        let model = self
            .models
            .binary_search_by_key(&handle, |m| m.handle)
            .expect("catalogued model");
        let changed = at.is_err();
        let i = match at {
            Ok(at) => self.keys[at].1,
            Err(at) => {
                if self.free.is_empty() && self.instances.len() >= self.capacity as usize {
                    return Some(self.capacity + model as u32);
                }
                let i = self.free.pop().unwrap_or(self.instances.len());
                if i == self.instances.len() {
                    self.instances.push(None);
                }
                self.instances[i] = Some(Instance {
                    scope,
                    owner: owner.clone(),
                    model,
                    clips: self
                        .playback
                        .binary_search_by(|(k, _)| k.cmp(&key))
                        .ok()
                        .map(|n| self.playback[n].1),
                    paired: [[0; 3]; 2],
                    error: [None; 2],
                    rows: self.models[model].rest.clone(),
                    revision: 0,
                    sampled: None,
                });
                self.keys.insert(at, (key, i));
                i
            }
        };
        let instance = self.instances[i].as_mut().expect("live instance");
        if changed || instance.model != model {
            instance.model = model;
            self.pair(i);
        }
        Some(i as u32)
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, value) in c.of::<Animate>() {
            let key = (out.view(), owner.clone());
            let clips = value.map(|v| v.0);
            match (self.playback.binary_search_by(|(k, _)| k.cmp(&key)), clips) {
                (Ok(n), Some(clips)) => self.playback[n].1.set(clips, c.tick(), c.starts_over()),
                (Err(n), Some(clips)) => self
                    .playback
                    .insert(n, (key.clone(), ClockPair::new(clips, c.tick()))),
                (Ok(n), None) => {
                    self.playback.remove(n);
                }
                _ => {}
            }
            let clips = self
                .playback
                .binary_search_by(|(k, _)| k.cmp(&key))
                .ok()
                .map(|n| self.playback[n].1);
            if let Some(i) = self.find(out.view(), owner) {
                let instance = self.instances[i].as_mut().expect("live instance");
                if instance.clips != clips {
                    instance.clips = clips;
                    self.pair(i);
                }
            }
        }
    }
    fn frame(&mut self, at: &FrameAt, out: &mut FrameData<'_>) {
        draw::frame(self, at, out);
    }
    fn until(&self, view: ViewId) -> Option<Tick> {
        [None, Some(view)]
            .into_iter()
            .any(|scope| self.deadlines.binary_search_by_key(&scope, |s| s.0).is_ok())
            .then_some(Tick(u64::MAX))
            .or_else(|| {
                self.views
                    .iter()
                    .find(|v| v.id == view && !v.dirty.is_empty())
                    .map(|_| Tick(u64::MAX))
            })
    }
    fn forget(&mut self, view: ViewId) {
        self.views.retain(|v| v.id != view);
    }
    fn report(
        &mut self,
        handle: u64,
        part: usize,
        posed: &Posed<'_>,
        at: (Option<ViewId>, (Tick, f32)),
        view: &ViewMath,
    ) -> Option<Option<Placed>> {
        draw::report(self, handle, part, posed, at, view)
    }
    fn refusals(&mut self, out: &mut Reported<'_>) {
        self.report_refusals(out, |_| false);
    }
}

impl Palettes {
    fn report_refusals(
        &self,
        out: &mut Reported<'_>,
        socket: impl Fn(&(Option<ViewId>, Owner)) -> bool,
    ) {
        let scope = out.view();
        if scope.is_none() {
            out.capacity(
                "A-animate-capacity",
                self.keys.len(),
                self.instances.len(),
                self.capacity,
                self.refused.len(),
            );
        }
        for key @ (view, owner) in self.refused.keys() {
            if *view == scope && !socket(key) {
                out.reject(owner, "A-animate-capacity");
            }
        }
        for s in self.instances.iter().flatten().filter(|s| s.scope == scope) {
            let (tick, phase) = out.frame_time();
            let side = s.clips.map_or(1, |mut clips| {
                if clips.turn(tick) {
                    1
                } else {
                    clips.at(phase).2
                }
            });
            if let Some(code) = s.error[side].and(s.error[1]) {
                out.reject(&s.owner, code);
            }
        }
    }
}
