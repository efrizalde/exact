//! Opt-in development compilation, provenance, turn detail, and read-only style snapshot
//! surface on [`CoreEngine`]. Compiled only when the `development` feature is enabled
//! outside `exact_core_no_std` and `exact_core_product` builds, so no product links any
//! compiler or runner development symbols.
use super::*;
use contract::resolved_use::{EnclosingArm, ResolvedNode, UseViews};
use contract::{ComponentLocations, DevelopmentLocation, DevelopmentTable, SourceMap};
use exact_core::scene_delta::StringProperty;
use exact_plan::{ComponentUsesId, EventKind, Opcode, Plan, RegionKind, SlotsId};
use exact_plan_observe as persist;
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

mod authored_scroll;
mod focus;
mod menus;
mod named;
mod offline_images;
mod viewport;

/// One turn's detail, beside the turn of the same index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detail {
    /// The test id of the node the input was aimed at.
    pub target: Option<String>,
    /// The action the node's handler for the input names.
    pub handler: Option<String>,
    /// Each write's value before the turn, in the turn's order; none at launch.
    pub old: Vec<Option<String>>,
    /// The cause of a refused turn or a dropped command in an accepted turn.
    pub refusal: Option<String>,
}

/// A declaration's kind, as the source map lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Declaration {
    Slot,
    Resource,
    Action,
}

/// One-based `file:line:col`, using the source's public identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    pub line: u32,
    pub col: u32,
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.col)
    }
}

/// A mount, its nearest mounted ancestor and the calls enclosing its innermost use.
pub type SelectionMount = (Mounted, Option<Node>, Vec<u32>);

/// A region that keeps a declared node out of the scene now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exclusion {
    /// The plan site of the node it excludes.
    pub site: u64,
    /// The compiled use of the declaration, if it is shared.
    pub use_id: Option<u32>,
    /// Public source file and byte extent of that caller, when retained.
    pub caller: Option<(String, std::ops::Range<u32>)>,
    /// The region, as the development table numbers it.
    pub region: u64,
    /// `condition` for an `if`, `list` for a `for`, `match` for a `match`.
    pub kind: &'static str,
    /// What the subject is now: `false` or `true` for a condition whose other arm is
    /// taken, `empty` for a list, `none` or `some` for a match.
    pub now: &'static str,
    /// The state paths the subject reads, through derives and the lists it is inside.
    pub reads: Vec<String>,
}

type Declarations = BTreeMap<(Declaration, String), Place>;

struct Locations {
    table: DevelopmentTable,
    uses: Option<ComponentLocations>,
}

impl Locations {
    fn read(map: &SourceMap, bytes: &[u8]) -> Result<Self, String> {
        let (table_bytes, uses) = if map.captures_callers() {
            (
                map.development_table_with_uses(bytes, false)?,
                Some(map.component_locations()?),
            )
        } else {
            (map.verification_table(bytes)?, None)
        };
        let table = SourceMap::read_development_table(&table_bytes, bytes)?;
        Ok(Self { table, uses })
    }
}

/// An app compiled once: its plan and its development source map, from which
/// [`CoreEngine::compiled`] builds each engine without recompiling.
pub struct Compiled {
    manifest: PathBuf,
    plan: exact_core_plan::PlanRef,
    portable: [std::cell::OnceCell<Result<Admitted<true, { u32::MAX }>, String>>; 2],
    dev: DevState,
}

impl Compiled {
    /// Compile `app`, an app's `app.contract`, with its development source map.
    pub fn new(app: &Path) -> Result<Self, String> {
        Self::with_refusal(app, |error| error.to_string())
    }

    /// Compile with the calling host's source diagnostic renderer.
    pub fn with_refusal(
        app: &Path,
        refuse: impl FnOnce(contract::CompileError) -> String,
    ) -> Result<Self, String> {
        let (plan, map) = contract::compile_path_mapped(app).map_err(refuse)?;
        Self::from_map(app, plan, &map)
    }

    /// Compile `app` (`app.contract`) inside an explicit [`contract::CompileSession`].
    pub fn with_session(
        session: &mut contract::CompileSession,
        app: &Path,
    ) -> Result<Self, String> {
        let (plan, map) = session
            .compile_path_mapped(app)
            .map_err(|e| e.to_string())?;
        Self::from_map(app, plan, &map)
    }

    /// Keep declaration provenance for checks, without recording caller locations.
    pub fn for_verification(app: &Path) -> Result<Self, String> {
        Self::verification_with_refusal(app, |error| error.to_string())
    }

    /// Keep verification sites and let the host classify compiler refusals.
    pub fn verification_with_refusal(
        app: &Path,
        refuse: impl FnOnce(contract::CompileError) -> String,
    ) -> Result<Self, String> {
        let (plan, map) = contract::compile_path_for_verification(app).map_err(refuse)?;
        Self::from_map(app, plan, &map)
    }

    fn from_map(app: &Path, plan: Plan, map: &SourceMap) -> Result<Self, String> {
        let directory = app
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|e| e.to_string())?;
        Self::mapped(plan, map, directory)
    }

    /// The compiled plan.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// An app compiled elsewhere: `plan` with the source `map` and its capture mode,
    /// named against the app's canonical `directory`.
    pub fn mapped<D: Into<PathBuf>>(
        plan: Plan,
        map: &SourceMap,
        directory: D,
    ) -> Result<Self, String> {
        let bytes = plan.encode();
        let declarations = parse_declarations(&map.declarations_json()?);
        let mut dev = DevState::new(Locations::read(map, &bytes)?, DEFAULT_VIEWPORT);
        dev.directory = directory.into();
        dev.declarations = declarations.into();
        Ok(Self {
            manifest: map.compiled_app_root().join("app.json"),
            plan: plan.into(),
            portable: Default::default(),
            dev,
        })
    }
}

#[derive(Clone)]
pub(super) struct DevState {
    pub(super) authored: bool,
    focused: Option<focus::Mount>,
    autofocus: Option<Box<focus::Autofocus>>,
    pub(super) tracks_context: bool,
    pub(super) open_menu: Option<(exact_core::SlotId, u32)>,
    directory: PathBuf,
    locations: Rc<Locations>,
    declarations: Rc<Declarations>,
    files: Vec<PathBuf>,
    details: BTreeMap<u64, Detail>,
    pub(super) viewport: Viewport,
    /// Held only by an authored test engine whose plan binds a scroll offset.
    scroll_requests: Option<authored_scroll::Requests>,
    list_error: Option<String>,
    offline_images: Option<Box<offline_images::Images>>,
    sizes: Option<Box<viewport::Sizes>>,
    #[cfg(debug_assertions)]
    visits: core::cell::Cell<usize>,
}

impl DevState {
    fn new(locations: Locations, viewport: Viewport) -> Self {
        Self {
            authored: false,
            focused: None,
            autofocus: None,
            tracks_context: false,
            open_menu: None,
            directory: PathBuf::from("."),
            locations: locations.into(),
            declarations: Rc::default(),
            files: Vec::new(),
            details: BTreeMap::new(),
            viewport,
            scroll_requests: None,
            list_error: None,
            offline_images: None,
            sizes: None,
            #[cfg(debug_assertions)]
            visits: Default::default(),
        }
    }

    pub(super) fn opened(&mut self) {
        self.focused = None;
        if let Some(autofocus) = self.autofocus.as_mut() {
            **autofocus = Default::default();
        }
        self.tracks_context = false;
        self.open_menu = None;
        if let Some(images) = self.offline_images.as_mut() {
            **images = Default::default();
        }
        if let Some(sizes) = self.sizes.as_mut() {
            **sizes = Default::default();
        }
        if let Some(requests) = self.scroll_requests.as_mut() {
            requests.clear();
        }
    }

    fn source(&mut self, kind: u8, key: u64) -> Option<Source> {
        let site = self.locations.table.get(kind, key)?;
        Some(intern_location(
            Path::new(&site.path),
            site.range,
            &mut self.files,
        ))
    }
}

impl InspectionState {
    pub(super) fn locate_write(&mut self, mut write: Write, pc: Option<u64>) -> Write {
        write.source = pc.and_then(|key| self.dev.as_mut()?.source(1, key));
        write
    }
}

fn intern_location(path: &Path, [start, end]: [u32; 2], files: &mut Vec<PathBuf>) -> Source {
    let index = files
        .iter()
        .position(|file| file == path)
        .unwrap_or(files.len());
    if index == files.len() {
        files.push(path.into());
    }
    Source {
        file: index as u32,
        start,
        end,
    }
}

fn parse_declarations(json: &str) -> Declarations {
    let Ok(map) = serde_json::from_str::<Json>(json) else {
        return Declarations::new();
    };
    let kinds = [
        ("slots", Declaration::Slot),
        ("resources", Declaration::Resource),
        ("actions", Declaration::Action),
    ];
    let mut out = Declarations::new();
    for (key, kind) in kinds {
        for (name, at) in map[key].as_object().into_iter().flatten() {
            let Some(file) = at["file"].as_str() else {
                continue;
            };
            let number = |k: &str| at[k].as_u64().unwrap_or_default() as u32;
            out.insert(
                (kind, name.clone()),
                Place {
                    file: file.into(),
                    line: number("line"),
                    col: number("col"),
                },
            );
        }
    }
    out
}

/// Monospace platform adapter matching `exact_kernel_style::mono_text::Monospace::default()`.
struct Monospace;

impl exact_scene::text::StyledPlatform for Monospace {
    fn measure(&self, request: &exact_scene::text::Measurement<'_>) -> Metrics {
        let m = exact_kernel_style::mono_text::Monospace::default().measure(
            request.runs,
            &request.paragraph,
            request.width,
        );
        Metrics {
            width: m.width,
            height: m.height,
            baseline: m.first_baseline.unwrap_or(m.height),
        }
    }
}

impl CoreEngine {
    /// Compile `app` (`app.contract`) and open a development [`CoreEngine`] on it.
    pub fn from_app(app: &Path, session: u64) -> Result<Self, String> {
        Self::compiled(&Compiled::new(app)?, session)
    }

    /// Construct a development [`CoreEngine`] from a precompiled [`Compiled`] app.
    pub fn compiled(app: &Compiled, session: u64) -> Result<Self, String> {
        Self::development(app, session, false, false)
    }

    /// Construct a development [`CoreEngine`] with account sources admitted and enabled.
    pub fn compiled_with_accounts(app: &Compiled, session: u64) -> Result<Self, String> {
        Self::development(app, session, true, false)
    }

    /// Authored tests can exercise actions without presenting the native scene.
    pub fn compiled_for_test(app: &Compiled, session: u64, accounts: bool) -> Result<Self, String> {
        Self::development(app, session, accounts, true)
    }

    /// Run one clock input. A virtual seek gives the host a chance to answer
    /// released work before advancing beyond that deadline.
    pub fn test_clock(&mut self, step: TestClock) -> Result<Option<TestClock>, String> {
        use exact_core_plan::TIMER_FIRE_LIMIT;
        let refused = "the Contract test's Clock was refused";
        let now = self.now_ms();
        let (by, seek) = match step {
            TestClock::Advance(ms) => (ms, Some((now + ms, 0))),
            TestClock::Resume { until_ms, fired } if fired <= TIMER_FIRE_LIMIT => {
                (until_ms - now, Some((until_ms, fired)))
            }
            TestClock::Resume { .. } => return Err(refused.into()),
            TestClock::RealSlice(ms) => (ms, None),
        };
        let input = Event::Clock { by_ms: Some(by) };
        if self.posted_len() != 0 || self.post(input) != Verdict::Queued {
            return Err(refused.into());
        }
        let start = self.log.turns.len();
        self.timing.seek = seek;
        let verdict = self.run();
        self.timing.seek = None;
        let turns = &self.log.turns[start..];
        // A pause or budget refusal has no final cutoff turn. Every recorded
        // clock turn in that batch is a fire, including those with zero delta.
        let fired = seek.map_or(0, |(_, fired)| fired) + turns.len();
        if verdict == Verdict::CommitRefused {
            if let Some(turn) = turns.iter().find(|t| t.verdict == Verdict::CommitRefused) {
                return Err(self
                    .detail(turn.index)
                    .and_then(|d| d.refusal.clone())
                    .unwrap_or_else(|| verdict.fix().into()));
            }
            if fired == TIMER_FIRE_LIMIT {
                return Err(format!(
                    "The clock step exceeded the limit of {TIMER_FIRE_LIMIT} timer fires. Split the advance into smaller `clock +N` steps."
                ));
            }
        }
        if verdict != Verdict::Accepted {
            return Err(refused.into());
        }
        Ok(seek.and_then(|(until_ms, _)| {
            (self.now_ms() < until_ms).then_some(TestClock::Resume { until_ms, fired })
        }))
    }

    /// Preserve the live viewport and unrelated host facts across authored changes.
    pub fn test_preference(&mut self, name: &str, value: &str) -> Verdict {
        use exact_plan_analysis::viewport::Preferences;
        let mut sample = self.viewport_sample();
        let mut media = Preferences::from_bits(sample.preferences);
        let before = media.bits();
        match (name, value) {
            ("prefers-reduced-motion", "reduce" | "no-preference") => {
                media.reduced_motion = value == "reduce"
            }
            ("prefers-color-scheme", "dark" | "light") => media.dark = value == "dark",
            ("root-font-size", size) => {
                let Ok(font) = size.strip_suffix("px").unwrap_or(size).parse() else {
                    return Verdict::AppRefused;
                };
                sample.font = font;
            }
            ("visibility-state", "hidden" | "visible") => {
                let mut page = self.window_page();
                let hidden = value == "hidden";
                if page.hidden == hidden && page.has_focus != hidden {
                    return Verdict::Idle;
                }
                page.hidden = hidden;
                page.has_focus = !hidden;
                return self.update_host_facts(|facts| facts.window_page = Some(page));
            }
            _ => return Verdict::AppRefused,
        }
        // The sample also carries pane flags outside the media bit field.
        sample.preferences ^= before ^ media.bits();
        self.resize_with_sample(sample)
    }

    fn development(
        app: &Compiled,
        session: u64,
        accounts: bool,
        test: bool,
    ) -> Result<Self, String> {
        use exact_core_plan::StyleColumn;
        let plan = &app.plan;
        let hostless = test && exact_core_plan::lists::uses_window(plan);
        let links = |column| {
            let mut links =
                exact_core_link::development(plan, column, accounts).with_wakelock(true);
            if let Some(regions) = &mut links.regions {
                regions.hostless_lists = hostless;
            }
            links.with_orientationlock(!accounts)
        };
        let start = |column, links| {
            let host = HostInputs {
                viewport: DEFAULT_VIEWPORT,
                platform: Box::new(Monospace),
                column,
            };
            if accounts || !matches!(column, StyleColumn::Web) {
                return Self::selected(plan, session, host, links);
            }
            Self::product_with(app.plan.clone(), session, host, links, |plan, links| {
                app.portable[usize::from(hostless)]
                    .get_or_init(|| Admitted::new(plan, links))
                    .clone()
            })
        };
        let portable = start(StyleColumn::Web, links(StyleColumn::Web));
        let mut engine = match (portable, test) {
            (Err(_), true) => {
                let writer = exact_core_link::app_clipboard_writer(plan, &app.manifest)?;
                let ios = Links {
                    native: Some(&exact_core_plan::native_tables::NativeTables::UIKIT_TEST),
                    ..links(StyleColumn::Ios)
                };
                start(StyleColumn::Ios, ios.with_clipboard_writer(writer))?
            }
            (result, _) => result?,
        };
        let mut dev = app.dev.clone();
        dev.authored = test;
        if test {
            if engine.admitted.used().contains_key("prop.autofocus") {
                dev.autofocus = Some(Box::default());
            }
            dev.scroll_requests = authored_scroll::bound(plan).then(BTreeMap::new);
            #[cfg(exact_native)]
            {
                engine.select_declared_back_guards();
                // The authored menu driver owns popovers, even without a UIKit presenter.
                engine.view.sites.dialogs = false;
            }
            if plan.handlers.iter().any(|h| h.event == EventKind::Resize) {
                dev.sizes = Some(Box::default());
            }
        }
        engine.inspect.dev = Some(Box::new(dev));
        Ok(engine)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn install_dev_table(&mut self, bytes: &[u8], plan: &[u8]) -> Result<(), String> {
        let table = SourceMap::read_development_table(bytes, plan)?;
        let dev = DevState::new(Locations { table, uses: None }, self.current_viewport());
        self.inspect.dev = Some(Box::new(dev));
        Ok(())
    }

    pub(super) fn current_viewport(&self) -> Viewport {
        if let Some(dev) = &self.inspect.dev {
            return dev.viewport;
        }
        Viewport {
            width: self.window.viewport.width as f32 / 64.,
            height: self.window.viewport.height as f32 / 64.,
            font: DEFAULT_VIEWPORT.font,
        }
    }

    pub(super) fn forget_dev_details(&mut self, before: u64) {
        if let Some(dev) = &mut self.inspect.dev {
            dev.details.retain(|&index, _| index >= before);
        }
    }

    pub(super) fn dev_sources(&self) -> Vec<String> {
        let Some(dev) = &self.inspect.dev else {
            return Vec::new();
        };
        dev.files
            .iter()
            .map(|p| {
                p.strip_prefix(&dev.directory)
                    .unwrap_or(p)
                    .display()
                    .to_string()
            })
            .collect()
    }

    pub(super) fn dev_site(&mut self, node: Node) -> Option<Site> {
        let session = self.session.as_ref()?;
        let id = self.view.numbers.resolve(&session.reader(), node)?;
        let (_, site) = self.view.sites.site(session.core(), id)?;
        let declaration = site.declaration;
        if declaration == exact_core_plan::lists::VIEW {
            return None;
        }
        let use_id = session.component_use_chain(id).last().copied();
        #[cfg(debug_assertions)]
        if !self.plan().component_uses.is_empty() {
            if let Some(dev) = self.inspect.dev.as_ref() {
                dev.visits.set(dev.visits.get() + 1);
            }
        }
        let tokens = self
            .style_snapshot()
            .map(|snap| snap.node_tokens(node))
            .unwrap_or_default();
        let dev = self.inspect.dev.as_mut()?;
        let source = dev.source(0, u64::from(declaration))?;
        let instance = use_id.and_then(|u| {
            let (path, range) = dev.locations.uses.as_ref()?.get(ComponentUsesId(u))?;
            let path = path.to_path_buf();
            let source = intern_location(&path, range, &mut dev.files);
            let file = dev
                .files
                .get(source.file as usize)
                .and_then(|p| p.to_str())
                .map(str::to_owned);
            Some(exact_engine_api::ComponentUseSource {
                use_id: u,
                file,
                source,
            })
        });
        let contract_revision = instance
            .as_ref()
            .and_then(|_| dev.locations.table.contract_revision().map(str::to_owned));
        Some(Site {
            declaration: Some(declaration),
            source,
            tokens,
            contract_revision,
            instance,
        })
    }

    pub(super) fn authored_text(
        &mut self,
        id: exact_core::SlotId,
        kind: EventKind,
        props: &exact_core::scene_delta::Properties,
        data: &str,
        paste: bool,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        use exact_core_plan::vocab::PropId;
        use exact_plan::Value;
        if props.flag(PropId::Editable as u16) == Some(false) || self.focusable_mount(id).is_none()
        {
            return Verdict::Dropped;
        }
        let (text, input_type) = if paste {
            let Ok(current) = props.owned(StringProperty::Value) else {
                return Verdict::CommitRefused;
            };
            let mut text = current.unwrap_or_default();
            text.push_str(data);
            (std::borrow::Cow::Owned(text), "insertFromPaste")
        } else {
            (std::borrow::Cow::Borrowed(data), "insertText")
        };
        let caret = text.encode_utf16().count();
        let value = Value::str(&text);
        let record =
            crate::input::controls::input_record(&value, false, caret, input_type, Some(data));
        self.deliver_control_event(id, kind, value, record, writes)
    }

    /// Prefer the direct handler. Resolve the same fallback for dispatch and its record.
    pub(super) fn authored_kind(&self, id: exact_core::SlotId, kind: EventKind) -> EventKind {
        use EventKind::{Focus, Input, Navigate, Press};
        let session = self.session.as_ref().expect("mounted target");
        let listens = |event| session.handler(id, event).is_some();
        if listens(kind) {
            return kind;
        }
        let authored = self.authored_test();
        let root = self.view.sites.roots.first() == Some(&id);
        let control = self.view.sites.site(session.core(), id).map(|(k, _)| k);
        match (kind, control) {
            (Input, _) if authored && root && listens(Navigate) => Navigate,
            (Press, Some(Kind::Field)) if authored => Focus,
            (Press, Some(Kind::Checkbox | Kind::Switch)) if self.hostless_input() => {
                self.edit_kind(id).unwrap_or(kind)
            }
            _ => kind,
        }
    }

    pub(super) fn dev_aim_input(
        &self,
        event: &Event,
    ) -> Option<(Option<String>, Option<String>, Vec<(String, String)>)> {
        self.inspect.dev.as_ref()?;
        let session = self.session.as_ref()?;
        let (node, kind) = match event {
            #[cfg(exact_native)]
            Event::Native { target, kind, .. } => (
                target.node,
                match kind {
                    exact_scene::NativeEvent::Activate => EventKind::Press,
                    exact_scene::NativeEvent::Close => EventKind::Close,
                    exact_scene::NativeEvent::Toggle => EventKind::Toggle,
                    exact_scene::NativeEvent::RequestClose => EventKind::Cancel,
                    exact_scene::NativeEvent::Navigate => EventKind::Navigate,
                    exact_scene::NativeEvent::Key => EventKind::Key,
                    exact_scene::NativeEvent::HoverEnter | exact_scene::NativeEvent::HoverLeave => {
                        EventKind::Hover
                    }
                    exact_scene::NativeEvent::PointerDown => EventKind::Pointerdown,
                    exact_scene::NativeEvent::PointerMove => EventKind::Pointermove,
                    exact_scene::NativeEvent::PointerUp => EventKind::Pointerup,
                    exact_scene::NativeEvent::SwipeRight => EventKind::Swiperight,
                    exact_scene::NativeEvent::SwipeLeft => EventKind::Swipeleft,
                    exact_scene::NativeEvent::DetentRelease => EventKind::Detentrelease,
                    exact_scene::NativeEvent::HeightRelease => EventKind::Heightrelease,
                    exact_scene::NativeEvent::TransformRelease => EventKind::Transformrelease,
                    exact_scene::NativeEvent::TransformGeometry => EventKind::Transformgeometry,
                    exact_scene::NativeEvent::DoubleTap => EventKind::Dblclick,
                    exact_scene::NativeEvent::LongPress => EventKind::Longpress,
                    exact_scene::NativeEvent::Pan => EventKind::Pan,
                    exact_scene::NativeEvent::PanCancel => EventKind::Pancancel,
                    exact_scene::NativeEvent::PanRelease => EventKind::Panrelease,
                    exact_scene::NativeEvent::ReorderDrop => EventKind::Reorderdrop,
                    exact_scene::NativeEvent::Focus => EventKind::Focus,
                    exact_scene::NativeEvent::Blur => EventKind::Blur,
                    exact_scene::NativeEvent::FieldSelection => EventKind::Selectionchange,
                    exact_scene::NativeEvent::Contextmenu => EventKind::Contextmenu,
                    exact_scene::NativeEvent::DragStart => EventKind::Dragstart,
                    exact_scene::NativeEvent::DragEnd => EventKind::Dragend,
                    exact_scene::NativeEvent::LocalDrop
                    | exact_scene::NativeEvent::LocalDropPreviewed => EventKind::Drop,
                    exact_scene::NativeEvent::LocalEnter => EventKind::Dragenter,
                    exact_scene::NativeEvent::LocalOver => EventKind::Dragover,
                    exact_scene::NativeEvent::LocalLeave => EventKind::Dragleave,
                    exact_scene::NativeEvent::ControlInput => EventKind::Input,
                    exact_scene::NativeEvent::ControlChange => EventKind::Change,
                    exact_scene::NativeEvent::Load => EventKind::Load,
                    exact_scene::NativeEvent::ImageError => EventKind::Error,
                    exact_scene::NativeEvent::Message => EventKind::Message,
                    exact_scene::NativeEvent::IntrinsicSize => return None,
                    exact_scene::NativeEvent::Submit => EventKind::Submit,
                    exact_scene::NativeEvent::Refresh => EventKind::Refresh,
                    exact_scene::NativeEvent::ScrollDragStart => EventKind::Scrolldragstart,
                },
            ),
            Event::KeyboardHeight { points }
                if self
                    .window
                    .env
                    .as_ref()
                    .map_or(0., |e| e.announced_keyboard)
                    != points.unwrap_or(0.) =>
            {
                let root = *self.view.sites.roots.first()?;
                (
                    session.reader().get(root)?.number,
                    EventKind::Keyboardgeometrychange,
                )
            }
            Event::Field { node, action } => (*node, crate::input::field_kind(action)),
            Event::Enter { node } => (*node, EventKind::Submit),
            Event::ContextMenu { node } => (*node, EventKind::Contextmenu),
            Event::Press { node } => (*node, EventKind::Press),
            Event::Pick { node, wire: None } => (*node, EventKind::Cancel),
            Event::Text { node, .. } | Event::Paste { node, .. } | Event::Pick { node, .. } => {
                (*node, EventKind::Input)
            }
            #[cfg(exact_native)]
            Event::Submit { target } => (target.node, EventKind::Submit),
            Event::Scroll { node, .. } => (*node, EventKind::Reachend),
            _ => (0, EventKind::Press),
        };
        let old = Self::snapshot_slots(&self.plan, session);
        let reader = session.reader();
        let Some(id) = reader.resolve(node) else {
            return Some((None, None, old));
        };
        let target = reader
            .get(id)
            .and_then(|row| row.properties.owned(StringProperty::TestId).ok().flatten());
        let kind = match event {
            Event::Text { .. } => self.authored_kind(id, self.edit_kind(id).unwrap_or(kind)),
            Event::Paste { .. } | Event::Pick { wire: Some(_), .. } => {
                self.edit_kind(id).unwrap_or(kind)
            }
            Event::Press { .. } => self.authored_kind(id, kind),
            _ => kind,
        };
        let handler = session
            .handler(id, kind)
            .map(|action| self.plan.str(self.plan.action(action).name).to_string());
        Some((target, handler, old))
    }

    pub(super) fn dev_snapshot_slots(&self) -> Option<Vec<(String, String)>> {
        self.inspect.dev.as_ref()?;
        Some(Self::snapshot_slots(&self.plan, self.session.as_ref()?))
    }

    fn snapshot_slots(plan: &Plan, session: &Session<DATA, SELECT>) -> Vec<(String, String)> {
        (0..plan.slots.len())
            .filter_map(|i| {
                let slot = SlotsId(i as u32);
                let write = journal::write(plan, slot, session.slot(slot)?);
                Some((write.slot, write.value))
            })
            .collect()
    }

    pub(super) fn record_dev_detail(&mut self) {
        let Some(dev) = &mut self.inspect.dev else {
            return;
        };
        let turn = self.log.turns.last().expect("recorded turn");
        let refusal = self.log.reason(turn.index).map(|reason| match reason {
            refusal::Reason::Named(key) => (*key).to_string(),
            refusal::Reason::Message(msg) => msg.clone(),
            refusal::Reason::Action(action) => action.message(&self.plan),
        });
        let detail = Detail {
            old: vec![None; turn.writes.len()],
            refusal,
            ..Detail::default()
        };
        dev.details.insert(turn.index, detail);
    }

    pub(super) fn describe_last_turn(
        &mut self,
        target: Option<String>,
        handler: Option<String>,
        old_slots: Vec<(String, String)>,
        secure: bool,
    ) {
        let (Some(turn), Some(dev)) = (self.log.turns.last(), &mut self.inspect.dev) else {
            return;
        };
        let Some(detail) = dev.details.get_mut(&turn.index) else {
            return;
        };
        detail.target = target;
        detail.handler = handler;
        let mask = cfg!(exact_native) && secure;
        for (old, write) in detail.old.iter_mut().zip(&turn.writes) {
            if let Some((_, value)) = old_slots.iter().find(|(slot, _)| *slot == write.slot) {
                *old = Some(if mask {
                    "\"•••\"".into()
                } else {
                    value.clone()
                });
            }
        }
        if mask && detail.refusal.is_some() {
            detail.refusal = Some("secure input was refused".into());
        }
    }

    /// Borrow the open engine's running plan and app directory for development reads.
    pub fn read_development<T>(
        &self,
        read: impl FnOnce(&Plan, &Path) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.session.is_none() {
            return Err("open a URL before reading development facts".into());
        }
        let app = self
            .inspect
            .dev
            .as_ref()
            .map_or(Path::new("."), |d| d.directory.as_path());
        read(self.plan(), app)
    }

    /// Read-only scene table projection of the live session, without mutating publication flight.
    pub fn walk(&self) -> Result<Option<exact_scene::Tables>, String> {
        let Some(session) = &self.session else {
            return Ok(None);
        };
        Self::walked(session, &self.view, self.inspect.dev.as_deref()).map(Some)
    }

    /// [`Self::walk`] for a caller that holds the session apart from the engine.
    pub(super) fn walked(
        session: &Session<DATA, SELECT>,
        view: &PublicationState<SELECT>,
        dev: Option<&DevState>,
    ) -> Result<exact_scene::Tables, String> {
        if let Some(error) = dev.and_then(|d| d.list_error.as_ref()) {
            return Err(error.clone());
        }
        let mut numbers = view.numbers.clone();
        let projection =
            view.sites
                .project::<EDITS>(&session.style_reader(), &view.entries, &mut numbers)?;
        #[cfg(debug_assertions)]
        if let Some(dev) = dev {
            dev.visits
                .set(dev.visits.get() + projection.tables.items.len());
        }
        #[cfg(not(exact_native))]
        view.scene.mark_input_stamp();
        Ok(projection.tables)
    }

    fn read_scene(&self) -> Result<(&Session<DATA, SELECT>, exact_scene::Producer), String> {
        let session = self
            .session
            .as_ref()
            .ok_or("open the app before reading the screen")?;
        let tables = Self::walked(session, &self.view, self.inspect.dev.as_deref())?;
        let mut producer = exact_scene::Producer::new(1, 1)?;
        producer.walked(tables)?;
        Ok((session, producer))
    }

    /// The active screen's text, in the scene's reading order, for development sessions.
    pub fn screen(&self) -> Result<Vec<String>, String> {
        let (_, producer) = self.read_scene()?;
        let scene = producer.snapshot();
        Ok(scene
            .reading_order()
            .into_iter()
            .filter_map(|node| scene.row::<exact_scene::Text>(node))
            .map(|(_, text)| text.clone())
            .collect())
    }

    /// The committed value of each named root state, in the persisted text form.
    pub fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        let session = self
            .session
            .as_ref()
            .ok_or("open the app before reading its state")?;
        paths
            .iter()
            .map(|path| {
                let value = session.slot_by_name(path).ok_or_else(|| {
                    format!("state `{path}` is not declared by the running app; reopen it")
                })?;
                let mut text = String::new();
                persist::encode(value, &mut text);
                Ok(text)
            })
            .collect()
    }

    /// The persisted state schema JSON for the running plan.
    #[cfg(feature = "state-schema")]
    pub fn state_schema(&self) -> Result<String, String> {
        self.read_development(|plan, _| persist::state_schema(plan))
    }

    /// The detail of turn `turn`; none without the development source map.
    pub fn detail(&self, turn: u64) -> Option<&Detail> {
        self.inspect.dev.as_ref()?.details.get(&turn)
    }

    /// Where the slot, resource or action `name` was declared.
    pub fn declared(&self, kind: Declaration, name: &str) -> Option<Place> {
        self.inspect
            .dev
            .as_ref()?
            .declarations
            .get(&(kind, name.to_string()))
            .cloned()
    }

    /// A source range's start, as a place, read from the file it names.
    pub fn source_place(&self, source: Source) -> Option<Place> {
        let dev = self.inspect.dev.as_ref()?;
        let file = dev.files.get(source.file as usize)?;
        let text = std::fs::read_to_string(dev.directory.join(file)).ok()?;
        let before = text.get(..source.start as usize)?;
        let line = before.matches('\n').count() as u32 + 1;
        let col = (before.len() - before.rfind('\n').map_or(0, |i| i + 1)) as u32 + 1;
        let file = file
            .strip_prefix(&dev.directory)
            .unwrap_or(file)
            .display()
            .to_string();
        Some(Place { file, line, col })
    }

    /// The place of plan node `id` (kind 0) or plan region `id` (kind 2).
    pub fn located(&self, kind: u8, id: u64) -> Option<Place> {
        let site = self.inspect.dev.as_ref()?.locations.table.get(kind, id)?;
        let [line, col, ..] = site.position;
        Some(Place {
            file: site.path.clone(),
            line,
            col,
        })
    }

    /// The public extents of a shared use's enclosing callers when unique.
    pub fn enclosing_callers(&self, id: u32) -> Option<impl Iterator<Item = (&Path, [u32; 2])>> {
        self.inspect
            .dev
            .as_ref()?
            .locations
            .uses
            .as_ref()?
            .enclosing(ComponentUsesId(id))
    }

    /// Node and call locations from the mounted development publication.
    pub fn development_locations(
        &self,
    ) -> Option<(&DevelopmentTable, Option<&ComponentLocations>)> {
        let dev = self.inspect.dev.as_ref()?;
        Some((&dev.locations.table, dev.locations.uses.as_ref()))
    }

    /// Check a local Contract source reading before using it with this publication.
    pub fn check_contract_revision(&self, revision: &str, file: &str) -> Result<(), String> {
        let current = self
            .development_locations()
            .and_then(|(table, _)| table.contract_revision());
        if current == Some(revision) {
            return Ok(());
        }
        Err(format!(
            "{file}: the source differs from the mounted publication; reopen the app"
        ))
    }

    /// Read and reset the work counted by development scene and site reads.
    #[cfg(debug_assertions)]
    pub fn take_development_visits(&self) -> usize {
        self.inspect
            .dev
            .as_ref()
            .map_or(0, |dev| dev.visits.replace(0))
    }

    /// Every node of the current scene, in tree order; none without the source map.
    pub fn scene(&self) -> Vec<Mounted> {
        self.mounts::<false, _>(|_| true, |mount, _, _| mount)
    }

    /// The current scene's mounts in tree order with their mounted ancestry.
    pub fn selection_scene(&self) -> Vec<SelectionMount> {
        self.mounts::<true, _>(|_| true, |mount, parent, outer| (mount, parent, outer))
    }

    /// Every node of the current scene that one of the plan sites `sites` made, in tree
    /// order, each with the keys of the rows it is in; none without the source map.
    pub fn mounted(&self, sites: &[u64]) -> Vec<Mounted> {
        self.mounts::<false, _>(|site| sites.contains(&site), |mount, _, _| mount)
    }

    /// The declarations and mounted nodes made by a public source position.
    pub fn mounted_at(
        &self,
        file: &str,
        line: u32,
        col: u32,
    ) -> Option<(DevelopmentLocation, Vec<u64>, Vec<Mounted>)> {
        let declared = self
            .inspect
            .dev
            .as_ref()?
            .locations
            .table
            .nodes_at(file, line, col);
        let location = declared.first()?.1.clone();
        let sites: Vec<_> = declared.into_iter().map(|(site, _)| site).collect();
        let nodes = self.mounted(&sites);
        Some((location, sites, nodes))
    }

    /// The plain mount identities for a plan without shared uses.
    pub fn plain_mounts(&self) -> Option<Vec<(u64, Vec<String>)>> {
        if !self.plan().component_uses.is_empty() {
            return None;
        }
        Some(self.mounts::<false, _>(
            |_| true,
            |mount, _, _| (mount.site, mount.keys.unwrap_or_default()),
        ))
    }

    fn mounts<const ANCESTRY: bool, T>(
        &self,
        keep: impl Fn(u64) -> bool,
        read: impl Fn(Mounted, Option<Node>, Vec<u32>) -> T,
    ) -> Vec<T> {
        let Some(dev) = self.inspect.dev.as_ref() else {
            return Vec::new();
        };
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let core = session.core();
        let reader = session.reader();
        let mut stack: Vec<(exact_core::SlotId, Option<Node>)> = self
            .view
            .sites
            .roots
            .iter()
            .rev()
            .copied()
            .map(|id| (id, None))
            .collect();
        let mut out = Vec::new();
        while let Some((id, parent)) = stack.pop() {
            let Some(row) = reader.get(id) else {
                continue;
            };
            #[cfg(debug_assertions)]
            dev.visits.set(dev.visits.get() + 2);
            let mut next_parent = parent;
            if let Some((_, site)) = self.view.sites.site(core, id) {
                if site.declaration != exact_core_plan::lists::VIEW {
                    let node = self.view.numbers.held(id).or_else(|| reader.number(id));
                    let site_id = u64::from(site.declaration);
                    if keep(site_id) {
                        let keys = crate::style_snapshot::row_keys_for(core, id);
                        let mut outer = session.component_use_chain(id);
                        let use_id = outer.pop();
                        let test_id = row.properties.owned(StringProperty::TestId).ok().flatten();
                        out.push(read(
                            Mounted {
                                use_id,
                                site: site_id,
                                keys: Some(keys),
                                node,
                                test_id,
                            },
                            if ANCESTRY { parent } else { None },
                            outer,
                        ));
                    }
                    if ANCESTRY {
                        next_parent = node.or(parent);
                    }
                }
            }
            let order = reader.child_order(id);
            for i in (0..order.len()).rev() {
                if let Some(child) = order.get(i) {
                    stack.push((child, next_parent));
                }
            }
        }
        let _ = dev;
        out
    }

    /// For each plan node whose test id is the literal `test_id`, the outermost region on
    /// its path whose arm is inactive; none when the plan declares no such node.
    pub fn excluded(&self, test_id: &str) -> Option<Vec<Exclusion>> {
        let dev = self.inspect.dev.as_ref()?;
        let plan = self.plan();
        let views = UseViews::new(plan);
        let declared: Vec<_> = views
            .nodes()
            .filter(|n| n.test_id().as_deref() == Some(test_id))
            .collect();
        if declared.is_empty() {
            return None;
        }
        let live = self
            .style_snapshot()
            .ok()
            .map_or_else(BTreeSet::new, |snap| snap.active_regions().clone());
        let mut out = Vec::new();
        let mut files = Vec::new();
        for node in declared {
            let mut frame_reads = Vec::new();
            for (depth, scope) in node.arms().iter().enumerate() {
                let arm = scope.id;
                let region = plan.arm(arm).region;
                let r = plan.region(region);
                let index = r.arms.iter().position(|a| a == arm).unwrap_or(0);
                let reads =
                    subject_reads(plan, &node, r.subject, &node.arms()[..depth], &frame_reads);
                if live.contains(&(region, index, scope.use_id)) {
                    frame_reads.push(match r.kind {
                        RegionKind::Each | RegionKind::Match => reads,
                        RegionKind::When => Vec::new(),
                    });
                    continue;
                }
                let (kind, now) = match (r.kind, index) {
                    (RegionKind::When, 0) => ("condition", "false"),
                    (RegionKind::When, _) => ("condition", "true"),
                    (RegionKind::Each, _) => ("list", "empty"),
                    (RegionKind::Match, 0) => ("match", "none"),
                    (RegionKind::Match, _) => ("match", "some"),
                };
                let caller = node.use_id.and_then(|id| {
                    let source = if let Some(uses) = &dev.locations.uses {
                        let (path, range) = uses.get(id)?;
                        intern_location(path, range, &mut files)
                    } else {
                        let site = dev.locations.table.component_use(id)?;
                        intern_location(Path::new(&site.path), site.range, &mut files)
                    };
                    let file = files.get(source.file as usize)?.to_str()?;
                    Some((file.to_owned(), source.start..source.end))
                });
                out.push(Exclusion {
                    site: u64::from(node.node.0),
                    use_id: node.use_id.map(|id| id.0),
                    caller,
                    region: u64::from(region.0),
                    kind,
                    now,
                    reads,
                });
                break;
            }
        }
        Some(out)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Replace only the design/theme publication of the running plan while preserving state
    /// and mounted node identities. Refuses any structural plan change.
    pub fn replace_design_plan(&mut self, bytes: &[u8]) -> Result<(), String> {
        let plan = Plan::decode(bytes).map_err(|e| e.to_string())?;
        // Development tables use the exact compiler publication as their identity.
        let shared = exact_core_plan::PlanRef::new(plan);
        let admitted = Admitted::<DATA, SELECT>::new(shared.clone(), self.links)?;
        let mut sites = publication::Sites::new(shared.clone(), admitted.used(), self.links)?;
        sites.back_guards = self.view.sites.back_guards;
        #[cfg(exact_native)]
        if self.authored_test() {
            sites.dialogs = false;
        }
        sites.drawn_bars = self.view.sites.drawn_bars;
        #[cfg(exact_canvas_images)]
        {
            sites.portable_symbols = self.view.sites.portable_symbols;
        }
        {
            let session = self.session.as_mut().ok_or("open the app before editing")?;
            session.replace_design_plan(shared.clone(), self.links, &self.view.sites.roots)?;
        }
        sites.roots = core::mem::take(&mut self.view.sites.roots);
        self.plan = shared;
        self.admitted = admitted;
        self.view.sites = sites;
        self.view.last = None;
        self.view.status.changed(true);
        Ok(())
    }

    fn publish_design(&mut self, plan: Plan, map: SourceMap) -> Result<(), String> {
        let bytes = plan.encode();
        let locations = Locations::read(&map, &bytes)?;
        self.replace_design_plan(&bytes)?;
        if let Some(dev) = self.inspect.dev.as_mut() {
            dev.locations = Rc::new(locations);
        }
        Ok(())
    }

    pub(super) fn edit_design_token(
        &mut self,
        name: String,
        value: String,
    ) -> Result<Answered, Verdict> {
        let Some(dev) = self.inspect.dev.as_ref() else {
            return Err(Verdict::AppRefused);
        };
        let entry = dev.directory.join("app.contract");
        let development = dev.locations.uses.is_some();
        let publish = |plan, map| self.publish_design(plan, map);
        let edit = if development {
            contract::forma_params::edit_design_token(&entry, &name, &value, publish)
        } else {
            contract::edit_design_token_for_verification(&entry, &name, &value, publish)
        }
        .map_err(|_| Verdict::AppRefused)?;
        Ok(Answered::Texts(edit.changed_lines()))
    }

    /// Replay a design token edit against an explicit [`contract::CompileSession`] (for
    /// staged-overlay replay with no disk mutation).
    pub fn replay_design_token(
        &mut self,
        session: &mut contract::CompileSession,
        name: &str,
        value: &str,
    ) -> Result<Vec<String>, Verdict> {
        let Some(dev) = self.inspect.dev.as_ref() else {
            return Err(Verdict::AppRefused);
        };
        let entry = dev.directory.join("app.contract");
        let publish = |plan, map| self.publish_design(plan, map);
        let edit = session
            .edit_design_token(&entry, name, value, publish)
            .map_err(|_| Verdict::AppRefused)?;
        Ok(edit.changed_lines())
    }

    /// Whether the current request is extending the committed page chain.
    pub fn pending_more(&self, name: &str) -> bool {
        self.session
            .as_ref()
            .and_then(|session| session.resource_tail(name))
            .is_some_and(|[_, _, pending, _, _]| pending == exact_plan::Value::Bool(true))
    }

    /// Observe whether a visible node reads the active resource or mutation failure.
    /// For a paginated resource, the read must match the failed head or tail.
    pub fn failure_read(
        &self,
        visible: &[u32],
        resource: Option<usize>,
        mutation: Option<usize>,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_ref() else {
            return Ok(false);
        };
        let reader = session.reader();
        let mut slots: Vec<_> = visible
            .iter()
            .filter_map(|&node| self.view.numbers.resolve(&reader, node))
            .collect();
        if slots.len() < visible.len() {
            let mut numbers = self.view.numbers.clone();
            let _ = self.view.sites.project::<EDITS>(
                &session.style_reader(),
                &self.view.entries,
                &mut numbers,
            );
            slots = visible
                .iter()
                .filter_map(|&node| numbers.resolve(&reader, node))
                .collect();
        }
        session.failure_read_target(&slots, resource, mutation)
    }

    /// Test-only helper for W1 seeded stamp-relation mutation: clears the acknowledged stamp.
    #[doc(hidden)]
    pub fn forget_input_stamp_for_test(&mut self) {
        #[cfg(not(exact_native))]
        self.view.scene.forget_input_stamp();
    }
}

/// State paths read by a subject, including the sources of its lexical bindings.
fn subject_reads(
    plan: &Plan,
    node: &ResolvedNode<'_, '_>,
    code: exact_plan::Code,
    scopes: &[EnclosingArm],
    frames: &[Vec<String>],
) -> Vec<String> {
    let caller_depth = scopes
        .iter()
        .take_while(|scope| scope.use_id.is_none())
        .count();
    let (mut out, mut seen, mut todo) =
        (BTreeSet::new(), BTreeSet::new(), vec![(code, frames.len())]);
    while let Some((code, depth)) = todo.pop() {
        let Ok(code) =
            exact_plan::bytecode::instructions(&plan.code_at(code)).collect::<Result<Vec<_>, _>>()
        else {
            continue;
        };
        for i in code {
            let at = i.args[0] as usize;
            match i.op {
                Opcode::LoadSlot => {
                    out.extend(plan.slots.get(at).map(|s| plan.str(s.name).to_string()))
                }
                Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::FailureResource
                | Opcode::CurrentResource
                | Opcode::HasMoreResource
                | Opcode::CappedResource
                | Opcode::PendingMoreResource
                | Opcode::FailedMoreResource
                | Opcode::FailureMoreResource => {
                    out.extend(plan.resources.get(at).map(|r| plan.str(r.name).to_string()))
                }
                Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
                    out.extend(plan.mutations.get(at).map(|m| plan.str(m.name).to_string()))
                }
                Opcode::LoadDerive if seen.insert(at) => {
                    if let Some((_, code)) = node.argument(at as u32) {
                        todo.push((code, caller_depth));
                    } else if let Some(derive) = plan.derives.get(at) {
                        let owner = scopes
                            .iter()
                            .position(|scope| Some(scope.id) == derive.owner);
                        todo.push((derive.body, owner.map_or(0, |index| index + 1)));
                    }
                }
                Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound => {
                    if let Some(frame) = depth.checked_sub(at + 1).and_then(|i| frames.get(i)) {
                        out.extend(frame.iter().cloned());
                    }
                }
                _ => {}
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests;
