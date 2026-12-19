//! A qualified origin product links a session archive of its own.

use super::*;
use crate::selection::{OriginArchive, OriginCollection};

pub(super) const RESOURCE: &str = "origin.plan";
const ARCHIVE: &str = "exact_apple_origin";
pub(super) const START: &str = "_exact_apple_origin_start";

/// Both the registry reader and the nested account reader use this archive's code storage.
pub(super) fn select_code(cargo: &mut std::process::Command, paged: bool) {
    cargo.env("EXACT_ORIGIN_CODE", if paged { "paged" } else { "flat" });
}

/// Link the Notebook origin product for SDK qualification and size recording.
#[doc(hidden)]
pub fn build(options: Options) -> Result<Product> {
    if options.reference || options.development {
        return Err("origin qualification requires a release host".into());
    }
    link_notebook(options, BuildAction::LinkOrigin)
}

#[derive(Clone, Copy)]
pub(super) struct Probe<'a> {
    pub name: &'a str,
    pub source: &'a Path,
}

/// Build simulator-only instrumentation with the release flags and a separate bundle identity.
#[doc(hidden)]
pub fn build_probe(name: &str, source: &Path) -> Result<Product> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(
            "choose a nonempty probe name with lowercase letters, digits or hyphens".into(),
        );
    }
    link_notebook(
        Options::release(true),
        BuildAction::LinkOriginProbe(Probe { name, source }),
    )
}

fn link_notebook(options: Options, action: BuildAction<'_>) -> Result<Product> {
    let source = root().join("apps/notes/fixtures/local/app.contract");
    options.link_standalone("notebook", &source, action)
}

/// Build the `exact-apple-origin` staticlib archive for a specific target triple (`aarch64-apple-darwin`
/// on macOS) with the plan's selected scene catalogue (`vectors`, `images`, `native_hints`,
/// `typography`, `scene_admission`) and return its path (`LLP 1252` Slice 2).
#[allow(clippy::too_many_arguments)]
pub fn build_target_origin_archive(
    out: &Path,
    target: &str,
    deployment_target: Option<&str>,
    envelope: &[u8],
    timer: bool,
    catalogue: &str,
    images: bool,
    literal_colours: bool,
) -> Result<(PathBuf, String, String)> {
    build_target_origin_archive_with_options(
        out,
        target,
        deployment_target,
        envelope,
        timer,
        catalogue,
        images,
        literal_colours,
        false,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_target_origin_archive_with_options(
    out: &Path,
    target: &str,
    deployment_target: Option<&str>,
    envelope: &[u8],
    timer: bool,
    catalogue: &str,
    images: bool,
    literal_colours: bool,
    debug_info: bool,
    appkit_host: bool,
) -> Result<(PathBuf, String, String)> {
    let selected = OriginArchive::for_envelope(envelope)?;
    let mut flags = Vec::new();
    catalogue_flags(&mut flags, catalogue, images);
    if literal_colours {
        flags.extend(["--cfg", "exact_no_scene_colours"]);
    }
    if appkit_host {
        flags.extend(["--cfg", "exact_host_appkit"]);
        if flags.contains(&"exact_native") {
            flags.extend(["--cfg", "exact_mac_markdown"]);
        }
    }
    let dir_suffix = if flags.is_empty() && !debug_info {
        String::new()
    } else {
        format!(
            "-{}{}{}{}{}",
            catalogue,
            if images { "-img" } else { "" },
            if literal_colours { "-lit" } else { "" },
            if appkit_host { "-mac" } else { "" },
            if debug_info { "-dbg" } else { "" }
        )
    };
    let private = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET").map(PathBuf::from);
    let mut directory =
        archive_directory(out, private.as_deref(), false, (selected.collection, timer));
    if !dir_suffix.is_empty() {
        let name = directory
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("rust-origin");
        directory.set_file_name(format!("{name}{dir_suffix}"));
    }
    let dir_str = directory
        .to_str()
        .ok_or("the origin output path is not UTF-8")?;
    let mut args = rust_archive_in(target, dir_str, "exact-apple-origin");
    args.extend(strings(selected.collection.features()));
    if timer {
        args.extend(strings(&["--features", "timer"]));
    }
    if debug_info {
        args.push("--config".into());
        args.push("profile.release.debug=\"line-tables-only\"".into());
    }
    push_rustflags(&mut args, &flags);
    args.push("--message-format=json-render-diagnostics".into());
    let mut cargo = catalogue::device_cargo(&root(), Path::new(dir_str), &mut args)?;
    select_code(&mut cargo, selected.paged_code);
    if let Some(deploy) = deployment_target {
        cargo.env("MACOSX_DEPLOYMENT_TARGET", deploy);
    }
    let messages = catalogue::run_recipe_command(&root(), cargo, "cargo", &args)?;
    let archive_path = core_product::artifact_archive(&messages, ARCHIVE)
        .ok_or_else(|| "Cargo reported no origin archive")?;
    let ((reg_h, reg_swift), _) = crate::selection::swift_origin_registry(envelope)?;
    let reg_swift = reg_swift
        .replace("import UIKit\n", "import AppKit\n")
        .replace(
            "extension SessionView { func presentEntries() throws {} }\n",
            "",
        );
    Ok((archive_path, reg_h, reg_swift))
}

/// The archive an origin product links: an account product's own unit in place of the
/// origin archive, so one origin archive carries the session's entries.
pub(super) fn product_archive(
    out: &Path,
    target: &str,
    catalogue: &str,
    piece: &str,
    (probe, origin, timer): (bool, &origin::Origin, bool),
    updates: bool,
) -> Result<PathBuf> {
    let selected = origin.archive.with_updates(updates);
    match origin.account {
        Some(_) => super::account_origin::archive(target, selected.paged_code),
        None => archive(out, target, catalogue, piece, (probe, selected, timer)),
    }
}

pub(super) fn archive(
    out: &Path,
    target: &str,
    catalogue: &str,
    piece: &str,
    selection: (bool, OriginArchive, bool),
) -> Result<PathBuf> {
    let (cargo, args) = command(out, target, (catalogue, piece), selection)?;
    let messages = catalogue::run_recipe_command(&root(), cargo, "cargo", &args)?;
    core_product::artifact_archive(&messages, ARCHIVE)
        .ok_or_else(|| "Cargo reported no origin archive".into())
}

pub(super) fn command(
    out: &Path,
    target: &str,
    (catalogue, piece): (&str, &str),
    (probe, selected, timer): (bool, OriginArchive, bool),
) -> Result<(std::process::Command, Vec<String>)> {
    if !matches!((catalogue, piece), ("rust", "shown" | "inputs")) {
        return Err(format!(
            "origin qualification needs the shown or inputs Rust archive, but this plan selects {catalogue}/{piece}"
        )
        .into());
    }
    let private = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET").map(PathBuf::from);
    let directory = archive_directory(out, private.as_deref(), probe, (selected.collection, timer));
    let directory = directory
        .to_str()
        .ok_or("the origin output path is not UTF-8")?;
    let mut args = rust_archive_in(target, directory, "exact-apple-origin");
    if probe {
        args.extend(strings(&["--features", "startup-probe"]));
    }
    args.extend(strings(selected.collection.features()));
    if timer {
        args.extend(strings(&["--features", "timer"]));
    }
    args.push("--message-format=json-render-diagnostics".into());
    let mut cargo = catalogue::device_cargo(&root(), Path::new(directory), &mut args)?;
    select_code(&mut cargo, selected.paged_code);
    Ok((cargo, args))
}

fn archive_directory(
    out: &Path,
    private: Option<&Path>,
    probe: bool,
    (collection, timer): (OriginCollection, bool),
) -> PathBuf {
    let name = match collection {
        OriginCollection::Flat => "rust-origin",
        OriginCollection::Projected => "rust-origin-projected",
        OriginCollection::Notebook => "rust-origin-notebook",
    };
    let name = if timer {
        format!("{name}-timer")
    } else {
        name.to_owned()
    };
    match private {
        Some(private) if probe => private.join(format!("{name}-probes")),
        Some(private) => private.join(name),
        None if probe => product_directory("simulator-notebook-origin-probes").join(name),
        None => out.join(name),
    }
}

#[cfg(test)]
#[test]
fn origin_archives_have_distinct_directories_under_a_shared_target() {
    let target = Path::new("shared");
    let out = Path::new("product");
    for (probe, timer, flat, projected) in [
        (false, false, "rust-origin", "rust-origin-projected"),
        (
            true,
            false,
            "rust-origin-probes",
            "rust-origin-projected-probes",
        ),
        (
            false,
            true,
            "rust-origin-timer",
            "rust-origin-projected-timer",
        ),
    ] {
        assert_eq!(
            archive_directory(out, Some(target), probe, (OriginCollection::Flat, timer)),
            target.join(flat)
        );
        assert_eq!(
            archive_directory(
                out,
                Some(target),
                probe,
                (OriginCollection::Projected, timer)
            ),
            target.join(projected)
        );
    }
}

pub(super) fn link(
    args: &mut Vec<String>,
    (bundle, identifier, simulator): (&Path, &str, bool),
    origin: &origin::Origin,
) -> Result<()> {
    let start = match origin.account {
        Some(_) if simulator => {
            super::account_origin::entitle(args, bundle, identifier)?;
            super::account_origin::START
        }
        Some(_) => super::account_origin::START,
        None => START,
    };
    args.extend(strings(&["-Xlinker", "-u", "-Xlinker", start]));
    fs::write(bundle.join(RESOURCE), &origin.envelope).map_err(|error| error.to_string().into())
}

pub fn identifiers(header: &mut String, swift: &mut String) {
    *header += "ExactIdentifierCursor *exact_origin_view_identifiers(void *, ExactIdentifierCursor *, void *, ExactIdentifierReceive);\n";
    *swift += "let exact_session_identifiers = exact_origin_view_identifiers\n";
}

/// Session aliases shared by the AppKit and UIKit Origin hosts.
pub fn origin_session_links(header: &mut String, swift: &mut String, clock: bool) {
    *header += "#include \"Origin.h\"\n";
    if clock {
        *header += "bool exact_origin_view_live_clock(void *, double (*)(void));\n";
        *header += "bool exact_origin_view_deadline(void *, double, double *, double *);\n";
        *header += "bool exact_origin_view_wake(void *, double);\n";
    }
    let mut alias = |name: &str| {
        use std::fmt::Write;
        let _ = writeln!(swift, "let exact_session_{name} = exact_origin_view_{name}");
    };
    for name in [
        "resize",
        "run",
        "take",
        "free",
        "error",
        "acknowledge",
        "refuse",
        "scrolled",
        "press",
        "text",
    ] {
        alias(name);
    }
    if clock {
        for name in ["live_clock", "deadline", "wake"] {
            alias(name);
        }
    }
}

pub(super) fn startup(
    header: &mut String,
    swift: &mut String,
    sources: &mut Vec<PathBuf>,
    simulator: bool,
    clock: bool,
    probe: Option<Probe<'_>>,
    account: Option<&str>,
) {
    if let Some(record) = account {
        return super::account_origin::startup(header, swift, sources, record);
    }
    origin_session_links(header, swift, clock);
    *swift += r#"@inline(__always) func appSceneDelegate(_: SceneDelegate.Type) -> AnyClass { OriginStartup.self }
@inline(__always) func defersAppSession(_: SessionView.Type) -> Bool { true }
func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool = true) -> UnsafeMutableRawPointer? { preconditionFailure("mount a certified origin session") }
let exact_session_scroll_quiet = exact_origin_view_scroll_quiet
let exact_session_scroll_interactive = exact_origin_view_scroll_interactive
let exact_session_take_renewed = exact_origin_view_take_renewed
"#;
    if simulator {
        *header += "#include \"Clock.h\"\n";
        sources.push(root().join("apple/tool/tests/origin/Observe.swift"));
    } else {
        *swift += "@inline(__always) func originStartupWitness(_ startup: OriginStartup, _ event: String) {}\n";
    }
    if let Some(probe) = probe {
        *header += include_str!("../../tests/origin/Probe.h");
        sources.push(probe.source.to_owned());
    } else {
        sources.push(root().join("apple/swift/OriginStartup.swift"));
        if simulator {
            *swift += "@inline(__always) func originProbeControl(_ startup: OriginStartup, _ control: OriginProbeControl) {}\n";
            *swift += "@inline(__always) func originProbeDraft(_ app: SessionView, _ draft: UITextField) {}\n";
            *swift +=
                "@inline(__always) func originProbeTouch(_ app: SessionView, _ name: String) {}\n";
            *swift += "@inline(__always) func originProbeBackground(_ app: SessionView) {}\n";
        }
        *swift += "@inline(__always) func originProbeReading(_ startup: OriginStartup) -> [String: Any] { [:] }\n@inline(__always) func originProbeTeardown(_ startup: OriginStartup, _ write: @escaping () -> Void) {}\n";
    }
}
