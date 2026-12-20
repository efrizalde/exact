//! One session on a display (LLP 1231 D2, D4): the engine driven through its doors, the
//! revision it published, and what only the host holds while that revision is shown,
//! which is the focus, each scroller's offset and a field's text as typed. A keyboard to
//! type on is in `typing`, and a pointer and a finger are in `pointer`.
//!
//! Input is aimed at the frame that was presented, and a revision is acknowledged only
//! once its frame has been handed to the display.

use crate::answer::{Answer, HttpAnswer, Mail, Mailbox, Typed};
use crate::font;
use crate::frame::{Frame, Picture, Rect};
use crate::keys::{chord_matches, Held, Key, Keys};
use crate::paint::{field_value, paint_with, Effect, Painted, View};
use crate::remote::{nearest, Direction};
pub use exact_core_engine::{ExactApp, VectorNodeRow};
use exact_core_engine::{Capability, CoreEngine, DataPath, HostInputs, TerminalCompanion};
use exact_core_plan::{Links, StyleColumn};
use exact_engine_api::{
    Acknowledgement, CallFailureKind, Deadlines, Engine, Event, FailureKind, Reply, ScrollMotion,
    ScrollPosition, Verdict, Viewport,
};
use exact_plan::{Plan, Value};
use exact_scene::{flag, Kind, Snapshot};
use std::collections::HashMap;
use std::sync::Arc;

pub mod height;
mod mount;
#[cfg(all(target_os = "linux", feature = "signed-live"))]
pub(crate) use mount::Request;
mod pointer;
mod stage;
mod typing;

pub use pointer::TOUCH_SLOP;

/// The app's own functions, which answer the sources its plan asks as calls.
pub trait Calls {
    /// A durable worker needs the final queued inputs and their replies before close.
    fn durable() -> bool
    where
        Self: Sized,
    {
        false
    }

    /// A cancellable queue can withdraw a retired call before writing it.
    fn cancellable() -> bool
    where
        Self: Sized,
    {
        false
    }

    fn cancel(&mut self, _key: u64) {}

    #[cfg(all(target_os = "linux", any(test, feature = "providers")))]
    fn view_command(&self, _name: &str, _args: &[Value]) -> Option<crate::providers::ViewCommand> {
        None
    }

    /// Write text to the system clipboard (a committed `copyText`).
    fn write_text(&self, _text: &str) {}

    /// Show the system open-file picker for the field `id`; the
    /// chosen paths, or `None` when this host has no picker (the
    /// command then does nothing, as a cancelled picker does).
    fn open_file_picker(&mut self, _id: &str, _multiple: bool) -> Option<Vec<String>> {
        None
    }

    /// Answer the call, here or by moving `answer` to the thread that does the work. A
    /// function that would wait (for a device, a child process, the network) answers
    /// later, so that the display keeps drawing and taking keys meanwhile.
    fn call(&mut self, source: &str, arguments: &[Value], answer: Answer);

    /// Sources whose mounted resources are asked again on this
    /// settle, because the module announced a topic they watch
    /// changed (LLP 1016.002). Taken once; `None` asks nothing.
    fn take_refresh(&mut self) -> Option<Vec<String>> {
        None
    }
}

impl Calls for () {
    fn call(&mut self, source: &str, _: &[Value], answer: Answer) {
        answer.give(Err(format!(
            "no function answers `{source}`; give the host the app's calls"
        )));
    }
}

/// What carries the plan's HTTP work.
pub trait Http {
    #[cfg(all(target_os = "linux", feature = "reader-trial"))]
    fn documents(&self) -> Option<&crate::desktop::reader::Documents> {
        None
    }

    #[cfg(all(target_os = "linux", feature = "showcase"))]
    fn regions(&self) -> Option<&dyn crate::desktop::regions::Registry> {
        None
    }

    #[cfg(all(target_os = "linux", feature = "desktop"))]
    fn image(
        &self,
        _url: String,
        _answer: Box<dyn FnOnce(Option<exact_linux_api::Raster>) + Send>,
    ) -> bool {
        false
    }

    /// A queued provider can check the live owner at dispatch without retaining the engine.
    fn dispatch<'a>(
        &mut self,
        _owner: &dyn Fn(&Capability) -> Option<exact_core_engine::HttpOwner<'a>>,
    ) {
    }

    fn finished(&mut self, _capability: &Capability) {}

    #[cfg(all(target_os = "linux", feature = "commands", feature = "sends"))]
    fn window_epoch(&mut self, _epoch: u64) {}

    /// A device or network request can return its answer from another thread.
    fn submit(&mut self, work: &exact_engine_api::Work<Capability>, answer: HttpAnswer) {
        answer.give(self.fetch(&work.method, &work.url, &work.body));
    }

    fn fetch(&mut self, _: &str, url: &str, _: &[u8]) -> Reply {
        Reply::Failed {
            kind: FailureKind::Refused,
            message: format!("no HTTP carrier is configured for {url}; give the host one"),
        }
    }
}

impl Http for () {}

/// What the app does after a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// It stays in front.
    Stay,
    /// Back had no step left, and the system took the app nowhere ([`Host::leave_with`]):
    /// it ends.
    Leave,
    /// The app closes.
    Close,
}

/// The system's keyboard: asked with a title and the field's text, it gives what the
/// person typed once it is put away.
pub type Keyboard = Box<dyn FnMut(&str, &str, Typed)>;

/// What the system does when Back has no step left in the app: it says whether it took
/// the app to the background, where the app keeps running.
pub type Leave = Box<dyn FnMut() -> bool>;

/// The app's pictures: asked with an image's source, it gives the picture to show now,
/// or nothing to keep the one it gave last.
pub type Pictures = Box<dyn FnMut(&str) -> Option<Picture>>;

/// The app's inline vector drawings: asked with a mounted `Svg`
/// root's plan site, whether its colour scheme is dark, and the
/// resolved paint rows of the root and its parts (each row's
/// `current`/`fill`/`stroke` is `(defined, light, dark)`; a bound
/// `color`/`fill`/`stroke` and `currentColor` arrive resolved to
/// the node's colour, as a symbol's tint does). A new picture for
/// a root replaces the last, so a bound colour change repaints.
pub type Vectors = Box<dyn FnMut(u32, bool, &[VectorNodeRow]) -> Option<Picture>>;

/// One focus interval on a mounted field. The same widget can be
/// focused again while a request to blur its previous edit is in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Editor {
    pub node: u32,
    pub generation: u32,
    pub serial: u64,
}

struct Editing {
    field: Editor,
    initial: Option<String>,
    changed: Option<String>,
}

/// What an action asks of a node it names.
#[derive(Debug, PartialEq, Eq)]
pub enum Aimed {
    Focus,
    Reveal,
    Edit(exact_core_engine::EditorCommand),
}

pub(crate) fn editor_node(scene: &TerminalCompanion, id: &str) -> Option<u32> {
    let mut nodes = scene
        .nodes
        .iter()
        .filter(|(_, m)| m.id.as_deref() == Some(id));
    let (&first, _) = nodes.next()?;
    nodes.next().is_none().then_some(first)
}

/// Of the stops given, each with its box, the one the focus moves to from a box in a
/// direction.
pub type Search = fn(Direction, Rect, &[(u32, Rect)]) -> Option<u32>;

#[cfg(all(target_os = "linux", feature = "desktop"))]
pub(crate) type Media = (
    Vec<exact_core_engine::ImageNodeRow>,
    Vec<exact_core_engine::VectorNodeRow>,
);

#[cfg(all(target_os = "linux", feature = "desktop"))]
pub(crate) fn media_for(plan: &exact_plan::Plan) -> Option<Box<Media>> {
    plan.nodes
        .iter()
        .any(|node| {
            use exact_core_plan::vocab::NodeType;
            node.node_type == NodeType::Image as u8 || node.node_type == NodeType::Svg as u8
        })
        .then(Box::default)
}

/// A session's engine with the product's selections (`exact_core_engine::CoreEngine`).
pub struct Host<
    C: Calls = (),
    H: Http = (),
    const DATA: bool = true,
    const EDITS: bool = true,
    const ROUTES: bool = true,
    const SELECT: u32 = { u32::MAX },
> {
    pub(crate) engine: CoreEngine<DATA, EDITS, ROUTES, SELECT>,
    #[cfg(all(target_os = "linux", feature = "signed-live"))]
    pub(crate) delivery: Option<mount::Request>,
    #[cfg(all(target_os = "linux", feature = "desktop", feature = "wall-clock"))]
    pub(crate) wall: Option<Box<crate::desktop::wall::Clock>>,
    #[cfg(all(target_os = "linux", feature = "activities"))]
    pub(crate) activities: Option<Box<crate::desktop::activity::Service>>,
    calls: C,
    http: H,
    /// What reaches the session from other threads, until a pass delivers it.
    mailbox: Arc<Mailbox>,
    /// The calls asked and not yet answered, by the number each answer carries.
    asked: HashMap<u64, Capability>,
    calls_asked: u64,
    size: (u32, u32),
    snapshot: Snapshot,
    pub(crate) navigation: crate::navigation::Navigation,
    companion: TerminalCompanion,
    sheet: Option<Box<height::Sheet>>,
    pub(crate) menus: exact_core_engine::terminal_menus::Menus,
    #[cfg(all(target_os = "linux", feature = "desktop"))]
    pub(crate) media: Option<Box<Media>>,
    /// The revision applied and not yet presented.
    unshown: Option<u64>,
    awaiting_display: bool,
    presented: Option<Painted>,
    focus: Option<u32>,
    scroll: HashMap<u32, f32>,
    /// Fork slice (koko-windows-host): each `scroll-start="end"`
    /// or `scrollFollowEnd` list's generation, last content end,
    /// and whether its opening placement has run.
    end_lists: HashMap<u32, (u32, f32, bool)>,
    typed: HashMap<u32, String>,
    /// A `keydown` handler called `preventDefault()` in the turn just settled.
    prevented: bool,
    /// Input was posted that no turn has run yet.
    posted: bool,
    /// What actions asked of a node by name, until the revision that may hold it is applied.
    aimed: Vec<(Aimed, String)>,
    #[cfg(feature = "providers")]
    pub(crate) view_commands: Vec<crate::providers::ViewCommand>,
    native_aim: Option<Vec<(u32, Aimed)>>,
    editor: Option<Editing>,
    blur: Option<Editor>,
    closed: bool,
    /// What is presented no longer shows the session: a new frame is due.
    stale: bool,
    pub(crate) deliveries: u64,
    /// The focus search an arrow runs.
    search: Search,
    /// The app's pictures, and the one it last gave for each image source.
    pictures: Option<Pictures>,
    given: HashMap<String, Picture>,
    /// Inline vector drawings: the provider rasterizes a plan site
    /// with that mounted root's resolved paint rows, and the picture
    /// last given for each mounted Svg root node.
    vectors: Option<Vectors>,
    given_vectors: HashMap<u32, Picture>,
    /// Each field's selection as character offsets, anchor first
    /// and the caret (the moving end) second; typing replaces the
    /// range between them. Absent means the caret is at the
    /// text's end with nothing selected.
    selection: HashMap<u32, [u32; 2]>,
    /// The caret advance in a field's authored face, where a native
    /// painter measures it; absent, the bitmap strike measures.
    advance: Option<crate::paint::FieldAdvance>,
    /// The IME composition in progress: its field and the
    /// not-yet-committed string painted over the selection.
    /// Committing inserts it; cancelling drops it. The field's
    /// value does not change while it stands.
    composition: Option<(u32, String)>,
    /// The system's keyboard, where the system has one.
    keyboard: Option<Keyboard>,
    /// The field the system's keyboard is up for.
    typing: Option<u32>,
    /// What the system does when Back has no step left.
    leave: Option<Leave>,
    /// Which keys the display's keyboard is, and the modifier keys held on it.
    keys: Keys,
    modifiers: u8,
    /// The focus is shown: a key put it there, or moved since a pointer did.
    ring: bool,
    /// How far a finger may drift from where it came down and still tap, in pixels.
    slop: f32,
    /// The control the pointer's button went down on.
    pressed: Option<u32>,
    /// Where the pressed pointer last reported, for pan travel.
    pan_at: Option<(f32, f32)>,
    /// The finger on the display.
    contact: Option<pointer::Contact>,
    /// The drop target a file drag is over, and where it last was,
    /// between enter and leave.
    drag_over: Option<(u32, f32, f32)>,
}

impl<C: Calls, H: Http> Host<C, H> {
    #[cfg(all(target_os = "linux", feature = "reader-trial"))]
    pub(crate) fn size_document(
        &mut self,
        measurement: crate::desktop::reader::Measurement,
    ) -> Result<(), String> {
        if measurement.apply(&mut self.engine)? {
            self.settle()?;
        }
        Ok(())
    }

    /// Boot `plan` at `url` on a display of `size` pixels, with links that admit any plan.
    /// A product boots with its own ([`Host::boot_product`]).
    pub fn boot(
        plan: Plan,
        url: &str,
        calls: C,
        http: H,
        size: (u32, u32),
    ) -> Result<Self, String> {
        let links = exact_core_link::dynamic_images(StyleColumn::Neutral);
        Self::boot_product(plan, url, calls, http, size, links)
    }
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    pub fn boot_product(
        plan: Plan,
        url: &str,
        calls: C,
        http: H,
        size: (u32, u32),
        links: Links,
    ) -> Result<Self, String> {
        let platform = Box::new(font::Measurer);
        Self::boot_measured(plan, url, calls, http, size, links, platform)
    }

    /// Use the toolkit's measurements when it draws the text and controls.
    pub fn boot_measured(
        plan: Plan,
        url: &str,
        calls: C,
        http: H,
        size: (u32, u32),
        links: Links,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
    ) -> Result<Self, String> {
        let mut host = Self::open_measured(plan, url, calls, http, size, links, platform)?;
        host.settle()?;
        Ok(host)
    }

    /// A world supplies its first public record before taking the initial revision.
    pub(crate) fn open_measured(
        plan: Plan,
        url: &str,
        calls: C,
        http: H,
        size: (u32, u32),
        links: Links,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
    ) -> Result<Self, String> {
        Self::start_measured(plan, (1, url, |_| {}), calls, http, size, links, platform)
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    #[cfg(all(target_os = "linux", feature = "desktop"))]
    pub(crate) fn engine(&self) -> &CoreEngine<DATA, EDITS, ROUTES, SELECT> {
        &self.engine
    }

    #[cfg(all(target_os = "linux", feature = "desktop"))]
    pub(crate) fn provider(&self) -> &H {
        &self.http
    }

    /// Plain passive boxes have no entry. Use the snapshot for node membership.
    pub fn companion(&self) -> &TerminalCompanion {
        &self.companion
    }

    pub fn focus(&self) -> Option<u32> {
        self.focus
    }

    /// Number of locally held field drafts and scroll offsets (for retention checks).
    pub fn retained_counts(&self) -> (usize, usize) {
        (self.typed.len(), self.scroll.len())
    }

    /// Put the focus on `node`, or on nothing, as a page's `focus()` does.
    pub fn set_focus(&mut self, node: Option<u32>) {
        self.focus = node;
        self.stale = true;
    }

    /// Replace the focus search, for a check that seeds another rule.
    pub fn search_with(&mut self, search: Search) {
        self.search = search;
    }

    /// The frame presented, which input is aimed at.
    pub fn presented(&self) -> Option<&Painted> {
        self.presented.as_ref()
    }

    /// Whether a frame is due: the session changed since the last one was presented.
    pub fn stale(&self) -> bool {
        self.stale
    }

    /// The node an author named with `id` or `testId`, in the applied revision.
    pub fn find(&self, name: &str) -> Option<u32> {
        let named = |m: &exact_core_engine::TerminalNodeMeta| {
            m.id.as_deref() == Some(name) || m.test_id.as_deref() == Some(name)
        };
        let found = self.companion.nodes.iter().find(|(_, m)| named(m));
        found.map(|(&node, _)| node)
    }

    /// The text of the node an author named `name`, as the applied revision holds it.
    pub fn text(&self, name: &str) -> Option<String> {
        let row = self.snapshot.row::<exact_scene::Text>(self.find(name)?);
        row.map(|(_, text)| text.clone())
    }

    /// The session's location.
    pub fn url(&self) -> String {
        self.engine.url()
    }

    /// The size the session is laid out at, in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Lay the session out again for a display of `size` pixels.
    pub fn resize(&mut self, size: (u32, u32)) -> Result<(), String> {
        self.resize_scaled(size, 1.)
    }

    pub fn resize_scaled(&mut self, size: (u32, u32), text_scale: f32) -> Result<(), String> {
        if self.size != size {
            self.cancel_height()?;
        }
        self.set_viewport(size, text_scale);
        self.settle()
    }

    pub(crate) fn set_viewport(&mut self, size: (u32, u32), text_scale: f32) {
        self.size = size;
        self.engine.resize(Viewport {
            font: font::SIZE * text_scale,
            ..viewport(size)
        });
        self.stale = true;
    }

    /// Run every turn that is ready, answer the calls and the HTTP work they release, do
    /// what their actions ask of the host, and apply the revision they publish, which is
    /// acknowledged when its frame is presented ([`Host::present`]). This is the one place
    /// that runs the engine: what posts input sets `posted` and leaves the turn to it.
    pub fn settle(&mut self) -> Result<(), String> {
        self.settle_from(false)
    }

    fn settle_from(&mut self, press: bool) -> Result<(), String> {
        for turn in 0..64 {
            while self.engine.run() != Verdict::Idle {}
            // This display never replays old turns. Each can hold a whole field.
            self.engine.forget_turns(self.engine.next_turn_index());
            let calls: Vec<exact_engine_api::Call<Capability>> = self.engine.released_calls();
            let work = self.engine.take_work();
            if C::cancellable() {
                for retired in self.engine.take_cancelled() {
                    self.asked.retain(|key, capability| {
                        if capability.ticket() != retired {
                            return true;
                        }
                        self.calls.cancel(*key);
                        false
                    });
                }
            }
            if press && turn == 0 {
                self.engine
                    .take_clipboard_writes(|text| self.calls.write_text(text));
            }
            let commands = self.engine.drain_terminal_commands();
            for call in &calls {
                // A completion in the next turn cannot reuse the initiating press.
                self.ask(call, press && turn == 0);
            }
            // What a function answered at once is here already; the rest arrives later.
            let mail = self.mailbox.take();
            self.deliveries += mail.len() as u64;
            // A topic announce since the last pass re-asks the
            // resources watching it, with no input turn needed.
            let refresh = self.calls.take_refresh().unwrap_or_default();
            if !refresh.is_empty() {
                let refs: Vec<&str> = refresh.iter().map(String::as_str).collect();
                self.engine.refresh_terminal_sources(&refs)?;
            }
            let quiet = calls.is_empty()
                && work.is_empty()
                && commands.is_empty()
                && mail.is_empty()
                && refresh.is_empty();
            for arrived in mail {
                match arrived {
                    Mail::Called(call, reply) => {
                        if let Some(capability) = self.asked.remove(&call) {
                            self.engine.deliver(&capability, Reply::Called(reply));
                        }
                    }
                    Mail::Fetched(capability, reply) => {
                        self.http.finished(&capability);
                        self.engine.deliver(&capability, reply);
                    }
                    Mail::Typed(field, text) => {
                        self.typing = None;
                        if let Some(text) = text {
                            self.type_text(field, text);
                        }
                    }
                }
            }
            #[cfg(all(target_os = "linux", feature = "commands", feature = "sends"))]
            self.http.window_epoch(self.engine.seen_auth_epoch());
            for item in work {
                let answer = HttpAnswer::to(item.capability.clone(), &self.mailbox);
                self.http.submit(&item, answer);
            }
            self.http.dispatch(&|cap| self.engine.http_owner(cap));
            for (name, arguments) in commands {
                self.command(&name, &arguments);
            }
            self.take()?;
            if quiet && !std::mem::take(&mut self.posted) {
                if self.unshown.is_none() && !self.awaiting_display {
                    let open = self.engine.open_modals();
                    if self.companion.open_modals != open {
                        self.companion.open_modals = open;
                        self.stale = true;
                    }
                }
                let gone = |focus: u32| self.snapshot.item(focus).is_none();
                if self.focus.is_some_and(gone) {
                    self.focus = None;
                }
                self.refresh();
                return Ok(());
            }
        }
        Err("the session ran 64 passes without settling; check its resources and actions for one that asks again on every answer".into())
    }

    /// Apply the revision the engine has published, then do what actions asked of a node
    /// it may hold. While an applied revision waits for its frame the engine keeps what
    /// changes and publishes it as one revision once that frame is presented, so a call
    /// that returns here loses nothing: [`Host::present`] settles again.
    fn take(&mut self) -> Result<(), String> {
        if self.unshown.is_some() || self.awaiting_display {
            return Ok(());
        }
        self.engine
            .prepare_list_viewports()
            .map_err(|v| format!("list viewport measurement failed: {v:?}"))?;
        // A projection admits only passive views with fixed membership
        // and metadata. A fallback takes a fresh companion in the same turn.
        let taken = if self.engine.presentation_offsets().is_some() {
            self.engine.take_revision()?.map(|rev| (rev, None))
        } else {
            self.engine
                .take_revision_with_display(Some(&self.companion))?
                .map(|(rev, meta)| (rev, Some(meta)))
        };
        if let Some((revision, companion)) = taken {
            self.snapshot.apply(&revision)?;
            if let Some(companion) = companion {
                // A later turn can replace a route before GTK paints this revision.
                #[cfg(all(target_os = "linux", feature = "desktop"))]
                if let Some(media) = self.media.as_deref_mut() {
                    *media = self.engine.image_and_vector_rows()?;
                }
                let navigation = crate::navigation::Navigation::read(
                    &self.snapshot,
                    &companion,
                    self.engine.selected_tab_orders(),
                );
                if (navigation.visit, &navigation.panels)
                    != (self.navigation.visit, &self.navigation.panels)
                {
                    self.menus.dismiss(0);
                    self.editor = None;
                } else {
                    self.menus.refresh(&self.snapshot, &companion, |n| {
                        navigation.covered(&self.snapshot, n)
                    });
                }
                self.navigation = navigation;
                self.navigation.back = self.engine.back_top_visit().is_some();
                self.companion = companion;
                if self.editor.as_ref().is_some_and(|e| {
                    let field = e.field;
                    self.inert(field.node)
                        || self
                            .snapshot
                            .item(field.node)
                            .is_none_or(|i| i.node.generation != field.generation)
                }) {
                    self.editor = None;
                }
            } else {
                self.companion.revision = revision.header.revision;
            }
            self.unshown = Some(revision.header.revision);
            // What the engine now holds as a field's value replaces what was typed into it;
            // drop entries for unmounted fields and scrollers.
            let held = &self.companion.nodes;
            self.typed
                .retain(|node, _| held.get(node).is_some_and(|m| m.value.is_none()));
            self.scroll
                .retain(|&node, _| self.snapshot.item(node).is_some());
            self.end_lists
                .retain(|&node, _| self.snapshot.item(node).is_some());
            self.stale = true;
        }
        self.place_end_lists();
        for (name, target) in std::mem::take(&mut self.aimed) {
            let node = match name {
                Aimed::Edit(_) => editor_node(&self.companion, &target),
                _ => self.find(&target),
            };
            let Some(node) = node else { continue };
            if let Some(requests) = &mut self.native_aim {
                requests.push((node, name));
                self.stale = true;
                continue;
            }
            match name {
                Aimed::Focus => {
                    self.focus = Some(node);
                    self.stale = true;
                }
                Aimed::Reveal => self.reveal(node),
                Aimed::Edit(edit) => self.apply_edit(node, edit),
            }
        }
        Ok(())
    }

    /// Hand a call to the app's function, with the answer it is to give.
    fn ask(&mut self, call: &exact_engine_api::Call<Capability>, _activated: bool) {
        self.calls_asked += 1;
        self.asked.insert(self.calls_asked, call.capability.clone());
        let answer = Answer::to(self.calls_asked, self.mailbox.clone());
        #[cfg(any(test, feature = "providers"))]
        let answer = {
            let mut answer = answer;
            answer.activated = _activated;
            answer
        };
        let mut reader = exact_plan::bytes::Reader::new(&call.args);
        let decoded = match Value::decode(&mut reader) {
            Ok(value) => value,
            Err(e) => {
                let source = &call.source;
                let message = format!("the arguments of `{source}` do not decode: {e:?}");
                return answer.fail_or(Err(message), CallFailureKind::BadArguments);
            }
        };
        let args = match &decoded {
            Value::List(items) => items.as_ref(),
            value => std::slice::from_ref(value),
        };
        #[cfg(all(target_os = "linux", feature = "activities"))]
        let Some(answer) = crate::desktop::activity::dispatch(
            self.activities.as_deref_mut(),
            &call.source,
            args,
            answer,
        ) else {
            return;
        };
        #[cfg(feature = "providers")]
        if let Some(cmd) = self.calls.view_command(&call.source, args) {
            if self.view_commands.len() >= 32 {
                return answer.give(Err("too many pending Linux view commands".into()));
            }
            self.view_commands.push(cmd);
            self.stale = true;
            return answer.give(Ok(Value::Unit));
        }
        self.calls.call(&call.source, args, answer);
    }

    /// Call `wake` whenever something arrives for the session from another thread: the
    /// loop that shows the session wakes and settles it.
    pub fn wake_with(&self, wake: Box<dyn Fn() + Send>) {
        self.mailbox.wake_with(wake);
    }

    /// How many calls the app's functions have yet to answer.
    pub fn unanswered(&self) -> usize {
        self.asked.len()
    }

    fn acknowledgement(&self, revision: u64) -> Acknowledgement {
        Acknowledgement {
            session: self.snapshot.header.session,
            generation: self.snapshot.header.generation,
            revision,
        }
    }

    /// A command a committed action gave the host. One that names a node waits until the
    /// revision that may hold the node is applied ([`Host::take`]).
    fn command(&mut self, name: &str, arguments: &[Value]) {
        if let Some((id, edit)) = exact_core_engine::EditorCommand::read(name, arguments) {
            self.aimed.push((Aimed::Edit(edit), id));
            return;
        }
        let word = |at: usize| arguments.get(at).and_then(Value::as_str);
        match (name, word(0)) {
            #[cfg(all(target_os = "linux", feature = "signed-live"))]
            ("deliveryCheck", _) if arguments.is_empty() => self.delivery = Some(Request::Check),
            #[cfg(all(target_os = "linux", feature = "signed-live"))]
            ("deliveryActivate", _) if arguments.is_empty() => {
                self.delivery = Some(Request::Activate)
            }
            ("preventDefault", _) => self.prevented = true,
            ("close", None | Some("")) => self.closed = true,
            ("close", Some(dialog)) => {
                self.engine.close_terminal_modal_silently(dialog);
            }
            ("blur", _) => {
                self.blur = self.editor.as_ref().map(|e| e.field);
                self.stale |= self.blur.is_some();
            }
            ("focus", Some(target)) => self.aimed.push((Aimed::Focus, target.to_string())),
            ("scrollIntoView", Some(target)) => {
                self.aimed.push((Aimed::Reveal, target.to_string()));
            }
            ("showOpenFilePicker", Some(target)) => {
                let multiple = matches!(arguments.get(1), Some(Value::Bool(true)));
                if let Some(paths) = self.calls.open_file_picker(target, multiple) {
                    if let Some(node) = editor_node(&self.companion, target) {
                        for path in &paths {
                            // The field's change handler hears each
                            // chosen path, as the web picker delivers
                            // the file to the input it names.
                            let _ = self.engine.terminal_change(node, path);
                        }
                        self.posted = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// A key of a keypad, against the frame presented. A shown button whose
    /// `aria-keyshortcuts` names the key takes it first, and is pressed unless it is
    /// disabled. Otherwise the page's `keydown` handlers hear it, at the focus and up
    /// from it, and one that calls `preventDefault()` keeps it. Otherwise the key does
    /// what a keypad's keys do: an arrow moves the focus, Ok presses it or puts the
    /// system's keyboard up for a field, Back goes one step back, and Escape dismisses an
    /// open dialog.
    pub fn key(&mut self, key: Key) -> Result<After, String> {
        self.strike(key, false)
    }

    /// A key still held, repeating. A repeat is not a press: a button takes its key again
    /// and is not pressed again, and Ok, Back and Escape act once for one hold. An arrow
    /// keeps moving the focus.
    pub fn repeat(&mut self, key: Key) -> Result<After, String> {
        self.strike(key, true)
    }

    fn strike(&mut self, key: Key, repeat: bool) -> Result<After, String> {
        if !self.menus.stack.is_empty() && matches!(key, Key::Back | Key::Named("Escape")) {
            if !repeat {
                self.dismiss_menu(self.menus.stack.len() - 1);
            }
            return Ok(self.after());
        }
        if let Some(name) = key.name() {
            if let Some(button) = self.answers(name, Held::default()) {
                if !repeat && self.enabled(button) {
                    self.press(button)?;
                }
                return Ok(self.after());
            }
            if self.heard(name)? {
                return Ok(self.after());
            }
        }
        match key {
            Key::Arrow(direction) => {
                self.step(direction);
                self.settle()?;
            }
            _ if repeat => {}
            Key::Ok => match self.live_focus() {
                Some(field) if self.editable(field) => self.ask_keyboard(field),
                Some(focus) => self.press(focus)?,
                None => {}
            },
            Key::Back => {
                return match self.back()? {
                    After::Leave if self.leave.as_mut().is_some_and(|leave| leave()) => {
                        Ok(After::Stay)
                    }
                    after => Ok(after),
                };
            }
            Key::Named("Escape") if !self.companion.open_modals.is_empty() => return self.back(),
            Key::Named(_) => {}
        }
        Ok(self.after())
    }

    /// Let the page's `keydown` handlers hear a key, at the focus and up from it, or at
    /// the open dialog. Says whether one kept the key with `preventDefault()`, or the app
    /// closed.
    fn heard(&mut self, name: &str) -> Result<bool, String> {
        self.prevented = false;
        let dialog = self
            .companion
            .open_modals
            .last()
            .and_then(|id| self.find(id));
        let focus = self.live_focus();
        self.engine.dispatch_terminal_key(focus, dialog, name)?;
        self.settle()?;
        Ok(self.prevented || self.closed)
    }

    fn after(&self) -> After {
        match self.closed {
            true => After::Close,
            false => After::Stay,
        }
    }

    pub(crate) fn inert(&self, node: u32) -> bool {
        self.navigation.covered(&self.snapshot, node)
            || self.snapshot.authored_inert(node)
            || self.menus.hidden(&self.snapshot, &self.companion, node)
    }

    pub fn title(&self) -> Option<&str> {
        self.companion
            .nodes
            .values()
            .find_map(|m| m.head_title.as_deref())
    }

    pub fn submit(&mut self, node: u32) -> Result<(), String> {
        if self.enabled(node) && !self.inert(node) {
            self.engine.terminal_submit(node)?;
            self.settle()?;
        }
        Ok(())
    }

    pub fn commands<K: Clone + Ord>(
        &self,
        normalize: impl Fn(&str) -> Option<K>,
    ) -> Vec<exact_core_engine::DesktopCommand<K>> {
        self.engine
            .desktop_commands(&self.snapshot, |node| !self.inert(node), normalize)
    }

    pub fn region(
        &self,
        node: u32,
        sites: &[exact_core_plan::remote::Site],
    ) -> Option<(usize, exact_core_plan::remote::Content<'_>)> {
        self.engine.terminal_region(node, sites)
    }

    pub fn reorders(&self) -> Vec<exact_core_engine::ReorderPart> {
        self.engine.terminal_reorders()
    }

    pub fn gesture(
        &mut self,
        node: u32,
        generation: u32,
        kind: exact_motion::gesture::GestureCommitKind,
    ) -> Result<(), String> {
        use exact_motion::gesture::GestureCommitKind::*;
        if !kind.is_valid() {
            return Ok(());
        }
        if self.companion.nodes.get(&node).is_some_and(|m| {
            (m.has_gesture || matches!(kind, ReorderDrop(_))) && !m.pointer_ignored
        }) && self.snapshot().item(node).is_some_and(|n| {
            n.node.generation == generation && n.node.flags & exact_scene::flag::DISABLED == 0
        }) && !self.inert(node)
        {
            if matches!(kind, ReorderDrop(_)) {
                self.engine
                    .terminal_reorder(node, generation, &kind.format_payload())?;
                return self.settle();
            }
            use exact_plan::{EventKind as Event, Value::Number};
            let (event, args): (_, &[exact_plan::Value]) = match kind {
                SwipeLeft => (Event::Swipeleft, &[]),
                SwipeRight => (Event::Swiperight, &[]),
                DoubleTap => (Event::Dblclick, &[]),
                TransformRelease {
                    x,
                    y,
                    scale,
                    vx,
                    vy,
                    vscale,
                } if [x, y, scale].iter().all(|&a| (a as f32).is_finite()) && scale as f32 > 0. => {
                    (
                        Event::Transformrelease,
                        &[
                            Number(x),
                            Number(y),
                            Number(scale),
                            Number(vx),
                            Number(vy),
                            Number(vscale),
                        ],
                    )
                }
                LongPress => (Event::Longpress, &[]),
                PanRelease { vx, vy } => (Event::Panrelease, &[Number(vx), Number(vy)]),
                HeightRelease { height, velocity } => {
                    (Event::Heightrelease, &[Number(height), Number(velocity)])
                }
                DetentRelease { target, velocity } if (target as f32).is_finite() => {
                    (Event::Detentrelease, &[Number(target), Number(velocity)])
                }
                _ => return Ok(()),
            };
            self.engine.terminal_gesture(node, event, args)?;
            self.settle()?;
        }
        Ok(())
    }

    pub fn hover(&mut self, node: u32, entered: bool) -> Result<(), String> {
        if self
            .companion
            .nodes
            .get(&node)
            .is_some_and(|m| m.has_hover && !m.pointer_ignored)
            && !self.inert(node)
        {
            self.engine.terminal_hover(node, entered)?;
            self.settle()?;
        }
        Ok(())
    }

    /// Press `node` as the frame shows it.
    pub fn press(&mut self, node: u32) -> Result<(), String> {
        let meta = self.companion.nodes.get(&node);
        if !self.enabled(node) || self.inert(node) {
            return Ok(());
        }
        if meta.is_some_and(|m| m.popover.is_some()) {
            let Some(binding) = self.menu_binding(node) else {
                return Ok(());
            };
            if meta.is_some_and(|m| m.has_press) {
                self.prevented = false;
                self.engine.post(Event::Press { node });
                self.settle_from(true)?;
                if self.prevented || self.menu_binding(node).as_ref() != Some(&binding) {
                    return Ok(());
                }
            }
            self.menus.activate(binding);
            self.stale = true;
            return Ok(());
        }
        if let Some(path) = meta
            .filter(|m| !m.has_press)
            .and_then(|m| m.href.as_deref())
            .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        {
            let fragment = path.split_once('#').map(|(_, part)| part.to_owned());
            if self.engine.open(path).is_ok() {
                self.finish_link(fragment)?;
            }
            return Ok(());
        }
        let command = meta.and_then(|m| m.dialog_command.clone());
        self.prevented = false;
        if command.is_none() || meta.is_some_and(|m| m.has_press) {
            self.engine.post(Event::Press { node });
            self.settle_from(true)?;
        }
        if let Some((action, id)) = command.filter(|_| !self.prevented && self.enabled(node)) {
            match action.as_str() {
                "show-modal" if self.find(&id).is_some() => {
                    self.engine.show_terminal_modal(&id);
                    self.settle()?;
                }
                "close" | "request-close" => self.close_dialog(&id, action == "request-close")?,
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn finish_link(&mut self, fragment: Option<String>) -> Result<(), String> {
        if let Some(target) = fragment {
            self.aimed.push((Aimed::Reveal, target));
        }
        self.settle()
    }

    fn menu_binding(&self, node: u32) -> Option<exact_core_engine::terminal_menus::Binding> {
        self.companion.menu_binding(&self.snapshot, node, |n| {
            self.navigation.covered(&self.snapshot, n)
        })
    }

    pub(crate) fn dismiss_menu(&mut self, depth: usize) {
        self.menus.dismiss(depth);
        self.stale = true;
    }

    fn close_dialog(&mut self, id: &str, request: bool) -> Result<(), String> {
        let Some(node) = self.find(id) else {
            return Ok(());
        };
        if !self.companion.open_modals.iter().any(|s| s == id) {
            return Ok(());
        }
        if request {
            self.prevented = false;
            self.engine.terminal_dialog_event(node, true)?;
            self.settle()?;
            if self.prevented {
                return Ok(());
            }
        }
        if self.engine.close_terminal_modal_silently(id) {
            self.engine.terminal_dialog_event(node, false)?;
            self.settle()?;
        }
        Ok(())
    }

    /// Measure field carets in the authored face a native painter
    /// paints, so a click and the IME window land where the glyphs
    /// stand instead of where the bitmap strike would put them.
    pub fn field_advance_with(&mut self, advance: crate::paint::FieldAdvance) {
        self.advance = Some(advance);
    }

    /// The caret's place in `node`'s authored face (x, line top,
    /// line height), where a native measure stands.
    pub fn field_caret_advance(
        &self,
        node: u32,
        text: &str,
        at: usize,
    ) -> Option<(f32, f32, f32)> {
        let advance = self.advance.as_ref()?;
        let style = crate::paint::FieldStyle::of(self.companion.nodes.get(&node));
        advance(text, at, style)
            .filter(|(x, y, h)| x.is_finite() && y.is_finite() && h.is_finite() && *h > 0.)
    }

    /// A native editor sees the same outstanding draft as a painted field.
    pub fn field_text(&self, node: u32) -> &str {
        field_value(&self.snapshot, &self.companion, &self.typed, node)
    }

    /// A field's selection as ordered character offsets, where
    /// one was set; the caret is one of the two ends.
    pub fn selection(&self, node: u32) -> Option<[u32; 2]> {
        self.selection
            .get(&node)
            .map(|&[anchor, caret]| [anchor.min(caret), anchor.max(caret)])
    }

    /// The text a field's selection covers, for copy and cut.
    pub fn selected_text(&self, node: u32) -> String {
        let text = self.field_text(node);
        let chars = text.chars().count() as u32;
        let [start, end] = self.selection(node).unwrap_or([chars, chars]);
        text.chars()
            .skip(start.min(chars) as usize)
            .take(end.min(chars).saturating_sub(start.min(chars)) as usize)
            .collect()
    }

    /// Write text to the system clipboard, as `copyText` does.
    pub fn write_clipboard(&self, text: &str) {
        self.calls.write_text(text);
    }

    /// The IME composition standing in `node`, if one is.
    pub fn composition(&self, node: u32) -> Option<&str> {
        self.composition
            .as_ref()
            .filter(|(field, _)| *field == node)
            .map(|(_, text)| text.as_str())
    }

    /// Set the IME composition in `node`: painted over the
    /// selection, underlined, without touching the value. An
    /// empty string ends it without committing (a cancel, or
    /// the composition the commit replaced).
    pub fn compose(&mut self, node: u32, text: &str) {
        self.composition = (!text.is_empty()).then(|| (node, text.to_string()));
        self.stale = true;
    }

    /// Drop a composition whose field lost the focus, so it
    /// cannot reappear when the field is focused again.
    pub fn retain_composition(&mut self) {
        if self
            .composition
            .as_ref()
            .is_some_and(|(field, _)| self.focus != Some(*field))
        {
            self.composition = None;
            self.stale = true;
        }
    }

    /// Apply an editor command a committed action gave the host:
    /// select the field's text, set its selection range, or replace
    /// a range of it. Offsets are characters, clamped to the text.
    fn apply_edit(&mut self, node: u32, edit: exact_core_engine::EditorCommand) {
        use exact_core_engine::EditorCommand;
        let text = self.field_text(node).to_string();
        let chars = text.chars().count() as u32;
        match edit {
            EditorCommand::Select => {
                self.focus = Some(node);
                self.selection.insert(node, [0, chars]);
            }
            EditorCommand::Range { offsets, .. } => {
                self.focus = Some(node);
                self.selection
                    .insert(node, [offsets[0].min(chars), offsets[1].min(chars)]);
            }
            EditorCommand::Replace(replacement) => {
                let (start, end) = match replacement.range {
                    Some([a, b]) => (a.min(b).min(chars), a.max(b).min(chars)),
                    None => self
                        .selection(node)
                        .map_or((chars, chars), |[a, b]| (a.min(chars), b.min(chars))),
                };
                let mut next: String = text.chars().take(start as usize).collect();
                next.push_str(&replacement.text);
                next.extend(text.chars().skip(end as usize));
                let caret = start + replacement.text.chars().count() as u32;
                self.selection.insert(node, [caret, caret]);
                self.type_text(node, next);
            }
        }
        self.stale = true;
    }

    /// Insert `text` into the field at its selection, replacing it,
    /// as a paste does; the caret lands after the inserted text.
    pub fn insert_text(&mut self, node: u32, text: &str) -> Result<(), String> {
        let current = self.field_text(node).to_string();
        let chars = current.chars().count() as u32;
        let [start, end] = self.selection(node).unwrap_or([chars, chars]);
        let (start, end) = (start.min(chars), end.min(chars));
        let mut next: String = current.chars().take(start as usize).collect();
        next.push_str(text);
        next.extend(current.chars().skip(end as usize));
        let caret = start + text.chars().count() as u32;
        self.selection.insert(node, [caret, caret]);
        self.enter(node, next)
    }

    /// Paste into the field: its paste handler hears the
    /// ClipboardEvent first; unless it calls preventDefault()
    /// (files, oversized text), the text inserts at the caret.
    pub fn paste_text(&mut self, node: u32, text: &str, files: &[String]) -> Result<(), String> {
        self.prevented = false;
        let heard = self.engine.terminal_paste(node, text, files)?;
        if heard {
            self.posted = true;
            self.settle()?;
            if self.prevented {
                return Ok(());
            }
        }
        if text.is_empty() {
            return Ok(());
        }
        self.insert_text(node, text)
    }

    /// Tell the field's selectionchange handler where its
    /// selection now stands.
    pub fn notify_selection(&mut self, node: u32) -> Result<(), String> {
        let text = self.field_text(node).to_string();
        let chars = text.chars().count() as u32;
        let [start, end] = self.selection(node).unwrap_or([chars, chars]);
        self.engine
            .terminal_selection_change(node, &text, start.min(chars), end.min(chars))?;
        self.posted = true;
        self.settle()
    }

    /// Give the field `node` the text `text`, as typing it would.
    pub fn enter(&mut self, node: u32, text: String) -> Result<(), String> {
        self.type_text(node, text);
        self.settle()
    }

    fn type_text(&mut self, field: u32, text: String) {
        if !self.enabled(field)
            || self.inert(field)
            || self
                .companion
                .nodes
                .get(&field)
                .and_then(|m| m.preferences.as_deref())
                .is_some_and(|p| p.read_only)
        {
            return;
        }
        if let Some(e) = self
            .editor
            .as_mut()
            .filter(|e| e.field.node == field && e.initial.is_some())
        {
            e.changed = Some(text.clone());
        }
        self.typed.insert(field, text.clone());
        self.stale = true;
        self.posted = true;
        self.engine.post(Event::Text { node: field, text });
    }

    #[cfg(all(target_os = "linux", feature = "desktop"))]
    pub(crate) fn size_images(
        &mut self,
        sizes: &[exact_image_api::ImageSize],
    ) -> Result<(), String> {
        use exact_engine_api::Verdict;
        if !sizes.is_empty() {
            match self.engine.image_sizes(sizes) {
                Verdict::Accepted => self.settle()?,
                Verdict::Idle | Verdict::Dropped => (),
                verdict => return Err(format!("could not measure images: {verdict:?}")),
            }
        }
        Ok(())
    }

    /// Use `pictures` as the app's pictures: each image the scene holds shows the picture
    /// given for its source. An app that draws (a graph, a camera's frame) wakes the loop
    /// when it has a new picture, and the session asks for it as it settles.
    pub fn pictures_with(&mut self, pictures: Pictures) {
        self.pictures = Some(pictures);
        self.refresh();
    }

    /// Use `vectors` for inline Svg drawings: asked with a plan
    /// site, its scheme, and its resolved paint rows, it gives the
    /// rasterized picture for that mounted drawing.
    pub fn vectors_with(&mut self, vectors: Vectors) {
        self.vectors = Some(vectors);
        self.refresh();
    }

    /// Ask the provider for each mounted Svg root's drawing, keyed
    /// by the plan site the engine reports for it, and forget the
    /// drawings of roots no longer mounted. The root's parts ride
    /// along, so bound paint resolves per mounted instance: two
    /// roots of one site in different colours draw differently,
    /// and a colour change asks again and repaints.
    fn refresh_vectors(&mut self) {
        if self.vectors.is_none() {
            return;
        }
        let Ok((_, rows)) = self.engine.image_and_vector_rows() else {
            return;
        };
        // Each row belongs to its nearest Svg ancestor (itself for a
        // root); a part with no root is not drawn here.
        let root_of = |mut node: u32| loop {
            let item = self.snapshot.item(node)?;
            if Kind::of(item.node.kind) == Some(Kind::Svg) {
                return Some(node);
            }
            node = self.snapshot.parent(node)?;
        };
        let mut roots: Vec<(u32, u32, Vec<VectorNodeRow>)> = Vec::new();
        for row in rows {
            let Some(root) = root_of(row.node) else {
                continue;
            };
            match roots.iter_mut().find(|(node, _, _)| *node == root) {
                Some((_, _, parts)) => parts.push(row),
                None if row.node == root => roots.push((root, row.site, vec![row])),
                // A part seen before its root: hold it under the root
                // with a placeholder site the root row then fills in.
                None => roots.push((root, u32::MAX, vec![row])),
            }
        }
        for (root, site, parts) in &mut roots {
            if *site == u32::MAX {
                *site = parts
                    .iter()
                    .find(|row| row.node == *root)
                    .map_or(u32::MAX, |row| row.site);
            }
        }
        roots.retain(|(_, site, _)| *site != u32::MAX);
        let before = self.given_vectors.len();
        self.given_vectors
            .retain(|node, _| roots.iter().any(|(root, _, _)| root == node));
        self.stale |= self.given_vectors.len() != before;
        // The scheme a root paints in: the nearest colour-scheme
        // scope at or above it, as the painter's palette enters it.
        let dark = |root: u32| {
            let mut node = Some(root);
            while let Some(id) = node {
                if let Some(dark) = self.companion.scopes.get(&id).and_then(|s| s.dark) {
                    return dark;
                }
                node = self.snapshot.parent(id);
            }
            false
        };
        let schemes: Vec<bool> = roots.iter().map(|(root, _, _)| dark(*root)).collect();
        let Some(vectors) = self.vectors.as_mut() else {
            return;
        };
        for ((node, site, parts), dark) in roots.into_iter().zip(schemes) {
            if let Some(picture) =
                vectors(site, dark, &parts).filter(|p| self.given_vectors.get(&node) != Some(p))
            {
                self.given_vectors.insert(node, picture);
                self.stale = true;
            }
        }
    }

    /// Ask the app for the picture of each image source the scene holds, and forget the
    /// pictures of sources it no longer holds.
    fn refresh(&mut self) {
        self.refresh_vectors();
        let Some(pictures) = self.pictures.as_mut() else {
            return;
        };
        let nodes = self.companion.nodes.values();
        let mut held: Vec<&str> = nodes.filter_map(|m| m.image_source.as_deref()).collect();
        held.sort_unstable();
        held.dedup();
        let before = self.given.len();
        self.given
            .retain(|source, _| held.binary_search(&source.as_str()).is_ok());
        self.stale |= self.given.len() != before;
        for source in held {
            if let Some(picture) = pictures(source).filter(|p| self.given.get(source) != Some(p)) {
                self.given.insert(source.to_string(), picture);
                self.stale = true;
            }
        }
    }

    /// Use `keyboard` as the system's keyboard: Ok on a field asks it for the field's text.
    pub fn keyboard_with(&mut self, keyboard: Keyboard) {
        self.keyboard = Some(keyboard);
    }

    /// Use `leave` as what the system does when a keypad's Back has no step left in the
    /// app. With none, or when it takes the app nowhere, the key reports [`After::Leave`].
    pub fn leave_with(&mut self, leave: Leave) {
        self.leave = Some(leave);
    }

    /// Ok on the field `field`: put the system's keyboard up for it, titled with the
    /// field's name. The keys are the keyboard's until it gives its text.
    fn ask_keyboard(&mut self, field: u32) {
        let Some(keyboard) = self.keyboard.as_mut().filter(|_| self.typing.is_none()) else {
            return;
        };
        let title = self.snapshot.name(field).unwrap_or_default();
        let text = field_value(&self.snapshot, &self.companion, &self.typed, field);
        self.typing = Some(field);
        keyboard(&title, text, Typed::into(field, self.mailbox.clone()));
    }

    /// The focus, if the presented frame shows it and it is enabled: the control a key
    /// acts on. A focus behind an open dialog, or one not yet shown, takes no key.
    fn live_focus(&self) -> Option<u32> {
        let controls = self.presented.iter().flat_map(|shown| &shown.controls);
        let shown = |focus: u32| controls.clone().any(|control| control.node == focus);
        self.focus
            .filter(|&focus| self.enabled(focus) && shown(focus))
    }

    fn editable(&self, node: u32) -> bool {
        let item = self.snapshot.item(node);
        item.is_some_and(|item| item.node.flags & flag::EDITABLE != 0)
    }

    fn enabled(&self, node: u32) -> bool {
        let item = self.snapshot.item(node);
        item.is_some_and(|item| item.node.flags & flag::DISABLED == 0)
    }

    /// The first button presented whose `aria-keyshortcuts` names `key` with the
    /// modifiers `held`, enabled or not: a disabled one still takes its key. Enter and
    /// Space on a focused button are that button's.
    fn answers(&self, key: &str, held: Held) -> Option<u32> {
        let shown = self.presented.as_ref()?;
        let presses = matches!(key, "Enter" | " ") && held.types();
        if presses && self.focus.is_some_and(|focus| self.button(focus)) {
            return None;
        }
        let declares = |node: &u32| {
            let meta = self.companion.nodes.get(node);
            let chords = meta
                .and_then(|m| m.aria_keyshortcuts.as_deref())
                .unwrap_or("");
            chords
                .split_ascii_whitespace()
                .any(|chord| chord_matches(chord, key, held))
        };
        let mut controls = shown.controls.iter().map(|control| control.node);
        controls.find(|node| self.button(*node) && declares(node))
    }

    /// A button, or a box an author made pressable.
    fn button(&self, node: u32) -> bool {
        let kind = self
            .snapshot
            .item(node)
            .and_then(|item| Kind::of(item.node.kind));
        matches!(kind, Some(Kind::Button | Kind::Pressable))
    }

    fn pressable(&self, node: u32) -> bool {
        let item = self.snapshot.item(node);
        let flagged = item.is_some_and(|item| item.node.flags & flag::PRESSABLE != 0);
        flagged || self.companion.nodes.get(&node).is_some_and(|m| m.has_press)
    }

    /// A node that is focusable for its handlers alone: not a control, a field or a
    /// pressable. One that holds a stop is no stop itself.
    fn container(&self, node: u32) -> bool {
        let item = self.snapshot.item(node);
        let kind = item.and_then(|item| Kind::of(item.node.kind));
        let plain = kind.is_some_and(|kind| !kind.drawn_by_role() && kind != Kind::Pressable);
        plain && !self.pressable(node)
    }

    fn inside(&self, node: u32, ancestor: u32) -> bool {
        let mut at = self.snapshot.parent(node);
        while let Some(parent) = at {
            if parent == ancestor {
                return true;
            }
            at = self.snapshot.parent(parent);
        }
        false
    }

    /// A control a keypad reaches by a key of its own: its `aria-keyshortcuts` names a
    /// key the keypad has, as a soft key's label does.
    fn keyed(&self, chords: Option<&str>) -> bool {
        let Keys::Keypad(keypad) = self.keys else {
            return false;
        };
        let names = keypad.iter().filter_map(|(_, key)| key.name());
        chords.unwrap_or("").split_ascii_whitespace().any(|chord| {
            names
                .clone()
                .any(|name| chord_matches(chord, name, Held::default()))
        })
    }

    /// The presented controls the focus stops at, in paint order, each with its box. On
    /// a keypad a control with a key of its own is reached by that key and is no stop for
    /// the arrows; `keyed` says whether such a control is a stop, as it is for Tab.
    fn stops(&self, keyed: bool) -> Vec<(u32, Rect)> {
        let Some(shown) = self.presented.as_ref() else {
            return Vec::new();
        };
        let reachable = |node: u32| {
            let flags = self.snapshot.item(node).map_or(0, |item| item.node.flags);
            let takes =
                flags & flag::DISABLED == 0 && flags & (flag::FOCUSABLE | flag::EDITABLE) != 0;
            takes
                && self.companion.nodes.get(&node).is_none_or(|meta| {
                    !meta.negative_tab_index
                        && (keyed || !self.keyed(meta.aria_keyshortcuts.as_deref()))
                })
        };
        let all: Vec<(u32, Rect)> = shown
            .controls
            .iter()
            .filter(|control| reachable(control.node))
            .map(|control| (control.node, control.rect))
            .collect();
        let holds = |node: u32| all.iter().any(|&(other, _)| self.inside(other, node));
        let stop = |&(node, _): &(u32, Rect)| !(self.container(node) && holds(node));
        all.iter().copied().filter(stop).collect()
    }

    /// An arrow: the focus moves to the nearest stop that way, which is scrolled into
    /// view. From no focus it takes the first stop; from a container, the first stop in
    /// it. With no stop that way the focus stays, and up or down scrolls the page a line.
    fn step(&mut self, direction: Direction) {
        let stops = self.stops(false);
        let shown = self.presented.as_ref();
        let boxed = |node: u32| {
            let controls = shown
                .map(|painted| painted.controls.as_slice())
                .unwrap_or(&[]);
            controls
                .iter()
                .find(|control| control.node == node)
                .map(|control| control.rect)
        };
        let next = match self.focus.and_then(|focus| Some((focus, boxed(focus)?))) {
            Some((focus, from)) => {
                let inner = stops.iter().find(|&&(stop, _)| self.inside(stop, focus));
                match inner.filter(|_| self.container(focus)) {
                    Some(&(inner, _)) => Some(inner),
                    None => {
                        let others: Vec<_> =
                            stops.iter().copied().filter(|s| s.0 != focus).collect();
                        (self.search)(direction, from, &others)
                    }
                }
            }
            None => stops.first().map(|&(stop, _)| stop),
        };
        match (next, direction) {
            (Some(next), _) => self.focus_by_key(next),
            (None, Direction::Down) => self.scroll_by(|_| font::LINE as f32),
            (None, Direction::Up) => self.scroll_by(|_| -(font::LINE as f32)),
            (None, _) => {}
        }
    }

    /// A key moved the focus to `node`: it is shown there and scrolled into view.
    fn focus_by_key(&mut self, node: u32) {
        self.focus = Some(node);
        self.ring = true;
        self.stale = true;
        self.reveal(node);
    }

    /// Scroll each scroller above `node` the least that brings `node` into its port.
    fn reveal(&mut self, node: u32) {
        let Some((_, mut top, _, height)) = self.snapshot.window_frame(node) else {
            return;
        };
        let mut at = self.snapshot.parent(node);
        while let Some(scroller) = at {
            at = self.snapshot.parent(scroller);
            let Some((port_top, port, content)) = self.port(scroller) else {
                continue;
            };
            let (within, offset) = (top - port_top, self.offset(scroller));
            let wanted = if within < offset {
                within
            } else if within + height > offset + port {
                within + height - port
            } else {
                offset
            };
            self.scroll_to(scroller, wanted, port, content);
            top -= self.offset(scroller);
        }
    }

    /// Transfer ordered focus, reveal and editor requests to the native presenter.
    pub fn take_native_aim(&mut self) -> Vec<(u32, Aimed)> {
        std::mem::take(self.native_aim.get_or_insert_with(Vec::new))
    }

    /// GTK keeps the live offset and reports only travel the engine observes.
    pub fn scroll_quiet_interval(&self, node: u32) -> Option<(f64, f64)> {
        self.engine.scroll_quiet_interval(node)
    }

    pub fn report_scroll(&mut self, node: u32, position: ScrollPosition) -> Result<(), String> {
        if !self
            .presented
            .iter()
            .flat_map(|p| &p.scrollers)
            .any(|p| p.node == node)
        {
            return Ok(());
        }
        // A queued offset can already be covered by the latest refill.
        // A second, shorter step could otherwise retire visible rows.
        if self
            .scroll_quiet_interval(node)
            .is_some_and(|(lo, hi)| (lo..hi).contains(&position.offset))
        {
            return Ok(());
        }
        self.engine.post(Event::Scroll {
            node,
            motion: ScrollMotion::Offset(position.offset),
            position: Some(position),
        });
        self.settle()
    }

    /// Move the single root scroller to an absolute display position.
    pub fn scroll_root(&mut self, offset: u32) -> Result<(), String> {
        if let &[root] = self.snapshot.roots() {
            if let Some((_, port, content)) = self.port(root) {
                self.scroll_to(root, offset as f32, port, content);
                return self.settle();
            }
        }
        Ok(())
    }

    /// A scroller's top in the window, its port's height and its content's.
    fn port(&self, node: u32) -> Option<(f32, f32, f32)> {
        let item = self.snapshot.item(node)?;
        if item.node.flags & flag::SCROLLS == 0 {
            return None;
        }
        let (_, top, _, port) = self.snapshot.window_frame(node)?;
        let content = self
            .companion
            .nodes
            .get(&node)
            .and_then(|m| m.content_bottom);
        Some((top, port, content.unwrap_or(port)))
    }

    fn offset(&self, scroller: u32) -> f32 {
        self.scroll.get(&scroller).copied().unwrap_or(0.0)
    }

    fn scroll_to(&mut self, scroller: u32, wanted: f32, port: f32, content: f32) {
        let most = (content - port).max(0.0);
        let next = wanted.clamp(0.0, most);
        if next == self.offset(scroller) {
            return;
        }
        self.scroll.insert(scroller, next);
        self.stale = true;
        self.posted = true;
        self.engine.post(Event::Scroll {
            node: scroller,
            motion: ScrollMotion::Offset(f64::from(next)),
            position: Some(ScrollPosition {
                offset: f64::from(next),
                maximum: f64::from(most),
            }),
        });
    }

    /// Fork slice (koko-windows-host): open a
    /// `scroll-start="end"` list at its end once it has content
    /// to scroll, and keep a `scrollFollowEnd` list at its end
    /// while it sits there as content grows (measured rows and
    /// arriving rows both grow it). Scrolling away from the end
    /// stops the following until the end is reached again.
    fn place_end_lists(&mut self) {
        let targets: Vec<(u32, bool, bool)> = self
            .companion
            .nodes
            .iter()
            .filter(|(_, meta)| meta.scroll_start_end || meta.scroll_follow_end)
            .map(|(&node, meta)| (node, meta.scroll_start_end, meta.scroll_follow_end))
            .collect();
        for (node, start_end, follow_end) in targets {
            let Some(item) = self.snapshot.item(node) else {
                continue;
            };
            let generation = item.node.generation;
            let Some((_, port, content)) = self.port(node) else {
                continue;
            };
            let most = (content - port).max(0.0);
            let offset = self.offset(node);
            let seen = self.end_lists.get(&node).copied();
            let (last_most, placed) = match seen {
                Some((seen_generation, last_most, placed)) if seen_generation == generation => {
                    (last_most, placed)
                }
                _ => (most, !start_end),
            };
            let opening = start_end && !placed && most > 0.0 && offset == 0.0;
            let following =
                follow_end && placed && offset >= last_most - 1.0 && most > offset + 0.5;
            let placed = placed || opening;
            self.end_lists.insert(node, (generation, most, placed));
            if opening || following {
                self.scroll_to(node, most, port, content);
            }
        }
    }

    /// Whether `scroller` can move `by` pixels: it is not at that end of its content.
    fn room(&self, scroller: u32, by: f32) -> bool {
        let Some((_, port, content)) = self.port(scroller) else {
            return false;
        };
        let before = self.offset(scroller);
        (before + by).clamp(0.0, (content - port).max(0.0)) != before
    }

    /// Move `scroller` by `by` pixels, as far as its content goes.
    fn scroll_node(&mut self, scroller: u32, by: f32) {
        if let Some((_, port, content)) = self.port(scroller) {
            self.scroll_to(scroller, self.offset(scroller) + by, port, content);
        }
    }

    /// Scroll the presented frame's first scroller that can move, by the pixels `by`
    /// gives for its port's height.
    fn scroll_by(&mut self, by: impl Fn(f32) -> f32) {
        let shown = self.presented.as_ref();
        let scrollers: Vec<u32> = shown
            .map(|painted| painted.scrollers.iter().map(|s| s.node).collect())
            .unwrap_or_default();
        for scroller in scrollers {
            let by = self.port(scroller).map_or(0.0, |(_, port, _)| by(port));
            if self.room(scroller, by) {
                return self.scroll_node(scroller, by);
            }
        }
    }

    /// Back: an open dialog is dismissed, else the route goes back one entry, else the
    /// app has no step left to take.
    fn back(&mut self) -> Result<After, String> {
        if let Some(dialog) = self.companion.open_modals.last().cloned() {
            self.close_dialog(&dialog, true)?;
            return Ok(self.after());
        }
        let before = self.engine.url();
        self.engine.post(Event::Back);
        self.settle()?;
        Ok(match self.engine.url() == before {
            true => After::Leave,
            false => self.after(),
        })
    }

    /// Make the session clock the host's, in milliseconds. A plan with a timer needs
    /// one before its first wake.
    pub fn lend_clock(&mut self, now_ms: Box<dyn FnMut() -> f64>) -> Result<(), String> {
        match self.engine.live_clock(now_ms) {
            Verdict::Accepted => Ok(()),
            verdict => Err(format!(
                "the engine refused the live clock ({verdict:?}); lend it once, after boot"
            )),
        }
    }

    /// When the session next needs a wake, on the lent clock; none while no timer is armed.
    pub fn deadline(&mut self) -> Option<f64> {
        self.engine.armed_deadline().map(|arm| arm.time.at_ms)
    }

    /// The lent clock reads `now_ms`: run the timer that is due, if one is.
    pub fn wake(&mut self, now_ms: f64) -> Result<(), String> {
        if let Some(arm) = self
            .engine
            .armed_deadline()
            .filter(|arm| arm.time.at_ms <= now_ms)
        {
            self.engine.post_deadline(arm, now_ms);
            self.settle()?;
        }
        Ok(())
    }
}

pub(crate) fn viewport(size: (u32, u32)) -> Viewport {
    Viewport {
        width: size.0 as f32,
        height: size.1 as f32,
        font: font::SIZE,
    }
}
