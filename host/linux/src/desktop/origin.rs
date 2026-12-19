//! The writer owns the directory. Only the worker drives the collection engine.
use super::*;
use crate::{host::viewport, navigation::Navigation, paint::View, Painted};
use backend::{Backend, Surface};
use exact_collection_door::{CollectionReply, CollectionWork, Collections};
use exact_core_engine::TerminalCompanion;
use exact_engine_api::{
    Acknowledgement, Engine, Event, FieldAction, ScrollMotion, ShownIdentity, ShownInputs, Verdict,
};
use exact_engine_origin::{Collecting, CollectionCapability, CollectionLinks, Origin};
use exact_origin_start::{CloseProgress, Collection, ProductLinks, Progress, Started};
use exact_origin_state::{
    time::{launching_with, WallPoll},
    Draws,
};
use exact_partition_writer::ProjectedOrigin;
use exact_scene::Snapshot;
use exact_store_file_host::{collection_partition, NativeDirectory};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

#[cfg(feature = "commands")]
pub(super) mod links;
pub(super) mod startup;

impl Options {
    pub(super) fn collection(_commands: bool, _plan: &exact_plan::Plan, dev: bool) -> Self {
        Self {
            dev,
            collection: Some(opening::Collection::Device),
            drain_on_close: true,
            #[cfg(feature = "commands")]
            commands: _commands.then(|| commands::Policy::read(_plan)),
            ..Default::default()
        }
    }
}

pub fn run_product(commands: bool) -> Result<(), String> {
    let provider = api::Provider::origin(commands && cfg!(feature = "commands"));
    run_presenter(provider, commands)
}

#[cfg(feature = "script")]
pub fn run_script_product() -> Result<(), String> {
    run_presenter(api::Provider::OriginScript, true)
}

fn run_presenter(provider: api::Provider, commands: bool) -> Result<(), String> {
    let Some((bundle, dev, entry)) = package_for::<false>(provider)? else {
        return Ok(());
    };
    let (app, plan) = bundle.decode(|bytes| decode(bytes, provider))?;
    entry.check(plan.plan())?;
    if dev && !app.dev {
        return Err("wrong Linux host or launch mode".into());
    }
    let catalogue = vector::decode(&app)?;
    let mut options = Options::collection(commands, plan.plan(), dev);
    options.entry = entry;
    window(app.name.clone(), options, move |font, channels| {
        run(data_dir(&app)?, app, plan, catalogue, font, channels, dev)
    })
}

pub(super) fn decode(
    bytes: &[u8],
    provider: api::Provider,
) -> Result<(api::App, exact_plan::collection::CollectionPlan), String> {
    let (app, plan) = match provider {
        #[cfg(feature = "script")]
        api::Provider::OriginScript => api::origin::decode_script(bytes)?,
        _ => api::origin::decode(bytes)?,
    };
    if app.provider(plan.plan()) != provider {
        return Err("wrong Linux collection presenter".into());
    }
    Ok((app, plan))
}

const LIMIT: Duration = Duration::from_secs(10);
struct Local(Collecting);
impl Collection for Local {
    type Capability = CollectionCapability;
    fn opening(&mut self) -> Option<CollectionWork<CollectionCapability>> {
        self.0.opening()
    }
    fn take_collection_work(&mut self) -> Vec<CollectionWork<CollectionCapability>> {
        self.0.take_collection_work()
    }
    fn deliver_collection(
        &mut self,
        capability: &CollectionCapability,
        reply: CollectionReply,
    ) -> Verdict {
        self.0.deliver_collection(capability, reply)
    }
    fn close_served(&mut self) {
        self.0.close_served()
    }
    fn unsaved(&self) -> usize {
        self.0.unsaved()
    }
    fn unconfirmed(&self) -> usize {
        self.0.unconfirmed()
    }
    fn rollbacks_owed(&self) -> usize {
        self.0.rollbacks_owed()
    }
    fn unstored_replies(&self) -> usize {
        self.0.unstored_replies()
    }
    fn unshown_refusals(&self) -> usize {
        self.0.unshown_refusals()
    }
}

pub(super) fn draw() -> [u8; 16] {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("system randomness for a new collection key");
    bytes
}

pub(super) fn clock(engine: &mut Collecting, start: Instant) -> Result<bool, String> {
    let elapsed = move || start.elapsed().as_secs_f64() * 1000.;
    if engine.live_clock(Box::new(elapsed)) != Verdict::Accepted {
        return Err("collection clock refused".into());
    }
    let plan = engine.engine().plan();
    Ok(exact_origin_state::time::reads_wall_clock(plan) || api::origin::has_datetime(plan))
}

pub(super) fn run(
    directory: std::path::PathBuf,
    app: api::App,
    envelope: exact_plan::collection::CollectionPlan,
    catalogue: vector::Catalogue,
    font: text::Font,
    channels: worker::Channels,
    dev: bool,
) -> Result<(), String> {
    let Ok(Action::Size(w, h)) = channels.events.recv() else {
        return Ok(());
    };
    let size = worker::dimensions(w, h)?;
    let symbol = font.row;
    let path = directory.join("Origin");
    let mut startup = startup::Startup::new(&channels, size);
    let Some(mut session) = startup.connect(&app, envelope, path, font, dev)? else {
        return Ok(());
    };
    #[cfg(feature = "script")]
    let calls = match app.payload {
        Some(api::Payload::DeviceScript(_, module)) => Some(script::CollectionCalls::open(
            session.engine.0.engine().plan(),
            module,
            channels.input.clone(),
        )?),
        _ => None,
    };
    let size = startup.size;
    let wall = WallPoll::start(wall::read)?;
    let zero = wall.origin;
    let engine = &mut session.engine.0;
    launching_with(wall.launch(), || engine.open(channels.entry.url()))
        .map_err(|e| format!("could not open the collection: {e:?}"))?;
    let timed = clock(engine, zero)?;
    engine.resize(viewport(size));
    let mut host = Device {
        wall: timed.then_some(wall),
        #[cfg(feature = "script")]
        calls,
        session,
        input: channels.input.clone(),
        size,
        view: Display {
            media: (!catalogue.is_empty() || !app.images.empty()).then(Box::default),
            ..Default::default()
        },
    };
    host.settle()?;
    worker::drive::<false, _>(
        host,
        Default::default(),
        catalogue,
        app.images,
        symbol,
        zero,
        channels,
        #[cfg(feature = "signed-live")]
        None,
    )
}

struct Edit {
    target: Target,
    initial: Option<String>,
    changed: Option<String>,
}

#[derive(Default)]
pub(super) struct Display {
    identity: Option<ShownIdentity>,
    #[cfg(feature = "commands")]
    modal_serial: u64,
    #[cfg(feature = "commands")]
    launches: links::Launches,
    #[cfg(feature = "commands")]
    pub(super) aim: Vec<(u32, crate::host::Aimed)>,
    focus_serial: u64,
    editor: Option<Edit>,
    scene: Snapshot,
    media: Option<Box<crate::host::Media>>,
    companion: TerminalCompanion,
    nav: Navigation,
    presented: Option<Painted>,
    typed: HashMap<u32, String>,
    scroll: HashMap<u32, f32>,
    pictures: HashMap<String, crate::Picture>,
    revision: Option<u64>,
    pub(super) dirty: bool,
    pub(super) held: bool,
}

struct Device {
    wall: Option<WallPoll>,
    #[cfg(feature = "script")]
    calls: Option<script::CollectionCalls<exact_engine_origin::Capability>>,
    session: Started<Local>,
    input: Sender<Action>,
    size: (u32, u32),
    view: Display,
}

impl Backend for Device {
    fn surface(&self) -> Surface<'_> {
        self.view.surface(&self.session.engine.0, self.size)
    }

    fn provider(&self) -> &impl Http {
        &()
    }
    #[cfg(feature = "commands")]
    fn aim(&mut self) -> Vec<(u32, crate::host::Aimed)> {
        std::mem::take(&mut self.view.aim)
    }

    fn stale(&self) -> bool {
        self.view.dirty
    }
    fn hold(&mut self) {
        self.view.held = true;
        self.view.dirty = false
    }
    fn present(
        &mut self,
        painted: Painted,
        _sizes: &[exact_image_api::ImageSize],
    ) -> Result<(), String> {
        self.view.present(&mut self.session.engine.0, painted);
        self.settle()
    }
    fn settle(&mut self) -> Result<(), String> {
        #[cfg(feature = "script")]
        if let Some(calls) = &mut self.calls {
            calls.drain(|capability, reply| {
                self.session.engine.0.deliver(&capability, reply);
            });
        }
        self.session.pump();
        while self.session.engine.0.run() != Verdict::Idle {}
        self.session.post_released();
        #[cfg(feature = "script")]
        if let Some(calls) = &mut self.calls {
            use exact_engine_api::Calls;
            calls.dispatch(self.session.engine.0.take_calls());
        }
        self.view.update(&mut self.session.engine.0)
    }

    fn take_change(&mut self, target: Target, serial: u64) -> Option<String> {
        self.view.take_change(target, serial)
    }

    #[cfg(feature = "commands")]
    fn pick_files(&mut self, target: Target, wire: &str) -> Result<bool, String> {
        let accepted = self
            .view
            .pick_files(&mut self.session.engine.0, target, wire)?;
        self.settle()?;
        Ok(accepted)
    }

    fn input(&mut self, action: Action) -> Result<(), String> {
        self.view
            .input(&mut self.session.engine.0, &mut self.size, action)?;
        self.settle()
    }

    fn deadline(&mut self) -> Option<f64> {
        let due = self.session.engine.0.timer_deadline().map(|(at, _)| at);
        self.wall.as_ref().map_or(due, |wall| wall.deadline(due))
    }
    fn wake(&mut self, now: f64) -> Result<(), String> {
        if let Some(wall) = &mut self.wall {
            wall::refresh_collection(wall, now, Some(&mut self.session.engine.0))?;
        }
        let engine = &mut self.session.engine.0;
        if engine.timer_deadline().is_some_and(|(due, _)| due <= now) {
            engine.clock_to(now);
        }
        self.settle()
    }
    fn finish(
        self,
        events: &Receiver<Action>,
        #[cfg(feature = "commands")] _: &super::windows::Ticket,
    ) -> Result<(), String> {
        #[cfg(feature = "script")]
        drop(self.calls);
        let notify = self.input;
        let closing = self.session.begin_close(move || {
            let _ = notify.send(Action::Wake);
        });
        drain(closing, events)
    }
}

pub(super) fn drain<
    E: Collection,
    D: exact_origin_start::Door<E::Capability> + exact_origin_start::AsyncClose,
>(
    mut closing: exact_origin_start::Closing<E, D>,
    events: &Receiver<Action>,
) -> Result<(), String> {
    let deadline = Instant::now() + LIMIT;
    loop {
        closing = match closing.pump() {
            CloseProgress::Closing(next) => next,
            CloseProgress::Closed(outcome) => {
                if outcome.unsaved > 0 || outcome.unconfirmed > 0 {
                    return Err(format!("Some edits may be missing ({} unsaved, {} unconfirmed). Reopen the app and check your changes.",outcome.unsaved,outcome.unconfirmed));
                }
                return if outcome.store_close.is_some() {
                    Err("Could not close the collection. Reopen the app to recover it.".into())
                } else {
                    Ok(())
                };
            }
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || events.recv_timeout(remaining).is_err() {
            return Err("Closing timed out. Reopen the app and check your changes.".into());
        }
    }
}

impl Display {
    pub(super) fn surface<'a>(&'a self, engine: &'a Collecting, size: (u32, u32)) -> Surface<'a> {
        Surface {
            #[cfg(feature = "commands")]
            collection_modal: Some(self.modal_serial),
            view: View {
                snapshot: &self.scene,
                companion: &self.companion,
                menus: None,
                scroll: &self.scroll,
                typed: &self.typed,
                pictures: &self.pictures,
                focus: None,
                caret: None,
                size,
            },
            nav: &self.nav,
            media: self.media.as_deref(),
            engine: engine.engine(),
            presented: self.presented.as_ref(),
        }
    }

    pub(super) fn present(&mut self, engine: &mut Collecting, painted: Painted) {
        self.presented = Some(painted);
        self.held = false;
        if let Some(revision) = self.revision.take() {
            engine.acknowledge(Acknowledgement {
                session: self.scene.header.session,
                generation: self.scene.header.generation,
                revision,
            });
        }
    }
    pub(super) fn update(&mut self, engine: &mut Collecting) -> Result<(), String> {
        if !self.held && self.revision.is_none() {
            #[cfg(feature = "commands")]
            if engine.take_terminal_dialog_change() {
                self.launches = links::Launches::default();
                self.modal_serial += 1;
                self.dirty = true;
            }
            if let Some((delta, companion)) =
                engine.take_revision_with_terminal(Some(&self.companion))?
            {
                if self.scene.header.revision == 0
                    && (cfg!(feature = "commands")
                        || api::origin::field_actions(engine.engine().plan()))
                {
                    self.identity = Some(engine.shown_identity());
                }
                #[cfg(feature = "commands")]
                {
                    self.launches = links::Launches::default();
                }
                self.scene.apply(&delta)?;
                if let Some(media) = self.media.as_deref_mut() {
                    *media = engine.engine().image_and_vector_rows()?;
                }
                let core = engine.engine();
                let selected = core.selected_tab_orders();
                let nav = Navigation::read(&self.scene, &companion, selected, Default::default());
                let previous = std::mem::replace(&mut self.nav, nav);
                if let Some(visit) = core.back_top_visit() {
                    // The app can read top(nav) without mounting a scene entry for that visit.
                    self.nav.visit = visit;
                    self.nav.back = true;
                }
                if self.nav.visit != previous.visit || self.nav.panels != previous.panels {
                    self.editor = None;
                    self.typed.clear();
                }
                if let Some(edit) = &mut self.editor {
                    let t = edit.target;
                    if self.scene.item(t.node).is_none_or(|i| {
                        i.node.generation != t.generation
                            || i.node.flags & exact_scene::flag::DISABLED != 0
                    }) || self.scene.authored_inert(t.node)
                        || self.nav.covered(&self.scene, t.node)
                    {
                        self.editor = None;
                    } else if let Some(value) =
                        companion.nodes.get(&t.node).and_then(|m| m.value.as_ref())
                    {
                        if edit
                            .changed
                            .as_ref()
                            .or(edit.initial.as_ref())
                            .is_some_and(|last| last != value)
                        {
                            edit.initial = Some(value.clone());
                            edit.changed = None;
                        }
                    }
                }
                self.companion = companion;
                self.typed.retain(|node, _| {
                    self.companion
                        .nodes
                        .get(node)
                        .is_some_and(|m| m.value.is_none())
                });
                self.revision = Some(delta.header.revision);
                self.dirty = true;
            } else {
                // A dialog command can change the active scope without changing any nodes.
                let open = engine.engine().open_modals();
                if self.companion.open_modals != open {
                    self.companion.open_modals = open;
                    self.dirty = true;
                }
            }
            #[cfg(feature = "commands")]
            for (id, edit) in engine.take_editor_commands() {
                if let Some(node) = crate::host::editor_node(&self.companion, &id) {
                    self.aim.push((node, crate::host::Aimed::Edit(edit)));
                    self.dirty = true;
                }
            }
        }
        Ok(())
    }

    pub(super) fn take_change(&mut self, target: Target, serial: u64) -> Option<String> {
        let edit = self
            .editor
            .as_mut()
            .filter(|e| e.target == target && self.focus_serial == serial)?;
        edit.changed
            .take()
            .filter(|s| Some(s) != edit.initial.as_ref())
    }

    #[cfg(feature = "commands")]
    fn dialog(
        &self,
        engine: &mut Collecting,
        button: Option<(Target, &str)>,
        name: &str,
    ) -> Result<(), String> {
        let Some(dialog) = self.companion.nodes.iter().find_map(|(&node, meta)| {
            (meta.id.as_deref() == Some(name) && meta.semantic_tag.as_deref() == Some("dialog"))
                .then_some(node)
        }) else {
            return Ok(());
        };
        let generation = self
            .scene
            .item(dialog)
            .ok_or("Missing dialog")?
            .node
            .generation;
        let (node, stamp) = button
            .map(|(t, _)| (t.node, t.generation))
            .unwrap_or((dialog, generation));
        let input = exact_engine_api::DialogInput {
            dialog,
            generation,
            name: name.into(),
            command: button.map(|(_, action)| action.into()),
            top: self.companion.open_modals.last().cloned(),
        };
        self.shown(
            engine,
            stamp,
            Event::Field {
                node,
                action: FieldAction::Dialog(Box::new(input)),
            },
        )
    }

    fn field(
        &self,
        engine: &mut Collecting,
        target: Target,
        action: FieldAction,
    ) -> Result<(), String> {
        let node = target.node;
        if !engine.engine().terminal_handles_field(node, &action) {
            return Ok(());
        }
        self.shown(engine, target.generation, Event::Field { node, action })
    }

    fn shown(&self, engine: &mut Collecting, generation: u32, event: Event) -> Result<(), String> {
        let identity = self.identity.ok_or("Missing collection presentation")?;
        match engine.post_shown(identity, self.scene.header.revision, generation, event) {
            Verdict::Queued => Ok(()),
            why => Err(format!("Collection field action refused: {why:?}")),
        }
    }

    #[cfg(feature = "commands")]
    pub(super) fn pick_files(
        &mut self,
        engine: &mut Collecting,
        target: Target,
        wire: &str,
    ) -> Result<bool, String> {
        if !engine.engine().posted_is_empty() {
            return Ok(false);
        }
        let Some(file) = engine.engine().picker(target.node).and_then(|p| p.file) else {
            return Ok(false);
        };
        let selection = exact_engine_api::FileSelection {
            accept: file.accept,
            multiple: file.multiple,
            wire: wire.to_owned(),
        };
        let before = engine.next_turn_index();
        self.shown(
            engine,
            target.generation,
            Event::Field {
                node: target.node,
                action: FieldAction::Files(Box::new(selection)),
            },
        )?;
        // run() can return an unrelated timer refusal. Only this input's
        // recorded disposition permits the worker to publish the copies.
        engine.run();
        let accepted = engine.turns(before).iter().any(|turn| {
            let exact_engine_api::Cause::Event(Event::Shown { input, .. }) = &turn.cause else {
                return false;
            };
            turn.verdict == Verdict::Accepted
                && matches!(input.as_ref(), Event::Field { node, action: FieldAction::Files(_) } if *node == target.node)
        });
        if accepted
            && self.media.is_none()
            && engine
                .engine()
                .plan()
                .nodes
                .iter()
                .any(|n| n.node_type == exact_schema::NodeType::Image as u8)
        {
            self.media = Some(Box::default());
        }
        Ok(accepted)
    }

    pub(super) fn input(
        &mut self,
        engine: &mut Collecting,
        size: &mut (u32, u32),
        action: Action,
    ) -> Result<(), String> {
        let event = match action {
            Action::Size(w, h) => {
                *size = worker::dimensions(w, h)?;
                engine.resize(viewport(*size));
                self.dirty = true;
                return Ok(());
            }
            Action::Back(_) => {
                let core = engine.engine();
                let modal = self.companion.open_modals.last();
                if modal != core.open_modals().last()
                    || self.nav.back.then_some(self.nav.visit) != core.back_top_visit()
                {
                    return Ok(());
                }
                if let Some(id) = modal {
                    #[cfg(feature = "commands")]
                    return self.dialog(engine, None, id);
                    #[cfg(not(feature = "commands"))]
                    {
                        engine.close_terminal_modal_silently(id);
                        return Ok(());
                    }
                }
                if !self.nav.back {
                    return Ok(());
                }
                Event::Back
            }
            #[cfg(feature = "commands")]
            Action::Link(t, request) => return self.follow(engine, t, request),
            #[cfg(feature = "commands")]
            Action::Hover(t, entered)
                if self
                    .companion
                    .nodes
                    .get(&t.node)
                    .is_some_and(|m| m.has_hover && !m.pointer_ignored) =>
            {
                return self.field(engine, t, FieldAction::Hover(entered));
            }
            Action::Press(t) => {
                #[cfg(feature = "commands")]
                if let Some(meta) = self
                    .companion
                    .nodes
                    .get(&t.node)
                    .filter(|m| m.href.is_some())
                {
                    // A shortcut can run its declared press handler, never the default link action.
                    return if meta.has_press {
                        self.shown(engine, t.generation, Event::Press { node: t.node })
                    } else {
                        Ok(())
                    };
                }
                #[cfg(feature = "commands")]
                if let Some((cmd, id)) = self
                    .companion
                    .nodes
                    .get(&t.node)
                    .and_then(|meta| meta.dialog_command.as_ref())
                {
                    return self.dialog(engine, Some((t, cmd)), id);
                }
                Event::Press { node: t.node }
            }
            #[cfg(feature = "commands")]
            Action::Control(t, edit) => {
                return self.shown(
                    engine,
                    t.generation,
                    Event::Field {
                        node: t.node,
                        action: FieldAction::Control(edit),
                    },
                );
            }
            #[cfg(feature = "commands")]
            Action::Choose(t, _, choice) => {
                return self.shown(
                    engine,
                    t.generation,
                    Event::Field {
                        node: t.node,
                        action: FieldAction::Choose(choice),
                    },
                );
            }
            #[cfg(feature = "commands")]
            Action::Pick(t, _, text) => {
                return self.shown(engine, t.generation, Event::Text { node: t.node, text });
            }
            Action::Editor(t, n, true) if self.identity.is_some() && n > self.focus_serial => {
                self.focus_serial = n;
                let initial = engine.engine().terminal_needs_commit(t.node).then(|| {
                    crate::paint::field_value(&self.scene, &self.companion, &self.typed, t.node)
                        .to_owned()
                });
                self.editor = Some(Edit {
                    target: t,
                    initial,
                    changed: None,
                });
                return self.field(engine, t, FieldAction::Focus);
            }
            Action::Change(t, value) => return self.field(engine, t, FieldAction::Change(value)),
            Action::Editor(t, n, false)
                if n == self.focus_serial
                    && self.editor.as_ref().is_some_and(|e| e.target == t) =>
            {
                self.editor = None;
                return self.field(engine, t, FieldAction::Blur);
            }
            Action::Submit(t, n)
                if n == self.focus_serial
                    && self.editor.as_ref().is_some_and(|e| e.target == t) =>
            {
                return self.field(engine, t, FieldAction::Submit);
            }
            Action::Edit(t, _, text) => {
                if self
                    .companion
                    .nodes
                    .get(&t.node)
                    .and_then(|m| m.preferences.as_deref())
                    .is_some_and(|p| p.read_only)
                {
                    return Ok(());
                }
                if let Some(edit) = self
                    .editor
                    .as_mut()
                    .filter(|e| e.target == t && e.initial.is_some())
                {
                    edit.changed = Some(text.clone());
                }
                self.typed.insert(t.node, text.clone());
                self.dirty = true;
                Event::Text { node: t.node, text }
            }
            Action::Scroll(t, position)
                if self
                    .presented
                    .iter()
                    .flat_map(|p| &p.scrollers)
                    .any(|p| p.node == t.node) =>
            {
                Event::Scroll {
                    node: t.node,
                    motion: ScrollMotion::Offset(position.offset),
                    position: Some(position),
                }
            }
            _ => return Ok(()),
        };
        engine.post(event);
        Ok(())
    }
}

#[cfg(test)]
#[path = "origin_tests.rs"]
pub(super) mod tests;
