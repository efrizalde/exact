//! Whether a property's check names something that runs. A `cargo` command's
//! packages are resolved in the workspace; a `cargo test` must select at
//! least one `#[test]` function of the targets it builds, read as the test
//! harness reads its filters, so a check that would run nothing and exit 0 is
//! refused. A command of another program is not resolved.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::discover::{self, Kind, Package, Target, Test};

/// The workspace's packages by name, each with its directory.
pub struct Workspace {
    root: PathBuf,
    packages: BTreeMap<String, PathBuf>,
    /// Each package's targets, read once.
    targets: RefCell<BTreeMap<PathBuf, Package>>,
}

fn package_name(dir: &Path) -> Option<String> {
    let m = discover::manifest(dir).ok()?;
    discover::string(m.get("package"), "name").map(String::from)
}

/// Which ignored tests run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ignored {
    #[default]
    Excluded,
    Only,
    Included,
}

/// A `cargo` command, read.
#[derive(Default)]
struct Cargo<'a> {
    sub: &'a str,
    packages: Vec<(String, PathBuf)>,
    kinds: Vec<Kind>,
    features: Vec<&'a str>,
    all_features: bool,
    no_defaults: bool,
    named: Vec<(Kind, &'a str)>,
    runs_nothing: Option<&'a str>,
    filters: Vec<&'a str>,
    skips: Vec<&'a str>,
    exact: bool,
    ignored: Ignored,
}

/// `--name=value` as `(--name, Some(value))`.
fn split_eq(word: &str) -> (&str, Option<&str>) {
    match word.split_once('=') {
        Some((name, value)) if name.starts_with("--") || name == "-F" => (name, Some(value)),
        _ if word.starts_with("-F") && word.len() > 2 => ("-F", Some(&word[2..])),
        _ => (word, None),
    }
}

impl Workspace {
    /// Reads the members of the root `Cargo.toml`.
    pub fn read(root: &Path) -> Result<Workspace, String> {
        let m = discover::manifest(root)?;
        let members = m
            .get("workspace")
            .and_then(|w| w.get("members")?.as_array())
            .ok_or("the root Cargo.toml lists no workspace members")?;
        let mut packages = BTreeMap::new();
        for member in members.iter().filter_map(|m| m.as_str()) {
            let dir = root.join(member);
            let name =
                package_name(&dir).ok_or(format!("member `{member}` has no package name"))?;
            packages.insert(name, dir);
        }
        Ok(Workspace {
            root: root.to_path_buf(),
            packages,
            targets: RefCell::default(),
        })
    }

    pub fn package(&self, name: &str) -> Option<&Path> {
        self.packages.get(name).map(PathBuf::as_path)
    }

    /// Resolves every `cargo` command in `check` (commands joined by `&&`).
    pub fn resolve(&self, check: &str) -> Result<(), String> {
        for command in check.split("&&") {
            let mut words = command.split_whitespace();
            if words.next() != Some("cargo") {
                continue;
            }
            let cargo = self.read_cargo(words)?;
            if cargo.sub == "test" {
                self.resolve_test(&cargo)?;
            }
        }
        Ok(())
    }

    /// A piece names one test command or a resolved binary target.
    pub fn resolve_piece(&self, command: &str) -> Result<(), String> {
        let mut words = command.split_whitespace();
        if words.next() != Some("cargo") || command.contains(['&', '|', ';', '\n']) {
            return Err(
                "write one `cargo test -p <package>` or `cargo run -p <package>` command".into(),
            );
        }
        let c = self.read_cargo(words)?;
        match c.sub {
            "test" => self.resolve_test(&c),
            "run" if c.packages.len() == 1 => {
                let (name, dir) = &c.packages[0];
                let targets = discover::package(dir)?.targets;
                let mut bins = targets.iter().filter(|t| t.kind == Kind::Bin);
                let manifest = discover::manifest(dir)?;
                let wanted = match c.named.as_slice() {
                    [] => discover::string(manifest.get("package"), "default-run"),
                    [(Kind::Bin, name)] => Some(*name),
                    _ => return Err(format!("{name}: expected one binary target")),
                };
                let found = match wanted {
                    Some(w) => bins.any(|b| b.name == w),
                    None => bins.count() == 1,
                };
                found.then_some(()).ok_or_else(|| {
                    format!("{name}: name an existing binary target with `--bin <name>`")
                })
            }
            _ => Err(
                "write `cargo test -p <package>` or `cargo run -p <package> --bin <name>`".into(),
            ),
        }
    }

    fn read_cargo<'a>(&self, mut args: impl Iterator<Item = &'a str>) -> Result<Cargo<'a>, String> {
        let mut c = Cargo {
            sub: args.next().unwrap_or(""),
            ..Cargo::default()
        };
        let mut packages = Vec::new();
        let mut manifest_path = None;
        let mut harness = false;
        while let Some(word) = args.next() {
            let (w, inline) = split_eq(word);
            let mut value = || {
                inline
                    .or_else(|| args.next())
                    .ok_or_else(|| format!("`{w}` has no value"))
            };
            match (harness, w) {
                (false, "--") => harness = true,
                (false, "-p" | "--package") => packages.push(value()?),
                (false, "--manifest-path") => manifest_path = Some(value()?),
                (false, "-F" | "--features") => c.features.extend(value()?.split(',')),
                (false, "--all-features") => c.all_features = true,
                (false, "--no-default-features") => c.no_defaults = true,
                (false, "--test") => c.named.push((Kind::Test, value()?)),
                (false, "--bin") => c.named.push((Kind::Bin, value()?)),
                (false, "--example") => c.named.push((Kind::Example, value()?)),
                (false, "--lib") => c.kinds.push(Kind::Lib),
                (false, "--bins") => c.kinds.push(Kind::Bin),
                (false, "--examples") => c.kinds.push(Kind::Example),
                (false, "--tests") => c.kinds.push(Kind::Test),
                (false, "--all-targets") => {
                    c.kinds
                        .extend([Kind::Lib, Kind::Bin, Kind::Test, Kind::Example])
                }
                (true, "--exact") => c.exact = true,
                (true, "--ignored") => c.ignored = Ignored::Only,
                (true, "--include-ignored") => c.ignored = Ignored::Included,
                (true, "--skip") => c.skips.push(value()?),
                (false, "--no-run" | "--doc" | "--benches") | (true, "--list") | (_, "--bench") => {
                    c.runs_nothing.get_or_insert(w);
                }
                (
                    false,
                    "--target-dir" | "--target" | "--profile" | "-j" | "--jobs"
                    | "--message-format" | "--config" | "--exclude",
                )
                | (true, "--test-threads" | "--format" | "--logfile" | "--shuffle-seed")
                | (_, "--color" | "-Z") => {
                    value()?;
                }
                _ if !w.starts_with('-') => c.filters.push(w),
                _ => {}
            }
        }
        // Cargo gives a group selector precedence over names of the same kind.
        c.named.retain(|(kind, _)| !c.kinds.contains(kind));
        let mut workspace = None;
        if let Some(path) = manifest_path {
            let path = self.root.join(path);
            let dir = path.parent().unwrap_or(&path);
            if let Some(name) = package_name(dir) {
                c.packages.push((name, dir.to_path_buf()));
            } else {
                workspace = Some(Self::read(dir).map_err(|why| {
                    format!(
                        "`--manifest-path {}`: {why}",
                        path.strip_prefix(&self.root).unwrap_or(&path).display()
                    )
                })?);
            }
        }
        let scope = workspace.as_ref().unwrap_or(self);
        for name in packages {
            let dir = scope
                .packages
                .get(name)
                .ok_or_else(|| format!("`{name}` is not a package of the workspace"))?;
            c.packages.push((name.into(), dir.clone()));
        }
        Ok(c)
    }
}

/// Whether the harness runs `test` under the command's filters.
fn runs(c: &Cargo, test: &Test) -> bool {
    let matches = |f: &str| {
        if c.exact {
            test.name == f
        } else {
            test.name.contains(f)
        }
    };
    let ignored_ok = match c.ignored {
        Ignored::Excluded => !test.ignored,
        Ignored::Only => test.ignored,
        Ignored::Included => true,
    };
    ignored_ok
        && (c.filters.is_empty() || c.filters.iter().any(|f| matches(f)))
        && !c.skips.iter().any(|s| matches(s))
}

/// The targets of a package the command builds and runs with the harness.
fn selected<'t>(c: &Cargo, name: &str, package: &'t Package) -> Result<Vec<&'t Target>, String> {
    let targets = &package.targets;
    let prefix = format!("{name}/");
    let mut pending = c.features.clone();
    pending.extend((!c.no_defaults).then_some("default"));
    let mut active = BTreeSet::new();
    while let Some(flag) = pending.pop() {
        let flag = flag.strip_prefix(&prefix).unwrap_or(flag);
        if active.insert(flag) {
            if let Some(more) = package.features.get(flag) {
                pending.extend(more.iter().map(String::as_str));
            }
        }
    }
    let enabled =
        |t: &Target| c.all_features || t.required.iter().all(|f| active.contains(f.as_str()));
    for &(kind, wanted) in &c.named {
        let word = match kind {
            Kind::Bin => "bin",
            Kind::Test => "test",
            Kind::Example => "example",
            Kind::Lib => "library",
        };
        let target = targets
            .iter()
            .find(|t| t.kind == kind && t.name == wanted)
            .ok_or_else(|| format!("{name} has no {word} target `{wanted}`"))?;
        if !enabled(target) {
            return Err(format!(
                "{name}'s {word} target `{wanted}` requires `--features {}`",
                target.required.join(",")
            ));
        }
        if !target.harness {
            return Err(format!("{name}'s {word} target `{wanted}` sets `harness = false`; what it runs is not read"));
        }
    }
    // `--tests` selects every target with `test = true`, including examples.
    let defaults = c.kinds.contains(&Kind::Test) || (c.kinds.is_empty() && c.named.is_empty());
    Ok(targets
        .iter()
        .filter(|t| t.harness && enabled(t))
        .filter(|t| {
            (defaults && t.by_default)
                || (t.kind != Kind::Test && c.kinds.contains(&t.kind))
                || c.named.contains(&(t.kind, t.name.as_str()))
        })
        .collect())
}

/// The names a filter may have meant: tests whose name ends in its last
/// segment.
fn near<'a>(filter: &str, tests: &'a [Test]) -> impl Iterator<Item = &'a str> {
    let last = filter.rsplit("::").next().unwrap_or(filter);
    tests
        .iter()
        .map(|t| t.name.as_str())
        .filter(|name| name.rsplit("::").next() == Some(last) || name.ends_with(filter))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(3)
}

impl Workspace {
    /// Whether a `cargo test` runs at least one test.
    fn resolve_test(&self, c: &Cargo) -> Result<(), String> {
        if let Some(flag) = c.runs_nothing {
            return Err(format!(
                "`{flag}` runs no `#[test]` function this record can read; \
                 name tests the harness runs"
            ));
        }
        if c.packages.is_empty() {
            return Err("a test check names its packages with `-p`".into());
        }
        let mut all: Vec<Test> = Vec::new();
        let mut chosen = false;
        for (name, dir) in &c.packages {
            let mut cache = self.targets.borrow_mut();
            if !cache.contains_key(dir) {
                cache.insert(dir.clone(), discover::package(dir)?);
            }
            let picked = selected(c, name, &cache[dir])?;
            let tests = picked.into_iter().flat_map(|t| &t.tests);
            if tests.clone().any(|t| runs(c, t)) {
                chosen = true;
            } else if c.filters.is_empty() {
                return Err(format!("the command runs no `#[test]` function of {name}"));
            } else if !chosen {
                all.extend(tests.cloned());
            }
        }
        if chosen {
            return Ok(());
        }
        let filters = c.filters.join("`, `");
        let mut message =
            format!("no `#[test]` function the command builds is selected by `{filters}`");
        if c.exact {
            message.push_str(" under `--exact`, which compares the whole name");
        }
        let candidates: Vec<_> = c.filters.iter().flat_map(|f| near(f, &all)).collect();
        if !candidates.is_empty() {
            message.push_str(&format!(
                "; the harness names it `{}`",
                candidates.join("` or `")
            ));
        }
        Err(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(name: &str, ignored: bool) -> Test {
        Test {
            name: name.into(),
            ignored,
        }
    }

    fn command(words: &'static str) -> Cargo<'static> {
        let ws = Workspace {
            root: PathBuf::new(),
            packages: BTreeMap::new(),
            targets: RefCell::default(),
        };
        ws.read_cargo(words.split_whitespace()).expect("reads")
    }

    #[test]
    fn a_filter_selects_as_the_harness_does() {
        let named = test("trial::comparison", false);
        let ignored = test("layout_equality::slow", true);
        let sel = |words: &'static str, t: &Test| runs(&command(words), t);
        assert!(sel("test trial::comparison -- --exact", &named));
        assert!(sel("test -- --exact trial::comparison", &named));
        assert!(sel("test compar", &named));
        assert!(sel("test -- compar", &named));
        assert!(!sel("test comparison -- --exact", &named));
        assert!(!sel("test -- --exact comparison", &named));
        assert!(!sel("test other::comparison", &named));
        assert!(!sel("test trial -- --skip comparison", &named));
        assert!(!sel("test layout_equality", &ignored));
        assert!(sel("test layout_equality -- --ignored", &ignored));
        assert!(sel("test -- --include-ignored", &ignored));
        assert!(!sel("test -- --ignored", &named));
    }

    #[test]
    fn options_with_values_are_not_filters() {
        let c = command("test --test it --features=x -- --test-threads 1 --skip slow name");
        assert_eq!(c.named, [(Kind::Test, "it")]);
        assert_eq!(c.filters, ["name"]);
        assert_eq!(c.skips, ["slow"]);
    }
}
