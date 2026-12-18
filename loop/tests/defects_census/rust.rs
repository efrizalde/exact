use super::{census::join, rust_source::Scan, shell::invocations};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Lib,
    Bin(String),
    Test(String),
}

// Inspect named Cargo targets, ordinary test declarations, inline and external modules, and
// literal includes. Macro-generated items, cfg resolution, and arbitrary launch code receive
// no inference. A test's name is qualified within its file and again in its selected harness.
pub fn orphans<'a>(
    sources: &BTreeMap<&str, String>,
    manifests: &BTreeMap<&str, String>,
    commands: impl Iterator<Item = &'a str>,
) -> Result<(BTreeMap<String, &'static str>, Vec<String>), String> {
    let mut workspaces = BTreeMap::new();
    let selectors: Vec<_> = commands
        .filter(|command| command.contains("cargo") && command.contains("test"))
        .flat_map(invocations)
        .filter_map(Selector::from_command)
        .filter_map(|selector| selector.resolve(manifests, &mut workspaces))
        .collect();
    let mut packages: BTreeMap<&str, Vec<&Selector>> = BTreeMap::new();
    let mut workspace_selectors = Vec::new();
    for selector in &selectors {
        if selector.packages.is_empty() {
            workspace_selectors.push(selector);
        }
        for package in &selector.packages {
            packages.entry(package).or_default().push(selector);
        }
    }
    let scan = Scan::new();
    let mut targets = Vec::new();
    let mut explicit_targets = BTreeSet::new();
    let mut no_autotests = BTreeSet::new();
    for (&path, source) in manifests {
        if !["[[test]]", "[[bin]]", "autotests"].iter().any(|key| source.contains(key)) {
            continue;
        }
        let manifest: toml::Value =
            toml::from_str(source).map_err(|error| format!("{path}: {error}"))?;
        let Some(package) = package_name(source) else { continue };
        let directory = path.strip_suffix("/Cargo.toml").unwrap_or("");
        if manifest.get("package").and_then(|p| p.get("autotests")).and_then(toml::Value::as_bool)
            == Some(false)
        {
            no_autotests.insert(directory);
        }
        for bin in manifest.get("bin").and_then(toml::Value::as_array).into_iter().flatten() {
            if ["test", "harness"]
                .iter()
                .any(|key| bin.get(key).and_then(toml::Value::as_bool) == Some(false))
            {
                continue;
            }
            let Some(name) = bin.get("name").and_then(toml::Value::as_str) else { continue };
            let Some(path) = bin.get("path").and_then(toml::Value::as_str) else { continue };
            let Some(file) = join(directory, path) else { continue };
            if sources.contains_key(file.as_str()) {
                let parent = file.rsplit_once('/').map_or("", |(parent, _)| parent).to_owned();
                targets.push((
                    directory,
                    package,
                    Target::Bin(name.into()),
                    file,
                    String::new(),
                    parent,
                ));
            }
        }
        for test in manifest.get("test").and_then(toml::Value::as_array).into_iter().flatten() {
            let Some(name) = test.get("name").and_then(toml::Value::as_str) else { continue };
            let file = if let Some(path) = test.get("path").and_then(toml::Value::as_str) {
                join(directory, path)
            } else {
                [format!("tests/{name}.rs"), format!("tests/{name}/main.rs")]
                    .iter()
                    .filter_map(|path| join(directory, path))
                    .find(|path| sources.contains_key(path.as_str()))
            };
            if let Some(file) = file {
                explicit_targets.insert((directory, file.clone()));
                if test.get("harness").and_then(toml::Value::as_bool) != Some(false) {
                    let parent = file.rsplit_once('/').map_or("", |(parent, _)| parent).to_owned();
                    targets.push((
                        directory,
                        package,
                        Target::Test(name.to_owned()),
                        file,
                        String::new(),
                        parent,
                    ));
                }
            }
        }
    }
    let mut tests = BTreeMap::new();
    let mut rust_sources = BTreeMap::new();
    let mut launches = Vec::new();
    let mut visited = BTreeSet::new();
    for (&path, source) in sources.iter().filter(|(p, _)| p.ends_with(".rs")) {
        let parsed = scan.source(path, source)?;
        let parent = path.rsplit_once('/').unwrap().0;
        if let Some(directory) = path.strip_suffix("/src/lib.rs") {
            if let Some(manifest) = manifests.get(format!("{directory}/Cargo.toml").as_str()) {
                if let Some(package) = package_name(manifest) {
                    targets.push((
                        directory,
                        package,
                        Target::Lib,
                        path.to_owned(),
                        String::new(),
                        parent.to_owned(),
                    ));
                }
            }
            rust_sources.insert(path, parsed);
            continue;
        }
        let Some((directory, file)) = path.split_once("/tests/") else {
            // Keep listed non-test module sources reachable from library and binary roots.
            rust_sources.insert(path, parsed);
            continue;
        };
        for name in &parsed.ignored {
            tests.insert(
                format!("{path}#{name}"),
                "ignored Rust test has no scheduled unit; name a unit that runs it",
            );
        }
        rust_sources.insert(path, parsed);
        let Some(manifest) = manifests.get(format!("{directory}/Cargo.toml").as_str()) else {
            continue;
        };
        let Some(package) = package_name(manifest) else { continue };
        let target = file
            .strip_suffix(".rs")
            .filter(|part| !part.contains('/'))
            .or_else(|| file.strip_suffix("/main.rs").filter(|part| !part.contains('/')));
        if let Some(target) = target {
            if !no_autotests.contains(directory)
                && !explicit_targets.contains(&(directory, path.to_owned()))
            {
                targets.push((
                    directory,
                    package,
                    Target::Test(target.to_owned()),
                    path.to_owned(),
                    String::new(),
                    parent.to_owned(),
                ));
            }
        }
    }
    let mut applicable = BTreeMap::<_, Vec<_>>::new();
    targets.retain(|(directory, package, target, _, _, _)| {
        !applicable
            .entry((*directory, target.clone()))
            .or_insert_with(|| {
                packages
                    .get(package)
                    .into_iter()
                    .flatten()
                    .copied()
                    .chain(workspace_selectors.iter().copied())
                    .filter(|selector| selector.selects(directory, package, target))
                    .collect()
            })
            .is_empty()
    });
    while let Some((directory, package, target, path, scope, module_dir)) = targets.pop() {
        let Some(parsed) = rust_sources.get(path.as_str()) else { continue };
        if !visited.insert((directory, target.clone(), path.clone(), scope.clone())) {
            continue;
        }
        let parent = path.rsplit_once('/').unwrap().0;
        let eligible = &applicable[&(directory, target.clone())];
        let qualified = |name: &str| {
            if scope.is_empty() || name.is_empty() {
                format!("{scope}{name}")
            } else {
                format!("{scope}::{name}")
            }
        };
        for name in &parsed.ignored {
            if eligible.iter().any(|selector| selector.matches(&qualified(name), true)) {
                tests.remove(&format!("{path}#{name}"));
            }
        }
        for (name, files) in &parsed.launches {
            let ignored = parsed.ignored.contains(name);
            if eligible.iter().any(|selector| selector.matches(&qualified(name), ignored)) {
                launches.extend(files.iter().filter_map(|file| join("", file)));
            }
        }
        for (inner, manifest_relative, file) in &parsed.includes {
            let base = if *manifest_relative { directory } else { parent };
            if let Some(file) = join(base, file) {
                targets.push((
                    directory,
                    package,
                    target.clone(),
                    file,
                    qualified(inner),
                    module_dir.clone(),
                ));
            }
        }
        for (inner, name, alternate) in &parsed.modules {
            let module_parent = join(&module_dir, &inner.replace("::", "/")).unwrap();
            let candidates = if let Some(file) = alternate {
                [join(parent, file), None]
            } else {
                [
                    join(&module_parent, &format!("{name}.rs")),
                    join(&module_parent, &format!("{name}/mod.rs")),
                ]
            };
            for file in candidates
                .into_iter()
                .flatten()
                .filter(|file| rust_sources.contains_key(file.as_str()))
            {
                let name =
                    if inner.is_empty() { name.to_string() } else { format!("{inner}::{name}") };
                let child_dir = if alternate.is_some() || file.ends_with("/mod.rs") {
                    file.rsplit_once('/').unwrap().0.to_owned()
                } else {
                    file.strip_suffix(".rs").unwrap().to_owned()
                };
                targets.push((
                    directory,
                    package,
                    target.clone(),
                    file,
                    qualified(&name),
                    child_dir,
                ));
            }
        }
    }
    Ok((tests, launches))
}

pub fn package_name(manifest: &str) -> Option<&str> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "name" {
                    return value.trim().strip_prefix(['\'', '"'])?.split(['\'', '"']).next();
                }
            }
        }
    }
    None
}

#[derive(Default)]
struct Selector {
    manifest: String,
    packages: Vec<String>,
    exclude: Vec<String>,
    targets: Vec<Target>,
    filters: Vec<String>,
    skip: Vec<String>,
    exact: bool,
    ignored_only: bool,
    include_ignored: bool,
    workspace: bool,
    all_tests: bool,
    other_targets: bool,
    bins: bool,
    selected_directories: Rc<BTreeSet<String>>,
}

impl Selector {
    fn from_command((cwd, words): (String, Vec<String>)) -> Option<Self> {
        let words = words.iter().map(String::as_str).collect::<Vec<_>>();
        let args = match words.as_slice() {
            ["cargo" | "cargo.exe", "test", args @ ..]
            | ["xvfb-run", "-a", "cargo", "test", args @ ..] => args,
            _ => return None,
        };
        let mut test = Self { manifest: join(&cwd, "Cargo.toml")?, ..Self::default() };
        let mut args = args.iter().copied();
        let mut harness = false;
        while let Some(arg) = args.next() {
            let (flag, value) =
                arg.split_once('=').map_or((arg, None), |(flag, value)| (flag, Some(value)));
            if matches!(
                flag,
                "--help" | "-h" | "--list" | "--no-run" | "--doc" | "--version" | "-V"
            ) {
                return None;
            }
            if !harness {
                let mut value = || value.or_else(|| args.next());
                match flag {
                    "--" => harness = true,
                    "-p" | "--package" => test.packages.push(value()?.into()),
                    "--exclude" => test.exclude.push(value()?.into()),
                    "--manifest-path" => test.manifest = join(&cwd, value()?)?,
                    "--test" => test.targets.push(Target::Test(value()?.into())),
                    "--bin" => test.targets.push(Target::Bin(value()?.into())),
                    "--all" | "--workspace" => test.workspace = true,
                    "--tests" | "--all-targets" => test.all_tests = true,
                    "--lib" => test.targets.push(Target::Lib),
                    "--bins" => test.bins = true,
                    "--benches" | "--examples" => test.other_targets = true,
                    "--bench" | "--example" => {
                        value()?;
                        test.other_targets = true;
                    }
                    "--config" | "--target-dir" | "--target" | "--features" | "-F" | "--jobs"
                    | "-j" | "--profile" | "-Z" | "--color" | "--message-format" => {
                        value()?;
                    }
                    _ if !arg.starts_with('-') => test.filters.push(arg.into()),
                    _ => (),
                }
            } else {
                match flag {
                    "--ignored" => test.ignored_only = true,
                    "--include-ignored" => test.include_ignored = true,
                    "--exact" => test.exact = true,
                    "--skip" => test.skip.push(value.or_else(|| args.next())?.into()),
                    "--test-threads" | "--format" | "--color" | "--logfile" => {
                        value.or_else(|| args.next())?;
                    }
                    _ if !arg.starts_with('-') => test.filters.push(arg.into()),
                    _ => (),
                }
            }
        }
        Some(test)
    }

    fn resolve(
        mut self,
        manifests: &BTreeMap<&str, String>,
        workspaces: &mut BTreeMap<(String, bool), Rc<BTreeSet<String>>>,
    ) -> Option<Self> {
        let manifest = manifests.get(self.manifest.as_str())?;
        let root = self.manifest.strip_suffix("Cargo.toml")?;
        let all_members = self.workspace || !self.packages.is_empty();
        let key = (self.manifest.clone(), all_members);
        if let Some(paths) = workspaces.get(&key) {
            self.selected_directories = paths.clone();
            return Some(self);
        }
        let mut paths = BTreeSet::new();
        let has_package = package_name(manifest).is_some();
        if has_package {
            paths.insert(root.trim_end_matches('/').into());
        }
        if all_members || !has_package {
            let document: toml::Value = toml::from_str(manifest).ok()?;
            if let Some(workspace) = document.get("workspace") {
                let members = workspace.get("members");
                let selected = if all_members {
                    members
                } else {
                    workspace.get("default-members").or(members)
                };
                for member in selected
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str)
                {
                    paths.extend(join(root, member));
                }
            }
        }
        self.selected_directories = Rc::new(paths);
        workspaces.insert(key, self.selected_directories.clone());
        Some(self)
    }

    fn selects(&self, directory: &str, package: &str, target: &Target) -> bool {
        let default_targets = self.targets.is_empty() && !self.bins && !self.other_targets;
        self.selected_directories.contains(directory)
            && (self.packages.is_empty() || self.packages.iter().any(|p| p == package))
            && !self.exclude.iter().any(|p| p == package)
            && (self.all_tests
                || default_targets
                || self.targets.contains(target)
                || (self.bins && matches!(target, Target::Bin(_))))
    }

    fn matches(&self, name: &str, ignored: bool) -> bool {
        if if ignored { !self.ignored_only && !self.include_ignored } else { self.ignored_only } {
            return false;
        }
        let matching = |filter: &String| {
            if self.exact {
                name == filter
            } else {
                name.contains(filter.as_str())
            }
        };
        (self.filters.is_empty() || self.filters.iter().any(matching))
            && !self.skip.iter().any(matching)
    }
}
