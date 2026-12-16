//! Embedded game world surfaces (`"worlds"`, `exactSurface`, `postMessage`) on `web/` (LLP 1241 D2).
//! Emits zero bytes on pages whose manifest declares no `"worlds"` surfaces.
use crate::{plan::Plan, resource::quote};
use exact_kernel_style::NodeType;
use exact_plan::{NodesRow, ResourcesRow, TypeKind, TypesId};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[path = "world_bundle.rs"]
mod bundle;
#[path = "world_message.rs"]
mod message;
pub(crate) use message::send;

/// Inline style for the world backing canvas inside its positioned wrapper.
pub(crate) const CANVAS_STYLE: &str =
    "position:absolute;inset:0;width:100%;height:100%;display:block;touch-action:none;z-index:-1;";

#[derive(Clone, Default)]
pub(crate) struct Worlds {
    names: BTreeSet<String>,
    input_outcomes: BTreeSet<String>,
    bundles: BTreeMap<String, bundle::Delivery>,
    options: BTreeMap<usize, String>,
    scales: BTreeMap<String, exact_plan::Code>,
}

impl Worlds {
    pub(crate) fn read(manifest: Option<&Value>, plan: &exact_plan::Plan) -> Result<Self, String> {
        let Some(manifest) = manifest else {
            return Ok(Self::default());
        };
        let rows = manifest
            .as_object()
            .ok_or("worlds needs an object keyed by surface name")?;
        let mut names = BTreeSet::new();
        for (name, value) in rows {
            if value.as_str().is_none_or(str::is_empty) {
                return Err(format!("World {name}: declare a non-empty crate name"));
            }
            if plan
                .surfaces
                .iter()
                .any(|surface| plan.str(surface.name) == name)
            {
                names.insert(name.clone());
            }
        }
        Ok(Self {
            names,
            ..Self::default()
        })
    }

    pub(crate) fn init(
        manifest: &Value,
        plan: &mut Plan,
        census: &mut crate::census::Census,
        app: &Path,
        inputs: &mut BTreeMap<String, Vec<u8>>,
        assets: &mut BTreeMap<String, Vec<u8>>,
        static_only: bool,
    ) -> Result<(), Box<exact_diag::Diagnostic>> {
        plan.facts.worlds = Self::read(manifest.get("worlds"), plan).map_err(|why| {
            crate::diagnostic::refusal(
                crate::diagnostic::INPUT,
                why,
                "Declare app.json \"worlds\" as an object mapping surface names to world crate names",
            )
        })?;
        if let Some(rows) = manifest.get("web_worlds").and_then(Value::as_object) {
            for (name, row) in rows {
                let selection = bundle::select(plan, name, row, app, inputs, assets, static_only)
                    .map_err(|why| {
                    crate::diagnostic::refusal(
                        crate::diagnostic::INPUT,
                        format!("World {name}: {why}"),
                        "Declare an app-local game delivery with its bridge.json and embed.mjs",
                    )
                })?;
                let Some(mut bundle) = selection else {
                    continue;
                };
                if row["input_outcomes"] == true {
                    plan.facts.worlds.input_outcomes.insert(name.clone());
                }
                if let Some(path) = row["url_prefix"].as_str() {
                    let prefix = bundle::url_prefix(path).map_err(|why| {
                        crate::diagnostic::refusal(
                            crate::diagnostic::INPUT,
                            format!("World {name}: {why}"),
                            format!("Set web_worlds.{name}.url_prefix to / or a path such as /games/vfx/"),
                        )
                    })?;
                    bundle.delivery.url.insert_str(0, prefix);
                }
                if !bundle.options.is_empty() {
                    plan.facts
                        .worlds
                        .options
                        .insert(bundle.site, bundle.options);
                }
                if let Some(expr) = bundle.scale {
                    plan.facts.worlds.scales.insert(name.clone(), expr);
                }
                plan.facts.worlds.names.insert(name.clone());
                plan.facts
                    .worlds
                    .bundles
                    .insert(name.clone(), bundle.delivery);
            }
        }
        census.worlds = plan.facts.worlds.clone();
        Ok(())
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.names.is_empty()
    }

    pub(crate) fn admits(&self, plan: &Plan, node: &NodesRow) -> bool {
        node.node_type == NodeType::Canvas as u8
            && node.surface.is_some_and(|id| {
                let surface = &plan.surfaces[id.0 as usize];
                self.names.contains(plan.str(surface.name))
            })
    }

    pub(crate) fn has_live_scale(&self) -> bool {
        !self.scales.is_empty()
    }

    pub(crate) fn scale(&self, plan: &Plan, node: &NodesRow) -> Option<exact_plan::Code> {
        let name = plan.str(plan.surface(node.surface?).name);
        self.scales.get(name).copied()
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub(crate) fn surface_name<'a>(&self, plan: &'a Plan, node: &NodesRow) -> Option<&'a str> {
        if !self.admits(plan, node) {
            return None;
        }
        let surface = &plan.surfaces[node.surface?.0 as usize];
        Some(plan.str(surface.name))
    }

    pub(crate) fn on_route(
        &self,
        plan: &Plan,
        runner: &exact_core_engine::DevStyleSnapshot,
    ) -> bool {
        if !self.enabled() {
            return false;
        }
        let mut route = Plan::new(plan);
        route.facts.route_arms = Some(crate::regions::selection(plan, runner));
        route.nodes.iter().any(|node| {
            self.admits(plan, &node) && crate::regions::included(&route, node.parent, node.arm)
        })
    }
}

/// Emit a combined runtime check for skipping quiet cold-action opening when worlds, modules, motion, or app.ts ESM are active.
pub(crate) fn active_surface_runtime(plan: &Plan) -> bool {
    plan.facts.worlds.enabled()
        || plan.facts.modules.enabled()
        || plan.facts.motion.enabled()
        || plan.facts.media.enabled()
        || plan.facts.app_module.enabled()
}
pub(crate) fn resource(plan: &Plan, row: &ResourcesRow) -> bool {
    if !plan.facts.worlds.enabled() {
        return false;
    }
    let Some(name) = exact_plan_analysis::surface_record::surface_name(plan, row) else {
        return false;
    };
    match plan.str(row.source) {
        exact_plan_analysis::surface_record::SOURCE => plan.facts.worlds.contains(name),
        exact_plan_analysis::canvas_performance::SOURCE => {
            plan.facts.worlds.bundles.contains_key(name)
        }
        _ => false,
    }
}

fn press_cursor(plan: &Plan, node: &NodesRow) -> bool {
    crate::mode::style(plan, node, exact_kernel_style::StyleId::PressCursor).is_some()
}

/// Cold HTML canvas element emitted as the first child of a world canvas wrapper.
pub(crate) fn cold_canvas_html(plan: &Plan, node: &NodesRow, site: usize, live: bool) -> String {
    let Some(name) = plan.facts.worlds.surface_name(plan, node) else {
        return String::new();
    };
    let key = if live {
        format!(" data-k=\"w{site}\"")
    } else {
        String::new()
    };
    let attrs = plan
        .facts
        .worlds
        .bundles
        .contains_key(name)
        .then(|| {
            let options = plan
                .facts
                .worlds
                .options
                .get(&site)
                .map(|s| format!(" data-world-options=\"{}\"", crate::projection::escape(s)))
                .unwrap_or_default();
            format!(" tabindex=\"0\"{options}")
        })
        .unwrap_or_default();
    let cursor = if press_cursor(plan, node) {
        " data-world-cursor"
    } else {
        ""
    };
    format!(
        "<canvas{key}{attrs}{cursor} data-exact-world=\"{}\" style=\"{CANVAS_STYLE}\"></canvas>",
        crate::projection::escape(name)
    )
}

/// Live view children wrapper prepending the backing canvas row for a world surface.
pub(crate) fn children(
    plan: &Plan,
    node: &NodesRow,
    site: usize,
    scope: &crate::expr::Scope,
    census: &mut crate::census::Census,
    children: String,
) -> String {
    let Some(name) = plan.facts.worlds.surface_name(plan, node) else {
        return children;
    };
    let attrs = if plan.facts.worlds.bundles.contains_key(name) {
        let options = plan
            .facts
            .worlds
            .options
            .get(&site)
            .map(|s| format!(",'data-world-options':{}", quote(s)))
            .unwrap_or_default();
        format!(",tabindex:'0'{options}")
    } else {
        String::new()
    };
    let cursor = if press_cursor(plan, node) {
        ",'data-world-cursor':''"
    } else {
        ""
    };
    let scale = plan
        .facts
        .worlds
        .scale(plan, node)
        .map(|code| {
            let value = census.expression(plan, code, scope, &format!("node:{site}"));
            format!(",worldScale:{value}")
        })
        .unwrap_or_default();
    format!(
        "[{{tag:'canvas',key:'w{site}'+k,attrs:{{'data-exact-world':{},style:{}{attrs}{cursor}}},children:[],world:{}{scale}}},...{children}]",
        quote(name),
        quote(CANVAS_STYLE),
        quote(name),
    )
}

/// Default positional value for a surface-record type (matches `exact_plan_analysis::surface_record`).
fn zero_value(plan: &Plan, ty: TypesId, depth: usize) -> Result<String, String> {
    if depth > 32 {
        return Err("exactSurface shape exceeds depth 32".into());
    }
    let row = plan.type_(ty);
    Ok(match row.kind {
        TypeKind::Number => "0".into(),
        TypeKind::Bool => "false".into(),
        TypeKind::String => {
            let default = row
                .fields
                .iter()
                .next()
                .map_or("", |f| plan.str(plan.field(f).name));
            quote(default)
        }
        TypeKind::Unit | TypeKind::Option => "null".into(),
        TypeKind::List => "[]".into(),
        TypeKind::Record => {
            let fields = row
                .fields
                .iter()
                .map(|id| zero_value(plan, plan.field(id).ty, depth + 1))
                .collect::<Result<Vec<_>, _>>()?
                .join(",");
            format!("[{fields}]")
        }
    })
}

/// Zero-defaulting JSON decoder matching `exact_plan_analysis::surface_record::decode`.
fn surface_decode(
    plan: &Plan,
    ty: TypesId,
    value: &str,
    path: &str,
    depth: usize,
) -> Result<String, String> {
    if depth > 32 {
        return Err("exactSurface shape exceeds depth 32".into());
    }
    let row = plan.type_(ty);
    Ok(match row.kind {
        TypeKind::Number => format!(
            "({value}===undefined?0:typeof {value}==='number'&&Number.isFinite({value})?{value}:(()=>{{throw Error('expected number')}})())"
        ),
        TypeKind::Bool => format!(
            "({value}===undefined?false:typeof {value}==='boolean'?{value}:(()=>{{throw Error('expected bool')}})())"
        ),
        TypeKind::String => {
            let default = row
                .fields
                .iter()
                .next()
                .map_or("", |f| plan.str(plan.field(f).name));
            format!(
                "({value}===undefined?{}:typeof {value}==='string'?{value}:(()=>{{throw Error('expected string')}})())",
                quote(default)
            )
        }
        TypeKind::Unit => {
            format!("({value}===undefined||{value}===null?null:(()=>{{throw Error('expected unit')}})())")
        }
        TypeKind::Option => {
            let elem = row.elem.ok_or("exactSurface option element")?;
            let inner = surface_decode(plan, elem, value, path, depth + 1)?;
            format!("({value}===undefined||{value}===null?null:{inner})")
        }
        TypeKind::List => {
            let elem = row.elem.ok_or("exactSurface list element")?;
            let elem_path = format!("{path}[]");
            let inner = surface_decode(plan, elem, "v", &elem_path, depth + 1)?;
            let checked = format!("(Array.isArray({value})?{value}:(()=>{{throw Error('expected list')}})())");
            let bounded = crate::list_maximum::limit(plan, ty, &checked, Some(path));
            format!("({value}===undefined?[]:{bounded}.map(v=>{inner}))")
        }
        TypeKind::Record => {
            let fields = row
                .fields
                .iter()
                .map(|id| {
                    let field = plan.field(id);
                    let name = plan.str(field.name);
                    let field_path = format!("{path}.{name}");
                    let read = format!("(Object.hasOwn(o,{})?o[{}]:undefined)", quote(name), quote(name));
                    surface_decode(plan, field.ty, &read, &field_path, depth + 1)
                })
                .collect::<Result<Vec<_>, _>>()?
                .join(",");
            format!(
                "(o=>{{if(o===undefined)return {};if(!o||typeof o!=='object'||Array.isArray(o))throw Error('expected object');return [{fields}]}})({value})",
                zero_value(plan, ty, depth)?
            )
        }
    })
}

/// Emit a game record or canvas measurement reader for a mounted surface.
pub(crate) fn resource_row(plan: &Plan, row: &ResourcesRow) -> Result<String, String> {
    let name = exact_plan_analysis::surface_record::surface_name(plan, row)
        .ok_or("exactSurface takes one string-literal surface name")?;
    if !plan.facts.worlds.contains(name) {
        return Err(format!(
            "exactSurface({name:?}) is not declared in app.json \"worlds\""
        ));
    }
    if plan.type_(row.ty).kind != TypeKind::Record {
        return Err("exactSurface expects a record shape".into());
    }
    let key = if plan.str(row.source) == exact_plan_analysis::canvas_performance::SOURCE {
        exact_plan_analysis::canvas_performance::validate(plan, row.ty)?;
        "worldSize"
    } else {
        "world"
    };
    let zero = zero_value(plan, row.ty, 0)?;
    let decode = surface_decode(plan, row.ty, "v", plan.str(row.name), 0)?;
    Ok(format!(
        "{{{key}:{},value:{zero},zero:()=>{zero},decode:v=>{decode},pending:false,failed:false,failure:null,active:null,gate:()=>false}}",
        quote(name),
    ))
}

/// Runtime JS bridge exposing `globalThis.exact.{views,surfaceRecord,gpu,pendingSurfaces,pendingPosts}`.
pub(crate) fn runtime(plan: &Plan, development: bool) -> String {
    if !plan.facts.worlds.enabled() {
        return String::new();
    }
    let bundles = &plan.facts.worlds.bundles;
    let mut js = String::new();
    if !bundles.is_empty() {
        let names: Vec<_> = bundles
            .iter()
            .map(|(name, bundle)| format!("[{},{}]", quote(name), quote(&bundle.url)))
            .collect();
        js.push_str(&format!(
            "const gameBundles=new Map([{}]);",
            names.join(",")
        ));
        let metrics = plan.resources.iter().any(|row| {
            plan.str(row.source) == exact_plan_analysis::canvas_performance::SOURCE
                && resource(plan, &row)
        });
        let mount =
            crate::routes::select_template(include_str!("world-mount.js"), "metrics", metrics);
        let mount =
            crate::routes::select_template(&mount, "scale", plan.facts.worlds.has_live_scale());
        let mount =
            crate::routes::select_template(&mount, "shortcuts", plan.facts.shortcuts.is_some());
        let mount = crate::routes::select_template(
            &mount,
            "late",
            bundles.values().any(|b| b.url.ends_with(".json")),
        );
        let mount = crate::routes::select_template(&mount, "frames", development);
        let sending = crate::commands::selected(plan).game_message;
        js.push_str(&crate::routes::select_template(&mount, "send", sending));
        if sending {
            js.push_str(include_str!("world-send.js"));
        }
    }
    let world =
        crate::routes::select_template(include_str!("world.js"), "bundle", !bundles.is_empty());
    let cursor = plan
        .view_nodes()
        .any(|(_, node)| plan.facts.worlds.admits(plan, &node) && press_cursor(plan, &node));
    js.push_str(&crate::routes::select_template(&world, "cursor", cursor));
    js.lines().map(str::trim).collect()
}

/// Retire every mounted world when its owning page closes.
pub(crate) fn wire(plan: &Plan, runtime: String) -> Result<String, String> {
    if !plan.facts.worlds.enabled() {
        return Ok(runtime);
    }
    crate::active::events::replace_once(
        &runtime,
        "addEventListener('pagehide',event=>{if(event.persisted)return;hidden=true;",
        "addEventListener('pagehide',event=>{if(event.persisted)return;hidden=true;worldDestroyAll();",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_world_runtime_hooks_require_exact_anchors() {
        let compiled = contract::compile(
            "type Hud = {\n  coins: number,\n}\ncomponent App:\n  resource hud = exactSurface(\"world\") as shape Hud\n  view:\n    canvas surface=world():\n      text `${hud.coins}`\n",
        )
        .unwrap();
        let manifest = serde_json::json!({ "worlds": { "world": "exact-game-plant-life" } });
        let mut plan = Plan::new(&compiled);
        plan.facts.worlds = Worlds::read(manifest.get("worlds"), &compiled).unwrap();
        assert!(plan.facts.worlds.enabled());
        assert!(!runtime(&plan, false).contains("data-world-cursor"));
        assert!(resource(&plan, &plan.resources[0]));
        let full = crate::mutation::full_transaction();
        assert!(wire(&plan, full.clone()).is_ok());
        let anchor = "addEventListener('pagehide',event=>{if(event.persisted)return;hidden=true;";
        for broken in [String::new(), anchor.repeat(2)] {
            assert!(
                wire(&plan, full.replace(anchor, &broken)).is_err(),
                "{anchor}"
            );
        }
    }

    #[test]
    fn plant_life_builds_on_static_web_with_world_surface() {
        let temp = tempfile::tempdir().unwrap();
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/plant-life");
        let out = temp.path().join("dist");
        let result = crate::build(&crate::Build {
            app,
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(
            result.verdict,
            exact_op::Verdict::Pass,
            "{:?}",
            result.findings
        );
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(html.contains("data-exact-world=\"world\""), "{html}");
        assert!(
            html.contains("worldExact.surfaceRecord=worldApplyRecord"),
            "{html}"
        );
        assert!(html.contains("worldPost("), "{html}");
        assert!(html.contains("worldMount("), "{html}");
        assert!(html.contains("worldStart();"), "{html}");
        assert!(
            html.contains("<script type=\"module\">") || html.contains("<script>"),
            "{html}"
        );
    }

    #[test]
    fn hello_pays_zero_world_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello");
        let out = temp.path().join("hello");
        let result = crate::build(&crate::Build {
            app,
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(
            result.verdict,
            exact_op::Verdict::Pass,
            "{:?}",
            result.findings
        );
        let html = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(!html.contains("worldExact"));
        assert!(!html.contains("data-exact-world"));
        assert!(!html.contains("<script"));
    }
}
