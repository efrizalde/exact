//! Receiver declarations, independent of the inventory's rows.
#[path = "enum_names.rs"]
mod enum_names;
use super::{root, Inventory};
use std::collections::{BTreeMap, BTreeSet};

#[allow(unexpected_cfgs)]
pub fn configuration() -> &'static str {
    match (
        cfg!(exact_typography),
        cfg!(exact_native),
        cfg!(exact_canvas_draw),
    ) {
        (false, false, false) => "default",
        (true, false, false) => "exact_typography",
        (false, true, false) => "exact_native",
        (true, true, false) => "exact_typography+exact_native",
        (false, false, true) => "exact_canvas_draw",
        (true, false, true) => "exact_typography+exact_canvas_draw",
        (false, true, true) => "exact_native+exact_canvas_draw",
        (true, true, true) => "exact_typography+exact_native+exact_canvas_draw",
    }
}

// All public boundary traits are read, including new traits and new methods. Synchronous
// lifecycle/query and outbound entries are excluded by name and reason; everything else
// requires a row. Deadlines and Calls retain their supporting entries in the inventory.
fn methods(source: &str, namespace: &str) -> BTreeSet<String> {
    let excluded = [
        ("Platform::measure", "synchronous platform layout question"),
        ("Engine::info", "capability inspection"),
        (
            "Engine::post",
            "Event is enumerated at its receiving variants",
        ),
        (
            "Engine::post_worker",
            "Worker input uses the same inventoried Event variants",
        ),
        ("Engine::run", "dispatches the already inventoried queue"),
        ("Engine::sync", "closed synchronous questions"),
        ("Engine::completions_held", "synchronous suspension query"),
        ("Engine::take_work", "outbound HTTP work"),
        (
            "Collections::take_collection_work",
            "outbound collection work",
        ),
        ("Collections::collection_info", "capability inspection"),
        ("Engine::take_cancelled", "outbound cancellations"),
        ("Engine::resize", "synchronous viewport update"),
        (
            "Engine::resize_recorded",
            "synchronous viewport update in a session journal",
        ),
        (
            "InsetViewport::resize_with_insets",
            "synchronous viewport update with safe-area insets",
        ),
        (
            "InsetViewport::resize_with_window_insets",
            "synchronous viewport update with view, window and display insets",
        ),
        (
            "EnvViewport::resize_with_sample",
            "synchronous atomic viewport, regions, keyboard, and fold update",
        ),
        (
            "Engine::acknowledge",
            "synchronous presentation acknowledgment",
        ),
        ("Engine::refuse", "synchronous presentation refusal"),
        ("Engine::take_revision", "outbound scene revision"),
        ("Engine::open", "synchronous boot or URL navigation"),
        (
            "KeptAnswers::open_kept",
            "synchronous boot with the host's kept image",
        ),
        ("KeptAnswers::take_kept", "outbound kept image"),
        ("Engine::url", "synchronous URL query"),
        ("Engine::turns", "synchronous development record query"),
        ("Engine::next_turn_index", "absolute journal cursor"),
        ("Engine::forget_turns", "turn retention boundary"),
        ("Engine::retire_step", "bounded layout retirement step"),
        (
            "Draws::take_draw_retirements",
            "outbound recorder retirements",
        ),
        ("Draws::draw_failure", "synchronous drawer failure query"),
        ("Draws::take_canvas_revision", "outbound scene and drawings"),
    ];
    let mut found = BTreeSet::new();
    for declaration in source.split("pub trait ").skip(1) {
        let name = declaration
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap();
        let body = declaration
            .split_once("\n}")
            .expect("public trait closes at module scope")
            .0;
        let code = body
            .lines()
            .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
            .collect::<Vec<_>>()
            .join("\n");
        let tokens: Vec<_> = code
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|s| !s.is_empty())
            .collect();
        for pair in tokens.windows(2).filter(|pair| pair[0] == "fn") {
            let path = format!("{name}::{}", pair[1]);
            if !excluded
                .iter()
                .any(|(p, reason)| *p == path && !reason.is_empty())
            {
                found.insert(format!("{namespace}::{path}"));
            }
        }
    }
    assert!(!found.is_empty(), "enumerate public receiving traits");
    found
}

fn scene_kinds(key: &str, ty: &str, native: bool) -> BTreeSet<String> {
    let table: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("scene/tables/scene.json")).unwrap(),
    )
    .unwrap();
    table[key]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["feature"].is_null() || (native && v["feature"] == "native"))
        .map(|v| {
            let name: String = v
                .as_str()
                .or_else(|| v["name"].as_str())
                .or_else(|| v[0].as_str())
                .unwrap()
                .split('-')
                .map(|word| {
                    let mut chars = word.chars();
                    chars
                        .next()
                        .unwrap()
                        .to_uppercase()
                        .chain(chars)
                        .collect::<String>()
                })
                .collect();
            format!("exact_scene::{ty}::{name}")
        })
        .collect()
}

pub fn current() -> BTreeSet<String> {
    let mut found = enum_names::names::<exact_engine_api::Event>("exact_engine_api::Event");
    found.extend(enum_names::names::<exact_engine_api::Reply>(
        "exact_engine_api::Reply",
    ));
    let observations = enum_names::names::<exact_scene::Observed>("exact_scene::Observed");
    assert_eq!(
        observations,
        scene_kinds("observations", "Observed", cfg!(exact_native)),
        "the compiled scene accepts every selected observation"
    );
    found.extend(observations);
    #[cfg(exact_native)]
    {
        let kinds = enum_names::names::<exact_scene::NativeEvent>("exact_scene::NativeEvent");
        let core = scene_kinds("native_events", "NativeEvent", true);
        let mut selected = core.clone();
        if cfg!(exact_canvas_field_events) {
            selected.extend(scene_kinds("native_field_events", "NativeEvent", true));
        }
        assert_eq!(
            kinds, selected,
            "the compiled native product accepts the complete declaration table"
        );
        // The inventory lists core configurations; the native matrix exercises field events too.
        found.extend(core);
    }
    for (file, namespace) in [
        ("lib.rs", "exact_engine_api"),
        ("images.rs", "exact_image_api"),
        ("collections.rs", "exact_collection_door"),
    ] {
        found.extend(methods(
            &std::fs::read_to_string(root().join("engine/api/src").join(file)).unwrap(),
            namespace,
        ));
    }
    #[cfg(exact_canvas_draw)]
    found.extend(drawing_methods());
    found
}

fn drawing_methods() -> BTreeSet<String> {
    let source = std::fs::read_to_string(root().join("engine/api/src/drawing.rs")).unwrap();
    methods(&source, "exact_engine_api")
}

// Extract only the declaration being compiled, with a single asserted hook. rustc, rather
// than a test-side cfg evaluator, chooses Event's variants for each host configuration.
// A census does not deserialize payloads: the probe aliases the optional scene payload
// to unit so a default build can audit native variant selection without linking native code.
// The native suite also enumerates the real compiled types and runs the actual receiver.
fn declaration<'a>(source: &'a str, name: &str) -> &'a str {
    let anchor = format!("pub enum {name} {{");
    assert_eq!(
        source.matches(&anchor).count(),
        1,
        "one {name} declaration hook"
    );
    let declaration = &source[source.find(&anchor).unwrap()..];
    let end = declaration
        .find("\n}")
        .expect("Event closes at module scope")
        + 2;
    let declaration = &declaration[..end];
    let compact: String = declaration.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(!compact.contains("serde("), "{name}: keep every receiver visible to the census; remove variant serialization attributes");
    declaration
}

pub fn configured(
    table: &Inventory,
    source: &str,
    seed: &str,
) -> BTreeMap<String, BTreeSet<String>> {
    let configurations = table.configuration.iter().filter(|(_, flags)| {
        flags.iter().any(|flag| flag == "exact_canvas_draw") == cfg!(exact_canvas_draw)
    });
    configurations.map(|(name, cfgs)| {
        let probe = format!(
            "use exact_engine_api::*;\ntype DrawList = (); type DrawFailure = ();\nmod exact_scene {{ pub use ::exact_scene::*; pub type NativeEvent = (); }}\n#[derive(serde::Deserialize)]\n{}\n#[derive(serde::Deserialize)]\n{}\n#[path={:?}] mod enum_names;\nfn main() {{ for path in enum_names::names::<Event>(\"exact_engine_api::Event\").into_iter().chain(enum_names::names::<Reply>(\"exact_engine_api::Reply\")) {{ println!(\"{{path}}\"); }} }}",
            declaration(source, "Event"), declaration(source, "Reply"), root().join("engine/api/tests/completions/enum_names.rs")
        );
        let result = crate::borrowing::probe(&probe, &format!("census-{name}-{seed}"), cfgs, true);
        assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
        let mut found = current();
        found.retain(|p| !p.starts_with("exact_engine_api::Event::") && !p.starts_with("exact_engine_api::Reply::") && !p.starts_with("exact_scene::") && !p.starts_with("exact_engine_api::Draws::"));
        found.extend(String::from_utf8(result.stdout).unwrap().lines().map(String::from));
        let native = found.contains("exact_engine_api::Event::Native");
        found.extend(scene_kinds("observations", "Observed", native));
        if native {
            found.extend(scene_kinds("native_events", "NativeEvent", native));
        }
        if cfgs.iter().any(|cfg| cfg == "exact_canvas_draw") {
            found.extend(drawing_methods());
        }
        (name.clone(), found)
    }).collect()
}

pub fn compare(table: &Inventory, configuration: &str, found: &BTreeSet<String>) -> Vec<String> {
    let mut errors = vec![];
    for receiver in found {
        let rows: Vec<_> = table
            .row
            .iter()
            .filter(|r| {
                r.configuration.iter().any(|c| c == configuration) && r.protocol.contains(receiver)
            })
            .map(|r| r.id.as_str())
            .collect();
        if rows.len() != 1 {
            errors.push(format!("{configuration}: receiver {receiver} has {} rows {rows:?}; declare exactly one receiving row", rows.len()));
        }
    }
    for row in table
        .row
        .iter()
        .filter(|r| r.configuration.iter().any(|c| c == configuration))
    {
        for receiver in row.protocol.iter().chain(&row.via) {
            if !found.contains(receiver) {
                errors.push(format!("{configuration}: {}: unresolved Rust protocol {receiver}; name a receiver enabled in this configuration", row.id));
            }
        }
    }
    errors
}

#[test]
fn seeded_new_trait_method_and_missing_declaration_hook_are_refused() {
    let source = std::fs::read_to_string(root().join("engine/api/src/lib.rs")).unwrap();
    let anchor = "pub trait Engine {";
    assert_eq!(source.matches(anchor).count(), 1);
    let changed = source.replace(
        anchor,
        "pub trait Engine {\n    fn\n    unlisted_receiver(&mut self);",
    );
    let mut found = current();
    found.extend(methods(&changed, "exact_engine_api"));
    let errors = compare(&super::load(), configuration(), &found);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("Engine::unlisted_receiver") && e.contains(configuration())),
        "{errors:?}"
    );
    for broken in [
        source.replace("pub enum Event {", "pub enum Missing {"),
        format!("{source}\npub enum Event {{}}"),
        source.replace(
            "pub enum Event {",
            "pub enum Event {\n    #[serde(skip)] InventorySeed,",
        ),
    ] {
        assert!(std::panic::catch_unwind(|| declaration(&broken, "Event")).is_err());
    }
}
