//! Local activity programs and their Linux package section (LLP 1231.000 D30).
#[cfg(feature = "activity-queries")]
use super::live;
use super::{delivery, App, Payload, Provider};
use exact_core_plan::{host_facts, vocab::NodeType};
use exact_plan::{bytecode::Instruction, Opcode, Plan, SlotsId, StrId, TypeKind, TypesId, Value};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const LIMIT: usize = 64;

pub const LIFETIME: &str = "Activity windows close when the app session ends.";
const TOPICS: usize = 4;

pub fn summary(app: &App) -> &'static str {
    if publishers(app).is_empty() {
        LIFETIME
    } else {
        "Public activity updates run only during this app session. Closing the session closes all activity windows."
    }
}

fn publishers(_app: &App) -> Vec<&str> {
    #[cfg(feature = "activity-queries")]
    if let Some(Payload::ActivityQueries(entries, _)) = &_app.payload {
        return entries
            .iter()
            .filter(|e| e.publisher.is_some())
            .map(|e| e.kind.as_str())
            .collect();
    }
    Vec::new()
}

fn valid_url(url: &str) -> bool {
    url.len() <= 2048
        && url.is_ascii()
        && !url.contains('?')
        && url.starts_with("https://")
        && super::read_url(url)
        && url
            .parse::<http::Uri>()
            .is_ok_and(|uri| uri.port_u16() != Some(0))
}

pub fn report(app: &App) -> serde_json::Value {
    let kinds = publishers(app);
    if !kinds.is_empty() {
        return json!({"lifetime":"session","presentation":"window","push":true,
            "transport":"public-https","kinds":kinds,"token":false,"frequent":false,
            "remoteStart":false,"backgroundWake":false,"recovery":false});
    }
    json!({"lifetime":"session","presentation":"window","push":false})
}

pub struct Local {
    pub images: super::Images,
    pub name: String,
    pub plan: Plan,
    pub placements: Vec<Placement>,
    pub installed: Option<delivery::Identity>,
    #[cfg(feature = "page-activities")]
    pub page: Option<(Vec<usize>, super::page::Page)>,
}

#[derive(Clone, Debug)]
pub struct Placement {
    pub kind: String,
    pub title: String,
    pub plan: Plan,
    pub slot: SlotsId,
    pub state: TypesId,
    pub index: usize,
    pub publisher: Option<String>,
    pub signatures: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Description {
    kind: String,
    title: String,
    push: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publisher: Option<String>,
    frequent: bool,
    bytes: usize,
}

pub use super::services::is_send;

#[cfg(feature = "activity-compiler")]
pub fn compile(root: &std::path::Path, owner: &Plan, dev: bool) -> Result<App, String> {
    compile_for(root, owner, dev, None)
}

#[cfg(feature = "activity-compiler")]
pub fn compile_for(
    root: &std::path::Path,
    owner: &Plan,
    dev: bool,
    package: Option<&str>,
) -> Result<App, String> {
    product(root, owner, dev, package, None)
}

#[cfg(feature = "activity-compiler")]
pub fn product(
    root: &std::path::Path,
    owner: &Plan,
    dev: bool,
    package: Option<&str>,
    release: Option<delivery::Release<'_>>,
) -> Result<App, String> {
    let installed = if package.is_some() {
        delivery::read(root, owner, release)?
    } else {
        None
    };
    let (mut placements, push) = placements(root, owner, false)?;
    admit(
        &mut placements,
        owner,
        package.is_some(),
        installed.as_ref(),
        push.as_deref(),
    )?;
    let payload = bundle(
        placements,
        package.map(|name| live::Receipt::new(name, installed)),
    );
    super::describe_inner(root, owner, dev, Some(payload))
}

/// The GTK drawing trial supplies its own drawers and optional bundled page.
#[cfg(feature = "activity-compiler")]
pub fn drawing(
    root: &std::path::Path,
    owner: &Plan,
    providers: &[(String, usize)],
    bundled_page: bool,
) -> Result<Vec<Placement>, String> {
    if bundled_page {
        exact_core_link::reader::bundled_entry(owner)?;
    }
    let (mut entries, push) = placements(root, owner, false)?;
    admit_drawing(
        owner,
        &mut entries,
        providers,
        bundled_page,
        push.as_deref(),
        None,
        false,
    )?;
    Ok(entries)
}

#[cfg(any(feature = "activity-compiler", feature = "drawing-activities"))]
fn admit_drawing(
    owner: &Plan,
    entries: &mut [Placement],
    providers: &[(String, usize)],
    bundled_page: bool,
    push: Option<&str>,
    installed: Option<&delivery::Identity>,
    live_drawing: bool,
) -> Result<(), String> {
    let services = live::check_services(
        owner,
        providers,
        bundled_page,
        true,
        installed,
        live_drawing,
    );
    validate(entries, owner, push, Some(services))?;
    if providers.is_empty()
        || providers
            .iter()
            .any(|(name, _)| !owner.surfaces.iter().any(|s| owner.str(s.name) == name))
        || entries
            .iter()
            .any(|e| !e.signatures.contains_key("startActivity"))
    {
        return Err("match each drawing and activity to the app plan".into());
    }
    if live_drawing {
        if !owner
            .resources
            .iter()
            .any(|r| owner.str(r.source) == "exactDelivery")
            || exact_core_plan::any_command(owner, |name, args| {
                !matches!(
                    (name, args),
                    ("reload" | "deliveryActivate" | "deliveryCheck", 0) | ("setScheme", 1)
                )
            })
        {
            return Err("Read exactDelivery() and use only reload(), setScheme(mode), deliveryCheck() and deliveryActivate() for a live drawing.".into());
        }
    } else if exact_core_plan::any_command(owner, |name, args| {
        !matches!((name, args), ("reload", 0) | ("setScheme", 1))
    }) {
        return Err("the GTK drawing session supports only reload() and setScheme(mode)".into());
    }
    Ok(())
}

/// A linked RGBA painter consumes drawer output. A projector places native children.
#[cfg(feature = "drawing-activities")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    pub drawers: Vec<(String, usize)>,
    pub projector: Option<(String, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<(String, usize)>,
}

#[cfg(feature = "drawing-activities")]
impl Drawing {
    /// Both kinds of native composition are supplied by the same linked crate.
    pub fn needs_projector_crate(&self) -> bool {
        self.projector.is_some() || self.artwork.is_some()
    }

    fn check_artwork(&self, owner: &Plan) -> Result<(), String> {
        let Some((name, _)) = &self.artwork else {
            return Ok(());
        };
        let mut children = std::collections::BTreeMap::new();
        for (index, node) in owner.nodes.iter().enumerate() {
            if node
                .surface
                .is_some_and(|s| owner.str(owner.surfaces[s.0 as usize].name) == name)
            {
                children.insert(index as u32, false);
            }
        }
        let invalid = "Linux artwork needs one direct scroll child.";
        if children.is_empty() {
            return Err(invalid.into());
        }
        for node in owner.nodes.iter() {
            if let Some(seen) = node.parent.and_then(|id| children.get_mut(&id.0)) {
                if *seen || node.node_type != NodeType::ScrollView as u8 {
                    return Err(invalid.into());
                }
                *seen = true;
            }
        }
        if children.values().any(|seen| !seen) {
            return Err(invalid.into());
        }
        Ok(())
    }

    fn admit(
        &self,
        owner: &Plan,
        entries: &mut [Placement],
        push: Option<&str>,
        installed: Option<&delivery::Identity>,
        bundled: bool,
        live_drawing: bool,
    ) -> Result<(), String> {
        if self.drawers.is_empty() {
            return Err("the drawing presenter needs a Canvas 2D source".into());
        }
        self.check_artwork(owner)?;
        let roster = self
            .drawers
            .iter()
            .chain(&self.projector)
            .chain(&self.artwork)
            .cloned()
            .collect::<Vec<_>>();
        admit_drawing(
            owner,
            entries,
            &roster,
            bundled,
            push,
            installed,
            live_drawing,
        )
    }

    #[cfg(feature = "activity-compiler")]
    pub fn product(
        &self,
        root: &std::path::Path,
        owner: &Plan,
        package: &str,
        release: Option<delivery::Release<'_>>,
    ) -> Result<App, String> {
        self.build(root, owner, package, release, None)
    }

    #[cfg(all(feature = "activity-compiler", feature = "page-activities"))]
    pub fn product_with_page(
        &self,
        root: &std::path::Path,
        owner: &Plan,
        package: &str,
        release: Option<delivery::Release<'_>>,
        names: &[&str],
    ) -> Result<App, String> {
        self.build(root, owner, package, release, Some(names))
    }

    #[cfg(feature = "activity-compiler")]
    fn build(
        &self,
        root: &std::path::Path,
        owner: &Plan,
        package: &str,
        release: Option<delivery::Release<'_>>,
        names: Option<&[&str]>,
    ) -> Result<App, String> {
        let installed = delivery::read(root, owner, release)?;
        let manifest = contract::Manifest::read(root)?;
        let mode = manifest
            .json
            .pointer("/host/linux/updates/mode")
            .and_then(|v| v.as_str());
        let signed =
            cfg!(feature = "signed-updates") && matches!(mode, Some("nextLaunch" | "live"));
        let (mut entries, push) = placements(root, owner, signed)?;
        let live =
            cfg!(all(feature = "signed-live", feature = "signed-updates")) && mode == Some("live");
        self.admit(
            owner,
            &mut entries,
            push.as_deref(),
            installed.as_ref(),
            names.is_some(),
            live,
        )?;
        let mut receipt = live::Receipt::new(package, installed);
        #[cfg(feature = "signed-live")]
        {
            receipt.live_drawing = live;
        }
        receipt.drawing = Some(Box::new(self.clone()));
        #[cfg(feature = "page-activities")]
        if let Some(names) = names {
            receipt.page = Some(Box::new(super::page::Files::read(
                owner, root, names, signed,
            )?));
        }
        super::describe_inner(root, owner, false, Some(bundle(entries, Some(receipt))))
    }

    /// The build links the package checksum into its presenter. Unpack recomputes it.
    pub fn decode(
        &self,
        bytes: &[u8],
        checksum: &[u8; 32],
        file: &std::path::Path,
    ) -> Result<Local, String> {
        self.load(bytes, checksum, file, false)
    }

    #[cfg(feature = "page-activities")]
    pub fn decode_page(
        &self,
        bytes: &[u8],
        checksum: &[u8; 32],
        file: &std::path::Path,
    ) -> Result<Local, String> {
        self.load(bytes, checksum, file, true)
    }

    fn load(
        &self,
        bytes: &[u8],
        checksum: &[u8; 32],
        file: &std::path::Path,
        bundled: bool,
    ) -> Result<Local, String> {
        if !bytes.starts_with(checksum) {
            return Err("this Linux drawing presenter belongs to another release".into());
        }
        decode_package(bytes, Package::Drawing(file, self, bundled)).map_err(remedy)
    }
}

#[cfg(feature = "activity-compiler")]
fn placements(
    root: &std::path::Path,
    owner: &Plan,
    signed: bool,
) -> Result<(Vec<Placement>, Option<String>), String> {
    use contract::snapshot::{self, Declaration};
    let items = contract::Manifest::read(root)?.live_activities()?;
    if !(1..=LIMIT).contains(&items.len()) {
        return Err(format!(
            "declare between one and {LIMIT} local activity kinds in app.json for Linux"
        ));
    }
    if root.join("app.ts").exists() || root.join("app.ibc").exists() {
        return Err("Linux local activities cannot run an application worker".into());
    }
    let (manifest, entries) =
        snapshot::compile_entries_for_build(root, &items[0].kind, Some("linux")).map_err(
            |errors| {
                errors
                    .into_iter()
                    .map(|e| e.remedy)
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        )?;
    if manifest.live_activities()? != items {
        return Err("activity declarations changed during compilation. Rebuild the app.".into());
    }
    let mut entries = entries.map_err(|e| contract::format_compile_errors(&e))?;
    let mut topics = match manifest.json.pointer("/host/linux/activityUpdates") {
        None => Default::default(),
        Some(value) if signed => value
            .as_object()
            .filter(|m| m.len() <= TOPICS)
            .ok_or("Set host.linux.activityUpdates to a map of up to four kinds to HTTPS URLs.")?
            .clone(),
        Some(_) => return Err("Linux activity push requires a signed drawing release.".into()),
    };
    let mut push = None;
    let mut placements = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let entry = entries.remove(&item.kind).ok_or("missing activity plan")?;
        let Declaration::Activity(declared) = entry.declaration else {
            return Err("expected an activity entry".into());
        };
        // The compiler checked the selected entry and returned all the plans from that read.
        if index != 0 {
            contract::check_plan_target(&entry.plan, "linux", None, &root.join("app.contract"))
                .map_err(|e| contract::format_compile_errors(&e))?;
        }
        let title = declared.title.unwrap_or_else(|| declared.kind.clone());
        let mut placement = Placement::new(declared.kind, title, entry.plan, owner)?;
        if item.frequent {
            return Err(format!(
                "Activity {} requests frequent push updates, unavailable on Linux.",
                item.kind
            ));
        }
        if item.push {
            if let Some(value) = topics.remove(&item.kind) {
                let url = value.as_str().filter(|s| valid_url(s)).ok_or_else(|| format!(
                    "Give activity {} a public HTTPS URL without credentials, query or fragment.", item.kind
                ))?;
                placement.publisher = Some(url.to_owned());
            } else {
                push.get_or_insert_with(|| item.kind.clone());
            }
        }
        placements.push(placement);
    }
    if !topics.is_empty() {
        return Err("List only declared push kinds in host.linux.activityUpdates.".into());
    }
    placements.sort_by(|a, b| a.kind.cmp(&b.kind));
    Ok((placements, push))
}

pub(super) fn encode(out: &mut Vec<u8>, entries: &[Placement], owner: &Plan) -> Result<(), String> {
    let mut programs = Vec::new();
    let descriptions = entries
        .iter()
        .map(|entry| {
            let bytes = entry.plan.encode();
            let size = bytes.len();
            programs.extend(bytes);
            Description {
                kind: entry.kind.clone(),
                title: entry.title.clone(),
                push: entry.publisher.is_some(),
                publisher: entry.publisher.clone(),
                frequent: false,
                bytes: size,
            }
        })
        .collect::<Vec<_>>();
    match descriptions.as_slice() {
        [one] => serde_json::to_writer(&mut *out, one),
        _ => serde_json::to_writer(&mut *out, &descriptions),
    }
    .map_err(|e| e.to_string())?;
    out.push(b'\n');
    out.extend(programs);
    out.extend(owner.encode());
    Ok(())
}

#[cfg(feature = "activity-queries")]
fn bundle(entries: Vec<Placement>, receipt: Option<live::Receipt>) -> Payload {
    match receipt {
        Some(r) => Payload::ActivityQueries(entries, r),
        None => Payload::Activities(entries),
    }
}

pub(super) fn present(app: &App) -> bool {
    match app.payload {
        Some(Payload::Activities(_)) => true,
        #[cfg(feature = "activity-queries")]
        Some(Payload::ActivityQueries(..)) => true,
        _ => false,
    }
}

pub fn decode(bytes: &[u8]) -> Result<Local, String> {
    decode_package(bytes, Package::Ordinary(None)).map_err(remedy)
}

#[cfg(feature = "activity-queries")]
pub fn decode_queries(bytes: &[u8], file: &std::path::Path) -> Result<Local, String> {
    decode_package(bytes, Package::Ordinary(Some(file))).map_err(remedy)
}

fn remedy(reason: String) -> String {
    format!("Rebuild the Linux activity package. {reason}")
}

#[derive(Clone, Copy)]
enum Package<'a> {
    Ordinary(Option<&'a std::path::Path>),
    #[cfg(feature = "drawing-activities")]
    Drawing(&'a std::path::Path, &'a Drawing, bool),
    #[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
    Update,
}

fn decode_package(bytes: &[u8], package: Package<'_>) -> Result<Local, String> {
    let (app, plan) = unpack(bytes, package)?;
    local(app, plan)
}

#[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
pub(super) fn update(bytes: &[u8]) -> Result<(App, Plan), String> {
    unpack(bytes, Package::Update)
}

fn unpack(bytes: &[u8], package: Package<'_>) -> Result<(App, Plan), String> {
    let (mut header, body) = super::unpack(bytes)?;
    let (presenter, file) = match package {
        #[cfg(feature = "drawing-activities")]
        Package::Drawing(path, ..) => (Provider::DrawingActivities, Some(path)),
        #[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
        Package::Update => (Provider::DrawingActivities, None),
        #[cfg(feature = "activity-queries")]
        Package::Ordinary(Some(path)) => (Provider::ActivityQueries, Some(path)),
        Package::Ordinary(path) => (Provider::Activities, path),
    };
    if header.protocol != presenter.protocol() || header.schema.is_some() {
        return Err("wrong Linux activity presenter".into());
    }
    #[cfg(feature = "activity-queries")]
    let (receipt, body) = match file {
        Some(path) => {
            let (r, body) = live::Receipt::read(body, path, presenter)?;
            (Some(r), body)
        }
        #[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
        None if matches!(package, Package::Update) => {
            let (r, body) = live::Receipt::parse(body, presenter)?;
            if r.native.is_none() {
                return Err("Missing signed drawing profile".into());
            }
            (Some(r), body)
        }
        None => (None, body),
    };
    let split = body
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("missing activity section")?;
    let line = &body[..split];
    let descriptions: Vec<Description> = if line.starts_with(b"[") {
        let entries: Vec<Description> = serde_json::from_slice(line).map_err(|e| e.to_string())?;
        if !(2..=LIMIT).contains(&entries.len())
            || !entries.windows(2).all(|p| p[0].kind < p[1].kind)
        {
            return Err("expected distinct activity kinds in order".into());
        }
        entries
    } else {
        vec![serde_json::from_slice(line).map_err(|e| e.to_string())?]
    };
    let mut kinds = BTreeSet::new();
    let mut programs = Vec::new();
    let mut owner = &body[split + 1..];
    #[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
    let signed = matches!(package, Package::Update);
    #[cfg(not(all(feature = "signed-updates", feature = "drawing-activities")))]
    let signed = false;
    if descriptions.iter().filter(|d| d.push).count() > TOPICS {
        return Err("Too many Linux activity publishers.".into());
    }
    for d in descriptions {
        if d.frequent
            || d.push != d.publisher.is_some()
            || d.publisher
                .as_deref()
                .is_some_and(|url| !signed || !valid_url(url))
        {
            return Err("Invalid Linux activity push configuration.".into());
        }
        if !kinds.insert(d.kind.to_ascii_lowercase()) {
            return Err("duplicate activity kind".into());
        }
        let (entry, rest) = owner
            .split_at_checked(d.bytes)
            .ok_or("truncated activity section")?;
        programs.push((d, entry));
        owner = rest;
    }
    let plan = Plan::decode(owner).map_err(|_| "The app plan is unreadable.")?;
    let mut placements = Vec::with_capacity(programs.len());
    for (d, entry) in programs {
        let activity = Plan::decode_snapshot(entry, &d.kind)
            .map_err(|_| "The snapshot is unreadable or belongs to another activity kind.")?;
        let mut placement = Placement::new(d.kind, d.title, activity, &plan)?;
        placement.publisher = d.publisher;
        placements.push(placement);
    }
    #[cfg(feature = "activity-queries")]
    let installed = receipt.as_ref().and_then(|r| r.installed.clone());
    #[cfg(not(feature = "activity-queries"))]
    let installed = None;
    match package {
        #[cfg(feature = "drawing-activities")]
        Package::Drawing(_, actual, bundled) => {
            #[cfg(feature = "page-activities")]
            if bundled != receipt.as_ref().is_some_and(|r| r.page.is_some()) {
                return Err("expected the matching Linux page presenter".into());
            }
            if header.app.dev || receipt.as_ref().and_then(|r| r.drawing.as_deref()) != Some(actual)
            {
                return Err("drawing providers do not match the installed application".into());
            }
            actual.admit(
                &plan,
                &mut placements,
                None,
                installed.as_ref(),
                bundled,
                false,
            )?;
        }
        #[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
        Package::Update => {
            let r = receipt.as_ref().ok_or("Missing drawing receipt")?;
            #[cfg(feature = "page-activities")]
            let bundled = r.page.is_some();
            #[cfg(not(feature = "page-activities"))]
            let bundled = false;
            r.drawing.as_ref().ok_or("Missing drawing roster")?.admit(
                &plan,
                &mut placements,
                None,
                installed.as_ref(),
                bundled,
                r.live_drawing(),
            )?;
        }
        Package::Ordinary(_) => admit(
            &mut placements,
            &plan,
            file.is_some(),
            installed.as_ref(),
            None,
        )?,
    }
    #[cfg(feature = "activity-queries")]
    let payload = bundle(placements, receipt);
    #[cfg(not(feature = "activity-queries"))]
    let payload = Payload::Activities(placements);
    header.app.payload = Some(payload);
    Ok((super::validate_header::<false, true>(header, &plan)?, plan))
}

pub(super) fn local(mut app: App, plan: Plan) -> Result<Local, String> {
    let installed = delivery::installed(&app).cloned();
    #[cfg(feature = "page-activities")]
    let page = match &mut app.payload {
        Some(Payload::ActivityQueries(_, r)) => {
            r.page.take().map(|files| files.open(&plan)).transpose()?
        }
        _ => None,
    };
    let placements = match app.payload.take() {
        Some(Payload::Activities(entry)) => entry,
        #[cfg(feature = "activity-queries")]
        Some(Payload::ActivityQueries(entry, _)) => entry,
        _ => return Err("missing activity placement".into()),
    };
    Ok(Local {
        images: app.images,
        #[cfg(feature = "page-activities")]
        page,
        installed,
        name: app.name,
        plan,
        placements,
    })
}

pub fn fact(kind: &str, id: &str, state: &str) -> serde_json::Value {
    json!({
        "id": id,
        "kind": kind,
        "state": state,
        "activityState": "active",
        "token": null
    })
}

pub fn facts(items: Vec<serde_json::Value>) -> String {
    json!({"activities": items, "frequentPushesEnabled": false}).to_string()
}

fn fields(plan: &Plan, ty: TypesId) -> Result<Vec<(&str, TypeKind)>, String> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Record {
        return Err("expected a record".into());
    }
    row.fields
        .iter()
        .map(|id| {
            let f = plan.field(id);
            let field = plan.type_(f.ty);
            if !field.fields.is_empty()
                || !matches!(
                    field.kind,
                    TypeKind::String | TypeKind::Number | TypeKind::Bool
                )
            {
                return Err("activity records require scalar fields".into());
            }
            Ok((plan.str(f.name), field.kind))
        })
        .collect()
}

fn viewport(plan: &Plan, row: &exact_plan::ResourcesRow) -> bool {
    plan.str(row.source) == exact_plan_analysis::viewport::SOURCE
        && row.args.len == 0
        && row.each.len == 0
        && exact_core_plan::viewport_data::project(plan, row.ty, &Default::default()).is_some()
}

impl Placement {
    fn new(kind: String, title: String, plan: Plan, owner: &Plan) -> Result<Self, String> {
        if !exact_plan::entry_identifier(&kind)
            || title.trim().is_empty()
            || title
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
            || plan.snapshot_entry != kind
            || plan.app_id != owner.app_id
            || !owner.snapshot_entry.is_empty()
            || !super::viewport_only(&plan)
            || plan.resources.iter().any(|r| !viewport(&plan, r))
            || !plan.mutations.is_empty()
            || !plan.modules.is_empty()
            || !plan.surfaces.is_empty()
            || exact_core_plan::any_command(&plan, |_, _| true)
        {
            return Err("expected a local activity belonging to this app".into());
        }
        let (id, row) = plan
            .slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.owner.is_none() && plan.str(s.name) == "snapshot_state")
            .ok_or("missing activity state")?;
        let state = row.ty;
        let index = plan
            .activity_slots
            .iter()
            .position(|s| plan.str(s.name) == "lockScreen")
            .ok_or("missing desktop placement")?;
        let root = plan.activity_slots[index].root;
        for (index, node) in plan.nodes.iter().enumerate() {
            let mut ancestor = Some(exact_plan::NodesId(index as u32));
            while let Some(id) = ancestor {
                if id == root {
                    if !matches!(
                        NodeType::from_wire(node.node_type),
                        Some(NodeType::Text | NodeType::View)
                    ) || node.handlers.len != 0
                    {
                        return Err(
                            "the desktop placement supports passive text and time only".into()
                        );
                    }
                    break;
                }
                ancestor = plan.node(id).parent;
            }
        }
        fields(&plan, state)?;
        Ok(Self {
            title,
            kind,
            plan,
            slot: SlotsId(id as u32),
            state,
            index,
            publisher: None,
            signatures: BTreeMap::new(),
        })
    }
}

fn admit(
    entries: &mut [Placement],
    p: &Plan,
    queries: bool,
    _installed: Option<&delivery::Identity>,
    push: Option<&str>,
) -> Result<(), String> {
    #[cfg(feature = "activity-queries")]
    let services = queries.then(|| live::services(p, &[], false, true, _installed));
    #[cfg(not(feature = "activity-queries"))]
    let services = queries.then(|| Err("missing Linux query presenter".into()));
    validate(entries, p, push, services)?;
    if !p.modules.is_empty()
        || !p.fetches.is_empty()
        || !p.surfaces.is_empty()
        || exact_core_plan::any_command(p, |_, _| true)
    {
        return Err("Linux local activities cannot be combined with other services".into());
    }
    Ok(())
}

fn validate(
    entries: &mut [Placement],
    p: &Plan,
    push: Option<&str>,
    queries: Option<Result<(), String>>,
) -> Result<(), String> {
    let mut result = Ok(());
    p.each_code(&mut |code| {
        if result.is_ok() {
            result = check_sends(entries, p, p.code(code));
        }
    });
    result?;
    if !entries
        .iter()
        .any(|entry| entry.signatures.contains_key("startActivity"))
    {
        return Err("no local activity start".into());
    }
    let unsupported = push
        .map(|kind| format!("Activity {kind} requires push. Set its public HTTPS URL in host.linux.activityUpdates for a signed drawing release."));
    if let Some(Err(reason)) = queries {
        return Err(match unsupported {
            Some(push) => format!("{push} {reason}"),
            None => reason,
        });
    }
    if let Some(reason) = unsupported {
        return Err(reason);
    }
    // A projection with an empty list would never visit the authored row type.
    let sample = host_facts::HostFacts {
        activities_linked: true,
        activities_json: Some(facts(vec![fact(&entries[0].kind, "1", "{}")])),
        ..Default::default()
    };
    for r in &p.resources {
        let name = p.str(r.source);
        if queries.is_some() && (!exact_plan::host_owned_source(name) || name == "exactDelivery") {
            continue;
        }
        if !viewport(p, r)
            && (!matches!(name, "exactActivities" | "exactTime")
                || host_facts::project(p, r, &sample).is_none())
        {
            return Err(format!("unsupported activity resource {}", p.str(r.source)));
        }
    }
    Ok(())
}

fn check_sends(entries: &mut [Placement], p: &Plan, code: &[u8]) -> Result<(), String> {
    use Opcode::{Filter, Jump, JumpIfFalse, JumpIfNone, Map, Send};
    if !exact_plan::bytecode::instructions(code).any(|op| op.ok().is_none_or(|op| op.op == Send)) {
        return Ok(());
    }
    let ops = exact_plan::bytecode::instructions(code)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid activity instruction")?;
    let targets = ops
        .iter()
        .filter(|op| matches!(op.op, Jump | JumpIfFalse | JumpIfNone | Map | Filter))
        .map(|op| op.args[0] as usize)
        .collect::<BTreeSet<_>>();
    let mut start = 0;
    for (i, op) in ops.iter().enumerate() {
        if targets.contains(&op.pc) {
            start = i;
        }
        if op.op == Send {
            check_send(entries, p, *op, &ops[start..i])?;
            start = i + 1;
        }
    }
    Ok(())
}

fn check_send(
    entries: &mut [Placement],
    p: &Plan,
    op: Instruction,
    prefix: &[Instruction],
) -> Result<(), String> {
    let [target, source, count] = op.args;
    let name = p.str(StrId(source as u32));
    let m = p
        .mutations
        .get(target as usize)
        .ok_or("unknown activity result")?;
    if fields(p, m.ty)? != [("id", TypeKind::String)]
        || m.then.is_some()
        || m.mode == exact_plan::MutationMode::Queue
    {
        return Err("expected an immediate activity id result".into());
    }
    let literal =
        |op: &Instruction| (op.op == Opcode::Str).then(|| p.str(StrId(op.args[0] as u32)));
    let (descriptor, args) = prefix.split_last().ok_or("missing activity arguments")?;
    let descriptor = literal(descriptor).ok_or("missing activity state descriptor")?;
    let types = descriptor
        .split(',')
        .map(|text| {
            let i = text.parse::<u32>().map_err(|_| "invalid activity type")?;
            p.types
                .get(i as usize)
                .map(|_| TypesId(i))
                .ok_or("missing activity type")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let string = |ty: TypesId| p.type_(ty).kind == TypeKind::String;
    if types.len() + 1 != count as usize || types.len() < 2 || !string(types[0]) {
        return Err("invalid activity descriptor".into());
    }
    let kind = match (name, types.len()) {
        ("startActivity", 2) => Some(
            start_kind(p, args, types[1])
                .and_then(literal)
                .ok_or("startActivity needs a literal kind and a named or inline state record")?,
        ),
        ("updateActivity", 2) => None,
        ("endActivity", 3)
            if string(types[2]) && args.last().and_then(literal) == Some("immediate") =>
        {
            None
        }
        _ => return Err(format!("unsupported local activity send {name}")),
    };
    let state = fields(p, types[1])?;
    let mut matched = false;
    for entry in entries {
        if kind.is_none_or(|k| k == entry.kind) && fields(&entry.plan, entry.state)? == state {
            entry
                .signatures
                .entry(name.to_owned())
                .or_default()
                .insert(descriptor.to_owned());
            matched = true;
        }
    }
    if !matched {
        return Err("activity kind or state does not match a declared placement".into());
    }
    Ok(())
}

// Walk back over one straight-line state expression. A string field inside the
// constructor must never be mistaken for the literal kind below its arguments.
fn start_kind<'a>(p: &Plan, args: &'a [Instruction], ty: TypesId) -> Option<&'a Instruction> {
    use Opcode::{
        Add, Bool, Concat, Div, Field, LoadDerive, LoadLocal, LoadParam, LoadResource, LoadSlot,
        Mul, Neg, Number, Record, Rem, Str, Sub,
    };
    let mut ops = args.iter().rev();
    let state = ops.next()?;
    match state.op {
        LoadDerive | LoadSlot | LoadLocal => return ops.next(),
        Record if state.args[0] == u64::from(ty.0) => {}
        _ => return None,
    }
    let mut needed = p.type_(ty).fields.len as usize;
    while needed > 0 {
        match ops.next()?.op {
            Str | Number | Bool | LoadSlot | LoadDerive | LoadLocal | LoadResource | LoadParam => {
                needed -= 1
            }
            Field | Neg => {}
            Add | Sub | Mul | Div | Rem | Concat => needed += 1,
            _ => return None,
        }
    }
    ops.next()
}

impl Placement {
    #[cfg(all(feature = "drawing-activities", feature = "signed-updates"))]
    pub fn replacement(&self, state: &serde_json::Value) -> Option<Value> {
        let object = state.as_object()?;
        let shape = fields(&self.plan, self.state).ok()?;
        if shape.len() != object.len() {
            return None;
        }
        let mut items = Vec::with_capacity(shape.len());
        for (name, ty) in shape {
            let value = object.get(name)?;
            items.push(match ty {
                TypeKind::String => Value::str(value.as_str().filter(|s| !s.contains('\0'))?),
                TypeKind::Bool => Value::Bool(value.as_bool()?),
                TypeKind::Number => Value::Number(value.as_f64()?),
                _ => return None,
            });
        }
        Some(Value::record(items))
    }

    pub fn encode(&self, value: &Value) -> Result<String, String> {
        if !value.conforms(&self.plan, self.state) {
            return Err("wrong activity shape".into());
        }
        let Value::Record(items) = value else {
            return Err("missing activity record".into());
        };
        let mut object = serde_json::Map::new();
        for ((key, _), item) in fields(&self.plan, self.state)?
            .into_iter()
            .zip(items.iter())
        {
            let scalar = match item {
                Value::Number(n) if n.is_finite() => json!(n),
                Value::Bool(b) => json!(b),
                _ => json!(item.as_str().ok_or("invalid activity field")?),
            };
            object.insert(key.to_owned(), scalar);
        }
        let state = serde_json::Value::Object(object);
        // The generation and shape digests each occupy 64 unescaped hex digits.
        let digest = "0".repeat(64);
        exact_plan_analysis::activity::payload_bytes(&self.kind, &digest, &digest, &state)?;
        Ok(state.to_string())
    }
}
