use crate::Result;
use exact_apple_stamp::classify::{container_nodes, has_heading};
use exact_engine_origin::{notebook_write_stamps, ClockEntries, CollectionLinks};
use exact_plan::collection::{Admission, CollectionPlan};
use exact_schema::{NodeType, PropId};
include!("../../link_table.rs");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RequestFlag(pub(crate) bool);
impl RequestFlag {
    pub(crate) fn classifies_accounts(self) -> bool {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListFlag(pub(crate) bool);
impl ListFlag {
    pub(crate) fn has_seek(self) -> bool {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RequiredLinks {
    pub(crate) requests: Option<RequestFlag>,
    pub(crate) transport: Option<()>,
    pub(crate) router: Option<()>,
    pub(crate) settings: Option<()>,
    pub(crate) lists: Option<ListFlag>,
    pub(crate) canvas: Option<()>,
    pub(crate) format: Option<()>,
    pub(crate) geometry: Option<()>,
    pub(crate) surface_answer: Option<()>,
    pub(crate) keyframes: Option<()>,
    pub(crate) components: Option<()>,
}

pub(crate) fn app_sources(bytes: &[u8]) -> Result<Vec<String>> {
    let plan = exact_plan::Plan::decode(bytes).map_err(|e| e.to_string())?;
    Ok(exact_core_plan::app_sources(&plan))
}

pub fn required_inputs(plan: &exact_plan::Plan) -> bool {
    !plan.timers.is_empty()
        || plan.nodes.iter().any(|node| {
            matches!(
                exact_schema::NodeType::from_wire(node.node_type),
                Some(exact_schema::NodeType::List | exact_schema::NodeType::ScrollView)
            )
        })
}

pub(crate) fn required_links(bytes: &[u8]) -> Result<RequiredLinks> {
    let plan = exact_plan::Plan::decode(bytes).map_err(|e| e.to_string())?;
    Ok(required_plan_links(&plan))
}

pub(crate) fn required_plan_links(plan: &exact_plan::Plan) -> RequiredLinks {
    scan_required_links(
        plan,
        false,
        || plan.needs_account_classification(),
        |f| plan.each_code(f),
    )
}

pub(crate) fn required_collection_links(opened: &CollectionPlan) -> RequiredLinks {
    let plan = opened.plan();
    scan_required_links(
        plan,
        true,
        || opened.needs_account_classification(),
        |f| {
            plan.each_code(f);
            for site in &opened.declaration().sites {
                f(site.argument);
            }
        },
    )
}

fn scan_required_links(
    plan: &exact_plan::Plan,
    origin: bool,
    needs_account: impl FnOnce() -> bool,
    each_unit: impl FnOnce(&mut dyn FnMut(exact_plan::Code)),
) -> RequiredLinks {
    use exact_plan::{bytes::Reader, BindingKind, Opcode, Operand, Stdlib, StrId};

    let node = |kind: NodeType| plan.nodes.iter().any(|n| n.node_type == kind as u8);
    let mut format = plan.format.is_some();
    let mut geometry = false;
    let mut seek = false;
    let mut transport = !plan.sequences.is_empty();
    let mut surface_answer = false;
    for row in &plan.resources {
        let name = plan.str(row.source);
        transport |= name == "exactTransport";
        surface_answer |= name == "exactSurface";
    }
    each_unit(&mut |code| {
        let (bytes, _) = plan.read_code(plan.code(code));
        let mut reader = Reader::new(bytes);
        while !reader.is_empty() {
            let Some(op) = reader.u8().ok().and_then(Opcode::from_wire) else {
                break;
            };
            let mut args = [0u64; 3];
            let mut ok = true;
            for (arg, operand) in args.iter_mut().zip(op.operands()) {
                let parsed = match operand {
                    Operand::U8 | Operand::Enum(_) => reader.u8().map(u64::from),
                    Operand::U16 => reader.u16().map(u64::from),
                    Operand::U32 | Operand::Idx(_) | Operand::Str => reader.u32().map(u64::from),
                    Operand::F64 => reader.f64().map(f64::to_bits),
                };
                match parsed {
                    Ok(value) => *arg = value,
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                break;
            }
            match op {
                Opcode::Command => {
                    let name = plan.str(StrId(args[0] as u32));
                    if name == "scrollIntoView" && args[1] == 7 {
                        seek = true;
                    }
                }
                Opcode::Call => {
                    if let Some(f) = Stdlib::from_wire(args[0] as u8) {
                        match f {
                            Stdlib::FormatTime if plan.format.is_none() => {}
                            Stdlib::FormatTime
                            | Stdlib::FormatDate
                            | Stdlib::FormatNumber
                            | Stdlib::ToFixed
                            | Stdlib::FormatDecimal
                            | Stdlib::FormatDay => format = true,
                            Stdlib::Frame
                            | Stdlib::Measure
                            | Stdlib::RangeFrame
                            | Stdlib::ElementFromPoint
                            | Stdlib::ElementsFromPoint
                            | Stdlib::QuerySelectorAll => geometry = true,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    });
    let lists = node(NodeType::List);
    if lists && !seek {
        let (mut group, mut handle) = (false, false);
        for binding in plan.bindings.iter() {
            if binding.kind == BindingKind::Prop {
                group |= binding.id == PropId::ReorderGroup as u16;
                handle |= binding.id == PropId::ReorderFor as u16;
            }
        }
        seek = group && handle;
    }
    let requests = if origin {
        let answered = |name| plan.str(name) == "exactTime";
        !plan.fetches.is_empty()
            || !plan.mutations.is_empty()
            || plan.sources.iter().any(|source| !answered(source.name))
            || plan
                .resources
                .iter()
                .any(|resource| !answered(resource.source))
    } else {
        !plan.sources.is_empty()
            || !plan.fetches.is_empty()
            || !plan.mutations.is_empty()
            || !plan.resources.is_empty()
    };
    let components = !plan.component_defs.is_empty()
        || !plan.route_params.is_empty()
        || !plan.redirects.is_empty()
        || !plan.route_guards.is_empty()
        || !plan.route_splits.is_empty()
        || !plan.route_windows.is_empty();
    RequiredLinks {
        requests: requests.then(|| RequestFlag(needs_account())),
        transport: transport.then_some(()),
        router: plan.router.is_some().then_some(()),
        settings: (!origin && plan.root_settings_required()).then_some(()),
        lists: lists.then_some(ListFlag(seek && lists)),
        canvas: node(NodeType::Canvas).then_some(()),
        format: format.then_some(()),
        geometry: geometry.then_some(()),
        surface_answer: surface_answer.then_some(()),
        keyframes: (!plan.keyframes.is_empty()).then_some(()),
        components: components.then_some(()),
    }
}
macro_rules! presenter {
    (core) => {
        true
    };
    (request) => {
        false
    };
}
macro_rules! names {
    ($($name:ident => $field:ident [$catalogue:ident $($selection:tt)*]),*) => {
        const NAMES: &[&str] = &[$(stringify!($name)),*];
        const PRESENTERS: &[bool] = &[$(presenter!($catalogue)),*];
    };
}
apple_links!(names);

mod canvas;
#[cfg(test)]
pub(crate) use canvas::canvas;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use canvas::drawing_worker;
pub(crate) use canvas::{app_canvas, app_drawers_requested, resident_canvas, CanvasSelection};

pub fn literal_string(plan: &exact_plan::Plan, expr: exact_plan::Code) -> Option<&str> {
    use exact_plan::{Opcode, StrId};
    let [op, index @ .., ret] = plan.read_code(plan.code(expr)).0 else {
        return None;
    };
    if *op != Opcode::Str as u8 || *ret != Opcode::Return as u8 {
        return None;
    }
    Some(plan.str(StrId(u32::from_le_bytes(index.try_into().ok()?))))
}

pub fn swift(bytes: &[u8]) -> Result<(String, String)> {
    swift_registry(bytes).map(|(registry, _)| registry)
}

pub(crate) fn swift_registry(bytes: &[u8]) -> Result<((String, String), bool)> {
    let plan = exact_plan::Plan::decode(bytes).map_err(|e| e.to_string())?;
    let required = required_plan_links(&plan);
    registry(&plan, &required, Registry::Ordinary)
}

pub(crate) fn swift_origin_registry(envelope: &[u8]) -> Result<((String, String), bool)> {
    let opened =
        CollectionPlan::decode_with_account(envelope, Admission::Open, CollectionPlan::decode)
            .map_err(|e| e.to_string())?;
    let required = required_collection_links(&opened);
    let collection = OriginCollection::for_plan(&opened);
    let clock = ClockEntries::for_plan(&opened).bits();
    let account = opened.account_partition().is_some();
    let plan = opened.plan();
    let ((mut header, mut swift), router) = registry(
        plan,
        &required,
        Registry::Origin {
            collection,
            clock,
            account,
        },
    )?;
    let open = origin_open(&opened);
    if open != "exact_origin_view_open" {
        header += &format!("bool {open}(void *, const uint8_t *, size_t);\n");
    }
    swift += &format!("let exact_session_open = {open}\n");
    Ok(((header, swift), router))
}

pub(crate) fn origin_open(opened: &CollectionPlan) -> &'static str {
    opener(ClockEntries::for_plan(opened))
}

/// The opener that boots with the clock reads `entries` names.
pub(crate) fn opener(entries: ClockEntries) -> &'static str {
    match (entries.wall, entries.elapsed) {
        (true, true) => "exact_origin_view_open_clocked",
        (true, false) => "exact_origin_view_open_wall",
        (false, true) => "exact_origin_view_open_monotonic",
        (false, false) => "exact_origin_view_open",
    }
}

/// The collection entries an origin product's archive compiles, decided from the plan by
/// the rule every host's selection follows ([`CollectionLinks::for_plan`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OriginCollection {
    /// Ascending primary key: the flat reader and entries.
    Flat,
    /// A declared order: the projected fold, window checks and store entries.
    Projected,
    /// The projected entries and Notebook's selected write entry.
    Notebook,
}

impl OriginCollection {
    /// The selection for an admitted envelope, checked against its declaration.
    pub(crate) fn for_envelope(envelope: &[u8]) -> Result<Self> {
        let opened =
            CollectionPlan::decode_with_account(envelope, Admission::Open, CollectionPlan::decode)
                .map_err(|e| e.to_string())?;
        Self::for_plan(&opened).check(opened)
    }

    fn for_plan(opened: &CollectionPlan) -> Self {
        if notebook_write_stamps(opened) {
            Self::Notebook
        } else if opened.declaration().projected_order().is_some() {
            Self::Projected
        } else {
            Self::Flat
        }
    }

    /// The generated registry calls the constructor exported only by its archive.
    pub(crate) fn constructor(self) -> &'static str {
        match self {
            Self::Flat => "exact_origin_links_create_flat",
            Self::Projected => "exact_origin_links_create_projected",
            Self::Notebook => "exact_origin_links_create_notebook",
        }
    }

    /// Refuse, by the collection's name, a plan whose declaration these entries do not carry.
    pub(crate) fn check(self, opened: CollectionPlan) -> Result<Self> {
        let links = match self {
            Self::Flat => CollectionLinks::FLAT,
            Self::Projected => CollectionLinks::FLAT.with_projected_order(),
            Self::Notebook => CollectionLinks::NOTEBOOK,
        };
        links.select(opened).map_err(|reason| {
            format!("{reason}; an Apple origin product carries the flat or the projected entries")
        })?;
        Ok(self)
    }

    /// The origin archive's Cargo features for this selection.
    pub(crate) fn features(self) -> &'static [&'static str] {
        match self {
            Self::Flat => &[],
            Self::Projected => &["--features", "projected-order"],
            Self::Notebook => &["--features", "notebook-write-stamps"],
        }
    }
}

#[derive(Clone, Copy)]
enum Registry {
    Ordinary,
    /// An origin's collection entries, the clock entries its product binds, and account scope.
    Origin {
        collection: OriginCollection,
        clock: u8,
        account: bool,
    },
}

fn registry(
    plan: &exact_plan::Plan,
    required: &RequiredLinks,
    registry: Registry,
) -> Result<((String, String), bool)> {
    use exact_schema::StyleId::{
        BorderWidthBottom, BorderWidthLeft, BorderWidthRight, BorderWidthTop,
    };
    let edges = [
        BorderWidthTop,
        BorderWidthRight,
        BorderWidthBottom,
        BorderWidthLeft,
    ];
    let borders = matches!(registry, Registry::Ordinary)
        && plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && edges.iter().any(|edge| *edge as u16 == b.id)
        });
    let selected = required_rows(required);
    Ok((
        emit_registry(&selected, accessibility(plan), registry, borders)?,
        required.router.is_some(),
    ))
}
fn required_rows(required: &RequiredLinks) -> Vec<&'static str> {
    macro_rules! select {
        ($($name:ident => $field:ident [$($selection:tt)*]),*) => {
            [$(apple_links!(@required required, $field [$($selection)*]).then_some(stringify!($name))),*]
        };
    }
    apple_links!(select).into_iter().flatten().collect()
}
#[cfg(test)]
fn emit(selected: &[&str], accessible: bool) -> Result<(String, String)> {
    emit_registry(selected, accessible, Registry::Ordinary, false)
}
pub(crate) fn link_border_grid(header: &mut String, swift: &mut String) {
    header.push_str("void exact_links_border_grid(void *, float);\n");
    swift.push_str(
        "    exact_links_border_grid(links, Float(UITraitCollection.current.displayScale))\n",
    );
}
fn emit_registry(
    selected: &[&str],
    accessible: bool,
    registry: Registry,
    borders: bool,
) -> Result<(String, String)> {
    let (mut header, mut swift) = match registry {
        Registry::Ordinary => (
            "void *exact_links_create(void);\nvoid *exact_links_create_deferred(void);\n".to_owned(),
            "import UIKit\nfunc appLinks(_ openAtCreation: Bool = true) -> UnsafeMutableRawPointer {\n    let links = (openAtCreation ? exact_links_create() : exact_links_create_deferred())!\n".to_owned(),
        ),
        Registry::Origin {
            collection, clock, ..
        } => {
            let create = collection.constructor();
            (
                format!("void *{create}(uint8_t);\n"),
                format!("import UIKit\n@_cdecl(\"exact_apple_origin_product_links\")\nfunc appOriginLinks() -> UnsafeMutableRawPointer {{\n    let links = {create}({clock})!\n"),
            )
        }
    };
    if borders {
        link_border_grid(&mut header, &mut swift);
    }
    if let Registry::Origin {
        collection,
        account,
        ..
    } = registry
    {
        let projected = collection == OriginCollection::Projected;
        for (used, name) in [
            (projected, "projected"),
            (account && collection == OriginCollection::Flat, "account"),
            (
                account && collection != OriginCollection::Flat,
                "account_projected",
            ),
        ] {
            if used {
                header += &format!("void exact_origin_links_{name}(void *);\n");
                swift += &format!("    exact_origin_links_{name}(links)\n");
            }
        }
    }
    let mut receipts = false;
    // Every core row selects receipts; a list row installs row pairs, so it is selected last.
    let list_row = |name: &&&str| matches!(**name, "lists" | "list_seek");
    let (lists, others): (Vec<&&str>, Vec<&&str>) = selected.iter().partition(list_row);
    for name in others.into_iter().chain(lists) {
        let Some(index) = NAMES.iter().position(|known| known == name) else {
            return Err(format!("unknown link {name}; extend apple/link_table.rs").into());
        };
        receipts |= PRESENTERS[index];
        let prefix = match (registry, *name) {
            (Registry::Origin { .. }, "lists" | "list_seek" | "requests" | "requests_account") => {
                "exact_origin_links"
            }
            _ => "exact_links",
        };
        header += &format!("void {prefix}_{name}(void *);\n");
        swift += &format!("    {prefix}_{name}(links)\n");
    }
    if accessible {
        // Protocol links preserve the publisher; presenter links choose receipts or row pairs.
        let publisher = if selected.contains(&"lists") {
            "row_pairs"
        } else if receipts {
            "receipts"
        } else {
            "walk"
        };
        header += &format!("void exact_links_accessibility_{publisher}(void *);\n");
        swift += &format!("    exact_links_accessibility_{publisher}(links)\n");
    }
    swift += "    return links\n}\n";
    if !selected.contains(&"router") {
        swift += "extension SessionView { func presentEntries() throws {} }\n";
    }
    Ok((header, swift))
}
#[cfg(test)]
#[path = "selection_account_tests.rs"]
mod account_tests;

#[test]
fn separator_keys_follow_the_authored_handler_without_selecting_fields() {
    let plan = |body| {
        contract::compile(&format!(
            "component App\n  state last = \"\"\n  action move(k: string)\n    last = k\n  view\n    column\n      {body}\n"
        )).unwrap()
    };
    let passive = plan(r#"view role="separator" aria-label="Resize""#);
    assert!(accessibility(&passive));
    assert!(!separator_keys(&passive));
    let active = plan(r#"view role="separator" tabindex=0 keydown=move"#);
    assert!(separator_keys(&active));
    assert!(!field_handles(&active, exact_plan::EventKind::Key));
    assert!(separator_keys(&plan("view role=last keydown=move")));
    assert!(!separator_keys(&plan(
        "view role=\"separator\"\n      input aria-label=\"Edit\" keydown=move"
    )));
    assert!(!separator_keys(&plan("view role=\"region\" keydown=move")));
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;

/// Multiple tab roots and authored hints select the native scene catalogue.
pub fn native_hints(plan: &exact_plan::Plan) -> bool {
    plan.routes
        .iter()
        .filter(|route| route.tab)
        .nth(1)
        .is_some()
        || field_insets(plan)
        || exact_core_plan::uses_text_selection(plan)
        || exact_core_link::plan_uses_gradient(plan)
        // The accent bits are a native field of the Paint row.
        || exact_core_link::plan_paints_accent(plan)
        || fields::content_insets(plan, exact_schema::NodeType::Text)
        || exact_core_link::plan_uses_foreground_blur(plan)
        || plan
            .bindings
            .iter()
            .any(|b| exact_core_plan::presentation::rotates(&b))
        || press_haptics(plan)
        || exact_apple_stamp::classify::system_bars(plan)
        || authored_native_hints(plan)
        // The placement table is native (LLP 1172.002.001).
        || exact_core_plan::lists::places(plan)
}

fn authored_native_hints(plan: &exact_plan::Plan) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json")).unwrap();
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).unwrap();
    plan.bindings.iter().any(|b| match b.kind {
        exact_plan::BindingKind::Prop => kernel["props"].as_array().unwrap().iter().any(|p| {
            p["id"] == b.id
                && scene["native_props"]
                    .as_array()
                    .unwrap()
                    .contains(&p["name"])
        }),
        exact_plan::BindingKind::Style => kernel["styles"].as_array().unwrap().iter().any(|p| {
            p["bit"] == b.id
                && scene["native_style_groups"][p["field"].as_str().unwrap()] == "fields"
        }),
    })
}
/// Authored appearance is a separate Swift source, absent from a plan that uses none.
pub fn appearance(plan: &exact_plan::Plan) -> bool {
    view_region_styles(plan)
        || native_property(plan, &exact_schema::safe_area::MARGIN_PROPERTIES)
        || selects_style(plan, |style, field| {
            style["layout"] != true
                || field.starts_with("border_")
                || ["overflow_x", "overflow_y"].contains(&field)
        })
}

// These styles need a view even if the box has no other presentation.
pub(crate) fn view_region_styles(plan: &exact_plan::Plan) -> bool {
    style_reads(plan, |_, _, text| {
        (text.contains("--exact-layout-margins-") || text.contains("--exact-readable-content-"))
            && exact_kernel_style::style::env::reads_local_region(text)
    })
}

pub(crate) fn emits_paint(plan: &exact_plan::Plan) -> bool {
    selects_style(plan, |_, field| {
        matches!(field, "background_color" | "background_image") || field.starts_with("border_")
    })
}

fn selects_style(
    plan: &exact_plan::Plan,
    selects: impl Fn(&serde_json::Value, &str) -> bool,
) -> bool {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && !exact_core_plan::visibility::declaration(&b)
            && schema["styles"].as_array().unwrap().iter().any(|s| {
                let field = s["field"].as_str().unwrap();
                s["bit"].as_u64() == Some(u64::from(b.id)) && selects(s, field)
            })
    })
}

/// A text container needs the styled measurer even when its runs use the default font.
pub fn inline_paragraphs(plan: &exact_plan::Plan) -> bool {
    container_nodes(plan).any(|parent| plan.node(parent).node_type == NodeType::Text as u8)
}

/// A leaf's authored state is already applied by the accessibility presenter.
pub(crate) fn accessibility_hidden(plan: &exact_plan::Plan) -> bool {
    container_nodes(plan).any(|parent| {
        plan.node(parent)
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .any(|binding| {
                binding.kind == exact_plan::BindingKind::Prop
                    && binding.id == exact_schema::PropId::AccessibilityElementsHidden as u16
            })
    })
}

/// A dynamic role can produce a heading; the property id comes from the kernel table.
pub fn heading(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::AccessibilityRole])
}

pub fn control_kind(
    plan: &exact_plan::Plan,
    n: &exact_plan::NodesRow,
) -> Option<exact_schema::ControlKind> {
    let (mut ty, mut role, mut has_val) = (None, None, false);
    for b in n
        .bindings
        .iter()
        .map(|i| plan.binding(i))
        .filter(|b| b.kind == exact_plan::BindingKind::Prop)
    {
        match PropId::from_wire(b.id) {
            Some(PropId::Type) => ty = literal_string(plan, b.expr),
            Some(PropId::AccessibilityRole) => role = literal_string(plan, b.expr),
            Some(PropId::Value | PropId::Start) => has_val = true,
            _ => {}
        }
    }
    exact_schema::ControlKind::from_parts(NodeType::Control, ty, role, has_val)
}

fn native_kind(
    plan: &exact_plan::Plan,
    node: &exact_plan::NodesRow,
) -> Option<exact_scene_images::Kind> {
    let ty = NodeType::from_wire(node.node_type)?;
    let control = if ty == NodeType::Control {
        control_kind(plan, node)
    } else {
        None
    };
    exact_scene_images::kind_of_schema(ty, control)
}

/// Whether this UIKit product links `Select.swift`.
pub(crate) fn select_control(plan: &exact_plan::Plan, canvas: bool, all_controls: bool) -> bool {
    !canvas && (all_controls || exact_core_link::plan_uses_select(plan))
}

pub(crate) fn slider(plan: &exact_plan::Plan, canvas: bool, all_controls: bool) -> bool {
    !canvas && (all_controls || native(plan, "Range"))
}

/// Whether this UIKit product links `Switch.swift`.
pub(crate) fn switch_control(plan: &exact_plan::Plan, canvas: bool, all_controls: bool) -> bool {
    !canvas && (all_controls || native(plan, "Switch"))
}

/// Select the system document picker only for file controls or a reloadable host.
pub(crate) fn file_picker(plan: &exact_plan::Plan, canvas: bool, all_controls: bool) -> bool {
    !canvas && (all_controls || native(plan, "File"))
}

/// Whether this Apple product links the date and time picker.
pub fn date_picker(plan: &exact_plan::Plan, canvas: bool, all_controls: bool) -> bool {
    !canvas && (all_controls || native(plan, "Date") || native(plan, "Time"))
}

/// Select Swift sources with the complete catalogue. The base catalogue omits Image.
pub fn native(plan: &exact_plan::Plan, kind: &str) -> bool {
    let Some(want) = exact_scene_images::Kind::named(kind).filter(|k| k.name() == kind) else {
        return false;
    };
    plan.nodes
        .iter()
        .any(|node| native_kind(plan, &node) == Some(want))
}

mod fields;
pub(crate) use fields::{
    field_completion, field_handles, field_insets, field_policy, field_submit, secure_field_text,
};
pub use fields::{growing_textarea, textarea};

fn scene_table() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../scene/tables/scene.json")).expect("scene schema")
}

#[derive(Debug)]
pub(crate) struct KindRefusal {
    pub key: String,
    pub description: String,
    pub guidance: String,
    pub nodes: Vec<exact_plan::NodesId>,
}

pub(crate) fn kind_refusals(plan: &exact_plan::Plan, draws: bool) -> Vec<KindRefusal> {
    let scene = scene_table();
    let mut sites = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (index, node) in plan.nodes.iter().enumerate() {
        if let Some(kind) =
            native_kind(plan, &node).filter(|kind| !kind.presented(exact_scene_images::Host::Uikit))
        {
            sites
                .entry(kind.name())
                .or_default()
                .push(exact_plan::NodesId(index as u32));
        }
    }
    scene["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| {
            let refusal = row.get("uikit_refusal")?;
            if draws && row["uikit_drawer"] == true {
                return None;
            }
            Some(KindRefusal {
                nodes: sites.remove(row["name"].as_str().unwrap())?,
                key: refusal["key"].as_str().unwrap().into(),
                description: refusal["description"].as_str().unwrap().into(),
                guidance: refusal["guidance"].as_str().unwrap().into(),
            })
        })
        .collect()
}

fn has_reorder_handle(plan: &exact_plan::Plan, node: &exact_plan::NodesRow) -> bool {
    node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && exact_schema::PropId::from_wire(b.id) == Some(exact_schema::PropId::ReorderFor)
    })
}
pub(crate) fn uses_box_transforms(plan: &exact_plan::Plan) -> bool {
    if exact_core_link::plan_uses_translate(plan) || exact_core_plan::presentation::hears_pan(plan)
    {
        return true;
    }
    let vectors = vector_sites(plan);
    plan.nodes.iter().enumerate().any(|(site, node)| {
        exact_core_plan::presentation::uses_box_transform(
            plan,
            &node,
            vectors.contains(&(site as u32)),
        )
    })
}

fn gesture_carried_style(id: u32) -> bool {
    id == exact_schema::StyleId::Translate as u32
        || id == exact_schema::StyleId::TranslatePercent as u32
        || id == exact_schema::StyleId::TranslateZ as u32
        || id == exact_schema::StyleId::Scale as u32
        || id == exact_schema::StyleId::Opacity as u32
        || id == exact_schema::StyleId::TouchAction as u32
}
/// Translation styles select the styled measurement and presentation link.
pub fn text_styles(plan: &exact_plan::Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && exact_scene_images::uikit_style(b.id.into())
                    .is_some_and(|r| r.3 && !(r.2 && !b.written && has_heading(plan, &n)))
        })
    })
}
pub use exact_core_plan::{format_tier2_promotion_diagnostic, tier2_carried_style, Tier2Promotion};

/// Build-time per-feature predicate (`P18`, `LLP 1186.003` D1, `LLP 1236.000` D3) naming
/// every authored plan node and property (outside SVG vector sites) that promotes an Apple
/// build from Tier 1 (`0 B` `exact-text`) to Tier 2 (`exact-text` + `CoreTextShaper` +
/// `GlyphTextView`).
pub fn tier2_text_promotions(plan: &exact_plan::Plan) -> Vec<Tier2Promotion> {
    exact_core_plan::tier2_text_promotions(plan, &vector_sites(plan))
}

/// Whether the authored plan promotes to Tier-2 inline text outside SVG vector sites
/// (`LLP 1186.003` D1, `LLP 1236.000` D3).
pub fn needs_tier2_text(plan: &exact_plan::Plan) -> bool {
    !tier2_text_promotions(plan).is_empty()
}

/// Every unsupported authored style is refused before a platform revision is applied.
pub fn style_refusals(plan: &exact_plan::Plan) -> Vec<(u32, &'static str)> {
    style_refusals_for_tier(plan, false)
}

/// Unsupported authored style refusals for Tier 1 (`tier2 = false`) or Tier 2 (`tier2 = true`).
pub fn style_refusals_for_tier(plan: &exact_plan::Plan, tier2: bool) -> Vec<(u32, &'static str)> {
    style_refusals_for_product(plan, tier2, false)
}

pub(crate) fn style_refusals_for_product(
    plan: &exact_plan::Plan,
    tier2: bool,
    canvas: bool,
) -> Vec<(u32, &'static str)> {
    use exact_schema::StyleId;
    let vectors = exact_apple_stamp::classify::authored_vector_sites(plan);
    // An unrelated promotion can coexist with a native row. A promotion
    // inherited by the row or introduced within its content cannot.
    let mut promoted = std::collections::BTreeSet::new();
    let mut parents = std::collections::BTreeSet::new();
    if tier2 && requires_label_breaks(plan) {
        promoted.extend(
            exact_core_plan::tier2_text_promotions(plan, &vectors)
                .into_iter()
                .map(|p| p.node),
        );
        // A different paragraph may already have linked the glyph renderer.
        // An unresolved wrap or alignment can select it later in this row.
        for (i, node) in plan.nodes.iter().enumerate() {
            if !vectors.contains(&(i as u32))
                && node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
                    b.kind == exact_plan::BindingKind::Style
                        && matches!(
                            StyleId::from_bit(b.id.into()),
                            Some(StyleId::OverflowWrap | StyleId::TextAlign)
                        )
                        && exact_core_plan::direct(plan.code(b.expr), exact_plan::Opcode::Str)
                            .is_none()
                })
            {
                promoted.insert(i as u32);
            }
        }
        for &site in &promoted {
            parents
                .extend(ancestor_nodes(plan, Some(exact_plan::NodesId(site)), None).map(|id| id.0));
        }
    }
    let menus = std::cell::OnceCell::new();
    exact_apple_stamp::classify::uikit_style_nodes(plan, vectors)
        .flat_map(|(i, n, styles)| {
            let gesture = exact_apple_stamp::gesture::has_gesture(plan, &n);
            let mut style =
                exact_apple_stamp::classify::uikit_node_style(plan, exact_plan::NodesId(i as u32));
            let reorder_handle = has_reorder_handle(plan, &n);
            let (parents, promoted) = (&parents, &promoted);
            let menus = &menus;
            let competing_pan = n
                .handlers
                .iter()
                .any(|h| plan.handler(h).event == exact_plan::EventKind::Pan)
                && (canvas
                    || exact_core_plan::presentation::may_have_gesture(plan, &n)
                    || reorder_handle
                    || n.bindings.iter().any(|id| {
                        let b = plan.binding(id);
                        b.kind == exact_plan::BindingKind::Prop
                            && matches!(
                                exact_schema::PropId::from_wire(b.id),
                                Some(
                                    exact_schema::PropId::HeightDragFor
                                        | exact_schema::PropId::TransformDragFor
                                )
                            )
                    }));
            let is_input = n.node_type == NodeType::TextInput as u8;
            styles
                .filter_map(move |b| {
                    let id = b.id as u32;
                    let conflicts = (id == StyleId::Hyphens as u32
                        || id == StyleId::TextBoxTrim as u32)
                        && !promoted.is_empty()
                        && (parents.contains(&(i as u32))
                            || ancestor_nodes(plan, n.parent, n.arm)
                                .any(|id| promoted.contains(&id.0)));
                    let (name, carried) = style(&b, conflicts);
                    if canvas
                        && (id == StyleId::BackgroundImage as u32
                            || id == StyleId::Rotate as u32
                            || id == StyleId::LayoutTransition as u32
                            || (!gesture && id == StyleId::Scale as u32)
                            || exact_core_plan::selection_binding(plan, &b))
                    {
                        return Some((i as u32, name));
                    }
                    let carried = carried
                        // UIKit positions only admitted menu popovers itself.
                        || (id == StyleId::PositionArea as u32
                            && n.node_type == NodeType::View as u8
                            && menus.get_or_init(|| crate::admit::bar_menu_nodes(plan)).contains(&exact_plan::NodesId(i as u32)))
                        || (tier2 && tier2_carried_style(id))
                        || (gesture && gesture_carried_style(id))
                        || (reorder_handle && id == StyleId::TouchAction as u32)
                        || (is_input && id == StyleId::OverflowWrap as u32);
                    (!carried).then_some((i as u32, name))
                })
                .chain(competing_pan.then_some((i as u32, "pan")))
        })
        .filter(|&(id, _)| !crate::admit::inactive_site(plan, exact_plan::NodesId(id)))
        .chain(exact_core_plan::presentation::invalid_handles(plan))
        .collect()
}

/// Lists read offsets for windowing and edges. Plain scrollers need reports
/// only for authored callbacks (LLP 1172.005 E2).
pub fn reports(plan: &exact_plan::Plan) -> bool {
    plan.nodes
        .iter()
        .any(|n| n.node_type == NodeType::List as u8)
        || plan.handlers.iter().any(|handler| {
            matches!(
                handler.event,
                exact_plan::EventKind::Scroll | exact_plan::EventKind::Scrollend
            )
        })
}
/// Select a native wake handler when the engine can report a deadline.
pub fn clock(plan: &exact_plan::Plan) -> bool {
    !exact_core_plan::never_wakes(plan)
}
fn ancestor_nodes(
    plan: &exact_plan::Plan,
    start: Option<exact_plan::NodesId>,
    start_arm: Option<exact_plan::ArmsId>,
) -> impl Iterator<Item = exact_plan::NodesId> {
    exact_apple_stamp::classify::ancestor_nodes(plan, start, start_arm).into_iter()
}

/// An image below a pressable control must pass the hit to that control.
pub(crate) fn image_control_hit(plan: &exact_plan::Plan) -> bool {
    plan.nodes
        .iter()
        .filter(|node| node.node_type == NodeType::Image as u8)
        .any(|image| {
            ancestor_nodes(plan, image.parent, image.arm).any(|parent| {
                let node_type = plan.node(parent).node_type;
                node_type == NodeType::Control as u8 || node_type == NodeType::Pressable as u8
            })
        })
}

pub(crate) mod symbols;
pub use symbols::SymbolIndex;

/// Optional native image roots are absent from an app that selects no image.
pub fn image_roots(symbols: &str) -> crate::Result<Vec<&'static str>> {
    Ok(SymbolIndex::parse(symbols)?.image_roots())
}

/// An accessibility role or state selects the accessibility presenter and the reader of state
/// (LLP 1172.023.000 R11): a binding of a state prop, or a role binding whose code
/// names a role the table presents with that source. A role computed from data, which the
/// build cannot read, selects it too.
pub fn accessibility(plan: &exact_plan::Plan) -> bool {
    accessibility_rows(plan, None)
}

pub fn landmarks(plan: &exact_plan::Plan) -> bool {
    accessibility_rows(plan, Some("LANDMARKS"))
}

// Keyboard-backed separators have no text editor. Select a key receiver without
// bringing in the editing window or field handlers for a standalone divider.
pub(crate) fn separator_keys(plan: &exact_plan::Plan) -> bool {
    use exact_plan::{BindingKind, EventKind};

    let roles = ["separator".to_owned()];
    plan.nodes.iter().any(|node| {
        node.handlers
            .iter()
            .any(|h| plan.handler(h).event == EventKind::Key)
            && node.bindings.iter().any(|id| {
                let b = plan.binding(id);
                b.kind == BindingKind::Prop
                    && b.id == PropId::AccessibilityRole as u16
                    && names_role(plan, b.expr, &roles)
            })
    })
}

pub(crate) fn status_announcements(plan: &exact_plan::Plan) -> bool {
    accessibility_rows(plan, Some("STATUS_ANNOUNCEMENTS"))
}

pub fn status_role(plan: &exact_plan::Plan) -> bool {
    let roles = ["status".to_owned()];
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_schema::PropId::AccessibilityRole as u16
            && names_role(plan, b.expr, &roles)
    })
}

fn accessibility_rows(plan: &exact_plan::Plan, flag: Option<&str>) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json"))
            .expect("scene schema");
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    let id = |name: &str| {
        kernel["props"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .and_then(|p| p["id"].as_u64())
    };
    let rows = |key: &str| scene[key].as_array().unwrap().clone();
    let props: Vec<u64> = rows("states")
        .iter()
        .filter(|_| flag.is_none())
        .filter_map(|s| s["prop"].as_str().and_then(id))
        .collect();
    let role = id("accessibilityRole").expect("role property");
    let mut names = vec![];
    for r in rows("roles")
        .iter()
        .filter(|r| r["uikit"]["feature"] == "accessibility")
        .filter(|r| flag.is_none_or(|flag| r["uikit"]["swift_flag"] == flag))
    {
        names.push(r["name"].as_str().unwrap().to_string());
        names.extend(
            r["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| a.as_str().unwrap().to_string()),
        );
    }
    plan.bindings
        .iter()
        .filter(|b| b.kind == exact_plan::BindingKind::Prop)
        .any(|b| {
            props.contains(&u64::from(b.id))
                || (!names.is_empty()
                    && u64::from(b.id) == role
                    && names_role(plan, b.expr, &names))
        })
}

/// Whether a role binding's code can name one of `roles`: a string it pushes has one as a
/// token, or it reads anything but constants.
fn names_role(plan: &exact_plan::Plan, code: exact_plan::Code, roles: &[String]) -> bool {
    use exact_plan::{Opcode, Operand};
    let bytes = &plan.code[code.offset as usize..(code.offset + code.len) as usize];
    let mut at = 0;
    while at < bytes.len() {
        let Some(op) = Opcode::from_wire(bytes[at]) else {
            return true;
        };
        at += 1;
        for operand in op.operands() {
            let width = match operand {
                Operand::U8 | Operand::Enum(_) => 1,
                Operand::U16 => 2,
                Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
                Operand::F64 => 8,
            };
            if let (Operand::Str, Some(word)) = (operand, bytes.get(at..at + 4)) {
                let text = plan.str(exact_plan::StrId(u32::from_le_bytes(
                    word.try_into().unwrap(),
                )));
                if text
                    .split_ascii_whitespace()
                    .any(|t| roles.iter().any(|r| r.eq_ignore_ascii_case(t)))
                {
                    return true;
                }
            }
            at += width;
        }
        if !matches!(
            op,
            Opcode::Str | Opcode::Number | Opcode::Bool | Opcode::Return
        ) {
            return true;
        }
    }
    false
}

/// The worker does not use the label's hyphenation or trim its line boxes.
pub fn requires_label_breaks(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && matches!(
                exact_schema::StyleId::from_bit(b.id.into()),
                Some(exact_schema::StyleId::Hyphens | exact_schema::StyleId::TextBoxTrim)
            )
    })
}

/// Optional typography fields select a separate catalogue; unused styles change no core records.
pub fn typography(plan: &exact_plan::Plan) -> bool {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json"))
            .expect("scene schema");
    plan.nodes.iter().any(|n| {
        n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            if n.node_type == NodeType::Text as u8
                && b.kind == exact_plan::BindingKind::Prop
                && b.id == PropId::Markup as u16
            {
                return literal_string(plan, b.expr)
                    .is_none_or(|s| s.eq_ignore_ascii_case("markdown"));
            }
            b.kind == exact_plan::BindingKind::Style
                && exact_scene::uikit_style(b.id.into()).is_some_and(|r| {
                    !(r.2 && !b.written && has_heading(plan, &n))
                        && table["uikit_styles"]["typography"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|name| name == r.0)
                })
        })
    })
}

/// Native dialogs and invokers select their own presentation and input adapter.
pub fn alerts(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && match PropId::from_wire(b.id) {
                Some(PropId::Commandfor | PropId::Popovertarget | PropId::Popover) => true,
                Some(PropId::SemanticTag) => names_role(plan, b.expr, &["dialog".into()]),
                Some(PropId::AccessibilityRole) => {
                    names_role(plan, b.expr, &["alertdialog".into()])
                }
                _ => false,
            }
    })
}

pub(crate) fn prompt_fields(plan: &exact_plan::Plan) -> bool {
    use exact_plan::{BindingKind, NodesId};

    let alert_role = ["alertdialog".into()];
    plan.nodes.iter().enumerate().any(|(index, field)| {
        field.node_type == NodeType::TextInput as u8
            && ancestor_nodes(plan, Some(NodesId(index as u32)), None).any(|id| {
                plan.node(id)
                    .bindings
                    .iter()
                    .map(|id| plan.binding(id))
                    .any(|row| {
                        row.kind == BindingKind::Prop
                            && row.id == PropId::AccessibilityRole as u16
                            && names_role(plan, row.expr, &alert_role)
                    })
            })
    })
}

fn native_style_group(plan: &exact_plan::Plan, group: &str) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json")).unwrap();
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && exact_scene::uikit_style(b.id.into())
                .is_some_and(|r| scene["native_style_groups"][r.0] == group)
    })
}
pub fn colour_scopes(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "colour_scope")
}
pub fn scroll_indicators(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "indicators")
}
pub fn snap(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "snap")
}
pub(crate) fn press_haptics(plan: &exact_plan::Plan) -> bool {
    plan.nodes.iter().any(|node| {
        node.bindings
            .iter()
            .any(|id| exact_core_plan::active_press_cue(plan, &plan.binding(id)))
            && (matches!(
                NodeType::from_wire(node.node_type),
                Some(NodeType::TextInput | NodeType::Pressable)
            ) || (node.node_type == NodeType::Control as u8
                && matches!(
                    control_kind(plan, &node),
                    Some(exact_schema::ControlKind::Button | exact_schema::ControlKind::Select)
                ))
                || exact_core_plan::has_press_action(plan, &node))
    })
}
pub fn visual_effects(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "effects") || native_property(plan, &[PropId::DisabledStyled])
}
pub fn appearance_effects(plan: &exact_plan::Plan) -> bool {
    visual_effects(plan) || snap(plan)
}

pub(crate) fn native_property(plan: &exact_plan::Plan, props: &[PropId]) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop && props.iter().any(|&prop| b.id == prop as u16)
    })
}
pub fn autofocus(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::Autofocus])
}

pub fn pinned_headers(plan: &exact_plan::Plan) -> bool {
    plan.nodes.iter().enumerate().any(|(index, node)| {
        node.bindings.iter().any(|id| {
            let b = plan.binding(id);
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_schema::StyleId::PositionType as u16
                && literal_string(plan, b.expr).is_none_or(|v| v == "sticky")
        }) && exact_core_plan::Site::section_header(plan, exact_plan::NodesId(index as u32))
    })
}

pub fn header_search(plan: &exact_plan::Plan) -> bool {
    plan.router.is_some()
        && plan.nodes.iter().any(|node| {
            node.node_type == NodeType::TextInput as u8
                && node.bindings.iter().any(|id| {
                    let b = plan.binding(id);
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == PropId::Type as u16
                        && literal_string(plan, b.expr).is_none_or(|value| value == "search")
                })
                && ancestor_nodes(plan, node.parent, node.arm).any(|parent| {
                    plan.node(parent).bindings.iter().any(|id| {
                        let b = plan.binding(id);
                        b.kind == exact_plan::BindingKind::Prop
                            && b.id == PropId::SemanticTag as u16
                            && literal_string(plan, b.expr) == Some("header")
                    })
                })
        })
}

pub fn navigation_chrome(plan: &exact_plan::Plan) -> bool {
    plan.router.is_some()
        && (native_property(
            plan,
            &[
                PropId::NavigationBar,
                PropId::NavigationScroll,
                PropId::ViewportFit,
            ],
        ) || plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Navigate))
}
pub fn local_drops(plan: &exact_plan::Plan) -> bool {
    use exact_plan::EventKind::{Dragenter, Dragleave, Dragover};
    native_property(plan, &[PropId::TransferType])
        && (native_property(plan, &[PropId::DropAccept])
            || plan
                .handlers
                .iter()
                .any(|h| matches!(h.event, Dragenter | Dragover | Dragleave)))
}

pub fn drag_links(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::TransferText, PropId::TransferFiles])
}
pub fn drag_assets(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::TransferPictures, PropId::TransferFiles])
}
pub fn spring_links(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::Springload])
}
pub fn hrefs(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::Href])
}
pub(crate) fn geometry_observations(plan: &exact_plan::Plan, regions_only: bool) -> bool {
    plan.resources.iter().any(|row| {
        plan.str(row.source) == "exactGeometry"
            && plan.type_(row.ty).fields.iter().any(|field| {
                let field = plan.field(field);
                plan.str(field.name) == "observations"
                    && (!regions_only
                        || plan.type_(field.ty).elem.is_some_and(|ty| {
                            plan.type_(ty).fields.iter().any(|id| {
                                matches!(
                                    plan.str(plan.field(id).name),
                                    "safeAreaCorners"
                                        | "layoutMargins"
                                        | "layoutMarginsCorners"
                                        | "readableContent"
                                        | "readableContentCorners"
                                )
                            })
                        }))
            })
    })
}

pub fn geometry_scroll(plan: &exact_plan::Plan) -> bool {
    plan.resources.iter().any(|row| {
        plan.str(row.source) == "exactGeometry"
            && plan
                .type_(row.ty)
                .fields
                .iter()
                .any(|i| plan.str(plan.field(i).name) == "scroll")
    })
}

pub fn viewport(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::ViewportFit])
        || geometry_observations(plan, false)
        || reads_viewport(
            plan,
            &[
                "safeAreaTop",
                "safeAreaRight",
                "safeAreaBottom",
                "safeAreaLeft",
            ],
        )
}

pub(crate) fn reads_local_safe_area(text: &str) -> bool {
    text.contains(exact_kernel_style::style::env::LOCAL_PREFIX)
}

pub(crate) fn reads_window_safe_area(text: &str) -> bool {
    text.split("env(")
        .skip(1)
        .any(|body| body.trim_start().starts_with("safe-area-inset-"))
}

// A local region adds one leading dash to the document name.
fn reads_layout_region(text: &str) -> bool {
    exact_kernel_style::style::env::Region::ALL
        .iter()
        .any(|region| text.contains(region.prefix()))
}

pub fn native_chain(plan: &exact_plan::Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| plan.str(row.source) == "exactNativeChain")
}

/// Select the two optional document measurements independently.
pub fn appkit_window_insets(plan: &exact_plan::Plan) -> (bool, bool) {
    use exact_kernel_style::style::env::{SCREEN_PREFIX, WINDOW_PREFIX};
    let reads = |prefix: &str| style_reads(plan, |_, _, text| text.contains(prefix));
    if native_chain(plan) {
        return (true, true);
    }
    (reads(WINDOW_PREFIX), reads(SCREEN_PREFIX))
}

/// A window can receive additional insets even with its normal title bar.
pub fn appkit_viewport(plan: &exact_plan::Plan) -> bool {
    viewport(plan)
        || style_reads(plan, |_, _, text| {
            reads_local_safe_area(text) || reads_window_safe_area(text) || reads_layout_region(text)
        })
}

pub fn keyboard_geometry(plan: &exact_plan::Plan) -> bool {
    plan.handlers
        .iter()
        .any(|h| h.event == exact_plan::EventKind::Keyboardgeometrychange)
}

fn reads_viewport(plan: &exact_plan::Plan, names: &[&str]) -> bool {
    plan.resources.iter().any(|res| {
        let reads = |id| names.contains(&plan.str(plan.field(id).name));
        plan.str(res.source) == "exactViewport" && plan.type_(res.ty).fields.iter().any(reads)
    })
}

/// Preferences need reports on trait changes even at a fixed window size.
pub fn viewport_preferences(plan: &exact_plan::Plan) -> bool {
    reads_viewport(
        plan,
        &[
            "screenReader",
            "prefersReducedMotion",
            "prefersReducedTransparency",
            "prefersContrast",
            "prefersColorScheme",
        ],
    )
}

/// Opt-in foldable posture & layout-region sampling selection (LLP 1245.000 S1, P9).
pub fn fold_env(plan: &exact_plan::Plan) -> bool {
    if !plan.route_splits.is_empty() || keyboard_geometry(plan) || viewport_preferences(plan) {
        return true;
    }
    if reads_viewport(
        plan,
        &[
            "devicePosture",
            "horizontalViewportSegments",
            "verticalViewportSegments",
            "segments",
            "keyboardHeight",
        ],
    ) {
        return true;
    }
    style_reads(plan, |_, _, text| {
        text.contains("viewport-segment-")
            || text.contains("env(-exact-")
            || reads_layout_region(text)
    })
}

pub(crate) fn style_reads(
    plan: &exact_plan::Plan,
    reads: impl Fn(u16, exact_plan::Code, &str) -> bool,
) -> bool {
    plan.bindings
        .iter()
        .filter(|b| b.kind == exact_plan::BindingKind::Style)
        .any(|b| {
            let code = b.expr;
            use exact_plan::{Opcode, Operand};
            let bytes = &plan.code[code.offset as usize..(code.offset + code.len) as usize];
            let mut at = 0;
            while at < bytes.len() {
                let Some(op) = Opcode::from_wire(bytes[at]) else {
                    return false;
                };
                at += 1;
                for operand in op.operands() {
                    let width = match operand {
                        Operand::U8 | Operand::Enum(_) => 1,
                        Operand::U16 => 2,
                        Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
                        Operand::F64 => 8,
                    };
                    if let (Operand::Str, Some(word)) = (operand, bytes.get(at..at + 4)) {
                        let text = plan.str(exact_plan::StrId(u32::from_le_bytes(
                            word.try_into().unwrap(),
                        )));
                        if reads(b.id, code, text) {
                            return true;
                        }
                    }
                    at = at.saturating_add(width);
                }
            }
            false
        })
}
/// SVG admission belongs to the build-time lowering, including every descendant's bindings.
pub fn vector_sites(plan: &exact_plan::Plan) -> std::collections::BTreeSet<u32> {
    exact_apple_stamp::classify::vector_sites(plan)
}

/// UIKit selects the identifier reader from the plan's compiled property bindings.
pub fn test_identifiers(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &[PropId::TestId])
}

/// Opt-in SDUI host bridge selection (`LLP 1210.000`, `P9`: 0 B on apps without SDUI surfaces).
pub(crate) fn sdui(plan: &exact_plan::Plan) -> bool {
    let has_x3rs_fetch = plan.fetches.iter().any(|fetch| {
        plan.fetch_parts(fetch.headers).any(|(name, value)| {
            name.eq_ignore_ascii_case("Accept") && value == "application/vnd.exact.x3rs+bin"
        })
    });
    if has_x3rs_fetch {
        return true;
    }
    let surfaces = ["remote-surface".into(), "widget-surface".into()];
    plan.bindings.iter().any(|binding| {
        binding.kind == exact_plan::BindingKind::Prop
            && binding.id == exact_schema::PropId::SemanticTag as u16
            && names_role(plan, binding.expr, &surfaces)
    })
}

#[cfg(test)]
#[path = "selection_border_tests.rs"]
mod border_tests;
