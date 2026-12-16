//! Every shader the engine creates has the key of the text it assembles (LLP 1187
//! D3): over every game and fixture the census registers, each creation's selection
//! names one text, and a session with the table from selection to key installed
//! creates each module by the key of exactly the text a session without it sends.
use super::source;
use exact_game_render_core::{PIXEL_CLEAR, Row, Selection, ShaderKeys, TableBuilder};
use exact_gpu_bake::{check_render_entries, reflect_wgsl, shader_key};
use exact_gpu_device::{Command, Frame, decode};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path, process::Command as Process};

/// What the check counted, and every failure it saw.
#[derive(Default, Debug)]
pub struct Counts {
    pub creations: usize,
    pub registrations: usize,
    pub selections: usize,
    pub texts: usize,
    pub failures: Vec<String>,
}

/// A case's selections as the capture writes them (`fixtures/frame.rs`): a
/// little-endian u32 count, then for each module a byte, 0 for text with no
/// selection and 1 for one, and for one the name's length and bytes, the word
/// count and the words, each a little-endian u32.
pub fn read_selections(bytes: &[u8]) -> Result<Vec<Option<Selection>>, String> {
    let mut at = bytes;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let (head, rest) = at
            .split_at_checked(n)
            .ok_or("a truncated selections record")?;
        at = rest;
        Ok(head)
    };
    let word = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("four bytes"));
    let count = word(take(4)?);
    let mut out = Vec::new();
    for _ in 0..count {
        match take(1)?[0] {
            0 => out.push(None),
            1 => {
                let length = word(take(4)?) as usize;
                let name = String::from_utf8(take(length)?.to_vec()).map_err(|e| e.to_string())?;
                let n = word(take(4)?) as usize;
                let len = n.checked_mul(4).ok_or("a truncated selections record")?;
                let (words, _) = take(len)?.as_chunks::<4>();
                let words = words.iter().copied().map(u32::from_le_bytes).collect();
                out.push(Some(Selection { name, words }));
            }
            tag => return Err(format!("a selection tagged {tag}")),
        }
    }
    match take(1) {
        Err(_) => Ok(out),
        Ok(_) => Err("bytes past the selections record".into()),
    }
}

/// The record `read_selections` reads.
pub fn write_selections(recorded: &[Option<Selection>]) -> Vec<u8> {
    let mut out = (recorded.len() as u32).to_le_bytes().to_vec();
    for s in recorded {
        let Some(s) = s else {
            out.push(0);
            continue;
        };
        out.push(1);
        out.extend((s.name.len() as u32).to_le_bytes());
        out.extend(s.name.as_bytes());
        out.extend((s.words.len() as u32).to_le_bytes());
        s.words.iter().for_each(|w| out.extend(w.to_le_bytes()));
    }
    out
}

fn selections(dir: &Path, case: &str) -> Result<Vec<Option<Selection>>, String> {
    let path = dir.join(format!("{case}.selections"));
    let bytes = fs::read(&path).map_err(|e| format!("{case}: {e}"))?;
    read_selections(&bytes).map_err(|e| format!("{case}: {e}"))
}

/// A selection as a failure names it.
fn line(s: &Option<Selection>) -> String {
    match s {
        Some(s) => format!("{} {:?}", s.name, s.words),
        None => "no selection".into(),
    }
}

fn texts(frame: &Frame) -> Vec<&str> {
    frame
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::CreateShaderModule(_, code, _) => Some(source(frame, *code)),
            _ => None,
        })
        .collect()
}

/// Reads each case's text frame and selections from `dir`, and the table they make.
fn table(dir: &Path, counts: &mut Counts) -> BTreeMap<Selection, (Row, String)> {
    let mut table: BTreeMap<Selection, (Row, String)> = BTreeMap::new();
    let mut texts_seen = BTreeSet::new();
    for case in cases(dir, "frame") {
        let frame = decode(&fs::read(dir.join(format!("{case}.frame"))).unwrap()).unwrap();
        let lines = selections(dir, &case).unwrap();
        let names = fs::read_to_string(dir.join(format!("{case}.names"))).unwrap();
        let texts = texts(&frame);
        counts.creations += texts.len();
        counts.registrations += names.lines().filter(|n| *n != "pixel-clear").count();
        if lines.len() != texts.len() {
            counts.failures.push(format!(
                "{case}: {} selections for {} creations",
                lines.len(),
                texts.len()
            ));
            continue;
        }
        for (recorded, text) in lines.into_iter().zip(texts) {
            texts_seen.insert(text.to_string());
            let line = line(&recorded);
            let Some(selection) = recorded else {
                counts
                    .failures
                    .push(format!("{case}: a module has no selection"));
                continue;
            };
            let key = shader_key(text).unwrap();
            match table.get(&selection) {
                Some((row, _)) if row.key != key => counts.failures.push(format!(
                    "{case}: {line} selects two texts; fix: record what selects the text"
                )),
                Some(_) => (),
                None => {
                    table.insert(selection, (Row::new(key, text), case.clone()));
                }
            }
        }
    }
    counts.selections = table.len();
    counts.texts = texts_seen.len();
    if counts.texts != counts.selections && counts.failures.is_empty() {
        // Two selections may name one text (a renderer's options that leave it alone).
        println!(
            "{} selections name {} texts",
            counts.selections, counts.texts
        );
    }
    table
}

fn cases(dir: &Path, extension: &str) -> Vec<String> {
    let mut cases = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_string())
        .collect::<Vec<_>>();
    cases.sort();
    cases
}

pub fn record(dir: &Path, keyed: bool) {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut p = Process::new("bun");
    p.arg("fixtures/record.mjs").arg(dir).arg(profile);
    if keyed {
        p.arg("keyed");
    }
    assert!(
        p.status().unwrap().success(),
        "game workspace fixture capture failed"
    );
}

/// Runs every census guest twice: from text, then with the table installed.
///
/// `seed` alters the table before the keyed run, as a stale bundle would hold it:
/// the key of the first selection of the case it names is replaced by another's,
/// which every case that registers that selection then sends.
pub fn check(dir: &Path, seed: Option<&str>) -> Counts {
    let mut counts = Counts::default();
    record(dir, false);
    let table = table(dir, &mut counts);
    let mut keys = ShaderKeys(
        table
            .iter()
            .map(|(s, (row, _))| (s.clone(), *row))
            .collect(),
    );
    if let Some(case) = seed {
        let selection = selections(dir, case).unwrap().remove(0).unwrap();
        let row = keys.0[&selection];
        let other = table.values().map(|(r, _)| r.key).find(|k| *k != row.key);
        keys.0.insert(
            selection,
            Row {
                key: other.unwrap(),
                ..row
            },
        );
    }
    fs::write(dir.join("keys.table"), keys.encode()).unwrap();
    record(dir, true);
    for case in cases(dir, "refused") {
        let refusal = fs::read_to_string(dir.join(format!("{case}.refused"))).unwrap();
        counts.failures.push(format!("{case}: refused: {refusal}"));
    }
    for case in cases(dir, "frame") {
        let text = decode(&fs::read(dir.join(format!("{case}.frame"))).unwrap()).unwrap();
        let Ok(keyed) = fs::read(dir.join(format!("{case}.keyed"))) else {
            if !dir.join(format!("{case}.refused")).exists() {
                counts
                    .failures
                    .push(format!("{case}: no keyed frame was written"));
            }
            continue;
        };
        let keyed = decode(&keyed).unwrap();
        let wanted = texts(&text)
            .into_iter()
            .map(|t| shader_key(t).unwrap())
            .collect::<Vec<_>>();
        let (mut sent, mut sources) = (Vec::new(), 0);
        for c in &keyed.commands {
            match c {
                Command::CreateBakedShaderModule(_, key, _) => sent.push(*key),
                Command::CreateShaderModule(..) => sources += 1,
                _ => (),
            }
        }
        if sources > 0 || sent != wanted {
            counts.failures.push(format!(
                "{case}: the keyed session sent {sources} texts and {} keys, {} of {} the keys of \
                 the texts a session without keys sends",
                sent.len(),
                sent.iter().zip(&wanted).filter(|(a, b)| a == b).count(),
                wanted.len()
            ));
        }
    }
    counts
}

/// One game's bundle as its build makes it, and what it was made from.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub struct Bundle {
    pub game: String,
    pub bytes: Vec<u8>,
    pub rows: ShaderKeys,
    pub pairs: BTreeSet<(exact_gpu_device::ShaderKey, [u8; 32])>,
    pub baked: std::time::Duration,
    /// The text of each module the game's requests name.
    pub texts: Vec<String>,
}

/// What a game's bundle is made from: each module's text and vertex layouts, in
/// the order its cases create them.
pub type Requests = Vec<(String, Vec<exact_gpu_device::VertexLayout>)>;

/// Each game's rows and requests, from the census's captures in `dir`, starting
/// from the classified games (`fixtures/places.mjs`): each case's `.games` names
/// the games that register its producers, and `empty.games` those that register
/// none, each of which has a bundle of no rows. Every other game's case must have
/// a readable capture. Rows are inserted once (`TableBuilder`): one selection with
/// two texts is refused, naming both cases. A case whose producers attach pixel
/// views has the pixel clear's modules captured beside it (`<case>.clear`).
pub fn gather(dir: &Path) -> Result<BTreeMap<String, (ShaderKeys, Requests)>, Vec<String>> {
    let mut failures = Vec::new();
    let mut games: BTreeMap<String, (TableBuilder, Requests)> = BTreeMap::new();
    let empty = fs::read_to_string(dir.join("empty.games"))
        .map_err(|e| vec![format!("the classified empty games: {e}")])?;
    for game in empty.lines().filter(|g| !g.is_empty()) {
        games.entry(game.to_string()).or_default();
    }
    for case in cases(dir, "games").into_iter().filter(|c| c != "empty") {
        let labels = fs::read_to_string(dir.join(format!("{case}.games"))).unwrap();
        let labels = labels.lines().filter(|g| !g.is_empty()).collect::<Vec<_>>();
        let read = |extension: &str| fs::read(dir.join(format!("{case}.{extension}")));
        let Ok(bytes) = read("frame") else {
            failures.push(format!(
                "{}: the capture of its case {case} is missing; fix: register its producers \
                 in the census guest, or classify it as registering none",
                labels.join(", ")
            ));
            continue;
        };
        let mut rows = TableBuilder::default();
        let mut requests = Vec::new();
        match selections(dir, &case) {
            Ok(s) => failures.extend(capture(&bytes, s, &case, false, &mut rows, &mut requests)),
            Err(e) => failures.push(e),
        }
        if let Ok(clear) = read("clear") {
            let named = fs::read_to_string(dir.join(format!("{case}.clear.names"))).unwrap();
            let pixel = Selection {
                name: PIXEL_CLEAR.into(),
                words: Vec::new(),
            };
            let s = named
                .lines()
                .map(|n| (n == PIXEL_CLEAR).then(|| pixel.clone()));
            let from = format!("{case}'s pixel clear");
            let s = s.collect();
            failures.extend(capture(&clear, s, &from, true, &mut rows, &mut requests));
        }
        for game in labels {
            let (table, all) = games.entry(game.to_string()).or_default();
            if let Err(e) = table.merge(&rows.clone().table(), &case) {
                failures.extend(e);
            }
            all.extend(requests.iter().cloned());
        }
    }
    let games = games
        .into_iter()
        .map(|(game, (rows, requests))| (game, (rows.table(), requests)))
        .collect();
    failures.is_empty().then_some(games).ok_or(failures)
}

/// One capture's rows, each module's under its selection, and its requests: each
/// refusal. With `only` set, a module with no selection is the capturing
/// renderer's own and is left out with its pipelines: the pixel clear's capture.
fn capture(
    bytes: &[u8],
    selections: Vec<Option<Selection>>,
    from: &str,
    only: bool,
    rows: &mut TableBuilder,
    requests: &mut Requests,
) -> Vec<String> {
    let mut failures = Vec::new();
    let frame = decode(bytes).unwrap();
    let (mut modules, mut seen) = (BTreeMap::new(), 0);
    for c in &frame.commands {
        match c {
            Command::CreateShaderModule(h, code, _) => {
                let text = source(&frame, *code).to_string();
                let at = seen;
                seen += 1;
                let Some(selection) = selections.get(at).cloned().flatten() else {
                    if !only {
                        failures.push(format!(
                            "{from}: module {at} has no selection; fix: record what selects its text"
                        ));
                    }
                    continue;
                };
                let (key, reflection) = reflect_wgsl(&text).unwrap();
                failures.extend(rows.insert(selection, Row::new(key, &text), from).err());
                modules.insert(*h, (text, reflection));
            }
            Command::CreateRenderPipeline(_, desc) => {
                if let Some((text, reflection)) = modules.get(&desc.shader) {
                    match check_render_entries(reflection, &frame, desc) {
                        Ok(()) => requests.push((text.clone(), desc.vertices.clone())),
                        Err(e) => failures.push(format!("{from}: {e}")),
                    }
                } else if !only {
                    failures.push(format!("{from}: pipeline references an unknown shader"));
                }
            }
            _ => (),
        }
    }
    failures
}

#[test]
fn a_captured_pipeline_cannot_name_the_wrong_stage_for_a_known_layout() {
    use exact_gpu_device::{Format, encode};
    let mut frame = super::mount_tests::first_frame(&Format::Rgba8Unorm);
    let check = |frame: &Frame| {
        let selection = Selection {
            name: "test".into(),
            words: vec![],
        };
        capture(
            &encode(frame),
            vec![Some(selection)],
            "test",
            false,
            &mut TableBuilder::default(),
            &mut Vec::new(),
        )
    };
    assert!(check(&frame).is_empty());
    let pipeline = frame
        .commands
        .iter_mut()
        .find_map(|command| match command {
            Command::CreateRenderPipeline(_, desc) if desc.fragment_entry.is_some() => Some(desc),
            _ => None,
        })
        .unwrap();
    pipeline.vertex_entry = pipeline.fragment_entry.unwrap();
    let errors = check(&frame);
    assert!(
        errors.iter().any(|e| e.contains("Vertex entry `f`")),
        "{errors:?}"
    );
}

/// Each game's bundle, from what `gather` reads in `dir`, then the manifest
/// `bake_game` writes for the modules and vertex layouts its cases create: Metal's
/// on a Mac, Vulkan's on Linux.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn bundles(dir: &Path) -> Result<Vec<Bundle>, Vec<String>> {
    use exact_gpu_bake::{GameShaderLedger, GameTarget, ShaderRequest, bake_game};
    use exact_gpu_manifest::{sha256, vertex_layouts_digest};
    let games = gather(dir)?;
    #[cfg(target_os = "macos")]
    let target = GameTarget::Metal(
        exact_gpu_manifest::MetalTarget::MacOs,
        exact_gpu_manifest::MetalMathMode::DefaultFast,
    );
    #[cfg(target_os = "linux")]
    let target = GameTarget::Vulkan(crate::native::validator());
    let mut out = Vec::new();
    let mut failures = Vec::new();
    for (game, (rows, requests)) in &games {
        let ledger: GameShaderLedger<'_> = [(
            game.as_str(),
            requests
                .iter()
                .map(|(text, vertices)| ShaderRequest {
                    source_sha256: sha256(text.as_bytes()),
                    wgsl: text,
                    vertices,
                })
                .collect(),
        )]
        .into();
        let start = std::time::Instant::now();
        let manifest = match bake_game(&ledger, game, &target) {
            Ok(m) => m,
            Err(e) => {
                failures.push(format!("{game}: {e}"));
                continue;
            }
        };
        let baked = start.elapsed();
        let pairs = requests
            .iter()
            .map(|(t, v)| (shader_key(t).unwrap(), vertex_layouts_digest(v)))
            .collect();
        let bytes = [rows.encode(), manifest].concat();
        let (game, rows) = (game.clone(), rows.clone());
        let texts = requests.iter().map(|(t, _)| t.clone()).collect();
        out.push(Bundle {
            game,
            bytes,
            rows,
            pairs,
            baked,
            texts,
        });
    }
    // The bundles are exactly the classified games, each once.
    let mut classified = BTreeSet::new();
    for case in cases(dir, "games") {
        let labels = fs::read_to_string(dir.join(format!("{case}.games"))).unwrap();
        classified.extend(labels.lines().filter(|g| !g.is_empty()).map(str::to_string));
    }
    let made = out.iter().map(|b| b.game.clone()).collect::<BTreeSet<_>>();
    if made != classified || made.len() != out.len() {
        failures.push(format!(
            "the bundles {made:?} are not the classified games {classified:?}"
        ));
    }
    failures.is_empty().then_some(out).ok_or(failures)
}

/// Verifies every bundle, and only when all pass writes each as
/// `<dir>/<game>.shaders`, through a temporary sibling renamed over it: a refresh
/// that fails leaves every file as it was. Gives every verification failure.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn keep(dir: &Path, bundles: &[Bundle]) -> Result<(), Vec<String>> {
    let failures = bundles.iter().filter_map(|b| verify(b).err());
    let failures = failures.collect::<Vec<_>>();
    if !failures.is_empty() {
        return Err(failures);
    }
    fs::create_dir_all(dir).map_err(|e| vec![e.to_string()])?;
    for b in bundles {
        let kept = dir.join(format!("{}.shaders", b.game));
        let temporary = dir.join(format!(".{}.shaders.{}", b.game, std::process::id()));
        let written = fs::write(&temporary, &b.bytes).and_then(|()| fs::rename(&temporary, &kept));
        written.map_err(|e| vec![format!("{}: {e}", kept.display())])?;
    }
    Ok(())
}

/// A bundle holds its game's rows and exactly its module and layout pairs.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn verify(b: &Bundle) -> Result<(), String> {
    let (rows, manifest) = ShaderKeys::decode(&b.bytes)?;
    if rows != b.rows {
        return Err(format!(
            "{}: the bundle's table is not the game's rows",
            b.game
        ));
    }
    #[cfg(target_os = "macos")]
    let found = exact_gpu_manifest::decode_metal_manifest(manifest)?
        .iter()
        .map(|e| (e.key, e.vertex_layouts_hash))
        .collect::<BTreeSet<_>>();
    #[cfg(target_os = "linux")]
    let found = exact_gpu_manifest::decode_vulkan_manifest(manifest)?
        .iter()
        .flat_map(|e| e.vertex_layouts.iter().map(|v| (e.reflection.key, *v)))
        .collect::<BTreeSet<_>>();
    let keys = rows.0.values().map(|r| r.key).collect::<BTreeSet<_>>();
    let made = found.iter().map(|(k, _)| *k).collect::<BTreeSet<_>>();
    if found != b.pairs || !made.is_subset(&keys) {
        return Err(format!(
            "{}: the manifest holds {} pairs of {} requested, over keys the table does not \
             name: {}",
            b.game,
            found.len(),
            b.pairs.len(),
            made.difference(&keys).count()
        ));
    }
    Ok(())
}

/// Runs each game's census case with the game's own table installed, the table of
/// its bundle: `<dir>/<game>.table` for each bundle.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn record_games(dir: &Path, bundles: &[Bundle]) {
    let tables = dir.join("tables");
    fs::create_dir_all(&tables).unwrap();
    for b in bundles {
        let (rows, _) = ShaderKeys::decode(&b.bytes).unwrap();
        fs::write(tables.join(format!("{}.table", b.game)), rows.encode()).unwrap();
    }
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let status = Process::new("bun")
        .arg("fixtures/record.mjs")
        .args([dir, Path::new(profile), Path::new("games"), &tables])
        .status()
        .unwrap();
    assert!(status.success(), "the games' keyed capture failed");
}

/// Each game's first frame from its own bundle, a launch on the mount its case's
/// capture states, makes the pipelines that mount's sets hold for the game and no
/// other: each failure, by game. A game that registers no producer has no frame.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn launches(dir: &Path, bundles: &[Bundle], census: &super::Census) -> Vec<String> {
    use super::mounts::{name, prepares, stated};
    let mut failures = Vec::new();
    let keyed = cases(dir, "keyed");
    for b in bundles {
        let suffix = format!(".{}", b.game);
        let Some(case) = keyed.iter().find_map(|k| k.strip_suffix(&suffix)) else {
            if !b.rows.0.is_empty() {
                failures.push(format!("{}: no launch from its own bundle", b.game));
            }
            continue;
        };
        let frame = fs::read(dir.join(format!("{case}{suffix}.keyed"))).unwrap();
        let frame = decode(&frame).unwrap();
        let mount = fs::read_to_string(dir.join(format!("{case}.mount"))).unwrap_or_default();
        let made = stated(case, &mount).and_then(|m| {
            let count = prepares(&b.game, &m, &frame, &census.prepared(&b.game, &m))?;
            Ok(format!(
                "{}\t{count} pipelines on a {} mount",
                b.game,
                name(&m)
            ))
        });
        match made {
            Ok(line) => println!("{line}"),
            Err(e) => failures.push(e),
        }
    }
    failures
}

/// Every game installs its own bundle on its own renderer, and its first frame's
/// modules and pipelines are created from that bundle on the native executor
/// with its manifest registered: each failure, by game.
#[cfg(target_os = "macos")]
pub fn installs(dir: &Path, bundles: &[Bundle]) -> Vec<String> {
    use exact_gpu_device::{Capabilities, Device, ReplyBody, SubmissionId};
    let mut failures = Vec::new();
    for b in bundles {
        let suffix = format!(".{}.keyed", b.game);
        let refused = format!(".{}.refused", b.game);
        let mut found = None;
        for f in fs::read_dir(dir).unwrap() {
            let name = f.unwrap().file_name().into_string().unwrap();
            if name.ends_with(&refused) {
                let why = fs::read_to_string(dir.join(&name)).unwrap();
                failures.push(format!("{}: its own bundle is refused: {why}", b.game));
            } else if name.ends_with(&suffix) {
                found = Some(name);
            }
        }
        // A game that registers no producer has no case and no frame: its bundle
        // of no rows registers on the device and is installed on no renderer.
        let frame = match found {
            Some(name) => decode(&fs::read(dir.join(name)).unwrap()).unwrap(),
            None if b.rows.0.is_empty() => Frame {
                commands: Vec::new(),
                bytes: Vec::new(),
            },
            None => {
                let named = format!("{}: ", b.game);
                if !failures.iter().any(|f| f.starts_with(&named)) {
                    failures.push(format!("{}: no frame from its own bundle", b.game));
                }
                continue;
            }
        };
        let mut made = frame.clone();
        made.commands.retain(|c| {
            matches!(
                c,
                Command::CreateBakedShaderModule(..)
                    | Command::CreateBindGroupLayout(..)
                    | Command::CreatePipelineLayout(..)
                    | Command::CreateRenderPipeline(..)
            )
        });
        let (_, manifest) = ShaderKeys::decode(&b.bytes).unwrap();
        let created = (|| -> Result<(), String> {
            let mut metal = exact_gpu_metal::MetalDevice::new(Capabilities::BASE_INSTANCE)?;
            metal.register_shaders(exact_gpu_manifest::decode_metal_manifest(manifest)?)?;
            metal.submit(SubmissionId(1), &made);
            let start = std::time::Instant::now();
            loop {
                for reply in metal.poll() {
                    match reply.body {
                        ReplyBody::Committed => return Ok(()),
                        ReplyBody::Refused(r) => {
                            return Err(format!("command {}: {}", r.command_index, r.reason));
                        }
                        ReplyBody::Fault { reason, .. } => return Err(reason),
                        _ => (),
                    }
                }
                if start.elapsed() > std::time::Duration::from_secs(30) {
                    return Err("the submission timed out".into());
                }
                std::thread::yield_now();
            }
        })();
        if let Err(e) = created {
            failures.push(format!("{}: its first frame on Metal: {e}", b.game));
        }
    }
    failures
}
