//! Each renderer type's public methods, against how the census covers each one. A
//! method the engine adds to any of these types fails here until it is classified;
//! the sprite sweep applies each kind the engine lists (`Sprites::KINDS`).
use std::path::Path;

/// How the census covers a method:
/// `swept`, the option sweep registers each choice it makes;
/// `probed`, the sweep runs to the first count the engine refuses;
/// `data`, its arguments reach buffers or textures only (asserted in the sweep where named);
/// `asset`, its text follows a game's catalogue, captured from each game;
/// a game case names the capture that registers the method's shader;
/// `query`, it reads state and registers nothing;
/// `development`, a seed, counter or fault no game build selects.
type Methods = &'static [(&'static str, &'static str)];
pub const TYPES: &[(&str, &str, Methods)] = &[
    (
        "Sprites",
        "2d",
        &[
            ("new", "swept"),
            ("screen_hud", "swept"),
            ("shapes", "swept"),
            ("numbers", "swept"),
            ("text", "swept"),
            ("pixel_art", "swept"),
            ("particles", "swept"),
            ("particles_with", "data"),
            ("particle_layers", "data"),
            ("particles_reported_with", "data"),
            ("layers", "swept"),
            ("pictures", "swept"),
            // `WAIT` asks only a sync when the shelf is ready (`pending_pictures`):
            // equal text either way, asserted in the option sweep; the selections family registers both.
            ("pictures_with", "data"),
            ("kept", "swept"),
            ("kept_with", "data"),
            // Resolves waiting payloads at sync, after registration: payload bytes only.
            ("sync_pictures", "data"),
            ("register_for", "swept"),
            ("register_cutout_for", "swept"),
            ("glyph_set", "data"),
            ("without_atlas", "data"),
            ("glyph_picture", "asset"),
            ("quad", "query"),
            ("sprite_part", "query"),
            ("watch_glyph_cache", "development"),
            ("watch_glyph_storage", "development"),
            ("watch_glyph_payloads", "development"),
            ("seed_number_metrics", "development"),
            ("seed_particle_sync", "development"),
            ("seed_builtin_advance", "development"),
            ("seed_layer_depth", "development"),
            ("seed_picture_scan", "development"),
            ("picture_work", "development"),
            ("inject", "development"),
        ],
    ),
    (
        "PixelArt",
        "2d",
        &[
            ("new", "swept"),
            ("integer_scale", "swept"),
            ("attach", "swept"),
            ("snapping", "data"),
            ("parallax", "data"),
        ],
    ),
    (
        "Tiles",
        "tiles",
        &[
            ("new", "swept"),
            ("of", "swept"),
            // `WAIT` reaches only `Sprites::kept_with`: as there.
            ("of_with", "data"),
            ("report_index", "query"),
            ("counter", "query"),
            ("seed_forget_removed", "development"),
            ("seed_ignore_alpha", "development"),
            ("seed_ignore_blend", "development"),
            ("seed_layer_depth", "development"),
            ("seed_unscoped", "development"),
            ("seed_retain_slots", "development"),
            ("seed_rebuild_all", "development"),
        ],
    ),
    (
        "Solids",
        "3d",
        &[
            ("new", "swept"),
            ("lamps", "swept"),
            ("local_shadows", "swept"),
            ("shadows", "probed"),
            ("panes", "swept"),
            ("glows", "swept"),
            // The selections family registers both choices across the other solids axes.
            ("effects", "swept"),
            ("effects_without_patterns", "probed"),
            ("diffuse_bounce", "swept"),
            ("no_sky", "data"),
            ("cloud_shadow", "swept"),
            ("translucency", "swept"),
            ("dither_discard", "swept"),
            ("ibl", "swept"),
            ("mip_lod_bias", "swept"),
            ("anisotropy", "data"),
            ("models", "swept"),
            // The selections family sweeps animation with and without sockets.
            ("animated_models", "swept"),
            // The selections family's socketed animation choice, crossed with its lamp axis.
            ("socket_models", "swept"),
            ("socket_lamps", "swept"),
            ("shape", "data"),
            ("cull", "data"),
            ("cull_cell", "data"),
            ("material", "data"),
            ("fitted", "query"),
            ("kept", "query"),
            ("visits", "query"),
            ("local_shadow_work", "query"),
            ("cluster_work", "development"),
            ("clear_cluster_work", "development"),
            ("cluster_seed", "development"),
            ("local_shadow_seed", "development"),
            ("inject", "development"),
            ("inject_shadow_quality", "development"),
        ],
    ),
    ("Particles3D", "3d", &[("new", "native-plant-life")]),
    (
        "Shadows",
        "3d",
        &[
            ("new", "swept"),
            ("cascades", "probed"),
            ("size", "data"),
            ("distance", "data"),
            ("filter_radius", "data"),
            ("quality", "swept"),
        ],
    ),
    (
        "ModelAssets",
        "3d",
        &[
            ("new", "probed"),
            ("with_capabilities", "data"),
            ("work", "query"),
            ("ready", "query"),
            ("group", "query"),
            ("socket", "query"),
        ],
    ),
    (
        "Post",
        "post",
        &[
            ("new", "swept"),
            ("effect", "swept"),
            ("declare", "swept"),
            ("registered", "swept"),
            ("builtins", "swept"),
            ("lit", "swept"),
            ("seeded", "development"),
        ],
    ),
    (
        "Meshes",
        "mesh",
        &[
            ("new", "swept"),
            ("linear", "swept"),
            ("model", "data"),
            ("inject", "development"),
        ],
    ),
];

/// The public methods of `ty`'s inherent impl blocks in `source`, at any depth: a
/// block a macro writes for each of a type's modes (`impl $($generic)* Solids<$mode>`)
/// as well as one at the top.
pub fn methods_in(source: &str, ty: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside: Option<usize> = None;
    for line in source.lines() {
        let text = line.trim_start();
        let indent = line.len() - text.len();
        if let Some(open) = inside {
            if indent == open && text.starts_with('}') {
                inside = None;
            } else if let Some(rest) = line
                .strip_prefix(&" ".repeat(open + 4))
                .and_then(|l| l.strip_prefix("pub fn "))
            {
                let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
                names.push(rest[..end.unwrap_or(rest.len())].to_string());
            }
            continue;
        }
        if text.starts_with("impl") && text.ends_with('{') && !text.contains(" for ") {
            let head = text.trim_end_matches('{').trim_end();
            let last = head.split_whitespace().last().unwrap_or("");
            let last = last.strip_prefix("crate::").unwrap_or(last);
            if last.split('<').next() == Some(ty) {
                inside = Some(indent);
            }
        }
    }
    names
}

/// The sources of a crate under the game workspace.
pub fn read(dir: &str) -> Vec<String> {
    fn walk(path: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&Path::new("../..").join(dir).join("src"), &mut files);
    files.sort();
    files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect()
}

/// Every unclassified and every absent method, in one refusal.
pub fn check(read: impl Fn(&str) -> Vec<String>) -> Result<(), String> {
    let mut failures = Vec::new();
    for (ty, dir, recorded) in TYPES {
        let sources = read(dir);
        let mut found = sources
            .iter()
            .flat_map(|s| methods_in(s, ty))
            .collect::<Vec<_>>();
        found.sort();
        found.dedup();
        for name in &found {
            if !recorded.iter().any(|(n, _)| n == name) {
                failures.push(format!("{ty}::{name} is unclassified"));
            }
        }
        for (name, _) in *recorded {
            if !found.iter().any(|n| n == name) {
                failures.push(format!("{ty}::{name} is no longer public"));
            }
        }
    }
    match failures.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "{}; fix: sweep, probe or classify each in game/tools/gpu-census/tests/corpus/axes.rs",
            failures.join("; ")
        )),
    }
}
