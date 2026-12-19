//! Resolve only the toolchains each JVM probe needs.

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn setting(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub(super) fn isolated(mut args: impl Iterator<Item = String>) -> bool {
    let (mut ignored, mut exact, mut filters) = (false, false, 0);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--" => {
                filters += args.count();
                break;
            }
            "--ignored" => ignored = true,
            "--exact" => exact = true,
            "--skip" | "--test-threads" | "--format" | "--logfile" | "--shuffle-seed"
            | "--color" | "-Z" => {
                args.next();
            }
            value if !value.starts_with('-') => filters += 1,
            _ => {}
        }
    }
    ignored && exact && filters == 1
}

pub fn unavailable(reason: &str) -> ! {
    // Exiting would discard the other tests' results in a combined run.
    if isolated(env::args().skip(1)) {
        // Libtest cannot flush captured output once this process exits.
        writeln!(
            io::stderr().lock(),
            "Android JVM probe unavailable (exit 77): {reason}"
        )
        .expect("write the missing tool diagnostic");
        std::process::exit(77);
    }
    panic!("Android JVM probe unavailable: {reason}");
}

pub fn diagnostic(output: &[u8]) -> String {
    without_options(output, |name| env::var_os(name))
}

pub(super) fn without_options(output: &[u8], setting: impl Fn(&str) -> Option<OsString>) -> String {
    let mut text = String::from_utf8_lossy(output).into_owned();
    for key in ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"] {
        let banner = format!("Picked up {key}:");
        // A wrapper can set options again after the probe clears the inherited environment.
        if let Some(value) = setting(key) {
            text = text.replace(&format!("{banner} {}", value.to_string_lossy()), &banner);
        }
        text = text
            .split_inclusive('\n')
            .filter(|line| {
                let line = line.trim_start();
                !line
                    .strip_prefix("NOTE: ")
                    .unwrap_or(line)
                    .starts_with(&banner)
            })
            .collect();
    }
    text
}

pub(super) fn jdk_major(program: &str, output: &[u8]) -> Option<u32> {
    String::from_utf8_lossy(output).lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let version = match (program, words.next()?) {
            ("java", "java" | "openjdk") => match words.next()? {
                "version" => words.next()?,
                v => v,
            },
            ("javac", "javac") => words.next()?,
            _ => return None,
        };
        let version = version.trim_matches('"');
        version
            .strip_prefix("1.")
            .unwrap_or(version)
            .split(['.', '-', '+', '_'])
            .next()?
            .parse()
            .ok()
    })
}

// A launcher whose interpreter is missing also fails to spawn with NotFound.
pub(super) fn launcher(program: &OsStr) -> Option<PathBuf> {
    let path = Path::new(program);
    let present = |p: &Path| !matches!(p.symlink_metadata(), Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory));
    if path.components().count() > 1 {
        return present(path).then(|| path.to_path_buf());
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(path))
        .find(|p| present(p))
}

// macOS ships launchers on PATH even when it has no Java runtime.
pub(super) fn missing_mac_runtime(path: &Path, code: Option<i32>, stderr: &[u8]) -> bool {
    matches!(path.to_str(), Some("/usr/bin/java" | "/usr/bin/javac"))
        && code == Some(1)
        && String::from_utf8_lossy(stderr).contains("Unable to locate a Java Runtime")
}

pub struct Jdk(Option<PathBuf>);

impl Jdk {
    pub fn resolve(programs: &[&str]) -> Self {
        let required = || format!("{} 17 or newer", programs.join(" and "));
        if let Some(home) = setting("JAVA_HOME") {
            return Self::at(Some(home), programs)
                .unwrap_or_else(|reason| panic!("JAVA_HOME requires {}. {reason}", required()));
        }
        let studio = "/Applications/Android Studio.app/Contents/jbr/Contents/Home";
        Self::at(Some(studio.into()), programs).unwrap_or_else(|bundled| {
            Self::at(None, programs).unwrap_or_else(|path| {
                unavailable(&format!(
                    "Need {}. Android Studio reported {bundled}. PATH reported {path}.",
                    required()
                ))
            })
        })
    }

    pub(super) fn at(home: Option<PathBuf>, programs: &[&str]) -> Result<Self, String> {
        let jdk = Self(home);
        for &name in programs {
            let mut cmd = jdk.command(name);
            let path = Path::new(cmd.get_program()).display().to_string();
            let out = match cmd.arg("-version").output() {
                Ok(out) => out,
                Err(e)
                    if e.kind() == ErrorKind::NotFound && launcher(cmd.get_program()).is_none() =>
                {
                    return Err(format!("{path} not found"));
                }
                Err(e) => panic!("cannot run {path} -version: {e}"),
            };
            if !out.status.success() {
                if cfg!(target_os = "macos")
                    && jdk.0.is_none()
                    && launcher(cmd.get_program()).is_some_and(|p| {
                        missing_mac_runtime(
                            &p,
                            out.status.code(),
                            diagnostic(&out.stderr).as_bytes(),
                        )
                    })
                {
                    return Err(format!("no runtime for {path}"));
                }
                panic!("{path} -version failed with {}", out.status);
            }
            // The Java and javac launchers can use different streams for their versions.
            let major = [&out.stdout, &out.stderr]
                .into_iter()
                .find_map(|bytes| jdk_major(name, diagnostic(bytes).as_bytes()))
                .unwrap_or_else(|| panic!("{path} -version returned no recognizable version"));
            if major < 17 {
                return Err(format!("{path} reported major version {major}"));
            }
        }
        Ok(jdk)
    }

    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let program = Path::new(program.as_ref());
        let bin = self.0.as_ref().map(|home| home.join("bin"));
        let mut cmd = match &bin {
            Some(bin) if program == Path::new("java") || program == Path::new("javac") => {
                Command::new(bin.join(program))
            }
            _ => Command::new(program),
        };
        if let (Some(home), Some(bin)) = (&self.0, bin) {
            let path = env::var_os("PATH").unwrap_or_default();
            let path = env::join_paths([bin].into_iter().chain(env::split_paths(&path))).unwrap();
            cmd.env("JAVA_HOME", home).env("PATH", path);
        } else {
            cmd.env_remove("JAVA_HOME");
        }
        // Launchers can print option values as properties. The Kotlin script also
        // consults JAVACMD and can switch its main class before it invokes Java.
        for key in [
            "JAVA_TOOL_OPTIONS",
            "JDK_JAVA_OPTIONS",
            "_JAVA_OPTIONS",
            "JDK_JAVAC_OPTIONS",
            "JAVA_OPTS",
            "KOTLIN_OPTS",
            "JAVACMD",
            "KOTLIN_RUNNER",
            "KOTLIN_COMPILER",
            "KOTLIN_TOOL",
            "KOTLIN_HOME",
        ] {
            cmd.env_remove(key);
        }
        cmd
    }
}

// An unreadable candidate need not prevent a later installation from working.
#[derive(Default)]
struct Search(Option<String>);

impl Search {
    fn inspect<T>(&mut self, path: &Path, result: std::io::Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => {
                self.0
                    .get_or_insert_with(|| format!("cannot inspect {}: {e}", path.display()));
                None
            }
        }
    }

    fn metadata(&mut self, path: &Path, on_path: bool) -> Option<std::fs::Metadata> {
        match path.metadata() {
            Err(e) if on_path && e.kind() == ErrorKind::NotADirectory => None,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // A dangling link names an installation even though its target is absent.
                self.inspect(path, path.symlink_metadata())?;
                self.0
                    .get_or_insert_with(|| format!("cannot resolve {}", path.display()));
                None
            }
            result => self.inspect(path, result),
        }
    }

    fn file(&mut self, path: &Path) -> bool {
        let Some(metadata) = self.metadata(path, false) else {
            return false;
        };
        if metadata.is_file() {
            return true;
        }
        self.0
            .get_or_insert_with(|| format!("not a file: {}", path.display()));
        false
    }

    fn check(self) {
        if let Some(reason) = self.0 {
            panic!("{reason}");
        }
    }
}

pub fn android_jar(minimum: u32, allow_newer: bool) -> PathBuf {
    let selected = setting("ANDROID_HOME").or_else(|| setting("ANDROID_SDK_ROOT"));
    let mut roots = Vec::new();
    if let Some(root) = &selected {
        roots.push(root.clone());
    } else if let Some(home) = setting("HOME") {
        roots.extend([home.join("Library/Android/sdk"), home.join("Android/Sdk")]);
    }
    sdk_from(&roots, minimum, allow_newer).unwrap_or_else(|| {
        let suffix = if allow_newer { "+" } else { "" };
        let reason = format!("Android API {minimum}{suffix} android.jar required under {roots:?}");
        if selected.is_some() {
            panic!("{reason}");
        }
        unavailable(&reason)
    })
}

pub(super) fn sdk_from(roots: &[PathBuf], minimum: u32, allow_newer: bool) -> Option<PathBuf> {
    let mut search = Search::default();
    for root in roots {
        let platforms = root.join("platforms");
        if !allow_newer {
            let jar = platforms.join(format!("android-{minimum}/android.jar"));
            if search.file(&jar) {
                return Some(jar);
            }
            continue;
        }
        let Some(entries) = search.inspect(&platforms, platforms.read_dir()) else {
            continue;
        };
        let best = entries
            .filter_map(|entry| {
                let entry = search.inspect(&platforms, entry)?;
                let name = entry.file_name();
                let api: u32 = name
                    .to_str()?
                    .strip_prefix("android-")?
                    .split(['.', '-'])
                    .next()?
                    .parse()
                    .ok()?;
                let jar = entry.path().join("android.jar");
                (api >= minimum && search.file(&jar)).then_some((api, jar))
            })
            .max();
        if let Some((_, jar)) = best {
            return Some(jar);
        }
    }
    search.check();
    None
}

pub fn kotlin(jdk: &Jdk) -> (impl Fn() -> Command + '_, PathBuf) {
    let studio = "/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc";
    let path = env::var_os("PATH").unwrap_or_default();
    let selected = setting("KOTLINC");
    let library = setting("KOTLIN_STDLIB");
    let mut search = Search::default();
    if let Some(file) = &library {
        if !search.file(file) {
            search.check();
            panic!("KOTLIN_STDLIB file not found at {}", file.display());
        }
    }
    let mut candidates = Vec::new();
    if let Some(compiler) = &selected {
        candidates.push(compiler.clone());
    } else {
        candidates.push(PathBuf::from(studio));
        if let Some(home) = setting("HOME") {
            candidates.push(home.join(".local/kotlinc/bin/kotlinc"));
        }
        candidates.extend(
            env::split_paths(&path)
                .filter(|dir| !dir.as_os_str().is_empty())
                .map(|dir| dir.join("kotlinc")),
        );
    }
    let cache = setting("HOME").map(|home| home.join(".gradle/caches/modules-2/files-2.1"));
    let (program, args, stdlib) =
        kotlin_from(candidates, library, selected.is_some(), cache.as_deref()).unwrap_or_else(
            || {
                unavailable(
                    "no matching Kotlin compiler and standard library in Android Studio, \
                     the local installation, PATH or the Gradle cache",
                )
            },
        );
    let command = move || {
        let mut cmd = jdk.command(&program);
        cmd.args(&args);
        cmd
    };
    (command, stdlib)
}

pub(super) fn kotlin_from(
    candidates: Vec<PathBuf>,
    library: Option<PathBuf>,
    explicit: bool,
    cache: Option<&Path>,
) -> Option<(PathBuf, Vec<OsString>, PathBuf)> {
    let mut search = Search::default();
    for candidate in candidates {
        let Some(metadata) = search.metadata(&candidate, !explicit) else {
            if explicit {
                search.check();
                panic!("KOTLINC not found at {}", candidate.display());
            }
            continue;
        };
        if !metadata.is_file() {
            assert!(!explicit, "KOTLINC is not a file: {}", candidate.display());
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o111 == 0 {
                assert!(
                    !explicit,
                    "KOTLINC is not executable: {}",
                    candidate.display()
                );
                continue;
            }
        }
        let Some(compiler) = search.inspect(&candidate, candidate.canonicalize()) else {
            continue;
        };
        if let Some(stdlib) = library.clone().or_else(|| {
            let root = compiler.parent()?.parent()?;
            ["lib", "libexec/lib"]
                .map(|dir| root.join(dir).join("kotlin-stdlib.jar"))
                .into_iter()
                .find(|p| search.file(p))
        }) {
            return Some((compiler, Vec::new(), stdlib));
        }
        if explicit {
            search.check();
            panic!(
                "KOTLINC at {} needs an adjacent standard library or an explicit KOTLIN_STDLIB",
                candidate.display()
            );
        }
    }
    let cached = cache
        .filter(|_| !explicit)
        .and_then(|root| cached_command(root, library));
    if cached.is_none() {
        search.check();
    }
    cached
}

fn cached_command(
    cache: &Path,
    library: Option<PathBuf>,
) -> Option<(PathBuf, Vec<OsString>, PathBuf)> {
    let (version, compiler, stdlib) = cached_kotlin(cache, library)?;
    let mut jars = vec![compiler, stdlib.clone()];
    let jar = |module, release| cached_jar(cache, module, release);
    // Reflection can be an older dependency of the compiler.
    jars.extend(jar(
        "org.jetbrains.kotlin/kotlin-script-runtime",
        Release::Exact(&version),
    ));
    jars.extend(jar(
        "org.jetbrains.kotlin/kotlin-reflect",
        Release::Prefer(&version),
    ));
    jars.extend(jar(
        "org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm",
        Release::Latest,
    ));
    jars.extend(jar("org.jetbrains/annotations", Release::Latest));
    let args = vec![
        "-cp".into(),
        env::join_paths(jars).unwrap(),
        "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler".into(),
    ];
    Some((PathBuf::from("java"), args, stdlib))
}

impl Search {
    fn directories(&mut self, root: &Path) -> Vec<PathBuf> {
        let Some(entries) = self.inspect(root, root.read_dir()) else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| {
                let entry = self.inspect(root, entry)?;
                let path = entry.path();
                self.inspect(&path, entry.file_type())?
                    .is_dir()
                    .then_some(path)
            })
            .collect()
    }

    fn jars(&mut self, cache: &Path, module: &str) -> Vec<(String, PathBuf)> {
        let (_, artifact) = module.rsplit_once('/').unwrap();
        let mut jars = Vec::new();
        for dir in self.directories(&cache.join(module)) {
            let version = dir.file_name().unwrap().to_string_lossy();
            let release = version.split('-').next().unwrap();
            let Ok(key) = release
                .split('.')
                .map(str::parse)
                .collect::<Result<Vec<u32>, _>>()
            else {
                continue;
            };
            // A cache may hold only sources or metadata for this release.
            let file = format!("{artifact}-{version}.jar");
            for hash in self.directories(&dir) {
                let jar = hash.join(&file);
                if self.file(&jar) {
                    jars.push((key.clone(), version == release, version.to_string(), jar));
                }
            }
        }
        jars.sort_unstable();
        jars.into_iter()
            .rev()
            .map(|(_, _, version, path)| (version, path))
            .collect()
    }
}

pub(super) enum Release<'a> {
    Latest,
    Exact(&'a str),
    Prefer(&'a str),
}

pub(super) fn cached_jar(cache: &Path, module: &str, release: Release<'_>) -> Option<PathBuf> {
    let mut search = Search::default();
    let jars = search.jars(cache, module);
    let exact = |version: &str| jars.iter().find(|(v, _)| v == version);
    let result = match release {
        Release::Latest => jars.first(),
        Release::Exact(v) => exact(v),
        Release::Prefer(v) => exact(v).or_else(|| jars.first()),
    };
    if result.is_none() {
        search.check();
    }
    result.map(|(_, path)| path.clone())
}

pub(super) fn cached_kotlin(
    cache: &Path,
    library: Option<PathBuf>,
) -> Option<(String, PathBuf, PathBuf)> {
    let mut search = Search::default();
    let compilers = search.jars(cache, "org.jetbrains.kotlin/kotlin-compiler-embeddable");
    // A newer library from another project can contain metadata the compiler cannot read.
    let libraries = if library.is_none() {
        search.jars(cache, "org.jetbrains.kotlin/kotlin-stdlib")
    } else {
        Vec::new()
    };
    for (version, compiler) in compilers {
        if let Some(library) = library {
            return Some((version, compiler, library));
        }
        if let Some((_, path)) = libraries.iter().find(|(v, _)| *v == version) {
            return Some((version, compiler, path.clone()));
        }
    }
    search.check();
    None
}
