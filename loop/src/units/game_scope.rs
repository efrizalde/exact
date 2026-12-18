use super::blocking_policy::literal;
use crate::hourly::artifacts::{option_values, relative_manifest, Step};
use crate::process::{capture_blocking, BlockingEnvironment};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(super) fn game_path(path: &str) -> bool {
    ["game", "gpu", "apple/world", "android/shell"].iter().any(|root| crate::under(path, root))
        && !path.split('/').any(|part| part == "..")
}

/// Whether a command's Cargo steps name a game or GPU manifest.
pub(super) fn selects(command: &str) -> bool {
    crate::hourly::artifacts::steps(command).into_iter().flatten().any(|step| {
        let words: Vec<_> = step.words.iter().map(String::as_str).collect();
        let manifests = option_values(&words, "--manifest-path", "--manifest-path");
        manifests.into_iter().any(|manifest| {
            relative_manifest(manifest)
                .and_then(|path| path.to_str().map(game_path))
                .unwrap_or(false)
        })
    })
}

/// A workspace's manifest, each member's manifest and package name, and each member's
/// directory and targets, every path relative to the checkout.
pub(super) struct Workspace {
    pub(super) manifest: PathBuf,
    pub(super) members: BTreeMap<PathBuf, String>,
    pub(super) targets: Vec<(String, Vec<super::Target>)>,
}

// A separate game/GPU gate will take over these workspace checks.
pub(super) struct Scope {
    root: PathBuf,
    pub(super) workspaces: Vec<Workspace>,
}

impl Scope {
    /// The game and GPU workspaces' members. Only a missing manifest leaves its workspace out;
    /// a metadata failure, or a stop of the helper, is the caller's to report.
    pub(super) fn new(
        root: &Path,
        deadline: Option<Instant>,
        environment: Option<&BlockingEnvironment>,
    ) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let mut workspaces = Vec::new();
        for manifest in ["game/Cargo.toml", "gpu/Cargo.toml"] {
            let path = root.join(manifest);
            let refusal = |reason: String| {
                if crate::process::stopped(&reason) {
                    reason
                } else {
                    format!(
                        "{manifest}: {reason}; repair the workspace game rows are admitted from"
                    )
                }
            };
            match path.canonicalize() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(refusal(e.to_string())),
                Ok(resolved) if resolved != path => {
                    return Err(refusal("the manifest resolves through a symbolic link".into()))
                }
                Ok(_) => {}
            }
            let text = capture_blocking(
                &root,
                &[
                    "cargo",
                    "metadata",
                    "--offline",
                    "--locked",
                    "--no-deps",
                    "--format-version",
                    "1",
                    "--manifest-path",
                    manifest,
                ],
                deadline,
                environment,
            )
            .map_err(refusal)?;
            let metadata: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| refusal(format!("cargo metadata output: {e}")))?;
            let (mut members, mut targets) = (BTreeMap::new(), Vec::new());
            for package in metadata["packages"].as_array().into_iter().flatten() {
                let name = package["name"].as_str();
                let file = package["manifest_path"].as_str().map(Path::new);
                let (Some(name), Some(file)) = (name, file) else {
                    return Err(refusal(
                        "cargo metadata lists a package without a name or manifest".into(),
                    ));
                };
                let member = file.strip_prefix(&root).ok().and_then(Path::to_str);
                let inside = member.is_some_and(game_path)
                    && file.canonicalize().is_ok_and(|resolved| resolved == file);
                let Some(member) = member.filter(|_| inside) else {
                    return Err(refusal(format!(
                        "member {name} is not a game or GPU manifest at its own path"
                    )));
                };
                let mut kinds: Vec<super::Target> =
                    serde_json::from_value(package["targets"].clone())
                        .map_err(|e| refusal(format!("cargo metadata targets of {name}: {e}")))?;
                for target in &mut kinds {
                    if let Ok(source) = Path::new(&target.src_path).strip_prefix(&root) {
                        target.src_path = source.to_string_lossy().into_owned();
                    }
                }
                let directory = Path::new(member).parent().unwrap_or(Path::new(""));
                targets.push((directory.to_string_lossy().into_owned(), kinds));
                members.insert(PathBuf::from(member), name.to_owned());
            }
            workspaces.push(Workspace { manifest: PathBuf::from(manifest), members, targets });
        }
        Ok(Self { root, workspaces })
    }

    /// Each workspace's target kinds, which completion evidence reads a command's run headers by.
    pub(super) fn add_targets(&self, targets: &mut crate::hourly::artifacts::Targets) {
        for workspace in &self.workspaces {
            let packages = workspace.targets.iter().map(|(dir, kinds)| (dir.as_str(), &kinds[..]));
            targets.add(&workspace.manifest.to_string_lossy(), packages);
        }
    }

    pub(super) fn command(&self, command: &str) -> bool {
        !command.contains(['\n', '\r'])
            && crate::hourly::artifacts::steps(command).is_some_and(|steps| {
                steps.iter().all(|step| {
                    step.joined.as_deref().is_none_or(|joined| joined == "&&") && self.step(step)
                })
            })
    }

    fn step(&self, step: &Step) -> bool {
        let assignments = step.assignments.iter().all(|word| {
            word.split_once('=').is_some_and(|(name, value)| {
                matches!(name, "CARGO_BUILD_JOBS" | "CARGO_PROFILE_DEV_DEBUG" | "CARGO_INCREMENTAL")
                    && value.parse::<u32>().is_ok()
            })
        });
        let args: Vec<_> = step.words.iter().map(String::as_str).collect();
        assignments
            && match args.as_slice() {
                ["cargo", "test" | "build", args @ ..] => self.cargo(args),
                ["bun", "test", files @ ..] => {
                    !files.is_empty() && files.iter().all(|file| literal(file) && game_path(file))
                }
                ["command", "-v", "python3" | "c++", ">/dev/null"] => true,
                ["python3", "game/physics/core/tests/sweep/replay.py", "--gate" | "--prepare"] => {
                    true
                }
                ["bun", "game/fixtures/arena-shooter/tests/wasm-pins.mjs", "${CARGO_TARGET_DIR:-game/target}/wasm32-unknown-unknown/release/examples/arena_pins_wasm.wasm"] => {
                    true
                }
                _ => false,
            }
    }

    fn cargo(&self, args: &[&str]) -> bool {
        if !args.iter().all(|arg| literal(arg)) {
            return false;
        }
        let split = args.iter().position(|arg| *arg == "--").unwrap_or(args.len());
        let args = &args[..split];
        if args.iter().any(|arg| {
            arg.starts_with('-')
                && !arg.starts_with("--")
                && !arg.starts_with("-p")
                && !matches!(*arg, "-j" | "-F" | "-q" | "-r" | "-v")
        }) {
            return false;
        }
        let manifests = option_values(args, "--manifest-path", "--manifest-path");
        let [manifest] = manifests.as_slice() else { return false };
        let packages = option_values(args, "--package", "-p");
        let Some(path) = relative_manifest(manifest) else { return false };
        if self.root.join(manifest).canonicalize().ok().as_deref()
            != Some(self.root.join(&path).as_path())
        {
            return false;
        }
        let selected =
            self.workspaces.iter().find(|w| w.manifest == path || w.members.contains_key(&path));
        selected.is_some_and(|workspace| {
            packages.into_iter().all(|name| workspace.members.values().any(|p| p == name))
        })
    }
}
