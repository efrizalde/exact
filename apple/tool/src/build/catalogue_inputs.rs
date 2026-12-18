use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeSet, ffi::OsStr, io, os::unix::fs::MetadataExt};

type Hash = [u8; 32];
const MANIFESTS: &str = ":(glob)**/Cargo.toml";

// Files read across package boundaries that are not implied by the Rust dependency
// graph. Cargo target paths below also cover the sibling image and scene source trees.
fn declared_sources(package: &str) -> &'static [&'static str] {
    match package {
        "exact-apple-session" => &["apple/canvas/commands.rs", "apple/canvas/session.rs"],
        "exact-apple-inputs" | "exact-apple-shown" => &[
            "apple/link_table.rs",
            "apple/transport/carrier.rs",
            "apple/transport/tests/bridge.rs",
        ],
        "exact-apple-transport" => &["apple/link_table.rs", "apple/transport/tests/bridge.rs"],
        "exact-apple-images" | "exact-apple-images-shown" | "exact-apple-vectors" => &[
            "apple/src/observation.rs",
            "apple/src/revision.rs",
            "apple/src/snapshot.rs",
        ],
        "exact-core-plan" => &["modules/packages/clipboard/src/identity.rs"],
        "exact-image-api" => &["engine/api/src/images.rs"],
        "exact-schema" => &[
            "kernel/tables/schema.json",
            "kernel/tables/scale-measured.md",
        ],
        "contract-lower" | "exact-scene" | "exact-scene-images" => &["kernel/tables/schema.json"],
        "contract" => &[
            "canvas/types.d.ts",
            "contract/lib/content.contract",
            "contract/lib/motion.contract",
            "contract/reference/docs/contract-grammar.md",
            "contract/reference/docs/recipes",
            "contract/reference/operations.txt",
            "kernel/tables/schema.json",
            "data/storage.d.ts",
        ],
        _ => &[],
    }
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
    workspace_members: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    source: Option<String>,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    src_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
    features: Vec<String>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
    target: Option<String>,
}

fn locked_packages(
    workspace: &Path,
    bytes: &[u8],
    metadata: &Metadata,
    used: &BTreeSet<&str>,
) -> Result<(Hash, BTreeMap<String, Hash>)> {
    let mut lock: toml::Table = std::str::from_utf8(bytes)
        .map_err(|error| error.to_string())?
        .parse()
        .map_err(|error| format!("read archive Cargo.lock: {error}"))?;
    let records = lock
        .remove("package")
        .and_then(|value| value.as_array().cloned())
        .ok_or("archive Cargo.lock lacks its package records")?;
    // An unused patch is outside Cargo's resolved graph. Keep the format and any
    // other lockfile-wide fields until their effects are known.
    if let Some(toml::Value::Table(patch)) = lock.get_mut("patch") {
        patch.remove("unused");
        if patch.is_empty() {
            lock.remove("patch");
        }
    }
    let common = Sha256::digest(toml::to_string(&lock).map_err(|error| error.to_string())?);
    let field = |record: &toml::Table, name| match record.get(name) {
        Some(toml::Value::String(value)) => Ok(value.clone()),
        None if name == "source" => Ok(String::new()),
        _ => Err(format!("archive Cargo.lock package lacks a valid {name}")),
    };
    let mut locked = BTreeMap::new();
    for record in records {
        let mut record = record
            .as_table()
            .cloned()
            .ok_or("invalid Cargo.lock package")?;
        let key = (
            field(&record, "name")?,
            field(&record, "version")?,
            field(&record, "source")?,
        );
        // Metadata supplies resolved edges, including the dependency name, kind and
        // target. The lockfile does not distinguish development edges.
        record.remove("dependencies");
        let record = toml::to_string(&record).map_err(|error| error.to_string())?;
        if locked.insert(key, record).is_some() {
            return Err("archive Cargo.lock repeats a package identity".into());
        }
    }
    let mut identities = BTreeMap::new();
    for package in metadata
        .packages
        .iter()
        .filter(|package| used.contains(package.id.as_str()))
    {
        let key = (
            package.name.clone(),
            package.version.clone(),
            package.source.clone().unwrap_or_default(),
        );
        let record = locked.get(&key).ok_or_else(|| {
            format!(
                "resolved archive package {} differs from Cargo.lock",
                package.name
            )
        })?;
        let mut hash = Sha256::new();
        frame(&mut hash, record.as_bytes());
        hash.update([u8::from(metadata.workspace_members.contains(&package.id))]);
        if package.source.is_none() {
            let path = package
                .manifest_path
                .strip_prefix(workspace)
                .unwrap_or(&package.manifest_path);
            frame(&mut hash, path.as_os_str().as_encoded_bytes());
        }
        identities.insert(package.id.as_str(), Hash::from(hash.finalize()));
    }
    let records = metadata
        .resolve
        .nodes
        .iter()
        .filter(|node| used.contains(node.id.as_str()))
        .map(|node| {
            let mut hash = Sha256::new();
            let identity = |id| {
                identities
                    .get(id)
                    .ok_or("resolved archive dependency lacks an identity")
            };
            hash.update(identity(node.id.as_str())?);
            let features: BTreeSet<_> = node.features.iter().collect();
            hash.update((features.len() as u64).to_le_bytes());
            for feature in features {
                frame(&mut hash, feature.as_bytes());
            }
            let mut edges = BTreeSet::new();
            for dep in &node.deps {
                for kind in &dep.dep_kinds {
                    if kind.kind.as_deref() != Some("dev") {
                        edges.insert((
                            &dep.name,
                            identity(dep.pkg.as_str())?,
                            &kind.kind,
                            &kind.target,
                        ));
                    }
                }
            }
            for (name, package, kind, target) in edges {
                hash.update(package);
                frame(&mut hash, name.as_bytes());
                frame(&mut hash, kind.as_deref().unwrap_or("").as_bytes());
                frame(&mut hash, target.as_deref().unwrap_or("").as_bytes());
            }
            Ok((node.id.clone(), hash.finalize().into()))
        })
        .collect::<Result<_>>()?;
    Ok((common.into(), records))
}

#[derive(Default)]
pub(super) struct Snapshot {
    files: BTreeMap<PathBuf, Option<FileState>>,
    library_directories: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    listing: Option<(Vec<String>, String)>,
    manifests: BTreeSet<String>,
}

#[derive(PartialEq, Eq)]
struct FileState {
    identity: (u64, u64),
    changed: (i64, i64),
    modified: (i64, i64),
    size: u64,
    link: (u64, u64, i64, i64),
    #[cfg(target_os = "linux")]
    digest: Option<Hash>,
}

// Linux can stamp two writes with the same ctime tick. Only inputs still
// inside the timestamp window at watch time need a content comparison.
// Keep that choice through verification even if the build takes minutes.
#[cfg(target_os = "linux")]
fn recent_digest(
    path: &Path,
    meta: &fs::Metadata,
    before: Option<&FileState>,
) -> io::Result<Option<Hash>> {
    if !meta.is_file() {
        return Ok(None);
    }
    let compare = before.map_or_else(
        || {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            meta.ctime() >= now.as_secs() as i64 - 1
        },
        |state| state.digest.is_some(),
    );
    if !compare {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(Some(hash.finalize().into()))
}

fn file_state(path: &Path, _before: Option<&FileState>) -> io::Result<Option<FileState>> {
    let metadata = fs::symlink_metadata(path).and_then(|entry| {
        let target = entry.is_symlink().then(|| fs::metadata(path)).transpose()?;
        Ok((entry, target))
    });
    let (entry, target) = match metadata {
        Ok(pair) => pair,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = target.as_ref().unwrap_or(&entry);
    Ok(Some(FileState {
        identity: (meta.dev(), meta.ino()),
        changed: (meta.ctime(), meta.ctime_nsec()),
        modified: (meta.mtime(), meta.mtime_nsec()),
        size: meta.len(),
        link: (entry.dev(), entry.ino(), entry.ctime(), entry.ctime_nsec()),
        #[cfg(target_os = "linux")]
        digest: recent_digest(path, meta, _before)?,
    }))
}

impl Snapshot {
    pub(super) fn watch(&mut self, path: &Path) -> io::Result<()> {
        if !self.files.contains_key(path) {
            self.files.insert(path.to_owned(), file_state(path, None)?);
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<()> {
        if let Some((args, before)) = &self.listing {
            let after = run("git", args)?;
            self.verify_manifests(&after)?;
            if after != *before {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        self.verify_library_directories(self.library_directories.keys())?;
        self.verify_files(self.files.keys())
    }

    fn verify_library_directories<'a>(
        &self,
        directories: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<()> {
        for directory in directories {
            let after = library_paths(directory)
                .map_err(|error| format!("{error}; rerun its publisher"))?;
            if after != self.library_directories[directory] {
                return Err(format!(
                    "Rust library directory {} changed; rerun its publisher",
                    directory.display()
                )
                .into());
            }
        }
        Ok(())
    }

    fn verify_manifests(&self, listing: &str) -> Result<()> {
        if listed_manifests(listing).collect::<BTreeSet<_>>()
            != self.manifests.iter().map(String::as_str).collect()
        {
            return Err("the archive manifest list changed; rerun its publisher".into());
        }
        Ok(())
    }

    fn verify_files<'a>(&self, files: impl IntoIterator<Item = &'a PathBuf>) -> Result<()> {
        match self.changed(files)? {
            Some(file) => Err(format!(
                "archive input {} changed; rerun its publisher",
                file.display()
            )
            .into()),
            None => Ok(()),
        }
    }

    /// Find the first changed input, including same-size rewrites with restored modification times.
    fn changed<'a>(
        &self,
        files: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<Option<&'a PathBuf>> {
        for file in files {
            let after = file_state(file, self.files[file].as_ref())
                .map_err(|error| format!("check archive input {}: {error}", file.display()))?;
            if after != self.files[file] {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub(super) fn first_changed(&self) -> Result<Option<PathBuf>> {
        Ok(self.changed(self.files.keys())?.cloned())
    }

    /// The watched files that were present when watched.
    pub(super) fn present(&self) -> impl Iterator<Item = &Path> {
        (self.files.iter()).filter_map(|(path, state)| state.as_ref().map(|_| path.as_path()))
    }

    #[cfg(test)]
    pub(super) fn watched(&self) -> usize {
        self.files.len()
    }
}

pub(super) struct Settings {
    pub(super) hash: Hash,
    pub(super) bypass: Option<&'static str>,
    wrapper: Vec<u8>,
    sysroot: PathBuf,
    host: String,
}

#[cfg_attr(test, derive(Default))]
pub(super) struct Inputs {
    common: Hash,
    pub(super) bypass: Option<&'static str>,
    pub(super) snapshot: Snapshot,
    pub(super) loader: Vec<PathBuf>,
    pub(super) wrapper: Vec<u8>,
    packages: BTreeMap<String, ArchiveInputs>,
    covered: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    common_files: BTreeSet<PathBuf>,
    shared_watch: Vec<PathBuf>,
    exempt: Vec<PathBuf>,
    host_library_directory: Option<PathBuf>,
    targets: BTreeMap<String, (Hash, Option<PathBuf>)>,
    source_roots: BTreeSet<PathBuf>,
    source_owners: BTreeSet<PathBuf>,
}

#[cfg_attr(test, derive(Default))]
struct ArchiveInputs {
    hash: Hash,
    roots: BTreeSet<PathBuf>,
    watch: Vec<PathBuf>,
    listing: Option<(Vec<String>, BTreeSet<String>)>,
}

fn cargo_metadata(recipe: &[String], loader: &[PathBuf]) -> Result<Metadata> {
    let mut args = strings(&["metadata", "--locked", "--offline", "--format-version", "1"]);
    if let Some(manifest) = flag(recipe, "--manifest-path") {
        args.extend(strings(&["--manifest-path", manifest]));
    }
    // The release config is checked to contain only compiler and profile settings.
    for config in
        recipe_configs(recipe).filter(|config| *config != RELEASE_CONFIG && !only_rustflags(config))
    {
        args.extend(strings(&["--config", config]));
    }
    let mut metadata: Metadata = serde_json::from_str(&run_catalogue_tool("cargo", &args, loader)?)
        .map_err(|error| error.to_string())?;
    for package in &mut metadata.packages {
        for target in &mut package.targets {
            let path = &target.src_path;
            let normalized = audit::normalize(path);
            if path != &normalized && path.canonicalize().ok() == normalized.canonicalize().ok() {
                target.src_path = normalized;
            }
        }
    }
    Ok(metadata)
}

fn local_path<'a>(workspace: &Path, file: &'a Path) -> Option<&'a Path> {
    let relative = file.strip_prefix(workspace).ok()?;
    if relative
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return None;
    }
    file.canonicalize()
        .ok()?
        .starts_with(workspace)
        .then_some(relative)
}

impl Inputs {
    #[cfg(test)]
    pub(super) fn fixture(package: &str, target: &str, files: &[&Path]) -> Self {
        let mut inputs = Self::default();
        for &file in files {
            inputs.snapshot.watch(file).unwrap();
            inputs.common_files.insert(file.to_owned());
            inputs.shared_watch.push(file.to_owned());
        }
        inputs
            .packages
            .insert(package.into(), ArchiveInputs::default());
        inputs.targets.insert(target.into(), ([0; 32], None));
        inputs
    }

    pub(super) fn load(
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self> {
        Self::load_from(
            &root(),
            sdk,
            packages,
            targets,
            recipes,
            read,
            cargo_metadata,
        )
    }

    fn load_from(
        workspace: &Path,
        sdk: &str,
        packages: &BTreeSet<&str>,
        targets: &BTreeSet<&str>,
        recipes: &[Vec<String>],
        read: impl Fn(&Path) -> io::Result<Vec<u8>>,
        resolve: impl FnOnce(&[String], &[PathBuf]) -> Result<Metadata>,
    ) -> Result<Self> {
        let snapshot = RefCell::new(Snapshot::default());
        let watch = |path: &Path| snapshot.borrow_mut().watch(path);
        let read_file = |path: &Path| {
            watch(path)?;
            read(path)
        };
        let cargo_home = cargo_home(workspace);
        let loader = compiler_loader();
        let Settings {
            hash: common,
            mut bypass,
            wrapper,
            sysroot,
            host,
        } = settings(workspace, sdk, &read_file, cargo_home.clone(), &loader)?;
        // The resolver watches the root manifest, but the key only includes its projection.
        let root_manifest = workspace.join("Cargo.toml");
        let common_files = snapshot
            .borrow()
            .files
            .iter()
            .filter(|(path, state)| *path != &root_manifest && state.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        let exempt = std::iter::once(sysroot.clone())
            .chain(cargo_home.map(|home| home.join("registry/src")))
            .filter_map(|directory| directory.canonicalize().ok())
            .collect();
        let representative = recipes.first().ok_or("Apple catalogue has no recipes")?;
        // Inline Rust flags select Rust code after dependency resolution.
        let resolution = |recipe: &[String]| {
            recipe_configs(recipe)
                .filter(|config| !only_rustflags(config))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let configs = resolution(representative);
        bypass = bypass.or_else(|| recipes.iter().find_map(|recipe| recipe_bypass(recipe)));
        if configs.iter().any(|config| config != RELEASE_CONFIG)
            || recipes.iter().any(|recipe| resolution(recipe) != configs)
        {
            bypass = bypass.or(Some("unkeyed recipe Cargo configuration"));
        }
        // Watch the resolver's lockfile for races. A compiler record that reads
        // the whole lockfile keeps that archive local.
        let lock = read_file(&workspace.join("Cargo.lock"))
            .map_err(|e| format!("read Cargo.lock: {e}"))?;
        let mut shared_watch: Vec<_> = snapshot.borrow().files.keys().cloned().collect();
        if bypass.is_some() {
            return Ok(Self {
                common,
                bypass,
                snapshot: snapshot.into_inner(),
                loader,
                wrapper,
                packages: BTreeMap::new(),
                covered: BTreeMap::new(),
                common_files,
                shared_watch,
                exempt,
                host_library_directory: None,
                targets: BTreeMap::new(),
                source_roots: BTreeSet::new(),
                source_owners: BTreeSet::new(),
            });
        }
        // Resolution can read an unreached member's manifest as well as the
        // manifests in any one archive's closure.
        let manifests = run("git", &source_args(workspace, [Path::new(MANIFESTS)]))?;
        let manifests: BTreeSet<_> = listed_manifests(&manifests).map(str::to_owned).collect();
        let resolver_files: Vec<_> = manifests
            .iter()
            .map(|name| workspace.join(name))
            .chain([workspace.join("Cargo.lock")])
            .collect();
        for path in &resolver_files {
            watch(path)
                .map_err(|error| format!("watch archive input {}: {error}", path.display()))?;
        }
        shared_watch.extend(resolver_files.iter().cloned());
        shared_watch.sort();
        shared_watch.dedup();
        snapshot.borrow_mut().manifests = manifests;
        let metadata = resolve(representative, &loader)?;
        let nodes: BTreeMap<_, _> = metadata
            .resolve
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), &node.deps))
            .collect();
        let mut roots = BTreeSet::new();
        let mut outside = BTreeSet::new();
        let mut local = BTreeMap::new();
        for package in metadata
            .packages
            .iter()
            .filter(|package| package.source.is_none())
        {
            match local_path(workspace, &package.manifest_path).and_then(Path::parent) {
                Some(directory) => {
                    if !snapshot.borrow().files.contains_key(&package.manifest_path) {
                        bypass = bypass.or(Some("Cargo manifest absent from resolution snapshot"));
                    }
                    local.insert(directory, package);
                }
                None => {
                    outside.insert(package.id.as_str());
                }
            }
        }
        let owners: BTreeSet<_> = local.keys().map(|path| path.to_path_buf()).collect();
        let mut paths = BTreeMap::new();
        let mut required = BTreeMap::new();
        for (&owner, package) in &local {
            let mut inputs = BTreeSet::from([owner]);
            let mut files = vec![package.manifest_path.as_path()];
            inputs.extend(declared_sources(&package.name).iter().map(Path::new));
            // Vectors and image scene targets are declared in one crate and written in another.
            for target in &package.targets {
                if !target.kind.iter().any(|kind| {
                    matches!(
                        kind.as_str(),
                        "lib" | "rlib" | "staticlib" | "custom-build" | "proc-macro"
                    )
                }) {
                    continue;
                }
                let Some(path) = local_path(workspace, &target.src_path) else {
                    outside.insert(package.id.as_str());
                    continue;
                };
                files.push(&target.src_path);
                if !path.starts_with(owner) {
                    let parent = path.parent().unwrap();
                    inputs.insert(
                        parent
                            .ancestors()
                            .find(|dir| owners.contains(*dir))
                            .unwrap_or(parent),
                    );
                }
            }
            paths.insert(package.id.as_str(), inputs);
            required.insert(package.id.as_str(), files);
        }
        let registry: BTreeMap<_, _> = metadata
            .packages
            .iter()
            .filter(|package| package.source.is_some())
            .map(|package| (package.id.as_str(), package.manifest_path.parent().unwrap()))
            .collect();
        let mut registry_inputs = BTreeMap::new();
        let covered = RefCell::new(BTreeMap::<PathBuf, BTreeSet<PathBuf>>::new());
        let registry_directories = RefCell::new(BTreeMap::new());
        let mut closures = BTreeMap::new();
        for package in packages {
            let id = metadata
                .packages
                .iter()
                .find(|candidate| candidate.name == *package && candidate.source.is_none())
                .ok_or_else(|| format!("missing archive package {package}"))?
                .id
                .as_str();
            let mut pending = vec![id];
            let mut selected = BTreeSet::new();
            let mut inputs = BTreeSet::<&Path>::new();
            while let Some(id) = pending.pop() {
                if !selected.insert(id) {
                    continue;
                }
                if outside.contains(id) {
                    bypass = bypass.or(Some("Cargo dependency or target outside the workspace"));
                }
                if let Some(paths) = paths.get(id) {
                    inputs.extend(paths.iter().copied());
                } else if !outside.contains(id) && !registry_inputs.contains_key(id) {
                    let directory = registry.get(id).ok_or("archive dependency lacks sources")?;
                    let read = |path: &Path| {
                        let data = read_file(path)?;
                        covered
                            .borrow_mut()
                            .entry(path.to_owned())
                            .or_default()
                            .insert(directory.to_path_buf());
                        Ok(data)
                    };
                    let watch_directory = |path: &Path| {
                        watch(path)?;
                        registry_directories
                            .borrow_mut()
                            .insert(path.to_path_buf(), directory.to_path_buf());
                        Ok(())
                    };
                    registry_inputs
                        .insert(id, external_sources(directory, &read, &watch_directory)?);
                }
                let deps = nodes.get(id).ok_or("missing archive dependency node")?;
                pending.extend(
                    deps.iter()
                        .filter(|dep| {
                            dep.dep_kinds
                                .iter()
                                .any(|kind| kind.kind.as_deref() != Some("dev"))
                        })
                        .map(|dep| dep.pkg.as_str()),
                );
            }
            roots.extend(inputs.iter().map(|path| path.to_path_buf()));
            closures.insert(package.to_string(), (selected, inputs));
        }
        let used = closures
            .values()
            .flat_map(|(selected, _)| selected.iter().copied())
            .collect();
        let (lock_format, locked) = locked_packages(workspace, &lock, &metadata, &used)?;
        let listing = source_list(workspace, &roots)?;
        let inputs = hash_sources(workspace, &roots, &owners, &listing.1, &read_file, &covered)?;
        let mut snapshot = snapshot.into_inner();
        snapshot.verify_manifests(&listing.1)?;
        snapshot.verify_files(&resolver_files)?;
        let covered = covered.into_inner();
        let mut watched_by_root = BTreeMap::<_, Vec<_>>::new();
        for (path, directory) in registry_directories.into_inner() {
            watched_by_root.entry(directory).or_default().push(path);
        }
        for (path, groups) in &covered {
            for group in groups {
                watched_by_root
                    .entry(group.clone())
                    .or_default()
                    .push(path.clone());
            }
        }
        if closures.values().any(|(selected, _)| {
            selected
                .iter()
                .filter_map(|id| required.get(id))
                .flatten()
                .any(|file| {
                    !covered.contains_key(*file)
                        || !snapshot.files.get(*file).is_some_and(Option::is_some)
                })
        }) {
            bypass = bypass.or(Some("Cargo dependency or target absent from keyed sources"));
        }
        let packages = closures
            .into_iter()
            .map(|(package, (selected, paths))| {
                let mut hash = Sha256::new();
                let mut covered_roots = BTreeSet::new();
                let mut resolved = BTreeSet::new();
                for id in selected {
                    resolved.insert(locked[id]);
                    if let Some(digest) = registry_inputs.get(id) {
                        frame(&mut hash, id.as_bytes());
                        hash.update(digest);
                        covered_roots.insert(registry[id].to_owned());
                    }
                }
                for record in resolved {
                    hash.update(record);
                }
                for &path in &paths {
                    frame(&mut hash, path.as_os_str().as_encoded_bytes());
                    hash.update(inputs[path]);
                    covered_roots.insert(path.to_owned());
                }
                let watch = covered_roots
                    .iter()
                    .filter_map(|root| watched_by_root.get(root))
                    .flatten()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .cloned()
                    .collect();
                let listing = (!paths.is_empty()).then(|| {
                    (
                        source_args(
                            workspace,
                            paths.iter().copied().chain([Path::new(MANIFESTS)]),
                        ),
                        scope_sources(&listing.1, &roots, &owners, &covered_roots),
                    )
                });
                (
                    package,
                    ArchiveInputs {
                        hash: hash.finalize().into(),
                        roots: covered_roots,
                        watch,
                        listing,
                    },
                )
            })
            .collect();
        snapshot.listing = Some(listing);
        let libraries = |target: &str, snapshot: &mut Snapshot| {
            let path = sysroot.join("lib/rustlib").join(target).join("lib");
            let hash = target_libraries(&path, snapshot)
                .map_err(|error| format!("read Rust libraries for {target}: {error}"))?;
            Ok::<_, Failure>((hash, path))
        };
        let (host_libraries, host_library_directory) = libraries(&host, &mut snapshot)?;
        let targets = targets
            .iter()
            .map(|&target| {
                let digest = if target == host {
                    (host_libraries, None)
                } else {
                    let (hash, directory) = libraries(target, &mut snapshot)?;
                    (hash, Some(directory))
                };
                Ok((target.into(), digest))
            })
            .collect::<Result<_>>()?;
        let mut hash = Sha256::new();
        hash.update(common);
        hash.update(lock_format);
        hash.update(host_libraries);
        Ok(Self {
            common: hash.finalize().into(),
            bypass,
            snapshot,
            loader,
            wrapper,
            packages,
            covered,
            common_files,
            shared_watch,
            exempt,
            host_library_directory: Some(host_library_directory),
            targets,
            source_roots: roots,
            source_owners: owners,
        })
    }

    pub(super) fn key(&self, package: &str, target: &str, args: &[String]) -> String {
        if self.bypass.is_some() {
            return archive_key(&self.common, &[0; 32], args);
        }
        let mut hash = Sha256::new();
        hash.update(self.packages[package].hash);
        hash.update(self.targets[target].0);
        archive_key(&self.common, &hash.finalize().into(), args)
    }

    pub(super) fn covers(&self, package: &str, path: &Path) -> bool {
        self.common_files.contains(path)
            || self.covered.get(path).is_some_and(|roots| {
                !roots.is_disjoint(&self.packages[package].roots)
                    && self.snapshot.files.get(path).is_some_and(Option::is_some)
            })
            || self.exempt.iter().any(|root| {
                path.starts_with(root)
                    && path.canonicalize().is_ok_and(|path| path.starts_with(root))
            })
    }

    pub(super) fn verify_archive(&self, package: &str, target: &str) -> Result<()> {
        let package = &self.packages[package];
        if let Some((args, before)) = &package.listing {
            let files = run("git", args)?;
            self.snapshot.verify_manifests(&files)?;
            if scope_sources(
                &files,
                &self.source_roots,
                &self.source_owners,
                &package.roots,
            ) != *before
            {
                return Err("the archive source list changed; rerun its publisher".into());
            }
        }
        let libraries = self
            .host_library_directory
            .iter()
            .chain(self.targets[target].1.iter());
        self.snapshot
            .verify_library_directories(libraries.clone())?;
        self.snapshot.verify_files(
            self.shared_watch
                .iter()
                .chain(
                    libraries.flat_map(|directory| &self.snapshot.library_directories[directory]),
                )
                .chain(&package.watch),
        )
    }
}

pub(super) fn frame(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

pub(super) fn archive_key(common: &Hash, sources: &Hash, args: &[String]) -> String {
    let mut hash = Sha256::new();
    hash.update(common);
    hash.update(sources);
    for argument in args {
        frame(&mut hash, argument.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn source_args<'a>(workspace: &Path, roots: impl IntoIterator<Item = &'a Path>) -> Vec<String> {
    let mut args = strings(&[
        "-C",
        &workspace.display().to_string(),
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.into_iter().map(|p| p.display().to_string()));
    args
}

fn source_list(workspace: &Path, roots: &BTreeSet<PathBuf>) -> Result<(Vec<String>, String)> {
    let args = source_args(
        workspace,
        roots
            .iter()
            .map(PathBuf::as_path)
            .chain([Path::new(MANIFESTS)]),
    );
    Ok((args.clone(), run("git", &args)?))
}

fn listed_manifests(listing: &str) -> impl Iterator<Item = &str> {
    listing
        .split_terminator('\0')
        .filter(|name| Path::new(name).file_name() == Some(OsStr::new("Cargo.toml")))
}

fn source_groups<'a>(
    name: &'a str,
    roots: &BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
) -> impl Iterator<Item = &'a Path> {
    let path = Path::new(name);
    let owner = |path: &'a Path| {
        path.ancestors()
            .find(|path| owners.contains(*path) || roots.contains(*path))
    };
    let primary = owner(path).filter(|owner| {
        roots.contains(*owner)
            // Only the Rust session and the shared link declaration feed its archive.
            && (*owner != Path::new("apple")
                || path.starts_with("apple/src")
                || matches!(name, "apple/Cargo.toml" | "apple/link_table.rs"))
            && (*owner == path
                || (!path.components().any(|part| {
                    matches!(part.as_os_str().to_str(), Some("tests" | "benches" | "target"))
                }) && !name.ends_with("_tests.rs")))
    });
    let parent = primary
        .filter(|owner| *owner == path)
        .and_then(|path| path.parent())
        .and_then(owner)
        .filter(|parent| roots.contains(*parent));
    primary.into_iter().chain(parent)
}

fn scope_sources(
    files: &str,
    roots: &BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
    scope: &BTreeSet<PathBuf>,
) -> BTreeSet<String> {
    files
        .split_terminator('\0')
        .filter(|name| source_groups(name, roots, owners).any(|group| scope.contains(group)))
        .map(str::to_owned)
        .collect()
}

fn hash_sources(
    workspace: &Path,
    roots: &BTreeSet<PathBuf>,
    owners: &BTreeSet<PathBuf>,
    files: &str,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    covered: &RefCell<BTreeMap<PathBuf, BTreeSet<PathBuf>>>,
) -> Result<BTreeMap<PathBuf, Hash>> {
    let mut hashes: BTreeMap<_, _> = roots
        .iter()
        .map(|path| (path.to_path_buf(), Sha256::new()))
        .collect();
    for name in files.split_terminator('\0').collect::<BTreeSet<_>>() {
        let mut groups = source_groups(name, roots, owners).peekable();
        if groups.peek().is_none() {
            continue;
        }
        let file = workspace.join(name);
        // Keep absent tracked files in the scope too: their directory listing
        // can remain the same when they reappear.
        let mut covered = covered.borrow_mut();
        let watched = covered.entry(file.clone()).or_default();
        match read(&file) {
            Ok(bytes) => {
                for group in groups {
                    watched.insert(group.to_owned());
                    let hash = hashes.get_mut(group).unwrap();
                    frame(hash, name.as_bytes());
                    frame(hash, &bytes);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                watched.extend(groups.map(Path::to_owned));
            }
            Err(error) => return Err(format!("read archive input {name}: {error}").into()),
        }
    }
    Ok(hashes
        .into_iter()
        .map(|(path, hash)| (path, hash.finalize().into()))
        .collect())
}

fn external_sources(
    directory: &Path,
    read: &impl Fn(&Path) -> io::Result<Vec<u8>>,
    watch: &impl Fn(&Path) -> io::Result<()>,
) -> Result<Hash> {
    fn visit(
        root: &Path,
        dir: &Path,
        files: &mut BTreeSet<PathBuf>,
        watch: &impl Fn(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        watch(dir)?;
        for entry in dir.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_str(), Some(".git" | ".cargo-ok" | "target")) {
                continue;
            }
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                visit(root, &path, files, watch)?;
            } else {
                files.insert(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
        Ok(())
    }
    let mut paths = BTreeSet::new();
    visit(directory, directory, &mut paths, watch)
        .map_err(|e| format!("list archive dependencies: {e}"))?;
    let mut hash = Sha256::new();
    for file in paths {
        frame(&mut hash, file.as_os_str().as_encoded_bytes());
        frame(
            &mut hash,
            &read(&directory.join(&file))
                .map_err(|e| format!("read archive dependency {}: {e}", file.display()))?,
        );
    }
    Ok(hash.finalize().into())
}

pub(super) fn settings(
    workspace: &Path,
    sdk: &str,
    read: &impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    cargo_home: Option<PathBuf>,
    loader: &[PathBuf],
) -> Result<Settings> {
    let mut hash = Sha256::new();
    frame(&mut hash, b"apple-archive-v6");
    let mut release = Vec::new();
    let mut wrapper = Vec::new();
    for file in [
        "Cargo.toml",
        "rust-toolchain.toml",
        RELEASE_CONFIG,
        REMAP_WRAPPER,
    ] {
        frame(&mut hash, file.as_bytes());
        let bytes = read(&workspace.join(file)).map_err(|e| format!("read {file}: {e}"))?;
        if file == "Cargo.toml" {
            // Key Cargo's root settings here. The reached package records carry the
            // resolved effects of the workspace member lists. The audit refuses a build
            // whose compiler or declared build-script inputs read the raw manifest; a
            // build script that reads it without declaring it is not seen.
            frame(&mut hash, root_manifest_input(&bytes)?.as_bytes());
        } else {
            frame(&mut hash, &bytes);
        }
        if file == RELEASE_CONFIG {
            release = bytes;
        } else if file == REMAP_WRAPPER {
            wrapper = bytes;
        }
    }
    let sdk_path = sdk_tool("xcrun", &strings(&["--sdk", sdk, "--show-sdk-path"]))?;
    let sysroot = run_catalogue_tool("rustc", &strings(&["--print", "sysroot"]), loader)?;
    let rustc = run_catalogue_tool("rustc", &strings(&["-vV"]), loader)?;
    let host = rustc
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("rustc did not report its host target")?
        .to_owned();
    let tool_roots = [Path::new(&sysroot), Path::new(&sdk_path)];
    let mut bypass = config_bypass(&release, tool_roots, true);
    for identity in [
        run_catalogue_tool("cargo", &strings(&["-V", "-v"]), loader)?,
        rustc,
        sysroot.clone(),
        sdk_tool(
            "xcrun",
            &strings(&["--sdk", sdk, "--show-sdk-build-version"]),
        )?,
        sdk_tool("xcrun", &strings(&["--sdk", sdk, "clang", "--version"]))?,
        sdk_path.clone(),
    ] {
        frame(&mut hash, identity.as_bytes());
    }
    frame(
        &mut hash,
        &read(&Path::new(&sdk_path).join("SDKSettings.json")).map_err(|e| e.to_string())?,
    );
    for (name, value) in std::env::vars_os().collect::<BTreeMap<_, _>>() {
        bypass = bypass.or_else(|| environment_bypass(&name, &value, tool_roots));
        if name == LOADER {
            let toolchain_lib = Path::new(&sysroot).join("lib");
            let host_lib = toolchain_lib.join("rustlib").join(&host).join("lib");
            // Cargo adds these two directories to its test processes.
            let toolchain_loaders = [toolchain_lib, host_lib];
            for path in loader
                .iter()
                .filter(|path| !toolchain_loaders.contains(path))
            {
                frame(&mut hash, name.as_encoded_bytes());
                frame(&mut hash, path.as_os_str().as_encoded_bytes());
                // A caller's library can affect the compiler and can change in place.
                bypass = bypass.or(Some("external dynamic loader directory"));
            }
        } else if build_environment(&name) {
            frame(&mut hash, name.as_encoded_bytes());
            frame(&mut hash, value.as_encoded_bytes());
            let selected = Path::new(&value);
            if bypass.is_none() && selected.is_absolute() && selected.is_file() {
                frame(
                    &mut hash,
                    &read(selected).map_err(|e| format!("read compiler input: {e}"))?,
                );
            }
        }
    }
    let directories = workspace
        .ancestors()
        .enumerate()
        .map(|(depth, path)| (Some(depth), path.join(".cargo")))
        .filter(|(_, path)| Some(path) != cargo_home.as_ref());
    for (depth, directory) in directories.chain(cargo_home.clone().map(|path| (None, path))) {
        for file in ["config", "config.toml"] {
            match read(&directory.join(file)) {
                Ok(bytes) => {
                    match depth {
                        Some(depth) => frame(&mut hash, &(depth as u64).to_le_bytes()),
                        None => frame(&mut hash, b"user"),
                    }
                    frame(&mut hash, file.as_bytes());
                    frame(&mut hash, &bytes);
                    bypass = bypass.or_else(|| config_bypass(&bytes, tool_roots, false));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("read Cargo configuration: {error}").into()),
            }
        }
    }
    if let Some(reason) = bypass {
        frame(&mut hash, reason.as_bytes());
        frame(&mut hash, workspace.as_os_str().as_encoded_bytes());
    }
    Ok(Settings {
        hash: hash.finalize().into(),
        bypass,
        wrapper,
        sysroot: sysroot.into(),
        host,
    })
}

fn only_rustflags(config: &str) -> bool {
    if !config.starts_with("build.rustflags=") {
        return false;
    }
    config.parse::<toml::Table>().is_ok_and(|table| {
        table.len() == 1
            && table
                .get("build")
                .and_then(toml::Value::as_table)
                .is_some_and(|build| build.len() == 1 && build.contains_key("rustflags"))
    })
}

fn response_file_flags(value: &str) -> bool {
    value
        .split(|ch: char| {
            ch.is_whitespace() || matches!(ch, '\u{1f}' | '\'' | '"' | '[' | ']' | ',' | '=')
        })
        .any(|argument| argument.starts_with('@') && argument.len() > 1)
}

pub(super) fn recipe_bypass(args: &[String]) -> Option<&'static str> {
    if args.iter().any(|arg| response_file_flags(arg)) {
        return Some("response file flags");
    }
    if recipe_configs(args).any(|config| config.starts_with("build.build-dir=")) {
        return Some("external Cargo build directory");
    }
    args.iter()
        .any(|arg| profile_flags(arg))
        .then_some("profile-guided flags")
}

fn profile_flags(value: &str) -> bool {
    [
        "profile-use",
        "profile-generate",
        "profile-instr-use",
        "profile-instr-generate",
        "profile-sample-use",
        "sample-profile",
        "auto-profile",
        "llvm-profdata",
    ]
    .iter()
    .any(|flag| value.contains(flag))
}

fn outside_toolchain(value: &OsStr, tool_roots: [&Path; 2]) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        || !path
            .canonicalize()
            .is_ok_and(|canonical| tool_roots.iter().any(|root| canonical.starts_with(root)))
}

pub(super) fn environment_bypass(
    name: &OsStr,
    value: &OsStr,
    tool_roots: [&Path; 2],
) -> Option<&'static str> {
    let name = name.to_str()?;
    match name {
        "RUSTC_WRAPPER"
        | "RUSTC_WORKSPACE_WRAPPER"
        | "CARGO_BUILD_RUSTC_WRAPPER"
        | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER" => Some("compiler wrapper"),
        "RUSTC" | "CARGO_BUILD_RUSTC" if outside_toolchain(value, tool_roots) => {
            Some("compiler outside the toolchain or SDK")
        }
        name if name.starts_with("CARGO_TARGET_")
            && name.ends_with("_LINKER")
            && outside_toolchain(value, tool_roots) =>
        {
            Some("linker outside the toolchain or SDK")
        }
        "ICU4X_DATA_DIR" => Some("external ICU data directory"),
        "CARGO_BUILD_BUILD_DIR" => Some("external Cargo build directory"),
        _ if build_environment(OsStr::new(name))
            && response_file_flags(&value.to_string_lossy()) =>
        {
            Some("response file flags")
        }
        _ if build_environment(OsStr::new(name)) && profile_flags(&value.to_string_lossy()) => {
            Some("profile-guided flags")
        }
        _ => None,
    }
}

fn config_bypass(bytes: &[u8], tool_roots: [&Path; 2], release: bool) -> Option<&'static str> {
    let Some(config) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return Some("unreadable Cargo configuration");
    };
    if config.contains_key("include") || config.contains_key("env") {
        return Some("Cargo configuration adds files or environment");
    }
    if !release && config.contains_key("paths") {
        return Some("Cargo configuration overrides dependency paths");
    }
    let build = config.get("build").and_then(toml::Value::as_table);
    if release && build.is_none() {
        return Some("compiler wrapper");
    }
    if release
        && (config.keys().any(|key| key != "build" && key != "profile")
            || build.is_some_and(|build| {
                build
                    .keys()
                    .any(|key| key != "rustflags" && key != "rustc-wrapper")
            }))
    {
        return Some("release configuration may change Cargo metadata");
    }
    if let Some(build) = build {
        if build.contains_key("build-dir") {
            return Some("external Cargo build directory");
        }
        let wrapper = build.get("rustc-wrapper");
        if (release && wrapper.and_then(toml::Value::as_str) != Some("device/remap-rustc"))
            || (!release && wrapper.is_some())
            || build.contains_key("rustc-workspace-wrapper")
        {
            return Some("compiler wrapper");
        }
        if build
            .get("rustc")
            .and_then(toml::Value::as_str)
            .is_some_and(|value| outside_toolchain(OsStr::new(value), tool_roots))
        {
            return Some("compiler outside the toolchain or SDK");
        }
    }
    let targets = config.get("target").and_then(toml::Value::as_table);
    let targets = targets
        .into_iter()
        .flat_map(|table| table.values())
        .filter_map(toml::Value::as_table);
    for section in targets.chain(build) {
        if section
            .get("linker")
            .and_then(toml::Value::as_str)
            .is_some_and(|value| outside_toolchain(OsStr::new(value), tool_roots))
        {
            return Some("linker outside the toolchain or SDK");
        }
        if let Some(flags) = section.get("rustflags").map(ToString::to_string) {
            if response_file_flags(&flags) {
                return Some("response file flags");
            }
            if profile_flags(&flags) {
                return Some("profile-guided flags");
            }
        }
    }
    None
}

fn cargo_home(workspace: &Path) -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|path| PathBuf::from(path).join(".cargo")))
        .map(|path| workspace.join(path))
}

pub(super) const LOADER: &str = "DYLD_FALLBACK_LIBRARY_PATH";

pub(super) fn compiler_loader() -> Vec<PathBuf> {
    let Some(value) = std::env::var_os(LOADER) else {
        return Vec::new();
    };
    let workspace = root();
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .or_else(|| std::env::var_os("CARGO_BUILD_TARGET_DIR"))
        .map(|path| workspace.join(path));
    let dispatcher = std::env::var_os("EXACT_HOURLY_GUARD_ROOT").map(|path| Dispatcher {
        target: PathBuf::from(path).join("target"),
        executable: std::env::current_exe().ok(),
    });
    loader_paths(&workspace, target.as_deref(), &value, dispatcher)
}

struct Dispatcher {
    target: PathBuf,
    executable: Option<PathBuf>,
}

fn loader_paths(
    workspace: &Path,
    target: Option<&Path>,
    value: &OsStr,
    dispatcher: Option<Dispatcher>,
) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::env::split_paths(value).collect();
    if let Some(dispatcher) = dispatcher {
        if let Some(first) = paths
            .first()
            .filter(|first| {
                first.starts_with(dispatcher.target.join("hourly/prebuilt-artifacts"))
                    || (first.starts_with(&dispatcher.target)
                        && dispatcher.executable.as_deref().and_then(Path::parent)
                            == Some(first.as_path()))
            })
            .cloned()
        {
            // The dispatcher prepends its dependency directory and joins its inherited value.
            paths.retain(|path| *path != first);
            if paths == [PathBuf::new()] {
                paths.clear();
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let defaults = [
            PathBuf::from(home).join("lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/usr/lib"),
        ];
        if paths.ends_with(&defaults) {
            paths.truncate(paths.len() - defaults.len());
        }
    }
    let default_target = workspace.join("target");
    paths.retain(|path| {
        let absolute = workspace.join(path);
        !absolute.starts_with(&default_target)
            && !target.is_some_and(|target| absolute.starts_with(target))
    });
    paths
}

pub fn build_environment(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    declared_build_environment(name)
        || [
            "CARGO_PROFILE_",
            "CARGO_TARGET_",
            "CARGO_BUILD_",
            "CARGO_CFG_",
            "CARGO_FEATURE_",
            "RUSTC_",
            "RUSTFLAGS",
            "RUSTDOCFLAGS",
            "SOURCE_DATE_EPOCH",
            "CARGO_ENCODED_RUSTFLAGS",
            "SDKROOT",
            "DEVELOPER_DIR",
            "MACOSX_DEPLOYMENT_TARGET",
            "IPHONEOS_DEPLOYMENT_TARGET",
            "CC_",
            "CFLAGS",
            "AR_",
            "CXX_",
            "CXXFLAGS",
            "LDFLAGS",
            "DYLD_",
        ]
        .into_iter()
        .any(|prefix| name.starts_with(prefix))
            && !matches!(
                name,
                "CARGO_TARGET_DIR" | "CARGO_BUILD_JOBS" | "CARGO_BUILD_TARGET_DIR"
            )
        || matches!(name, "RUSTC" | "CC" | "AR" | "CXX" | "CARGO_INCREMENTAL")
}

fn library_paths(directory: &Path) -> io::Result<BTreeSet<PathBuf>> {
    directory
        .read_dir()
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect()
        })
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "list Rust library directory {}: {error}",
                    directory.display()
                ),
            )
        })
}

pub(super) fn target_libraries(directory: &Path, snapshot: &mut Snapshot) -> io::Result<Hash> {
    let files = library_paths(directory)?;
    let mut hash = Sha256::new();
    for file in &files {
        snapshot.watch(file)?;
        let state = snapshot.files[file]
            .as_ref()
            .ok_or_else(|| io::Error::other(format!("{} disappeared", file.display())))?;
        frame(&mut hash, file.file_name().unwrap().as_encoded_bytes());
        hash.update(state.size.to_le_bytes());
        hash.update(state.modified.0.to_le_bytes());
        hash.update(state.modified.1.to_le_bytes());
    }
    snapshot
        .library_directories
        .insert(directory.to_owned(), files);
    Ok(hash.finalize().into())
}

#[cfg(test)]
#[path = "catalogue_metadata_tests.rs"]
mod metadata_tests;
