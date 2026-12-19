//! Installed Linux application format and admission (LLP 1231.000 D1–D2).
#[cfg(feature = "account")]
pub mod account;
#[cfg(feature = "activities")]
pub mod activity;
mod artwork;
#[cfg(feature = "facts")]
pub mod delivery;
#[cfg(feature = "script")]
pub mod documents;
mod images;
mod metadata;
#[cfg(feature = "bundled-page")]
pub mod page;
#[cfg(feature = "transfers")]
pub mod photos;
#[cfg(feature = "wall-clock")]
pub mod services;
pub use metadata::{check_dataset, check_dataset_for};
#[cfg(feature = "queries")]
pub mod live;
#[cfg(feature = "providers")]
pub mod providers;
pub mod regions;
#[cfg(feature = "script")]
pub mod script;
mod transfers;
pub mod workspace;
mod world;
pub use world::{Descriptor, World};
pub mod origin;
pub use artwork::illustration;
use exact_plan::{BindingKind, Plan};
use exact_schema::{NodeType, PropId, StyleId};
pub use images::{open_window, origin as http_origin, png, png_pixels, raster, Images, Raster};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    pub name: String,
    pub dev: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<World>,
    /// Restored only by the linked registry after matching the package schema.
    #[serde(skip)]
    pub regions: Option<regions::Profile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<workspace::Workspace>,
    pub binding: Option<Binding>,
    /// Carried as the binary payload, never as a second copy in the header.
    #[serde(skip)]
    pub payload: Option<Payload>,
    #[serde(default, skip_serializing_if = "Images::empty")]
    pub images: Images,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub vectors: std::collections::BTreeMap<u32, Vec<u8>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub version: u32,
    pub url: String,
    pub rows: Vec<Row>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: u32,
    pub title: String,
}

#[derive(Clone, Debug)]
pub enum Payload {
    #[cfg(feature = "providers")]
    Providers([u8; 32]),
    #[cfg(feature = "activities")]
    Activities(Vec<activity::Placement>),
    #[cfg(feature = "activity-queries")]
    ActivityQueries(Vec<activity::Placement>, live::Receipt),
    #[cfg(feature = "facts")]
    Facts(Option<delivery::Identity>),
    #[cfg(feature = "signed-live")]
    Live(delivery::Handoff),
    #[cfg(feature = "queries")]
    Queries(live::Receipt),
    #[cfg(feature = "script")]
    Script(Vec<u8>),
    #[cfg(feature = "script")]
    Documents(Box<documents::Binding>, Vec<u8>),
    #[cfg(feature = "script")]
    DeviceScript(Vec<u8>, Vec<u8>),
    Device(Vec<u8>),
    #[cfg(feature = "account")]
    Account(Box<account::Account>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    #[cfg(feature = "providers")]
    Providers,
    #[cfg(feature = "activities")]
    Activities,
    #[cfg(feature = "activity-queries")]
    ActivityQueries,
    #[cfg(feature = "drawing-activities")]
    DrawingActivities,
    #[cfg(feature = "wall-clock")]
    TimedFacts,
    #[cfg(feature = "facts")]
    Facts,
    #[cfg(feature = "signed-live")]
    Live,
    #[cfg(feature = "queries")]
    Queries,
    #[cfg(feature = "query-clock")]
    TimedQueries,
    #[cfg(feature = "account")]
    Account,
    #[cfg(all(feature = "account", feature = "script"))]
    AccountScript,
    #[cfg(feature = "account")]
    AccountCommands,
    #[cfg(feature = "script")]
    Script,
    #[cfg(feature = "script")]
    Documents,
    Regions,
    Plain,
    Transfer,
    DataTransfer(DataWindow),
    Commands,
    World(World),
    Origin,
    #[cfg(feature = "script")]
    OriginScript,
    OriginCommands,
    Motion,
    MotionWindow(MotionWindow),
    Local,
    Reads,
    Sends,
    LocalCommands,
    ReadsCommands,
    SendsCommands,
}

pub fn reads_page(plan: &Plan) -> bool {
    plan.sources.iter().any(|s| plan.str(s.name) == "exactPage")
}

fn viewport_only(plan: &Plan) -> bool {
    plan.fetches.is_empty()
        && plan
            .sources
            .iter()
            .all(|s| plan.str(s.name) == "exactViewport")
}

#[derive(Default, PartialEq)]
struct Interactions {
    motion: bool,
    collection_commands: bool,
    other_commands: bool,
}

fn command_control(name: &str) -> bool {
    matches!(
        name,
        "select" | "checkbox" | "switch" | "range" | "date" | "time"
    ) || (cfg!(feature = "commands") && name == "file")
}

fn interactions(plan: &Plan, drawing: bool) -> Interactions {
    use PropId::*;
    let mut motion = false;
    let commands = presenter::commands(plan);
    let mut collection_commands = commands.editor;
    let other_commands = commands.open_window || reads_page(plan);
    for b in plan.bindings.iter().filter(|b| b.kind == BindingKind::Prop) {
        match PropId::from_wire(b.id) {
            Some(Dataset) => motion |= exact_core_link::literal_gesture(plan, &b).is_some(),
            Some(ReorderFor | ReorderGroup | HeightDragFor) => motion = true,
            Some(AccessibilityKeyShortcuts) => collection_commands |= !drawing,
            Some(MenuPlacement | MenuRemove | MenuKeys | Title) => collection_commands = true,
            Some(Type) => {
                if let Some(id) =
                    exact_core_plan::direct(plan.code(b.expr), exact_plan::Opcode::Str)
                {
                    let name = plan.str(exact_plan::StrId(id));
                    collection_commands |= command_control(name);
                }
            }
            _ => {}
        }
    }
    collection_commands |= plan.nodes.iter().any(|n| {
        NodeType::from_wire(n.node_type) == Some(NodeType::TextInput)
            && n.bindings
                .iter()
                .map(|id| plan.binding(id))
                .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Markup as u16)
    });
    Interactions {
        motion,
        collection_commands,
        other_commands,
    }
}

use presenter::package_protocol;
pub use presenter::{field_groups, DataWindow, MotionWindow};
mod presenter;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    url: String,
    seed: String,
}

pub fn describe(root: &Path, plan: &Plan, dev: bool) -> Result<App, String> {
    describe_inner(root, plan, dev, None)
}

fn manifest(root: &Path) -> Result<serde_json::Value, String> {
    let path = root.join("app.json");
    let json = match fs::read(&path) {
        Ok(raw) => serde_json::from_slice::<serde_json::Value>(&raw)
            .map_err(|e| format!("app.json: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
        Err(e) => return Err(format!("app.json: {e}")),
    };
    Ok(json)
}

fn describe_inner(
    root: &Path,
    plan: &Plan,
    dev: bool,
    payload: Option<Payload>,
) -> Result<App, String> {
    if exact_core_link::reader::selected(plan) && !metadata::has_page(payload.as_ref()) {
        exact_core_link::reader::documents(plan, root, payload.is_some(), "Linux", false)?;
        return Err(
            "The Linux local HTML reader is unqualified. Use native content for this build.".into(),
        );
    }
    let json = manifest(root)?;
    #[cfg(feature = "script")]
    {
        let expected = match &payload {
            Some(Payload::Documents(binding, _)) => Some(binding.as_ref()),
            _ => None,
        };
        if documents::declared(root, plan, &json)?.as_ref() != expected {
            return Err("Use the Linux document presenter for host.linux.store with app.ts".into());
        }
    }
    let app = json.get("app").unwrap_or(&json);
    let declared = app["id"].as_str();
    let id = declared.unwrap_or("local.exact.app").to_string();
    let name = app["name"].as_str().unwrap_or("Exact").to_string();
    if !json.is_null() && app["id"].as_str().is_none() {
        return Err("set app.id in app.json to a unique dotted id".into());
    }
    if payload.is_some() && app["id"].as_str().is_none() {
        return Err("set app.id for a Linux app with a bundled provider".into());
    }
    let mut local = None;
    if let Some(binding) = json.pointer("/host/linux/local") {
        if app["id"].as_str().is_none() {
            return Err("local storage requires an explicit app id".into());
        }
        let Source { version, url, seed } = serde_json::from_value(binding.clone())
            .map_err(|e| format!("Linux data binding: {e}"))?;
        let file = root
            .join(seed)
            .canonicalize()
            .map_err(|e| format!("local seed: {e}"))?;
        if !file.starts_with(root.canonicalize().map_err(|e| e.to_string())?) || !file.is_file() {
            return Err("local seed must be an app file".into());
        }
        let rows = serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
            .map_err(|e| format!("local seed: {e}"))?;
        local = Some(Binding { version, url, rows });
    }
    let mut vectors = std::collections::BTreeMap::new();
    if plan
        .nodes
        .iter()
        .any(|n| n.node_type == NodeType::Svg as u8)
    {
        let (records, errors) = exact_vector::lower::lower_catalogue(plan, None, false);
        if let Some(error) = errors.first() {
            return Err(format!(
                "SVG site {}: {}. {}",
                error.site, error.what, error.fix
            ));
        }
        for item in records {
            vectors.insert(item.site, exact_vector::record::try_encode(&item.record)?);
        }
    }
    let mut app = App {
        world: world::binding(&json)?,
        regions: regions::request(&json)?,
        images: Images::collect(root, plan)?,
        vectors,
        id,
        name,
        workspace: workspace::Workspace::read(&json)?,
        binding: local,
        payload,
        dev,
    };
    if app.provider(plan).submits() && declared.is_none() {
        return Err("set app.id for a Linux submission history".into());
    }
    if let Some(profile) = app.regions {
        profile.validate(&app, plan)?;
    }
    admit::<true, true>(&mut app, plan)?;
    Ok(app)
}

/// Prefer the GTK theme for these roles. Other portable symbols use their baked paths.
pub fn symbol(source: &str) -> Option<&'static str> {
    Some(match source.strip_prefix("symbol:")? {
        "star-fill" => "starred-symbolic",
        "alert" => "dialog-warning-symbolic",
        "add" => "list-add-symbolic",
        "remove" => "list-remove-symbolic",
        "search" => "edit-find-symbolic",
        "close" => "window-close-symbolic",
        "back" => "go-previous-symbolic",
        "forward" => "go-next-symbolic",
        "delete" => "user-trash-symbolic",
        "edit" => "document-edit-symbolic",
        "save" => "document-save-symbolic",
        "settings" => "emblem-system-symbolic",
        "refresh" => "view-refresh-symbolic",
        "home" => "go-home-symbolic",
        _ => return None,
    })
}

/// The compiler expands path arguments. An argument must never select an authority.
pub fn read_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    if host.contains(['@', '{', '}']) || url.contains(['#', '\\']) {
        return false;
    }
    let Ok(authority) = host.parse::<http::uri::Authority>() else {
        return false;
    };
    let name = authority.host();
    if name.is_empty() || (name.len() != host.len() && authority.port_u16().is_none()) {
        return false;
    }
    match scheme {
        "https" => true,
        "http" => matches!(name, "127.0.0.1" | "[::1]"),
        _ => false,
    }
}

pub fn web_link(value: &str) -> bool {
    let base = value.split('#').next().unwrap_or_default();
    value.starts_with("https://") && read_url(base) && value.chars().all(|c| !c.is_control())
}

// Reserve host facts before matching operations. A URL cannot claim the
// same slot and a second slot cannot masquerade as the same source.
fn window_sources(
    plan: &Plan,
    provider: Provider,
) -> Result<std::collections::BTreeSet<usize>, String> {
    let mut ids = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::new();
    for (id, source) in plan.sources.iter().enumerate() {
        let name = plan.str(source.name);
        if !names.insert(name) {
            return Err("duplicate Linux data source".into());
        }
        if matches!(name, "exactPage" | "exactViewport") {
            if !provider.data_commands() {
                return Err("Linux window facts require a window presenter".into());
            }
            ids.insert(id);
        }
    }
    Ok(ids)
}

fn network(app: &App, plan: &Plan) -> Result<(), String> {
    if app.provider(plan).submits() && plan.app_id != app.id {
        return Err("use the declared app id for Linux submissions".into());
    }
    let mut sources = window_sources(plan, app.provider(plan))?;
    for call in plan.modules.iter() {
        if call.source.0 as usize >= plan.sources.len() || !sources.insert(call.source.0 as usize) {
            return Err("each Linux module operation needs its own source".into());
        }
    }
    for read in plan.fetches.iter() {
        let method = plan.str(read.method);
        let body = plan.str(read.body);
        let source = plan
            .sources
            .get(read.source.0 as usize)
            .ok_or("missing Linux source")?
            .name;
        if method != "GET" && plan.resources.iter().any(|r| r.source == source) {
            let query = match body {
                "graphql" => {
                    exact_plan::launch_set::is_readonly_graphql_document(plan.str(read.document))
                }
                "json" => plan
                    .fetch_parts(read.params)
                    .any(|(name, _)| name == "query"),
                _ => false,
            };
            if method != "POST" || !query {
                return Err("a Linux resource needs GET or a read-only GraphQL POST".into());
            }
        }
        let valid = match method {
            "GET" => body.is_empty() && read.headers.is_empty(),
            "POST" | "PATCH" => {
                matches!(body, "" | "json" | "graphql")
                    && read.headers.len <= 1
                    && plan.fetch_parts(read.headers).all(|(name, value)| {
                        name.eq_ignore_ascii_case("content-type")
                            && value == "application/json"
                            && !body.is_empty()
                    })
            }
            _ => false,
        };
        if !valid
            || !sources.insert(read.source.0 as usize)
            || plan.str(read.origin) == Plan::SERVING_ORIGIN
            || !read_url(plan.str(read.url))
        {
            return Err("Linux needs GET or a JSON POST or PATCH over HTTPS or numeric loopback HTTP without custom headers".into());
        }
    }
    if sources.len() != plan.sources.len() {
        return Err("Linux needs a declared URL for every remote source".into());
    }
    Ok(())
}

pub fn desktop_links() -> exact_core_plan::Links {
    exact_core_plan::Links {
        native: Some(&exact_core_plan::native_tables::NativeTables::GTK),
        ..exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Neutral)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Drag,
    Photo,
}

pub fn gesture_spec(dataset: &str) -> Option<(Gesture, String)> {
    let mut values: std::collections::BTreeMap<String, String> =
        serde_json::from_str(dataset).ok()?;
    let spec = values.remove("exact-gesture")?;
    values.is_empty().then_some((gesture_kind(&spec)?, spec))
}

fn gesture_kind(text: &str) -> Option<Gesture> {
    use exact_motion::gesture::{
        parse_gesture_dsl, DslRelation, GestureClause, GestureProgram, GestureSpec, InputChannel,
        ReleaseRule, ScrollPolicy, SequenceMode,
    };
    let dsl = parse_gesture_dsl(text).ok()?;
    if dsl.relations == [DslRelation::Simultaneous(0, 1)] {
        return matches!(dsl.clauses.as_slice(), [
            GestureClause::Program(GestureProgram::TransformPair(pair)),
            GestureClause::Recognizer { spec: GestureSpec::Tap { required_taps: 2, .. }, scroll: ScrollPolicy::DirectionalLock }
        ] if pair.scroll == ScrollPolicy::BlockScroll).then_some(Gesture::Photo);
    }
    if matches!(
        dsl.relations.as_slice(),
        [DslRelation::Sequence {
            first: 0,
            second: 1,
            mode: SequenceMode::OnFirstBegan
        }]
    ) {
        return matches!(dsl.clauses.as_slice(), [
            GestureClause::Recognizer { spec: GestureSpec::LongPress {min_duration_s, ..}, scroll: ScrollPolicy::BlockScroll },
            GestureClause::Recognizer { spec: GestureSpec::Pan { min_pointers: 1, max_pointers: 1, .. }, scroll: ScrollPolicy::DirectionalLock }
        ] if *min_duration_s * 1000. <= f64::from(u32::MAX)).then_some(Gesture::Drag);
    }
    matches!(dsl.clauses.as_slice(), [GestureClause::Program(GestureProgram::Single(single))]
        if dsl.relations.is_empty()
            && matches!((single.property, single.channel, single.scroll, &single.release),
                (exact_motion::Property::Translate, InputChannel::PanX, ScrollPolicy::DirectionalLock, ReleaseRule::CommitThreshold { .. })
                | (exact_motion::Property::Height, InputChannel::PanY, ScrollPolicy::BlockScroll, ReleaseRule::SnapDetents { .. })
                | (exact_motion::Property::Translate, InputChannel::PanY, ScrollPolicy::HandoffScroll, ReleaseRule::SnapDetents { .. }))).then_some(Gesture::Drag)
}

// A border shorthand distributes a condition over all four styles,
// even when only the colours differ between the alternatives.
fn solid_choices(p: &Plan, expr: exact_plan::Code) -> bool {
    use exact_plan::Opcode::*;
    let Ok(code) = exact_plan::bytecode::instructions(p.code(expr)).collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    let [item, field, branch, yes, skip, no, end] = code.as_slice() else {
        return false;
    };
    item.op == LoadItem
        && field.op == Field
        && branch.op == JumpIfFalse
        && branch.args[0] as usize == no.pc
        && skip.op == Jump
        && skip.args[0] as usize == end.pc
        && end.op == Return
        && [yes, no]
            .iter()
            .all(|v| v.op == Str && p.str(exact_plan::StrId(v.args[0] as u32)) == "solid")
}

fn sheet_transitions(p: &Plan) -> Result<std::collections::BTreeSet<u32>, String> {
    use exact_core_plan::presentation;
    use exact_motion::{Property, TimingFunction, TransitionProperty, Transitions};
    let mut accepted = std::collections::BTreeSet::new();
    if !p
        .bindings
        .iter()
        .any(|b| b.kind == BindingKind::Prop && b.id == PropId::HeightDragFor as u16)
    {
        return Ok(accepted);
    }
    if let Some((node, name)) = presentation::invalid_handles(p).next() {
        return Err(format!("invalid Linux {name} on node {node}"));
    }
    for &(site, ref row) in presentation::resolve(p).iter() {
        if !row.target {
            continue;
        }
        let node = p.node(exact_plan::NodesId(site));
        let style = |key: StyleId| {
            node.bindings.iter().find(|&id| {
                let b = p.binding(id);
                b.kind == BindingKind::Style && b.id == key as u16
            })
        };
        let literal =
            |key| style(key).and_then(|id| exact_core_plan::literal_value(p, &p.binding(id)));
        let sizing = literal(StyleId::BoxSizing);
        let border = sizing == Some(exact_plan::Value::str("border-box"))
            || sizing
                == Some(exact_plan::Value::Number(
                    exact_schema::BoxSizing::BorderBox as u8 as f64,
                ));
        if NodeType::from_wire(node.node_type) != Some(NodeType::View)
            || !border
            || style(StyleId::Height).is_none()
            || literal(StyleId::Height).is_some_and(
                |v| !matches!(v,exact_plan::Value::Number(n) if n>=0. && n.is_finite()),
            )
        {
            return Err("Linux sheets need a border-box container with a numeric height".into());
        }
        let Some(id) = style(StyleId::Transition) else {
            continue;
        };
        let expr = p.binding(id).expr;
        let timing = exact_core_plan::direct(p.code(expr), exact_plan::Opcode::Str)
            .and_then(|s| Transitions::parse(p.str(exact_plan::StrId(s))).ok());
        let supported = timing.is_some_and(|t| {
            let [one] = t.0.as_slice() else { return false };
            one.property == TransitionProperty::Property(Property::Height)
                && !matches!(&one.timing, TimingFunction::Spring(s) if s.damping <= 0.)
        });
        if !supported {
            return Err("Linux sheets need one literal height transition that settles".into());
        }
        accepted.insert(id.0);
    }
    Ok(accepted)
}

fn admit<const MOTION: bool, const DATA: bool>(app: &mut App, p: &Plan) -> Result<(), String> {
    if app.id.len() > 120
        || !app.id.contains('.')
        || app.id.split('.').any(|s| {
            s.is_empty()
                || !s.as_bytes()[0].is_ascii_lowercase()
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        || app.name.trim().is_empty()
        || app.name.contains(['\\', '\n', '\r', '\0'])
    {
        return Err("use a lowercase dotted app id and a single-line app name".into());
    }
    app.images.check(p)?;
    #[cfg(feature = "transfers")]
    app.images.photos.check(p)?;
    let presenter = app.provider(p);
    if transfers::requested(p) {
        #[cfg(not(feature = "transfers"))]
        return Err("Linux transfers need a transfer presenter".into());
        #[cfg(feature = "transfers")]
        {
            if !presenter.transfers() {
                return Err("Linux transfers need a compatible window without gestures".into());
            }
            transfers::validate(p)?;
        }
    }
    #[cfg(feature = "drawing-activities")]
    let drawing = presenter.has_drawing();
    #[cfg(not(feature = "drawing-activities"))]
    let drawing = false;
    let Interactions {
        motion,
        collection_commands,
        other_commands,
    } = interactions(p, drawing);
    if motion && (!MOTION || !matches!(presenter, Provider::Motion | Provider::MotionWindow(_))) {
        return Err("wrong Linux host or launch mode".into());
    }
    if !DATA
        && presenter.base() != Provider::Commands
        && app.payload.is_none()
        && (app.binding.is_some() || !viewport_only(p) || app.images.remote())
    {
        return Err("Linux application requires a data provider".into());
    }
    if collection_commands || other_commands || app.workspace.is_some() {
        match presenter.base() {
            Provider::Commands => {}
            provider if provider.collection() && !other_commands && app.workspace.is_none() => {}
            provider if DATA && provider.data_commands() => {}
            #[cfg(feature = "script")]
            Provider::Script | Provider::Documents => {}
            _ => return Err("Linux commands require a command or TypeScript presenter".into()),
        }
        if let Some(workspace) = &app.workspace {
            workspace.validate(p)?;
        }
    }
    if let Some(world) = app.world {
        if app.payload.is_some()
            || app.binding.is_some()
            || motion
            || app.images.remote()
            || app
                .images
                .files
                .keys()
                .any(|key| !key.starts_with("symbol:"))
            || !app.vectors.is_empty()
            || p.sources.len() != 1
            || p.str(p.sources[0].name) != "exactSurface"
            || !p.fetches.is_empty()
        {
            return Err("a Linux game needs a self-contained Contract HUD".into());
        }
        world.descriptor().admit(p)?;
    }
    #[cfg(feature = "providers")]
    let linked = matches!(app.payload, Some(Payload::Providers(_)));
    #[cfg(not(feature = "providers"))]
    let linked = false;
    if app.payload.is_some()
        && (app.id != p.app_id || app.binding.is_some() || (!linked && app.images.remote()))
    {
        return Err(
            "Linux bundled providers require the declared app identity and no other provider"
                .into(),
        );
    }
    if app.images.remote() && app.binding.is_some() {
        return Err("a Linux local binding cannot open a network image".into());
    }
    let links = match &app.payload {
        #[cfg(feature = "signed-live")]
        Some(Payload::Live(_)) => delivery::live_links(),
        #[cfg(all(feature = "signed-live", feature = "drawing-activities"))]
        Some(Payload::ActivityQueries(_, r)) if r.live_drawing() => delivery::live_links(),
        #[cfg(feature = "account")]
        Some(Payload::Account(_)) => account::links(p),
        #[cfg(feature = "providers")]
        Some(Payload::Providers(_)) => providers::links(p),
        _ => desktop_links(),
    };
    let admission = links.admit(p)?;
    if !admission.missing.is_empty() {
        return Err(format!(
            "Linux engine does not admit {:?}",
            admission.missing
        ));
    }
    if !p.modules.is_empty() && !linked {
        return Err("Linux needs native implementations of the app-owned modules. Use an entry without those packages on this host.".into());
    }
    if !p.tools.is_empty()
        || (app.world.is_none() && !drawing && !p.surfaces.is_empty())
        || !p.sounds.is_empty()
        || !p.keyframes.is_empty()
        || !p.looks.is_empty()
    {
        return Err("Linux alpha supports static controls without tools, embedded surfaces, sounds or animations".into());
    }
    #[cfg(feature = "wall-clock")]
    let timed = services::check(app, p)?;
    let mut roots = 0;
    let sheets = sheet_transitions(p)?;
    let mut grips = std::collections::BTreeSet::new();
    let mut photo_scales = std::collections::BTreeSet::new();
    let page = metadata::has_page(app.payload.as_ref());
    let mut checked_bindings = std::collections::BTreeSet::new();
    for (site, n) in p.nodes.iter().enumerate() {
        let kind = NodeType::from_wire(n.node_type).ok_or("unknown node kind")?;
        let mut control = None;
        let prop_value = |id: PropId| {
            n.bindings
                .iter()
                .map(|k| p.binding(k))
                .find(|b| b.kind == BindingKind::Prop && b.id == id as u16)
        };
        let literal = |id: PropId, value: &str| {
            prop_value(id).is_some_and(|b| {
                exact_core_plan::literal_value(p, &b)
                    .as_ref()
                    .and_then(|v| v.as_str())
                    == Some(value)
            })
        };
        let root = prop_value(PropId::Popover).is_some();
        let target = prop_value(PropId::Popovertarget).is_some();
        let action = prop_value(PropId::Popovertargetaction).is_some();
        let popup = prop_value(PropId::AccessibilityHasPopup).is_some();
        let area = n
            .bindings
            .iter()
            .map(|id| p.binding(id))
            .find(|b| b.kind == BindingKind::Style && b.id == StyleId::PositionArea as u16);
        let button = kind == NodeType::Pressable
            || (kind == NodeType::Control && literal(PropId::Type, "button"));
        if presenter.collection() {
            let command = prop_value(PropId::Command).is_some();
            if command != prop_value(PropId::Commandfor).is_some() || (command && !button) {
                return Err("A collection dialog command needs a button and commandfor".into());
            }
            if (prop_value(PropId::MenuPlacement).is_some()
                || prop_value(PropId::AccessibilityKeyShortcuts).is_some())
                && (!button
                    || (!command
                        && !n
                            .handlers
                            .iter()
                            .any(|i| p.handler(i).event == exact_plan::EventKind::Press)))
            {
                return Err("A collection menu item or shortcut needs a button with a press action or dialog command".into());
            }
        }
        if root || target || action || popup || area.is_some() {
            if presenter.collection()
                || presenter == Provider::Regions
                || (root
                    && (kind != NodeType::View
                        || !literal(PropId::Popover, "auto")
                        || !literal(PropId::AccessibilityRole, "menu")
                        || prop_value(PropId::Id).is_none()))
                || !root && !target
                || area.is_some_and(|b| {
                    !root
                        || exact_core_plan::literal_value(p, &b)
                            != Some(exact_plan::Value::str("right span-bottom"))
                })
                || (target
                    && (!button
                        || prop_value(PropId::Href).is_some()
                        || prop_value(PropId::Command).is_some()))
                || (action && (!target || !literal(PropId::Popovertargetaction, "hide")))
                || (popup && (!target || !literal(PropId::AccessibilityHasPopup, "menu")))
            {
                return Err(
                    "Linux needs automatic menus with a button target and toggle or hide action"
                        .into(),
                );
            }
        }
        for prop in n
            .bindings
            .iter()
            .map(|id| p.binding(id))
            .filter(|b| b.kind == BindingKind::Prop)
        {
            match PropId::from_wire(prop.id) {
                Some(PropId::Type) if kind == NodeType::Control => {
                    control = exact_core_plan::direct(p.code(prop.expr), exact_plan::Opcode::Str)
                        .map(|id| p.str(exact_plan::StrId(id)));
                }
                Some(PropId::MenuKeys | PropId::MenuRemove | PropId::MenuPlacement) => {
                    let id = exact_core_plan::direct(p.code(prop.expr), exact_plan::Opcode::Str)
                        .ok_or("Linux menu policy must be literal")?;
                    if p.str(exact_plan::StrId(id)).trim() == "status" {
                        return Err("Linux cannot reach a status item without a window".into());
                    }
                }
                Some(PropId::ReorderFor | PropId::HeightDragFor) => {
                    if !MOTION || kind != NodeType::View {
                        return Err("Linux drag handles need a container".into());
                    }
                    grips.extend(n.bindings.iter().map(|id| id.0));
                }
                Some(PropId::ReorderGroup) if !MOTION || kind != NodeType::List => {
                    return Err("Linux reorder groups need a virtual list".into())
                }
                Some(PropId::Hatch) => {
                    let name = exact_core_plan::direct(p.code(prop.expr), exact_plan::Opcode::Str)
                        .map(|s| p.str(exact_plan::StrId(s)))
                        .ok_or("Linux needs a declared literal hatch")?;
                    if p.handles_hatch(name, "linux")
                        || !p
                            .hatches
                            .iter()
                            .any(|h| p.str(h.word) == name && h.platforms != 0)
                    {
                        return Err(format!("No Linux fallback for hatch {name:?}"));
                    }
                }
                Some(PropId::Dataset) => {
                    if metadata::passive(p, prop.expr).is_some() {
                        continue;
                    }
                    if kind != NodeType::View || !MOTION {
                        return Err("Linux gesture needs a container and the motion runner".into());
                    }
                    let gesture = exact_core_link::literal_gesture(p, &prop)
                        .and_then(gesture_kind)
                        .ok_or("Linux needs a supported literal gesture on each target")?;
                    if gesture == Gesture::Photo {
                        photo_scales.extend(n.bindings.iter().map(|id| id.0));
                    }
                }
                _ => {}
            }
        }
        #[cfg(feature = "commands")]
        if control == Some("file") {
            checked_bindings.extend(n.bindings.iter().filter_map(|id| {
                let b = p.binding(id);
                (b.kind == BindingKind::Prop
                    && matches!(
                        PropId::from_wire(b.id),
                        Some(PropId::Accept | PropId::Multiple)
                    ))
                .then_some(id.0)
            }));
        }
        if kind == NodeType::Control
            && !control
                .is_some_and(|name| matches!(name, "button" | "progress") || command_control(name))
        {
            return Err("unsupported Linux control type".into());
        }
        if matches!(
            exact_scene::kind_of_schema(kind, None),
            Some(exact_scene::Kind::Svg | exact_scene::Kind::SvgPart)
        ) {
            if kind == NodeType::Svg {
                let record = app
                    .vectors
                    .get(&(site as u32))
                    .ok_or("missing Linux vector record")?;
                exact_vector::record::validate_runtime_wire(record)?;
                roots += 1;
            }
            // The shared vector compiler checks the SVG vocabulary and
            // emits bounded geometry. No shape is a separate GTK widget.
            checked_bindings.extend(n.bindings.iter().map(|id| id.0));
            continue;
        }
        if page && kind == NodeType::WebView {
            checked_bindings.extend(metadata::page_bindings(p, n));
            continue;
        }
        if !matches!(
            kind,
            NodeType::View
                | NodeType::Text
                | NodeType::TextInput
                | NodeType::Control
                | NodeType::Pressable
                | NodeType::ScrollView
                | NodeType::List
                | NodeType::Image
                | NodeType::Head
        ) && !(linked && kind == NodeType::NativeView)
            && !((app.world.is_some() || drawing) && kind == NodeType::Canvas)
        {
            return Err(format!("Linux alpha does not support {}", kind.name()));
        }
    }
    if roots != app.vectors.len() {
        return Err("unexpected Linux vector record".into());
    }
    let gesture_translations =
        MOTION && motion && !exact_core_link::plan_uses_standalone_translate(p);
    for (index, b) in p.bindings.iter().enumerate() {
        if checked_bindings.contains(&(index as u32)) {
            continue;
        }
        match b.kind {
            BindingKind::Style => {
                use StyleId::*;
                let style = StyleId::from_bit(b.id.into()).ok_or("unknown style")?;
                if style == Transition && sheets.contains(&(index as u32)) {
                    continue;
                }
                if style == TouchAction && grips.contains(&(index as u32)) {
                    let value = exact_core_plan::literal_value(p, &b);
                    if value != Some(exact_plan::Value::str("none"))
                        && value
                            != Some(exact_plan::Value::Number(
                                exact_schema::TouchAction::None as u8 as f64,
                            ))
                    {
                        return Err("Linux drag handles need touch-action none".into());
                    }
                    continue;
                }
                if style == Scale && photo_scales.contains(&(index as u32)) {
                    continue;
                }
                if gesture_translations
                    && matches!(style, Translate | TranslatePercent | TranslateZ)
                {
                    continue;
                }
                if matches!(
                    style,
                    BorderStyleTop
                        | BorderStyleRight
                        | BorderStyleBottom
                        | BorderStyleLeft
                        | CornerShape
                ) && ((style != CornerShape && solid_choices(p, b.expr))
                    || exact_core_plan::literal_value(p, &b).is_some_and(|v| {
                        match (style, v.as_str()) {
                            (CornerShape, value) => {
                                value == Some("-exact-grouped-card-corner-shape")
                            }
                            (_, Some("solid" | "none" | "-exact-grouped-card-edge-style")) => true,
                            _ => false,
                        }
                    }))
                {
                    continue;
                }
                if !matches!(
                    style,
                    Width
                        | Height
                        | PaddingTop
                        | PaddingLeft
                        | PaddingBottom
                        | PaddingRight
                        | FlexDirection
                        | ZIndex
                        | ObjectFit
                        | GlassTint
                        | TintColor
                        | ColorScheme
                        | AccentColor
                        | CaretColor
                        | PositionType
                        | Top
                        | Right
                        | Left
                        | Bottom
                        | RowGap
                        | ColumnGap
                        | GridTemplateColumns
                        | AspectRatio
                        | Display
                        | BoxSizing
                        | BackgroundColor
                        | FontSize
                        | FontFamily
                        | FontStyle
                        | LineHeight
                        | LetterSpacing
                        | LineClamp
                        | TextOverflow
                        | TextDecorationLine
                        | Direction
                        | TextWrapStyle
                        | PointerEvents
                        | ScrollPaddingTop
                        | ScrollPaddingRight
                        | ScrollPaddingBottom
                        | ScrollPaddingLeft
                        | ScrollMarginTop
                        | ScrollMarginRight
                        | ScrollMarginBottom
                        | ScrollMarginLeft
                        | ScrollbarWidth
                        | BorderColorTop
                        | BorderColorRight
                        | BorderColorBottom
                        | BorderColorLeft
                        | BorderWidthTop
                        | BorderWidthRight
                        | BorderWidthBottom
                        | BorderWidthLeft
                        | ScrollSnapType
                        | ScrollSnapAlign
                        | FontWeight
                        | TextAlign
                        | TextColor
                        | Appearance
                        | AlignItems
                        | AlignSelf
                        | JustifyContent
                        | FlexGrow
                        | FlexShrink
                        | FlexBasis
                        | FlexWrap
                        | MinWidth
                        | MinHeight
                        | MaxWidth
                        | MaxHeight
                        | MarginTop
                        | MarginBottom
                        | MarginLeft
                        | MarginRight
                        | BorderRadiusTopLeft
                        | BorderRadiusTopRight
                        | BorderRadiusBottomLeft
                        | BorderRadiusBottomRight
                        | FontVariantNumeric
                        | PlaceholderColor
                        | Opacity
                        | WhiteSpace
                        | OverflowX
                        | OverflowY
                        | Hyphens
                        | OverflowWrap
                        | PositionArea
                ) {
                    return Err(format!("unsupported Linux style {style:?}"));
                }
            }
            BindingKind::Prop => {
                use PropId::*;
                let prop = PropId::from_wire(b.id).ok_or("unknown property")?;
                if prop == InteractiveWidget {
                    if exact_core_plan::literal_value(p, &b)
                        .as_ref()
                        .and_then(|v| v.as_str())
                        != Some("resizes-content")
                    {
                        return Err(
                            "Linux uses the allocated client area for resizes-content".into()
                        );
                    }
                    continue;
                }
                #[cfg(feature = "transfers")]
                if presenter.transfers() && transfers::property(prop) {
                    continue;
                }
                if prop == BackgroundMaterial {
                    if exact_core_plan::binding_closed_values(p, &b, |v| {
                        matches!(v.as_str(), Some("glass" | "glass-clear" | "none")).then_some(())
                    })
                    .is_none()
                    {
                        return Err(
                            "Linux materials must resolve to glass, glass-clear or none".into()
                        );
                    }
                    continue;
                }
                if matches!(prop, SmartQuotes | SmartDashes | TextReplacement) {
                    if exact_core_plan::binding_literal_value(p, &b)
                        != Some(exact_plan::Value::Bool(false))
                    {
                        return Err(format!("Linux supports only literal false for {prop:?}"));
                    }
                    continue;
                }
                #[cfg(feature = "wall-clock")]
                if timed && matches!(prop, Datetime | TimeFormat) {
                    continue;
                }
                if linked && matches!(prop, NativeViewModuleName | NativeViewProps) {
                    continue;
                }
                if matches!(
                    prop,
                    Dataset | Hatch | ReorderGroup | ReorderFor | HeightDragFor
                ) {
                    continue;
                }
                if !matches!(
                    prop,
                    Text | Placeholder
                        | Checked
                        | Min
                        | Max
                        | Step
                        | Editable
                        | AccessibilityInvalid
                        | AccessibilityLabel
                        | Disabled
                        | DisabledStyled
                        | TestId
                        | Type
                        | Value
                        | AccessibilityRole
                        | Popover
                        | Popovertarget
                        | Popovertargetaction
                        | AccessibilityHasPopup
                        | AccessibilityHeadingLevel
                        | SemanticTag
                        | ViewportFit
                        | RetainFocus
                        | FocusGuide
                        | NavigationScroll
                        | NavigationBar
                        | NavigationKey
                        | NavigationBack
                        | FontShorthand
                        | MenuRemove
                        | MenuKeys
                        | MenuPlacement
                        | AccessibilityKeyShortcuts
                        | Title
                        | HeadTitle
                        | HeadDescription
                        | HeadStatus
                        | Loading
                        | Fetchpriority
                        | Markup
                        | AccessibilityLive
                        | Scope
                        | ImageSource
                        | Href
                        | Id
                        | AccessibilityExpanded
                        | AccessibilitySelected
                        | AccessibilityChecked
                        | AccessibilityPressed
                        | AccessibilityBusy
                        | AccessibilityControls
                        | AccessibilityElementsHidden
                        | Command
                        | Commandfor
                        | Closedby
                        | AlertPart
                        | Destructive
                        | GlassGroup
                        | Autocorrect
                        | Autofocus
                        | Spellcheck
                        | Autocapitalize
                        | Autocomplete
                        | InputMode
                        | EnterKeyHint
                        | GroupedAction
                        | GroupedRowSeparator
                        | ListStyle
                        | KeyboardDismissMode
                        | EstimatedItemHeight
                        | Virtualized
                        | ListRows
                        | ListItemKey
                        | ReachMargin
                ) {
                    return Err(format!("unsupported Linux property {prop:?}"));
                }
                if matches!(prop, Href | Command | SemanticTag) {
                    let Some(id) = exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str)
                    else {
                        if prop == Href {
                            continue;
                        }
                        return Err(format!("Linux needs a literal {prop:?}"));
                    };
                    let value = p.str(exact_plan::StrId(id));
                    match prop {
                        SemanticTag
                            if app.regions.is_none()
                                && matches!(value, "remote-surface" | "widget-surface") =>
                        {
                            return Err("a remote region requires a declared provider".into())
                        }
                        Href if app.regions.is_some() && web_link(value) => {
                            return Err("private sample profiles have no external links".into())
                        }
                        Href if !(value.starts_with('/') && !value.starts_with("//")
                            || web_link(value)) =>
                        {
                            return Err(
                                "Linux links must name an in-app path or an HTTPS address".into()
                            )
                        }
                        Command if !matches!(value, "show-modal" | "close" | "request-close") => {
                            return Err(format!("unsupported Linux command {value:?}"))
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    #[cfg(feature = "providers")]
    if linked {
        return providers::validate(app, p);
    }
    #[cfg(feature = "activities")]
    if activity::present(app) {
        if !DATA
            || app.world.is_some()
            || app.regions.is_some()
            || app.workspace.is_some()
            || !app.vectors.is_empty()
        {
            return Err("use only local controls in an activity app".into());
        }
        return Ok(());
    }
    #[cfg(feature = "signed-live")]
    if let Some(Payload::Live(contract)) = &app.payload {
        return contract.check(app, p, DATA);
    }
    #[cfg(feature = "facts")]
    if let Some(Payload::Facts(installed)) = &app.payload {
        if !DATA || !presenter.is_facts() {
            return Err("wrong Linux facts presenter".into());
        }
        return delivery::standalone(p, installed.as_ref(), presenter != Provider::Facts);
    }
    #[cfg(feature = "queries")]
    if let Some(Payload::Queries(receipt)) = &app.payload {
        if !DATA {
            return Err("wrong Linux query presenter".into());
        }
        return live::validate(app, p, receipt);
    }
    if !DATA {
        return Ok(());
    }
    #[cfg(feature = "script")]
    match &app.payload {
        Some(Payload::Script(module)) => return script::validate(app, p, module, &[]),
        Some(Payload::Documents(binding, module)) => {
            binding.validate(p)?;
            return script::validate(app, p, module, &binding.sources);
        }
        _ => {}
    }
    match &app.binding {
        None if presenter.base() == Provider::Commands
            || app.regions.is_some()
            || app.world.is_some()
            || app.payload.is_some()
            || viewport_only(p) =>
        {
            Ok(())
        }
        None => network(app, p),
        Some(local) => {
            let mut slots = window_sources(p, presenter)?;
            let url = local.url.as_str();
            let item = format!("{url}/{{id}}");
            let mut expected = vec![
                ("GET", url, ""),
                ("GET", item.as_str(), ""),
                ("PATCH", item.as_str(), "json"),
            ];
            let mut ids = std::collections::BTreeSet::new();
            if local.version != 1
                || !url.starts_with("https://")
                || url.ends_with('/')
                || p.sources.len() != slots.len() + 3
                || local.rows.is_empty()
                || local
                    .rows
                    .iter()
                    .any(|r| r.id == 0 || r.title.contains(['\0', '\n', '\r']) || !ids.insert(r.id))
            {
                return Err("local v1 requires a nonempty list with distinct positive ids and three sources".into());
            }
            for f in p.fetches.iter() {
                if f.source.0 as usize >= p.sources.len() || !slots.insert(f.source.0 as usize) {
                    return Err("unbound local source".into());
                }
                let op = (p.str(f.method), p.str(f.url), p.str(f.body));
                let index = expected
                    .iter()
                    .position(|r| *r == op)
                    .ok_or("unbound local request")?;
                let parameters: Vec<_> = f
                    .params
                    .iter()
                    .map(|id| p.str(p.fetch_part(id).name))
                    .collect();
                let names: &[&str] = if op.0 == "PATCH" {
                    &["id", "title"]
                } else if op.1 == url {
                    &[]
                } else {
                    &["id"]
                };
                if !f.headers.is_empty() || parameters != names {
                    return Err("unexpected local request options".into());
                }
                expected.remove(index);
            }
            if !expected.is_empty() {
                return Err("missing local request".into());
            }
            Ok(())
        }
    }
}

impl Binding {
    pub fn fingerprint(&self) -> String {
        let ids = self.rows.iter().map(|r| r.id).collect::<Vec<_>>();
        format!(
            "{:x}",
            Sha256::digest(format!(
                "v{}/id:u32/title:string/{}/{ids:?}",
                self.version, self.url
            ))
        )
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header<A = App> {
    schema: Option<String>,
    protocol: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    field_groups: bool,
    app: A,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<(String, usize)>,
    #[cfg(feature = "transfers")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    photos: Vec<(String, usize)>,
}

pub fn encode(app: &App, plan: &Plan) -> Result<Vec<u8>, String> {
    let mut body = vec![0; 32];
    serde_json::to_writer(
        &mut body,
        &Header {
            protocol: package_protocol(app, plan),
            field_groups: field_groups(plan),
            schema: app
                .regions
                .map(|p| p.digest().to_string())
                .or_else(|| app.binding.as_ref().map(Binding::fingerprint)),
            app,
            files: app.images.index()?,
            #[cfg(feature = "transfers")]
            photos: app.images.photos.index(),
        },
    )
    .map_err(|e| e.to_string())?;
    body.push(b'\n');
    for bytes in app.images.files.values() {
        body.extend_from_slice(bytes);
    }
    #[cfg(feature = "transfers")]
    app.images.photos.append(&mut body);
    match &app.payload {
        #[cfg(feature = "providers")]
        Some(Payload::Providers(id)) => {
            body.extend_from_slice(id);
            body.extend_from_slice(&plan.encode());
        }
        #[cfg(feature = "activities")]
        Some(Payload::Activities(entry)) => activity::encode(&mut body, entry, plan)?,
        #[cfg(feature = "activity-queries")]
        Some(Payload::ActivityQueries(entry, r)) => {
            r.write(&mut body)?;
            activity::encode(&mut body, entry, plan)?;
        }
        #[cfg(feature = "signed-live")]
        Some(Payload::Live(contract)) => {
            contract.check(app, plan, true)?;
            serde_json::to_writer(&mut body, contract).map_err(|e| e.to_string())?;
            body.push(b'\n');
            body.extend_from_slice(&plan.encode());
        }
        #[cfg(feature = "facts")]
        Some(Payload::Facts(installed)) => {
            serde_json::to_writer(&mut body, installed).map_err(|e| e.to_string())?;
            body.push(b'\n');
            body.extend_from_slice(&plan.encode());
        }
        #[cfg(feature = "queries")]
        Some(Payload::Queries(r)) => live::encode(&mut body, r, plan)?,
        #[cfg(feature = "script")]
        Some(Payload::DeviceScript(bytes, code)) => script::pack(&mut body, bytes, code),
        Some(Payload::Device(bytes)) => body.extend_from_slice(bytes),
        #[cfg(feature = "account")]
        Some(Payload::Account(account)) => account.encode(&mut body)?,
        #[cfg(feature = "script")]
        Some(Payload::Script(module)) => script::encode(&mut body, plan, module),
        #[cfg(feature = "script")]
        Some(Payload::Documents(binding, module)) => {
            serde_json::to_writer(&mut body, binding).map_err(|e| e.to_string())?;
            body.push(b'\n');
            script::encode(&mut body, plan, module);
        }
        None => body.extend_from_slice(&plan.encode()),
    }
    let digest = Sha256::digest(&body[32..]);
    body[..32].copy_from_slice(&digest);
    Ok(body)
}

pub fn decode(bytes: &[u8]) -> Result<(App, Plan), String> {
    decode_for::<true>(bytes)
}

/// Hosts without gestures must reject the capability before linking its parser.
pub fn decode_for<const MOTION: bool>(bytes: &[u8]) -> Result<(App, Plan), String> {
    decode_desktop::<MOTION, true>(bytes)
}

pub fn decode_desktop<const MOTION: bool, const DATA: bool>(
    bytes: &[u8],
) -> Result<(App, Plan), String> {
    let (header, plan) = unpack_plan(bytes)?;
    Ok((validate_header::<MOTION, DATA>(header, &plan)?, plan))
}

fn unpack_plan(bytes: &[u8]) -> Result<(Header, Plan), String> {
    let (header, payload) = unpack(bytes)?;
    let plan = Plan::decode(payload).map_err(|e| format!("{e:?}"))?;
    Ok((header, plan))
}

fn unpack(bytes: &[u8]) -> Result<(Header, &[u8]), String> {
    let (digest, body) = bytes
        .split_at_checked(32)
        .ok_or("truncated Linux application")?;
    if digest != &Sha256::digest(body)[..] {
        return Err("damaged Linux application".into());
    }
    let split = body
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("missing package header")?;
    let mut header: Header = serde_json::from_slice(&body[..split]).map_err(|e| e.to_string())?;
    let files = std::mem::take(&mut header.files);
    let payload = header.app.images.install(files, &body[split + 1..])?;
    #[cfg(feature = "transfers")]
    let payload = header
        .app
        .images
        .photos
        .install(std::mem::take(&mut header.photos), payload)?;
    Ok((header, payload))
}

fn validate_header<const MOTION: bool, const DATA: bool>(
    mut header: Header,
    p: &Plan,
) -> Result<App, String> {
    if header.protocol != package_protocol(&header.app, p)
        || header.field_groups != field_groups(p)
        || header.schema != header.app.binding.as_ref().map(Binding::fingerprint)
    {
        return Err("incompatible Linux application".into());
    }
    admit::<MOTION, DATA>(&mut header.app, p)?;
    Ok(header.app)
}
