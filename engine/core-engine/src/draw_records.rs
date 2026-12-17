//! Per-node Canvas 2D draw record tracking for [`CoreDrawing`].
#![cfg(all(exact_canvas_draw, feature = "canvas-draw", not(exact_core_no_std)))]

use super::drawing::{Door, DrawingCapability};
use exact_canvas::list;
use exact_engine_api::{
    CanvasDrawing, DrawBox, DrawCause, DrawEnvironment, DrawFailure, DrawIdentity, DrawList,
    DrawRequest, DrawStamp, Reply, Verdict,
};
use exact_plan::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Stable mounted Canvas identity `(host_node, mount_generation)`.
pub(super) type CanvasKey = (u32, u32);

/// Arguments evaluated for one mounted canvas in the session that owns it.
#[derive(Clone, PartialEq)]
pub struct CanvasBinding {
    pub node: u32,
    pub generation: u32,
    pub name: String,
    pub names: Vec<String>,
    pub values: Vec<Value>,
}

impl CanvasBinding {
    fn key(&self) -> CanvasKey {
        (self.node, self.generation)
    }
}

#[derive(Default)]
pub(super) struct DrawRecords {
    records: HashMap<CanvasKey, Record>,
    geometry: BTreeSet<CanvasKey>,
    due: BTreeSet<CanvasKey>,
    retry: BTreeSet<CanvasKey>,
    room: usize,
    ready: BTreeSet<CanvasKey>,
    cleared: BTreeSet<CanvasKey>,
    rescaling: bool,
    retirements: Vec<u64>,
    #[cfg(exact_canvas_images)]
    mounting: BTreeSet<CanvasKey>,
    dark: Option<bool>,
    sequence: u64,
    #[cfg(exact_app_calls)]
    waiting: BTreeMap<String, BTreeSet<CanvasKey>>,
    #[cfg(debug_assertions)]
    pub(super) counts: [usize; 7],
    #[cfg(debug_assertions)]
    pub(super) visits: [usize; 3],
    #[cfg(debug_assertions)]
    pub(super) seed_scan: bool,
}

struct Record {
    inputs: CanvasBinding,
    content: Option<DrawBox>,
    environment: DrawEnvironment,
    mounted: f64,
    cause: DrawCause,
    version: u64,
    recorder: u64,
    reset: bool,
    pending: bool,
    #[cfg(exact_canvas_images)]
    first_draw: bool,
    list: Option<DrawList>,
    failure: Option<DrawFailure>,
    gradients: Vec<u32>,
    #[cfg(exact_app_calls)]
    waiting: Option<String>,
    #[cfg(exact_app_calls)]
    resource_stamp: u64,
}

impl Record {
    fn new(inputs: CanvasBinding, mounted: f64) -> Self {
        Self {
            inputs,
            mounted,
            content: None,
            environment: DrawEnvironment::default(),
            cause: DrawCause::Mount,
            version: 0,
            recorder: 0,
            reset: true,
            pending: false,
            #[cfg(exact_canvas_images)]
            first_draw: true,
            list: None,
            failure: None,
            gradients: vec![],
            #[cfg(exact_app_calls)]
            waiting: None,
            #[cfg(exact_app_calls)]
            resource_stamp: 0,
        }
    }

    fn retire(&mut self, retired: &mut Vec<u64>) {
        if self.recorder != 0 {
            retired.push(std::mem::take(&mut self.recorder));
        }
        self.reset = true;
        self.gradients.clear();
    }

    fn invalidate(&mut self, cause: DrawCause, retired: &mut Vec<u64>) {
        if self.pending || self.list.is_some() || cause == DrawCause::Geometry {
            self.retire(retired);
        }
        self.cause = cause;
        self.version = 0;
        self.pending = false;
        self.list = None;
        self.failure = None;
    }

    fn identity(&self, session: u64, incarnation: &DrawStamp, key: CanvasKey) -> DrawIdentity {
        DrawIdentity {
            session,
            incarnation: incarnation.clone(),
            node: self.inputs.node,
            generation: key.1,
            version: self.version,
        }
    }
}

impl DrawRecords {
    pub(super) fn observe(&mut self, live: Vec<CanvasBinding>, now_ms: f64) {
        let live_keys: BTreeSet<CanvasKey> = live.iter().map(CanvasBinding::key).collect();
        let gone: Vec<CanvasKey> = self
            .records
            .keys()
            .copied()
            .filter(|k| !live_keys.contains(k))
            .collect();
        for key in gone {
            self.remove(key);
        }
        for update in live {
            let key = update.key();
            #[cfg(debug_assertions)]
            {
                self.counts[1] += 1;
            }
            if let Some(record) = self.records.get_mut(&key) {
                if record.inputs == update {
                    continue;
                }
                record.invalidate(DrawCause::Arguments, &mut self.retirements);
                record.inputs = update;
                self.retry.remove(&key);
                self.ready.remove(&key);
            } else {
                self.records.insert(key, Record::new(update, now_ms));
                self.geometry.insert(key);
            }
            self.schedule(key);
        }
    }

    fn schedule(&mut self, key: CanvasKey) {
        #[cfg(exact_app_calls)]
        if self.records[&key].waiting.is_some() {
            return;
        }
        self.due.insert(key);
    }

    #[cfg(exact_app_calls)]
    pub(super) fn wake(&mut self, resources: BTreeSet<String>) {
        for resource in resources {
            for key in self.waiting.remove(&resource).into_iter().flatten() {
                if let Some(record) = self.records.get_mut(&key) {
                    record.waiting = None;
                    self.due.insert(key);
                }
            }
        }
    }

    fn remove(&mut self, key: CanvasKey) {
        if let Some(mut record) = self.records.remove(&key) {
            record.retire(&mut self.retirements);
            #[cfg(exact_app_calls)]
            if let Some(resource) = record.waiting.take() {
                if let Some(keys) = self.waiting.get_mut(&resource) {
                    keys.remove(&key);
                }
            }
            self.geometry.remove(&key);
            self.due.remove(&key);
            self.retry.remove(&key);
            self.ready.remove(&key);
            self.cleared.remove(&key);
            #[cfg(exact_canvas_images)]
            self.mounting.remove(&key);
        }
    }

    pub(super) fn laid_out(
        &mut self,
        dark: bool,
        mut read: impl FnMut(CanvasKey) -> Option<(DrawBox, DrawEnvironment)>,
    ) {
        if self.dark.replace(dark).is_some_and(|old| old != dark) {
            #[cfg(debug_assertions)]
            {
                self.counts[0] += self.records.len();
            }
            self.geometry.extend(self.records.keys().copied());
        }
        #[cfg(debug_assertions)]
        if self.seed_scan {
            self.geometry.extend(self.records.keys().copied());
        }
        let keys: Vec<CanvasKey> = self.records.keys().copied().collect();
        for key in keys {
            if let Some((content, environment)) = read(key) {
                self.update_inputs(key, content, environment);
            } else {
                self.remove(key);
            }
        }
        self.geometry.clear();
    }

    fn update_inputs(
        &mut self,
        key: CanvasKey,
        content: DrawBox,
        environment: DrawEnvironment,
    ) -> bool {
        let record = self.records.get_mut(&key).expect("tracked canvas");
        let moved = record.content != Some(content);
        if !moved && record.environment == environment {
            return false;
        }
        if record.content.is_some() {
            let cause = if moved {
                self.cleared.insert(key);
                DrawCause::Geometry
            } else {
                DrawCause::Style
            };
            if record.environment.p3 != environment.p3 {
                record.retire(&mut self.retirements);
            }
            record.invalidate(cause, &mut self.retirements);
            self.ready.remove(&key);
            self.retry.remove(&key);
        }
        record.content = Some(content);
        record.environment = environment;
        self.schedule(key);
        true
    }

    pub(super) fn check_layout(
        &mut self,
        key: CanvasKey,
        inputs: Option<(DrawBox, DrawEnvironment)>,
    ) -> Result<(), Verdict> {
        let (content, environment) = inputs.ok_or(Verdict::OwnerGone)?;
        if self.update_inputs(key, content, environment) {
            return Err(Verdict::StaleGeneration);
        }
        Ok(())
    }

    pub(super) fn take(
        &mut self,
        session: u64,
        incarnation: &DrawStamp,
        scale: f64,
        time_ms: f64,
        #[cfg(exact_app_calls)] resources: &super::draw_resources::Resources,
    ) -> Result<Vec<DrawRequest<DrawingCapability>>, String> {
        let mut out = Vec::new();
        let room = std::mem::take(&mut self.room);
        let retry = std::iter::from_fn(|| self.retry.pop_first()).take(room);
        for key in retry.chain(std::mem::take(&mut self.due)) {
            #[cfg(debug_assertions)]
            {
                self.counts[3] += 1;
            }
            let Some(record) = self.records.get_mut(&key) else {
                continue;
            };
            #[cfg(exact_app_calls)]
            {
                let (stamp, blocking) = resources.status(&record.inputs.name);
                if let Some(resource) = blocking {
                    self.waiting
                        .entry(resource.to_owned())
                        .or_default()
                        .insert(key);
                    record.waiting = Some(resource.to_owned());
                    #[cfg(exact_canvas_images)]
                    self.mounting.remove(&key);
                    continue;
                }
                record.resource_stamp = stamp;
            }
            let Some(content) = record.content else {
                continue;
            };
            if (f64::from(content.width) * scale).round() < 1.
                || (f64::from(content.height) * scale).round() < 1.
            {
                #[cfg(exact_canvas_images)]
                self.mounting.remove(&key);
                continue;
            }
            self.sequence = self
                .sequence
                .checked_add(1)
                .ok_or("draw versions exhausted; reopen the session")?;
            record.version = self.sequence;
            if record.recorder == 0 {
                record.recorder = record.version;
            }
            record.pending = true;
            #[cfg(exact_canvas_images)]
            if record.first_draw {
                self.mounting.insert(key);
            }
            let identity = record.identity(session, incarnation, key);
            out.push(DrawRequest {
                capability: DrawingCapability(Door::Draw(identity.clone())),
                identity,
                surface: record.inputs.name.clone(),
                args: Value::list(record.inputs.values.clone()).to_bytes(),
                names: record.inputs.names.clone(),
                content,
                environment: record.environment,
                scale,
                time_ms,
                mounted_ms: record.mounted,
                cause: record.cause,
                recorder: record.recorder,
            });
        }
        #[cfg(debug_assertions)]
        {
            self.counts[4] += out.len();
        }
        Ok(out)
    }

    pub(super) fn queue_room(&mut self, room: usize) {
        self.room = room;
    }

    pub(super) fn retirements(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.retirements)
    }

    pub(super) fn surface_by_node(&self, node: u32) -> Option<&str> {
        self.records
            .iter()
            .find(|((n, _), _)| *n == node)
            .map(|(_, record)| record.inputs.name.as_str())
    }

    pub(super) fn failure_by_node(&self, node: u32) -> Option<&DrawFailure> {
        self.records
            .iter()
            .find(|((n, _), _)| *n == node)
            .and_then(|(_, record)| record.failure.as_ref())
    }

    pub(super) fn check(&self, key: CanvasKey, version: u64) -> Result<(), Verdict> {
        let record = self.records.get(&key).ok_or(Verdict::OwnerGone)?;
        if record.version != version {
            return Err(Verdict::StaleGeneration);
        }
        if !record.pending {
            return Err(Verdict::Consumed);
        }
        Ok(())
    }

    #[cfg(exact_app_calls)]
    pub(super) fn check_resources(
        &mut self,
        key: CanvasKey,
        resources: &super::draw_resources::Resources,
    ) -> Result<(), Verdict> {
        let record = self.records.get_mut(&key).expect("checked draw identity");
        let (stamp, blocking) = resources.status(&record.inputs.name);
        if record.resource_stamp == stamp && blocking.is_none() {
            return Ok(());
        }
        record.invalidate(DrawCause::Arguments, &mut self.retirements);
        self.ready.remove(&key);
        self.retry.remove(&key);
        self.schedule(key);
        Err(Verdict::StaleGeneration)
    }

    pub(super) fn deliver_checked(&mut self, key: CanvasKey, reply: Reply) -> Verdict {
        #[cfg(debug_assertions)]
        {
            self.counts[5] += 1;
        }
        let record = self.records.get_mut(&key).expect("checked draw identity");
        record.pending = false;
        let (result, verdict) = match reply {
            Reply::Drawn(result) => {
                let mut verdict = Verdict::Accepted;
                let checked = result.and_then(|drawing| {
                    for bytes in &drawing.lists {
                        list::check(bytes, &mut record.gradients).map_err(|error| {
                            verdict = Verdict::CommitRefused;
                            DrawFailure::Unavailable(format!("invalid canvas list: {error}"))
                        })?;
                    }
                    Ok(drawing)
                });
                (checked, verdict)
            }
            _ => (
                Err(DrawFailure::Unavailable(
                    "use a draw reply for a draw capability".into(),
                )),
                Verdict::CommitRefused,
            ),
        };
        #[cfg(exact_canvas_images)]
        if !matches!(result, Err(DrawFailure::Full)) {
            self.mounting.remove(&key);
            record.first_draw = false;
        }
        match result {
            Ok(drawing) => {
                record.failure = None;
                record.list = Some(drawing);
                self.ready.insert(key);
            }
            Err(DrawFailure::Full) => {
                self.retry.insert(key);
            }
            Err(failure) => {
                record.retire(&mut self.retirements);
                if verdict == Verdict::Accepted {
                    record.list = Some(DrawList {
                        lists: Vec::new(),
                        wants_frame: false,
                    });
                    self.ready.insert(key);
                }
                record.failure = Some(failure);
            }
        }
        verdict
    }

    #[cfg(exact_canvas_images)]
    pub(super) fn mounting(&self) -> bool {
        !self.mounting.is_empty()
    }

    pub(super) fn ready(&self) -> bool {
        !self.ready.is_empty() || !self.cleared.is_empty()
    }

    pub(super) fn publish(
        &mut self,
        session: u64,
        incarnation: &DrawStamp,
        scale: f64,
        revision: u64,
    ) -> Vec<CanvasDrawing> {
        let mut drawings = Vec::new();
        let mut changed = std::mem::take(&mut self.ready);
        changed.append(&mut self.cleared);
        self.rescaling = false;
        for key in changed {
            let Some(record) = self.records.get_mut(&key) else {
                continue;
            };
            let list = record.list.take();
            let reset = list.is_none() || std::mem::take(&mut record.reset);
            drawings.push(CanvasDrawing {
                identity: record.identity(session, incarnation, key),
                content: record.content.expect("a draw has a box"),
                scale,
                revision,
                reset,
                list: list.unwrap_or_else(|| DrawList {
                    lists: Vec::new(),
                    wants_frame: false,
                }),
            });
        }
        #[cfg(debug_assertions)]
        {
            self.counts[6] += drawings.len();
        }
        drawings
    }

    pub(super) fn rescale(&mut self) {
        self.repaint();
        self.rescaling = !self.cleared.is_empty();
    }

    // Keep the previous frame visible until all runnable replacements can
    // be published together. A drawer waiting on a resource has no work yet.
    pub(super) fn waiting_for_scale(&self) -> bool {
        self.rescaling
            && self.cleared.iter().any(|key| {
                self.due.contains(key) || self.retry.contains(key) || self.records[key].pending
            })
    }

    pub(super) fn repaint(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.visits[2] += self.records.len();
        }
        for (&key, record) in &mut self.records {
            record.invalidate(DrawCause::Geometry, &mut self.retirements);
            #[cfg(exact_app_calls)]
            if record.waiting.is_none() {
                self.due.insert(key);
            }
            #[cfg(not(exact_app_calls))]
            self.due.insert(key);
            if record.content.is_some() {
                self.cleared.insert(key);
            }
        }
        self.ready.clear();
        self.retry.clear();
        self.room = 0;
    }
}
