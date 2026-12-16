//! App input closure fingerprinting for `exact dev` (LLP 1199 D4).
//! Walks the app directory skipping build artifacts, tracking file metadata and optional
//! top-level files. The build also reports explicit file lookups outside that walk.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

type Stamp = (u64, Option<SystemTime>, (u64, u64));

#[derive(PartialEq, Eq)]
struct Snapshot {
    files: BTreeMap<PathBuf, Stamp>,
    imports: BTreeMap<PathBuf, Option<Stamp>>,
    has_locale_directory: bool,
    surface: Option<Stamp>,
}

pub enum SourceTarget {
    Web,
    Macos,
}

pub struct InputWatch {
    root: PathBuf,
    web: BTreeSet<PathBuf>,
    macos: BTreeSet<PathBuf>,
    seen: Snapshot,
    ts_imports: Option<Vec<(PathBuf, Option<Stamp>)>>,
}

impl Snapshot {
    fn capture<'a>(root: &Path, imports: impl Iterator<Item = &'a PathBuf>) -> Self {
        let mut files = BTreeMap::new();
        walk(root, &mut files);
        Self {
            files,
            imports: imports.map(|path| (path.clone(), probe(path))).collect(),
            surface: probe(&root.join(contract::SURFACE_ARGUMENTS_FILE)),
            has_locale_directory: root.join("strings").is_dir(),
        }
    }
}

impl InputWatch {
    pub fn new(app: &Path) -> Self {
        let root = app.canonicalize().unwrap_or_else(|_| app.to_owned());
        Self {
            seen: Snapshot::capture(&root, std::iter::empty()),
            root,
            web: BTreeSet::new(),
            macos: BTreeSet::new(),
            ts_imports: None,
        }
    }

    pub fn watch_typescript(&mut self) {
        self.ts_imports = Some(
            exact_js_ts_build::calls::watch_inputs(&self.root)
                .into_iter()
                .map(|path| {
                    let stamp = probe(&path);
                    (path, stamp)
                })
                .collect(),
        );
    }

    pub fn observe(&mut self, target: SourceTarget, paths: Vec<PathBuf>, complete: bool) {
        let observed = match target {
            SourceTarget::Web => &mut self.web,
            SourceTarget::Macos => &mut self.macos,
        };
        if complete {
            observed.clear();
        }
        let surface = self.root.join(contract::SURFACE_ARGUMENTS_FILE);
        observed.extend(
            paths
                .into_iter()
                .filter(|p| p.is_absolute() && p != &surface && !self.seen.files.contains_key(p)),
        );
        // A retired edge cannot race the build that removed it. A newly discovered
        // edge has no pre-build stamp, so the next capture reconciles it once.
        self.seen
            .imports
            .retain(|p, _| self.web.contains(p) || self.macos.contains(p));
    }

    pub fn rebuild(&mut self, mut manual: bool, mut build: impl FnMut(&mut Self)) {
        loop {
            let next = Snapshot::capture(&self.root, self.web.union(&self.macos));
            if !manual
                && next == self.seen
                && self
                    .ts_imports
                    .as_ref()
                    .is_none_or(|inputs| inputs.iter().all(|(path, stamp)| probe(path) == *stamp))
            {
                return;
            }
            if self.ts_imports.is_some() {
                self.watch_typescript();
            }
            self.seen = next;
            manual = false;
            build(self);
        }
    }
}

fn stamp(_path: &Path, meta: fs::Metadata, _follow: bool) -> Stamp {
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(any(unix, windows)))]
    let id = (0, 0);
    // A directory listing on Windows has no file index. Keep size and time
    // when a sharing restriction prevents opening the file for attributes.
    #[cfg(windows)]
    let (meta, id) =
        exact_filesystem::metadata_with_identity(_path, _follow).unwrap_or((meta, (0, 0)));
    if meta.is_dir() {
        // Only existence and replacement matter. Sibling dependencies change mtime.
        (0, None, id)
    } else {
        (meta.len(), meta.modified().ok(), id)
    }
}

fn probe(path: &Path) -> Option<Stamp> {
    Some(stamp(path, fs::metadata(path).ok()?, true))
}

fn walk(dir: &Path, entries: &mut BTreeMap<PathBuf, Stamp>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if matches!(name, "target" | "node_modules") || name.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk(&path, entries);
        } else if meta.is_file() {
            let value = stamp(&path, meta, false);
            entries.insert(path, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::dev::server::DevServer;

    #[test]
    fn seeded_macos_dev_watch_tracks_only_reachable_package_inputs() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("apps/notes");
        let modules = root.path().join("node_modules");
        let package = modules.join("@shared/notes");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&package).unwrap();
        fs::write(app.join("app.ts"), "export { answer } from './helper';").unwrap();
        let helper = app.join("helper.ts");
        fs::write(&helper, "export { answer } from '@shared/notes';").unwrap();
        let manifest = package.join("package.json");
        fs::write(&manifest, r#"{"main":"index.ts"}"#).unwrap();
        let entry = package.join("index.ts");
        fs::write(&entry, "export { answer } from './value';").unwrap();
        let value = package.join("value.ts");
        fs::write(&value, "export const answer = 1;").unwrap();
        let mut inputs = InputWatch::new(&app);
        inputs.watch_typescript();
        fs::write(package.join("unused.ts"), "unreachable").unwrap();
        fs::create_dir_all(modules.join("unrelated")).unwrap();
        fs::create_dir_all(app.join("node_modules/@shared/unrelated")).unwrap();
        inputs.rebuild(false, |_| panic!("unrelated dependency triggered a reload"));

        let mut builds = 0;
        fs::write(&value, "export const answer = 100;").unwrap();
        inputs.rebuild(false, |_| builds += 1);
        assert_eq!(builds, 1);
        fs::write(&manifest, r#"{"main":"next.ts"}"#).unwrap();
        inputs.rebuild(false, |_| builds += 1);
        assert_eq!(builds, 2);
        fs::write(&value, "retired").unwrap();
        inputs.rebuild(false, |_| panic!("retired transitive dependency"));
        let next = package.join("next.ts");
        fs::write(&next, "export const answer = 2;").unwrap();
        inputs.rebuild(false, |_| {
            builds += 1;
            if builds == 3 {
                fs::write(&next, "export const answer = 30;").unwrap();
            }
        });
        assert_eq!(builds, 4);
        fs::remove_file(&next).unwrap();
        inputs.rebuild(false, |_| builds += 1);
        assert_eq!(builds, 5);
        let local = app.join("node_modules/@shared/notes");
        fs::create_dir_all(&local).unwrap();
        fs::write(local.join("index.ts"), "export const answer = 6;").unwrap();
        inputs.rebuild(false, |_| builds += 1);
        assert_eq!(builds, 6);
        fs::write(&next, "export const answer = 60;").unwrap();
        inputs.rebuild(false, |_| panic!("shadowed hoisted dependency"));
        fs::remove_dir_all(&local).unwrap();
        inputs.rebuild(false, |_| builds += 1);
        assert_eq!(builds, 7);
        fs::write(&helper, "export const answer = 4;").unwrap();
        inputs.rebuild(false, |_| builds += 1);
        fs::write(&next, "export const answer = 500;").unwrap();
        inputs.rebuild(false, |_| panic!("dependency is no longer imported"));
    }
    #[test]
    fn discovered_imports_follow_edits_refusals_and_removed_edges() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().canonicalize().unwrap();
        fs::write(
            app.join("app.json"),
            r#"{"name":"Watcher","lang":"en","app":{"id":"org.example.watch","name":"Watcher"}}"#,
        )
        .unwrap();
        let entry = app.join("app.contract");
        let first = app.join(".parts/first.contract");
        let next = app.join(".parts/next.contract");
        fs::create_dir(first.parent().unwrap()).unwrap();
        let use_card = |file: &str| {
            format!("use {{ Card }} from \"./.parts/{file}.contract\"\ncomponent App:\n  view:\n    Card()\n")
        };
        let card = |text: &str| format!("component Card:\n  view:\n    text \"{text}\"\n");
        fs::write(&entry, use_card("first")).unwrap();
        #[cfg(target_os = "macos")]
        {
            let mut paths = Vec::new();
            let native = exact_macos::build::build_dev_generation_observing(
                &app,
                temp.path(),
                Some(1),
                Some(&mut paths),
            );
            assert!(
                native.is_err() && paths.contains(&first),
                "the native refusal must report the missing import"
            );
        }
        let mut inputs = InputWatch::new(&app);
        let mut server = DevServer::bind(app.clone(), Some(0)).unwrap();
        let publish = |watch: &mut InputWatch, server: &mut DevServer| {
            let outcome = server.rebuild();
            watch.observe(SourceTarget::Web, outcome.source_paths, outcome.passed);
            outcome.passed
        };
        let mut results = Vec::new();
        inputs.rebuild(true, |watch| results.push(publish(watch, &mut server)));
        assert_eq!(
            results,
            [false, false],
            "reconcile the newly discovered missing import once"
        );
        inputs.rebuild(false, |_| panic!("unchanged refusal rebuilt"));

        fs::write(&first, card("First")).unwrap();
        results.clear();
        inputs.rebuild(false, |watch| results.push(publish(watch, &mut server)));
        assert_eq!(
            results,
            [true],
            "creating the missing import repairs the preview"
        );
        let staged = first.with_file_name("replacement");
        fs::write(&staged, card("Other")).unwrap();
        crate::ops::dev::dev_tests::replace_preserving_time(&staged, &first);
        results.clear();
        inputs.rebuild(false, |watch| results.push(publish(watch, &mut server)));
        assert_eq!(
            results,
            [true],
            "a replacement can keep the size and write time"
        );
        let (_, _, html) = crate::ops::dev::dev_tests::http_get(server.port(), "/");
        assert!(html.contains("Other"));

        fs::remove_file(&first).unwrap();
        results.clear();
        inputs.rebuild(false, |watch| results.push(publish(watch, &mut server)));
        assert_eq!(results, [false]);

        fs::write(&next, card("Discovered")).unwrap();
        fs::write(&entry, use_card("next")).unwrap();
        results.clear();
        inputs.rebuild(false, |watch| {
            results.push(publish(watch, &mut server));
            if results.len() == 1 {
                fs::write(&next, card("Saved during discovery")).unwrap();
            }
        });
        assert_eq!(
            results,
            [true, true],
            "reconcile a save before the new import was watched"
        );
        let (status, _, html) = crate::ops::dev::dev_tests::http_get(server.port(), "/");
        assert_eq!(status, 200);
        assert!(html.contains("Saved during discovery"));

        fs::write(&first, card("Retired")).unwrap();
        inputs.rebuild(false, |_| panic!("removed dependency rebuilt"));
        fs::write(&entry, "component App:\n  view:\n    text \"Standalone\"\n").unwrap();
        results.clear();
        inputs.rebuild(false, |watch| results.push(publish(watch, &mut server)));
        assert_eq!(
            results,
            [true],
            "retiring the final imported edge needs no follow-up"
        );
        fs::remove_file(&next).unwrap();
        inputs.rebuild(false, |_| panic!("retired import removal rebuilt"));
    }
    #[test]
    fn unavailable_inputs_remain_watched_until_each_target_retires_them() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let hidden = root.join(".shared.contract");
        let mut inputs = InputWatch::new(&root);
        inputs.observe(SourceTarget::Web, vec![hidden.clone()], false);
        inputs.observe(SourceTarget::Macos, vec![hidden.clone()], true);
        inputs.rebuild(false, |_| {});
        inputs.observe(SourceTarget::Web, Vec::new(), false);
        inputs.observe(SourceTarget::Macos, Vec::new(), true);
        fs::write(&hidden, "repaired").unwrap();
        let mut builds = 0;
        inputs.rebuild(false, |_| builds += 1);
        assert_eq!(builds, 1);
        inputs.observe(SourceTarget::Web, Vec::new(), true);
        fs::remove_file(hidden).unwrap();
        inputs.rebuild(false, |_| panic!("both targets retired this path"));
    }
}

#[cfg(test)]
mod publisher_tests;
