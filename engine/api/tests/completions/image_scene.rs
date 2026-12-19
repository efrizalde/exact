//! Test-only CoreEngine image companion publisher (`ImageScene` + `Imaged`) for `engine/api` tests.
#![allow(dead_code)]
#[cfg(exact_native)]
use exact_core_engine::LifecycleDialogs;
use exact_core_engine::{CoreEngine, ImageNodeRow, Lifecycle, LifecyclePublisher, VectorNodeRow};
use exact_engine_api::*;
use exact_image_api::ImageSize;
use exact_scene as core_scene;
use exact_scene_images as scene;
use std::collections::{BTreeMap, VecDeque};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SCOPE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSizeScope(u64);

pub struct ImageProducer {
    inner: scene::Producer,
    taken: bool,
}

impl ImageProducer {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            inner: scene::Producer::new(session, 1)?,
            taken: false,
        })
    }

    pub fn snapshot(&self) -> &scene::Snapshot {
        self.inner.snapshot()
    }
}

pub struct ImageScene {
    pub producer: ImageProducer,
    scope: ImageSizeScope,
    #[cfg(exact_native)]
    dialog_flight: Option<(Acknowledgement, Vec<DialogCommand>)>,
    #[cfg(debug_assertions)]
    scope_reads: usize,
}

impl ImageScene {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            producer: ImageProducer::new(session)?,
            scope: ImageSizeScope(NEXT_SCOPE.fetch_add(1, Ordering::Relaxed)),
            #[cfg(exact_native)]
            dialog_flight: None,
            #[cfg(debug_assertions)]
            scope_reads: 0,
        })
    }

    pub fn with_lifecycle(
        self,
        engine: CoreEngine,
        _access: Option<()>,
    ) -> Result<Lifecycle<CoreEngine, Self>, String> {
        Ok(Lifecycle::with_publisher(engine, self))
    }

    pub fn size_scope(&self) -> ImageSizeScope {
        self.scope
    }

    #[cfg(debug_assertions)]
    pub fn take_size_scope_reads(&mut self) -> usize {
        std::mem::take(&mut self.scope_reads)
    }

    #[cfg(debug_assertions)]
    pub fn seed_second_size_scope_read(
        &mut self,
        engine: &mut CoreEngine,
        scope: &ImageSizeScope,
        sizes: &[ImageSize],
    ) -> Verdict {
        self.scope_reads += 1;
        self.image_sizes_scoped(engine, scope, sizes)
    }

    pub fn session(&self) -> u64 {
        self.producer.inner.session()
    }

    pub fn take(&mut self, engine: &mut CoreEngine) -> Result<Option<scene::Revision>, String> {
        if self.producer.taken {
            return Ok(None);
        }
        let Some(core_tables) = engine.project_tables()? else {
            return Ok(None);
        };
        let (images, vectors) = engine.image_and_vector_rows()?;
        let tables = convert_tables(core_tables, &images, &vectors)?;
        let mut rev = self.producer.inner.walked(tables)?;
        #[cfg(exact_native)]
        let cmds = engine.take_companion_dialog_commands();
        #[cfg(exact_native)]
        if rev.is_none() && !cmds.is_empty() {
            rev = self.producer.inner.effect_revision().ok();
        }
        let Some(rev) = rev else {
            return Ok(None);
        };
        #[cfg(exact_native)]
        {
            let h = rev.header;
            self.dialog_flight = Some((
                Acknowledgement::new(h.session, h.revision, h.generation),
                cmds,
            ));
        }
        self.producer.taken = true;
        Ok(Some(rev))
    }

    fn check_flight(&self, a: Acknowledgement) -> Result<(), Verdict> {
        if a.session != self.session() {
            return Err(Verdict::WrongSession);
        }
        if !self.producer.taken
            || a.revision != self.producer.snapshot().header.revision
            || a.generation != self.producer.snapshot().header.generation
        {
            return Err(Verdict::OutOfOrder);
        }
        Ok(())
    }

    pub fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        if let Err(v) = self.check_flight(a) {
            return v;
        }
        let scene_ack = scene::Acknowledgement::new(a.session, a.revision, a.generation);
        if self.producer.inner.acknowledge(&scene_ack).is_err() {
            return Verdict::OutOfOrder;
        }
        self.producer.taken = false;
        Verdict::Accepted
    }

    pub fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        if let Err(v) = self.check_flight(a) {
            return v;
        }
        self.producer.inner.refused();
        #[cfg(exact_native)]
        {
            self.dialog_flight = None;
        }
        self.producer.taken = false;
        Verdict::Accepted
    }

    pub fn image_sizes(&mut self, engine: &mut CoreEngine, sizes: &[ImageSize]) -> Verdict {
        let header = self.producer.snapshot().header;
        if header.revision == 0 {
            return Verdict::Dropped;
        }
        let snapshot = self.producer.snapshot();
        for size in sizes {
            if size.session != header.session {
                return Verdict::WrongSession;
            }
            if size.revision == 0 || size.revision > header.revision {
                return Verdict::Dropped;
            }
            let shown_src = snapshot
                .row::<scene::ImageSource>(size.node)
                .map(|(_, s)| s.as_str());
            if snapshot
                .item(size.node)
                .is_none_or(|item| item.node.generation != size.generation)
                || shown_src != Some(size.source.as_str())
            {
                return Verdict::Dropped;
            }
        }
        engine.image_sizes_for_scene(header.session, header.revision, header.generation, sizes)
    }

    pub fn image_sizes_scoped(
        &mut self,
        engine: &mut CoreEngine,
        scope: &ImageSizeScope,
        sizes: &[ImageSize],
    ) -> Verdict {
        #[cfg(debug_assertions)]
        {
            self.scope_reads += 1;
        }
        if *scope != self.scope {
            return Verdict::StaleGeneration;
        }
        self.image_sizes(engine, sizes)
    }

    pub fn target(&self, engine: &CoreEngine, target: core_scene::Target) -> bool {
        if target.revision == 0 {
            return false;
        }
        let shown = self.producer.snapshot();
        if target.revision > shown.header.revision
            || shown.item(target.node).is_none_or(|i| {
                i.node.generation != target.generation || i.node.flags & scene::flag::DISABLED != 0
            })
            || shown.inert(target.node)
        {
            return false;
        }
        if engine.node_generation(target.node) != Some(target.generation) {
            return false;
        }
        if let Ok(Some(live)) = engine.project_tables() {
            if let Ok((images, vectors)) = engine.image_and_vector_rows() {
                if let Ok(tables) = convert_tables(live, &images, &vectors) {
                    if let Ok(mut p) = scene::Producer::new(self.session(), shown.header.generation)
                    {
                        if p.walked(tables).is_ok() {
                            return !p.snapshot().inert(target.node)
                                && p.snapshot()
                                    .item(target.node)
                                    .is_some_and(|i| i.node.generation == target.generation);
                        }
                    }
                }
            }
        }
        true
    }

    pub fn dispatch_shown(
        &self,
        engine: &mut CoreEngine,
        identity: ShownIdentity,
        target: core_scene::Target,
        event: Event,
    ) -> Verdict {
        if identity.construction.session != self.session() {
            return Verdict::WrongSession;
        }
        #[cfg(exact_native)]
        let requires_submit = matches!(event, Event::Submit { .. });
        #[cfg(not(exact_native))]
        let requires_submit = false;
        engine.dispatch_published_shown(identity, target, event, |e, t| {
            self.target(e, t)
                && (!requires_submit || self.producer.snapshot().field_accepts_submit(t.node))
        })
    }
}

impl LifecyclePublisher<CoreEngine> for ImageScene {
    type Publication = scene::Revision;
    const SCOPED_INPUT: bool = false;

    fn run(&mut self, engine: &mut CoreEngine) -> Verdict {
        engine.run()
    }

    fn take(&mut self, engine: &mut CoreEngine) -> Result<Option<Self::Publication>, String> {
        ImageScene::take(self, engine)
    }

    fn acknowledge(&mut self, _engine: &mut CoreEngine, shown: Acknowledgement) -> Verdict {
        ImageScene::acknowledge(self, shown)
    }

    fn refuse(&mut self, _engine: &mut CoreEngine, shown: Acknowledgement) -> Verdict {
        ImageScene::refuse(self, shown)
    }
}

#[cfg(exact_native)]
impl LifecycleDialogs<CoreEngine> for ImageScene {
    fn acknowledge_dialogs(
        &mut self,
        _engine: &mut CoreEngine,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        let v = self.acknowledge(shown);
        if v != Verdict::Accepted {
            return Err(v);
        }
        let commands = match self.dialog_flight.take() {
            Some((ack, commands)) if ack == shown => commands,
            Some(other) => {
                self.dialog_flight = Some(other);
                Vec::new()
            }
            None => Vec::new(),
        };
        Ok(commands)
    }

    fn set_presented_dialogs(&mut self, engine: &mut CoreEngine, open: &[Node]) {
        engine.set_presented_dialogs(open);
    }
}

pub struct Imaged {
    pub engine: CoreEngine,
    pub scene: ImageScene,
    pending_shown: VecDeque<(ShownIdentity, u64, u32, Event)>,
}

impl Imaged {
    pub fn new(engine: CoreEngine, session: u64) -> Result<Self, String> {
        Ok(Self {
            engine,
            scene: ImageScene::new(session)?,
            pending_shown: VecDeque::new(),
        })
    }

    pub fn post_shown(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: Event,
    ) -> Verdict {
        self.pending_shown
            .push_back((identity, revision, generation, input));
        Verdict::Queued
    }

    pub fn run(&mut self) -> Verdict {
        if let Some((identity, revision, generation, event)) = self.pending_shown.pop_front() {
            #[cfg(exact_native)]
            let target = match &event {
                Event::Submit { target } => Some(*target),
                Event::Native { target, .. } => Some(*target),
                _ => None,
            };
            #[cfg(not(exact_native))]
            let target: Option<core_scene::Target> = None;
            if let Some(target) = target {
                if target.revision != revision || target.generation != generation {
                    return Verdict::Dropped;
                }
                return self
                    .scene
                    .dispatch_shown(&mut self.engine, identity, target, event);
            }
            let posted = self
                .engine
                .post_shown(identity, revision, generation, event);
            if posted != Verdict::Queued {
                return posted;
            }
        }
        self.engine.run()
    }

    pub fn take_revision(&mut self) -> Result<Option<scene::Revision>, String> {
        self.scene.take(&mut self.engine)
    }

    pub fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.scene.acknowledge(a)
    }

    pub fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        self.scene.refuse(a)
    }

    pub fn image_sizes(&mut self, sizes: &[ImageSize]) -> Verdict {
        self.scene.image_sizes(&mut self.engine, sizes)
    }

    pub fn image_sizes_scoped(&mut self, scope: &ImageSizeScope, sizes: &[ImageSize]) -> Verdict {
        self.scene
            .image_sizes_scoped(&mut self.engine, scope, sizes)
    }

    pub fn with_lifecycle(self) -> Lifecycle<CoreEngine, ImageScene> {
        Lifecycle::with_publisher(self.engine, self.scene)
    }
}

impl Deref for Imaged {
    type Target = CoreEngine;
    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}

impl DerefMut for Imaged {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.engine
    }
}

fn map_kind(kind: u32) -> u32 {
    core_scene::Kind::of(kind)
        .and_then(|k| scene::Kind::named(k.name()))
        .map_or(kind, |k| k as u32)
}

fn convert_tables(
    core: core_scene::Tables,
    images: &[ImageNodeRow],
    vectors: &[VectorNodeRow],
) -> Result<scene::Tables, String> {
    let _ = vectors;
    let mut base = serde_json::to_value(scene::Sides::default()).map_err(|e| e.to_string())?;
    let src = serde_json::to_value(&core.sides).map_err(|e| e.to_string())?;
    if let (Some(dst_map), Some(src_map)) = (base.as_object_mut(), src.as_object()) {
        for (k, v) in src_map {
            if dst_map.contains_key(k) {
                dst_map.insert(k.clone(), v.clone());
            }
        }
    }
    let mut sides: scene::Sides = serde_json::from_value(base).map_err(|e| e.to_string())?;
    let image_nodes: BTreeMap<u32, &ImageNodeRow> =
        images.iter().map(|row| (row.node, row)).collect();
    let mut items = Vec::with_capacity(core.items.len());
    for item in core.items {
        let mut node: scene::Node =
            serde_json::from_value(serde_json::to_value(item.node).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if image_nodes.contains_key(&node.node) {
            node.kind = scene::Kind::Image as u32;
            node.flags |= scene::Kind::Image.flags();
        } else {
            node.kind = map_kind(node.kind);
        }
        items.push(scene::Item {
            node,
            children: item.children,
        });
    }
    for row in images {
        sides.images.insert(
            u64::from(row.node),
            (
                scene::ImageSource::new(row.node, row.kind),
                row.source.clone(),
            ),
        );
    }
    Ok(scene::Tables {
        roots: core.roots,
        items,
        sides,
    })
}
