//! `scene-check <description> <content dir> [--bake <bundle>] [--looks <part>] [--assets <assets
//! dir> <out dir>]`: checks every `.scene` file of a directory against an
//! authoring description, prints every refusal, and exits with 1 when there is
//! one and 2 when it could not read its inputs; with `--bake`, makes the bundle,
//! and with `--assets`, checks the game's declared assets and the handles its
//! scenes and tables name against the files and bakes them (LLP 1183.006).
//! With `--no-assets`, refuses any handle that would need a file.
//! Nothing is written unless every check of both passes: then the bundle and
//! its digest, `<bundle>.keys` beside it with its key texts, and the assets'
//! out directory.

use crate::{bake, check, Desc, Diagnostic, PartKind, Pos, Seed, Seeds, Verdict};
use exact_game_asset_bake::{prepare_dir, write_dir, Named, Prepared};
use exact_game_core::data::{encode, Hasher};
use std::path::Path;

const USAGE: &str = "usage: scene-check <description> <content dir> [--bake <bundle>] [--looks <part>] [--look-rust <source> --look-package <package>] [--assets <assets dir> <out dir> | --no-assets], or scene-check --resident";

/// Runs the command on its arguments, and gives its exit code. With
/// `--resident` alone it answers requests on its input until it ends
/// ([`crate::resident`]).
pub fn command(args: &[String]) -> u8 {
    if args == ["--resident"] {
        return crate::resident(std::io::stdin().lock(), std::io::stdout().lock());
    }
    run(args, Seeds::default(), &mut |_| {})
}

/// [`command`] with a seeded failure.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn command_seeded(args: &[String], seed: Seed) -> u8 {
    run(args, Seeds(Some(seed)), &mut |_| {})
}

/// [`command`], running `between` after each bundle output is staged and after
/// each is renamed into place.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn command_between(args: &[String], between: &mut dyn FnMut(&Path)) -> u8 {
    run(args, Seeds::default(), between)
}

/// [`command_between`] with a seeded failure.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn command_seeded_between(args: &[String], seed: Seed, between: &mut dyn FnMut(&Path)) -> u8 {
    run(args, Seeds(Some(seed)), between)
}

/// A bundle made and not yet written: its path, bytes, key texts and digest.
struct Bundle {
    out: String,
    bytes: Vec<u8>,
    keys: Vec<u8>,
    digest: u64,
}

/// A bundle whose two outputs have been admitted and written to temporary
/// files, or the direct-write seed retained for its refusal.
enum Staged {
    Files(
        Bundle,
        Option<std::path::PathBuf>,
        Vec<(std::path::PathBuf, String)>,
    ),
    Direct(Bundle),
}

fn run(args: &[String], seeds: Seeds, between: &mut dyn FnMut(&Path)) -> u8 {
    let (mut out, mut looks, mut rust, mut assets, mut bad) =
        (None, None, None, None, args.len() < 2);
    let mut package = None;
    let mut no_assets = false;
    let mut rest = args.iter().skip(2);
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--look-package" => (package, bad) = (rest.next(), bad || package.is_some()),
            "--look-rust" => (rust, bad) = (rest.next(), bad || rust.is_some()),
            "--looks" => (looks, bad) = (rest.next(), bad || looks.is_some()),
            "--bake" => (out, bad) = (rest.next(), bad || out.is_some()),
            "--assets" => assets = rest.next().zip(rest.next()),
            "--no-assets" if !no_assets => no_assets = true,
            _ => bad = true,
        }
    }
    let wanted = |flag: &str, given: bool| !args.iter().any(|a| a == flag) || given;
    if bad
        || (no_assets && assets.is_some())
        || rust.is_some() != package.is_some()
        || !wanted("--bake", out.is_some())
        || !wanted("--looks", looks.is_some())
        || !wanted("--look-rust", rust.is_some())
        || !wanted("--assets", assets.is_some())
    {
        eprintln!("{USAGE}");
        return 2;
    }
    let (description, dir) = (&args[0], &args[1]);
    let bytes = match std::fs::read(description) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("{description}: {e}");
            return 2;
        }
    };
    let desc = match Desc::read(&bytes) {
        Ok(desc) => desc,
        Err(fault) => {
            let (file, pos) = (description.clone(), Pos { line: 1, col: 1 });
            println!("{}", Diagnostic { file, pos, fault });
            return 1;
        }
    };
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("{dir}: {e}");
            return 2;
        }
    };
    let injected = seeds
        .has(Seed::DirectoryEntryError)
        .then(|| Err(std::io::Error::other("seeded directory entry error")));
    for entry in entries.chain(injected) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                eprintln!("{dir}: {e}");
                return 2;
            }
        };
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "scene") {
            match std::fs::read_to_string(&path) {
                Ok(text) => files.push((path.display().to_string(), text)),
                Err(e) => {
                    eprintln!("{}: {e}", path.display());
                    return 2;
                }
            }
        }
    }
    let verdict = check(&desc, &files);
    if no_assets && verdict.diagnostics.is_empty() {
        let handles = verdict
            .assets
            .iter()
            .map(|h| (&h.file, h.pos.line, &h.path));
        let declared = desc
            .description
            .assets
            .iter()
            .filter(|a| !a.code)
            .map(|a| (&a.file, a.line, &a.path));
        if let Some((file, line, path)) = handles.chain(declared).next() {
            eprintln!("{file}:{line}: `{path}` requires an asset directory. To fix this, set assets in page.mjs or pass --assets <assets dir> <out dir>.");
            return 1;
        }
    }
    if looks.or(rust).is_some() && verdict.diagnostics.is_empty() {
        if let Err(why) = crate::look_part(&desc, &verdict) {
            eprintln!("{why}");
            return 1;
        }
    }
    let early = seeds.has(Seed::WrittenBeforeChecked);
    let mut refused = !verdict.diagnostics.is_empty();
    let mut bundle = None;
    if let Some(out) = out.filter(|_| !refused) {
        match bake(&desc, &verdict) {
            Ok(b) => bundle = Some(made(out, &verdict, encode(&b))),
            Err(why) => (println!("{out}: {why}"), refused = true).1,
        }
    }
    if early {
        if let Some(code) = bundle.take().and_then(|b| locked_bundle(b, seeds, between)) {
            return code;
        }
    }
    let mut prepared = None;
    if let Some((from, to)) = assets {
        match prepare_assets(&desc, &verdict, from, to) {
            Ok(p) if early => drop(write_assets(to, p)),
            Ok(p) => prepared = Some((to, p)),
            Err(refusals) => {
                (
                    refusals.iter().for_each(|r| println!("{r}")),
                    refused = true,
                )
                    .1
            }
        }
    }
    if refused {
        if !verdict.diagnostics.is_empty() {
            println!("{}", verdict.report());
        }
        return 1;
    }
    let (_bundle_lock, staging) = match bundle.as_ref() {
        Some(bundle) => match lock_bundle(&bundle.out, seeds) {
            Ok(lock) => lock,
            Err(e) => {
                eprintln!("{e}");
                return 2;
            }
        },
        None => (None, None),
    };
    let late_stage = seeds.has(Seed::AssetsBeforeSceneStage);
    let mut staged = if late_stage {
        None
    } else {
        match bundle
            .take()
            .map(|b| stage_bundle(b, seeds, staging.as_deref(), between))
        {
            Some(Ok(staged)) => Some(staged),
            Some(Err(())) => return 2,
            None => None,
        }
    };
    let assets_published = prepared.is_some();
    if let Some((to, prepared)) = prepared {
        if let Some(code) = write_assets(to, prepared) {
            return code;
        }
    }
    if late_stage {
        staged = match bundle
            .take()
            .map(|b| stage_bundle(b, seeds, staging.as_deref(), between))
        {
            Some(Ok(staged)) => Some(staged),
            Some(Err(())) => return 2,
            None => None,
        };
    }
    if let Some(code) = staged.and_then(|b| publish_bundle(b, assets_published, between)) {
        return code;
    }
    if let Some(path) = rust {
        if let Err(error) = crate::look_rust(&desc, &verdict, package.unwrap()).and_then(|text| {
            // Cargo tracks the modification time of this include! input.
            if Path::new(path).is_file()
                && std::fs::read_to_string(path).is_ok_and(|old| old == text)
            {
                return Ok(());
            }
            std::fs::write(path, text).map_err(|e| e.to_string())
        }) {
            eprintln!("{path}: {error}");
            return 2;
        }
    }
    if let Some(path) = looks {
        if let Err(error) = crate::look_part(&desc, &verdict)
            .and_then(|part| std::fs::write(path, encode(&part)).map_err(|e| e.to_string()))
        {
            eprintln!("{path}: {error}");
            return 2;
        }
    }
    println!(
        "{} files checked against description {:#018x}: no refusal",
        files.len(),
        verdict.digest
    );
    0
}

/// The bundle's bytes and its key texts, beside it and out of its digest
/// (LLP 1183.004 K17).
fn made(out: &str, verdict: &Verdict, bytes: Vec<u8>) -> Bundle {
    let texts = verdict.parts.iter().flat_map(|p| match p.kind {
        PartKind::Table => p.rows.iter().map(|(k, _)| k.as_str()).collect(),
        PartKind::Scene => p.paths.iter().map(String::as_str).collect(),
        PartKind::Prefab | PartKind::Looks => Vec::new(),
    });
    let mut hash = Hasher::new();
    hash.bytes(&bytes);
    let digest = hash.finish();
    let keys = exact_game_scene::key_texts(digest, texts);
    Bundle {
        out: out.to_owned(),
        bytes,
        keys,
        digest,
    }
}

/// Writes a bundle and its keys; the exit code where it could not.
fn locked_bundle(bundle: Bundle, seeds: Seeds, between: &mut dyn FnMut(&Path)) -> Option<u8> {
    let (_lock, staging) = match lock_bundle(&bundle.out, seeds) {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("{e}");
            return Some(2);
        }
    };
    let staged = match stage_bundle(bundle, seeds, staging.as_deref(), between) {
        Ok(staged) => staged,
        Err(()) => return Some(2),
    };
    publish_bundle(staged, false, between)
}

/// Takes the bundle's lock until dropped. A second publisher is refused: what
/// it prepared may have been read while the first publisher was replacing it.
fn lock_bundle(
    out: &str,
    seeds: Seeds,
) -> Result<(Option<std::fs::File>, Option<std::path::PathBuf>), String> {
    if seeds.has(Seed::BundleUnlocked) {
        return Ok((None, None));
    }
    let path = format!("{out}.lock");
    let fail = |e: std::io::Error| format!("{path}: {e}");
    let file = std::fs::File::create(&path).map_err(fail)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(format!(
                "{path}: another bake is writing this bundle; bake again once it has finished"
            ))
        }
        Err(std::fs::TryLockError::Error(e)) => return Err(fail(e)),
    }
    let out = Path::new(out);
    let parent = bundle_parent(out, seeds);
    let base = out
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    if seeds.has(Seed::EmptyParentAsIs) {
        std::fs::read_dir(parent).map_err(fail)?;
    }
    if seeds.has(Seed::BroadStagingCleanup) {
        let prefix = format!("{base}.");
        for entry in std::fs::read_dir(parent).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".part") {
                std::fs::remove_file(entry.path()).map_err(fail)?;
            }
        }
    }
    if seeds.has(Seed::StageBesideDestination) {
        return Ok((Some(file), None));
    }
    let staging = parent.join(format!(".{base}.staging"));
    match std::fs::remove_dir_all(&staging) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", staging.display())),
    }
    std::fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    Ok((Some(file), Some(staging)))
}

fn bundle_parent(out: &Path, seeds: Seeds) -> &Path {
    let parent = out.parent().unwrap_or_else(|| Path::new("."));
    if !seeds.has(Seed::EmptyParentAsIs) && parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    }
}

/// Opens a temporary file of this publication's own beside `path`.
fn temporary(
    path: &Path,
    staging: Option<&Path>,
) -> Result<(std::path::PathBuf, std::fs::File), std::io::Error> {
    if let Some(staging) = staging {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".part");
        let part = staging.join(name);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)?;
        return Ok((part, file));
    }
    let mut last = None;
    for slot in 0..1024 {
        let mut part = path.as_os_str().to_owned();
        part.push(format!(".{}-{slot}.part", std::process::id()));
        let part = std::path::PathBuf::from(part);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)
        {
            Ok(file) => return Ok((part, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no temporary file name available")))
}

/// Stages a bundle and its keys under a lock already held by the caller.
fn stage_bundle(
    bundle: Bundle,
    seeds: Seeds,
    staging: Option<&Path>,
    between: &mut dyn FnMut(&Path),
) -> Result<Staged, ()> {
    use std::io::Write;
    if seeds.has(Seed::DirectBundleWrite) {
        return Ok(Staged::Direct(bundle));
    }
    let outputs = [
        (bundle.out.clone(), &bundle.bytes[..]),
        (format!("{}.keys", bundle.out), &bundle.keys[..]),
    ];
    let mut staged = Vec::new();
    for (path, bytes) in outputs {
        let (part, mut file) = match temporary(Path::new(&path), staging) {
            Ok(opened) => opened,
            Err(e) => return stage_failed(&staged, staging, &path, e),
        };
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return stage_failed(&staged, staging, &path, e);
        }
        drop(file);
        between(Path::new(&path));
        if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
            let _ = std::fs::remove_file(&part);
            return stage_failed(
                &staged,
                staging,
                &path,
                std::io::Error::other("destination is a directory"),
            );
        }
        staged.push((part, path));
    }
    Ok(Staged::Files(
        bundle,
        staging.map(Path::to_path_buf),
        staged,
    ))
}

fn stage_failed(
    staged: &[(std::path::PathBuf, String)],
    staging: Option<&Path>,
    path: &str,
    error: std::io::Error,
) -> Result<Staged, ()> {
    staged.iter().for_each(|(part, _)| {
        let _ = std::fs::remove_file(part);
    });
    if let Some(staging) = staging {
        let _ = std::fs::remove_dir(staging);
    }
    eprintln!("{path}: {error}");
    Err(())
}

/// Publishes two staged outputs, calling the boundary after each rename.
fn publish_bundle(
    staged: Staged,
    assets_published: bool,
    between: &mut dyn FnMut(&Path),
) -> Option<u8> {
    use std::io::Write;
    let bundle = match staged {
        Staged::Direct(bundle) => {
            let outputs = [
                (bundle.out.clone(), &bundle.bytes[..]),
                (format!("{}.keys", bundle.out), &bundle.keys[..]),
            ];
            for (index, (path, bytes)) in outputs.into_iter().enumerate() {
                let result = (|| {
                    let mut file = std::fs::File::create(&path)?;
                    between(Path::new(&path));
                    file.write_all(bytes)
                })();
                if let Err(e) = result {
                    publication_failed(&path, e, assets_published, index);
                    return Some(2);
                }
            }
            bundle
        }
        Staged::Files(bundle, staging, files) => {
            for (index, (part, path)) in files.into_iter().enumerate() {
                if let Err(e) = std::fs::rename(&part, &path) {
                    publication_failed(&path, e, assets_published, index);
                    return Some(2);
                }
                between(Path::new(&path));
            }
            if let Some(staging) = staging {
                if let Err(e) = std::fs::remove_dir(&staging) {
                    eprintln!("{}: {e}", staging.display());
                    return Some(2);
                }
            }
            bundle
        }
    };
    println!(
        "bundle {:#018x}, {} bytes",
        bundle.digest,
        bundle.bytes.len()
    );
    None
}

fn publication_failed(path: &str, error: std::io::Error, assets_published: bool, index: usize) {
    eprintln!("{path}: {error}");
    if assets_published && index == 0 {
        eprintln!(
            "publication is incomplete: new assets are on disk; the previous scene and keys remain, or there is no scene on a first bake. Bake again."
        );
    } else if assets_published {
        eprintln!(
            "publication is incomplete: the new scene is on disk with the previous keys, which a reader ignores. Bake again."
        );
    }
}

/// The asset pass: every declared asset and every handle the scenes name,
/// checked against the files and baked, nothing written.
fn prepare_assets(
    desc: &Desc,
    verdict: &Verdict,
    from: &str,
    to: &str,
) -> Result<Prepared, Vec<String>> {
    use exact_game_asset::Kind;
    let named = (verdict.assets.iter())
        .map(|h| Named {
            path: h.path.clone(),
            kind: [Kind::Picture, Kind::Sound][(h.kind == 2) as usize],
            file: h.file.clone(),
            line: h.pos.line,
        })
        .collect();
    let (d, at) = (&desc.description, std::path::Path::new);
    let seeds = exact_game_asset_bake::Seeds::default();
    prepare_dir(at(from), at(to), d.assets.clone(), named, d.hz, seeds)
}

/// Writes a prepared asset bake and reports it; the exit code where it could
/// not.
fn write_assets(to: &str, prepared: Prepared) -> Option<u8> {
    let report = match write_dir(std::path::Path::new(to), prepared) {
        Ok(report) => report,
        Err(errors) => {
            errors.iter().for_each(|e| eprintln!("{e}"));
            return Some(2);
        }
    };
    let b = &report.baked;
    let mut h = Hasher::new();
    h.bytes(&b.facts);
    println!(
        "assets: {} records ({} written, {} decoded), catalogue {} bytes, facts {:#018x}",
        b.records.len(),
        report.written,
        b.work.decoded,
        b.catalogue.len(),
        h.finish()
    );
    b.notes.iter().for_each(|n| println!("{n}"));
    print!("{}", b.ledger);
    None
}
