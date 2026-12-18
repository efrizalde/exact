//! Every byte of a bundle is attributed to a group (LLP 1172.006 E9): a Rust crate, the Swift
//! module, a generated source location, the system imports, the linker's own, a resource, or
//! the headers and link edit that no symbol owns. `apple/ledger.toml` caps each device group.
use crate::Result;
use std::{collections::BTreeMap, fs, path::Path};

mod v0;

pub type Ledger = BTreeMap<String, u64>;

/// What the link map's symbols do not cover in the stripped executable.
pub const UNOWNED: &str = "headers-alignment-and-linkedit";
/// Remapped generated source locations are stable under the named code ceiling.
pub const BUILD_PATHS: &str = "build-source-paths";
const RESOURCE: &str = "resource:";

/// The executable's groups, from the link map written before stripping, and each other file of
/// the bundle as a resource.
pub fn of_bundle(map: &Path, bundle: &Path, executable: &Path) -> Result<Ledger> {
    // The linker writes literal-string bytes into the map without UTF-8 escaping.
    let bytes = fs::read(map).map_err(|e| format!("read {}: {e}", map.display()))?;
    let size = fs::metadata(executable).map_err(|e| e.to_string())?.len();
    let app_module = bundle_scene_module(bundle);
    let mut ledger = of_link_map_for_module(&bytes, size, app_module.as_deref())?;
    resources(bundle, bundle, executable, &mut ledger)?;
    Ok(ledger)
}

fn bundle_scene_module(bundle: &Path) -> Option<String> {
    let plist = fs::read_to_string(bundle.join("Info.plist")).ok()?;
    let after = plist.split_once("<key>UISceneDelegateClassName</key>")?.1;
    let start = after.find("<string>")? + "<string>".len();
    let value = after[start..].split_once("</string>")?.0.trim();
    let (module, _) = value.rsplit_once('.')?;
    (!module.is_empty()).then(|| module.to_owned())
}

fn resources(
    directory: &Path,
    bundle: &Path,
    executable: &Path,
    ledger: &mut Ledger,
) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            resources(&path, bundle, executable, ledger)?;
        } else if path != executable {
            let name = path.strip_prefix(bundle).map_err(|e| e.to_string())?;
            let bytes = fs::metadata(&path).map_err(|e| e.to_string())?.len();
            ledger.insert(format!("{RESOURCE}{}", name.display()), bytes);
        }
    }
    Ok(())
}

/// The crate a Rust symbol's path starts in, from either mangling.
pub fn rust_crate(name: &str) -> Option<&str> {
    if let Some(rest) = name.strip_prefix("__ZN") {
        return identifier(rest);
    }
    let rest = name.strip_prefix("__R")?;
    // A crate root is `C`, an optional `s<base62>_` disambiguator, then a length-prefixed name.
    (0..rest.len())
        .filter(|&i| rest.as_bytes()[i] == b'C')
        .find_map(|i| {
            let mut tail = &rest[i + 1..];
            if let Some(after) = tail.strip_prefix('s') {
                tail = &after[after.find('_')? + 1..];
            }
            identifier(tail)
        })
}

fn identifier_tail(text: &str) -> Option<(&str, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let length: usize = text[..digits].parse().ok().filter(|&n| n > 0)?;
    let name = text.get(digits..digits + length)?;
    let mut chars = name.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic() || first == '_')
        .then_some(())
        .filter(|()| chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|()| (name, &text[digits + length..]))
}

fn identifier(text: &str) -> Option<&str> {
    identifier_tail(text).map(|(name, _)| name)
}

fn swift_module_tail(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix("_$s").and_then(identifier_tail)
}

fn link_map_rows(map: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut section = "";
    map.lines().filter_map(move |line| {
        if let Some(header) = line.strip_prefix("# ") {
            if header.ends_with(':') {
                section = header;
            }
            return None;
        }
        Some((section, line))
    })
}

/// Groups the map's live symbols; what they leave of `total` is `UNOWNED`.
pub fn of_link_map(bytes: &[u8], total: u64) -> Result<Ledger> {
    of_link_map_for_module(bytes, total, None)
}

/// Groups the map's live symbols using an explicit app Swift module when known
/// (such as from `Info.plist`), falling back to link-map inference otherwise.
pub fn of_link_map_for_module(
    bytes: &[u8],
    total: u64,
    app_module: Option<&str>,
) -> Result<Ledger> {
    let map = String::from_utf8_lossy(bytes);
    let mut objects: BTreeMap<u32, String> = BTreeMap::new();
    let mut symbols: Vec<(u32, u64, &str)> = Vec::new();
    // Mach-O zero-fill sections occupy virtual memory but no bytes in the file.
    let mut zero_fill = Vec::new();
    let hex = |value: &str| u64::from_str_radix(value.trim().trim_start_matches("0x"), 16).ok();
    for (section, line) in link_map_rows(&map) {
        if section == "Object files:" {
            if let Some((index, path)) = line.strip_prefix('[').and_then(|l| l.split_once(']')) {
                if let Ok(index) = index.trim().parse() {
                    objects.insert(index, path.trim().to_string());
                }
            }
            continue;
        }
        if section == "Sections:" {
            let mut fields = line.split_whitespace();
            let start = fields.next().and_then(hex);
            let size = fields.next().and_then(hex);
            if fields.next() == Some("__DATA")
                && matches!(fields.next(), Some("__bss" | "__common" | "__thread_bss"))
            {
                if let (Some(start), Some(size)) = (start, size) {
                    zero_fill.push(start..start.saturating_add(size));
                }
            }
            continue;
        }
        if section != "Symbols:" {
            continue;
        }
        let mut fields = line.splitn(3, '\t');
        let (Some(address), Some(size), Some(rest)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if hex(address).is_some_and(|addr| zero_fill.iter().any(|range| range.contains(&addr))) {
            continue;
        }
        let Some(size) = hex(size) else {
            continue;
        };
        let Some((index, name)) = rest.strip_prefix('[').and_then(|l| l.split_once(']')) else {
            continue;
        };
        let index = index
            .trim()
            .parse()
            .ok()
            .filter(|i| objects.contains_key(i))
            .ok_or_else(|| format!("link map names no object file for {line}"))?;
        symbols.push((index, size, name.trim()));
    }
    let swift_objects = infer_swift_objects(&objects, &symbols, app_module);
    let mut ledger = Ledger::new();
    for (index, size, name) in symbols {
        let object = &objects[&index];
        let swift_object = swift_objects.get(&index).map(String::as_str);
        *ledger.entry(group(name, object, swift_object)).or_insert(0) += size;
    }
    let live: u64 = ledger.values().sum();
    if live > total {
        return Err(format!("link-map symbols {live} exceed executable bytes {total}").into());
    }
    ledger.insert(UNOWNED.into(), total - live);
    Ok(ledger)
}

fn stem_matches_module(path: &Path, module: &str) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|stem| {
            stem == module
                || stem
                    .strip_prefix(module)
                    .is_some_and(|rest| rest.starts_with('-'))
        })
}

fn infer_swift_objects(
    objects: &BTreeMap<u32, String>,
    symbols: &[(u32, u64, &str)],
    app_module: Option<&str>,
) -> BTreeMap<u32, String> {
    let mut found: BTreeMap<u32, (String, bool)> = BTreeMap::new();
    let mut swift_object_indices = std::collections::HashSet::new();
    for &(index, _, name) in symbols {
        if name.starts_with("_$s") || name.starts_with("$s") || name.starts_with("l_$s") {
            swift_object_indices.insert(index);
        }
    }
    if let Some(module) = app_module {
        for (&index, object) in objects {
            if !object.ends_with(".o") || object.contains(".a(") {
                continue;
            }
            let path = Path::new(object);
            let is_exact_host = path.file_name().and_then(|f| f.to_str()) == Some("ExactHost.o");
            if is_exact_host
                || (stem_matches_module(path, module) && swift_object_indices.contains(&index))
            {
                found.insert(index, (module.to_owned(), true));
            }
        }
    }
    for &(index, _, name) in symbols {
        if matches!(found.get(&index), Some(&(_, true))) {
            continue;
        }
        let object = &objects[&index];
        if !object.ends_with(".o") || object.contains(".a(") {
            continue;
        }
        let Some((module, tail)) = swift_module_tail(name) else {
            continue;
        };
        let path = Path::new(object);
        let is_exact_host = path.file_name().and_then(|f| f.to_str()) == Some("ExactHost.o");
        let exact = stem_matches_module(path, module)
            || (is_exact_host
                && (tail.starts_with("11AppDelegate") || tail.starts_with("13SceneDelegate")));
        if exact {
            found.insert(index, (module.to_owned(), true));
        } else if is_exact_host {
            found.entry(index).or_insert((module.to_owned(), false));
        }
    }
    found.into_iter().map(|(i, (m, _))| (i, m)).collect()
}

fn group(name: &str, object: &str, swift_object: Option<&str>) -> String {
    if let Some(name) = rust_crate(name) {
        return format!("rust:{name}");
    }
    if object == "linker synthesized" {
        "linker-synthesized".into()
    } else if object.ends_with(".tbd")
        || object.ends_with(".dylib")
        || object.contains(".framework/")
    {
        // Stubs and pointers the executable holds for a system library's symbols.
        "system-imports".into()
    } else if let Some(module) = swift_object {
        format!("swift:{module}")
    } else if object.contains("compiler_builtins") {
        "rust:compiler_builtins".into()
    } else if object.contains(".a(")
        && name.starts_with("literal string: exact3/generated/")
        && name.ends_with(".rs")
    {
        BUILD_PATHS.into()
    } else if object.contains("libExactTransport.a(") {
        "swift:ExactTransport".into()
    } else if object.contains("libExactVectors.a(") {
        "swift:ExactVectors".into()
    } else if object.contains(".a(") {
        // Constants and literals in the one optimized Rust object; the map names no crate.
        "rust-unnamed-data".into()
    } else if stem_matches_module(Path::new(object), "ExactHello") {
        "swift:ExactHello".into()
    } else {
        let file = Path::new(object)
            .file_name()
            .map_or(object.into(), |f| f.to_string_lossy());
        format!("object:{file}")
    }
}

/// What a release link of a product on the incremental core must not hold (LLP 1190 C8),
/// by group and crate: the parsers a shipped plan does not need, the symbolizer the
/// standard panic hook keeps, URL and routing tables, motion, the standard library, and
/// the copied engine with the adapter that enters it. A name ending `_` is a prefix.
pub const FORBIDDEN: &[(&str, &[&str])] = &[
    ("css-parser", &["cssparser"]),
    ("json-parser", &["serde_json"]),
    (
        "symbolizer",
        &["gimli", "rustc_demangle", "addr2line", "object"],
    ),
    (
        "routing",
        &[
            "url",
            "idna",
            "icu_",
            "percent_encoding",
            "utf8_iter",
            "zerovec",
        ],
    ),
    ("motion", &["exact_motion"]),
    ("std", &["std"]),
    ("copied-engine", &["exact_kernel", "exact_runner", "taffy"]),
];

/// Entry points whose presence among a link's live symbols shows a forbidden group is
/// reachable, each a fragment of a symbol's name: the current engine's link registry and
/// its rows, the panic hook that keeps the symbolizer, and the parsers' entries.
pub const SENTINELS: &[(&str, &str)] = &[
    ("copied-engine", "_exact_links_"),
    ("symbolizer", "3std9panicking12default_hook"),
    ("json-parser", "10serde_json2de"),
    ("css-parser", "9cssparser6parser"),
    ("routing", "3url6parser"),
];

/// The forbidden group and crate a crate name belongs to.
fn forbidden_crate(name: &str) -> Option<(&'static str, &'static str)> {
    FORBIDDEN.iter().find_map(|(group, crates)| {
        let named = |c: &&&str| match c.strip_suffix('_') {
            Some(_) => name.starts_with(**c),
            None => name == **c,
        };
        crates.iter().find(named).map(|c| (*group, *c))
    })
}

/// The crate of a link input, from an archive member or object named `<crate>-<hash>.…`.
fn object_crate(path: &str) -> Option<&str> {
    let file = path.rsplit('/').next()?;
    let member = file.split_once('(').map_or(file, |(_, m)| m);
    let (name, hash) = member.split_once('-')?;
    let hash = hash.split('.').next()?;
    (hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some(name)
}

/// What one forbidden crate holds of a link's live bytes, by what the map can say of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub group: &'static str,
    /// The crate, or the prefix its crates share.
    pub name: &'static str,
    /// Bytes of the symbols the crate defines.
    pub owned: u64,
    /// Bytes of other crates' symbols instantiated over the crate's functions or closures.
    pub inlined: u64,
    /// Bytes of other crates' symbols that name only the crate's types. Not charged.
    pub named: u64,
}

/// The forbidden-object reading of one release link (LLP 1190 C8).
#[derive(Debug, Default, PartialEq)]
pub struct Forbidden {
    /// Each link input of a forbidden crate.
    pub objects: Vec<String>,
    /// Each forbidden crate the live symbols define, are instantiated over or name.
    pub crates: Vec<Held>,
    /// Each sentinel entry point a live symbol reaches.
    pub sentinels: Vec<String>,
    /// Live Rust symbols whose names the gate could not read: how many, their bytes and
    /// the first. An unread name could be any crate's, so it refuses the link.
    pub unread: Option<(usize, u64, String)>,
}

impl Forbidden {
    /// What refuses the link, one row a finding; a link that passes has none.
    pub fn findings(&self) -> Vec<String> {
        let own = self.crates.iter().filter(|c| c.owned > 0).map(|c| {
            let (group, name, bytes) = (c.group, c.name, c.owned);
            format!("contribution of {group}: {name} holds {bytes} B")
        });
        let inlined = self.crates.iter().filter(|c| c.inlined > 0).map(|c| {
            let (group, name, bytes) = (c.group, c.name, c.inlined);
            format!("contribution of {group}: symbols instantiated over {name}'s functions hold {bytes} B")
        });
        let unread = self.unread.iter().map(|(count, bytes, first)| {
            format!("unread: {count} Rust symbols holding {bytes} B have names the gate cannot read, the first {first}")
        });
        let objects = self.objects.iter().cloned();
        objects
            .chain(own)
            .chain(inlined)
            .chain(self.sentinels.iter().cloned())
            .chain(unread)
            .collect()
    }

    /// Scoped copied-engine findings for `std` Core products (LLP 1237.000 D3): refuses
    /// any `exact_kernel`, `exact_runner`, or `taffy` object/contribution/sentinel plus
    /// unread Rust symbols while allowing `std` and `serde_json`.
    pub fn copied_engine_findings(&self) -> Vec<String> {
        let objects = self
            .objects
            .iter()
            .filter(|o| o.starts_with("object of copied-engine:"))
            .cloned();
        let own = self
            .crates
            .iter()
            .filter(|c| c.group == "copied-engine" && c.owned > 0)
            .map(|c| {
                let (group, name, bytes) = (c.group, c.name, c.owned);
                format!("contribution of {group}: {name} holds {bytes} B")
            });
        let inlined = self
            .crates
            .iter()
            .filter(|c| c.group == "copied-engine" && c.inlined > 0)
            .map(|c| {
                let (group, name, bytes) = (c.group, c.name, c.inlined);
                format!("contribution of {group}: symbols instantiated over {name}'s functions hold {bytes} B")
            });
        let sentinels = self
            .sentinels
            .iter()
            .filter(|s| s.starts_with("sentinel of copied-engine:"))
            .cloned();
        let unread = self.unread.iter().map(|(count, bytes, first)| {
            format!("unread: {count} Rust symbols holding {bytes} B have names the gate cannot read, the first {first}")
        });
        objects
            .chain(own)
            .chain(inlined)
            .chain(sentinels)
            .chain(unread)
            .collect()
    }

    /// What the link holds that only names a forbidden crate's types: reported beside
    /// the findings, and charged to no one.
    pub fn named_only(&self) -> Vec<String> {
        let named = self.crates.iter().filter(|c| c.named > 0);
        named
            .map(|c| {
                let (group, name, bytes) = (c.group, c.name, c.named);
                format!(
                    "named only, not charged, {group}: symbols naming {name}'s types hold {bytes} B"
                )
            })
            .collect()
    }

    /// The reading as a table: a row a crate, then the totals.
    pub fn table(&self) -> String {
        let row = |name: &str, owned: u64, inlined: u64, named: u64| {
            format!("{name:<16} {owned:>10} {inlined:>10} {named:>10}\n")
        };
        let mut out = format!(
            "{:<16} {:>10} {:>10} {:>10}\n",
            "crate", "owned", "inlined", "named only"
        );
        let mut total = [0u64; 3];
        for c in &self.crates {
            out.push_str(&row(c.name, c.owned, c.inlined, c.named));
            for (sum, bytes) in total.iter_mut().zip([c.owned, c.inlined, c.named]) {
                *sum += bytes;
            }
        }
        out + &row("total", total[0], total[1], total[2])
    }
}

/// A legacy-mangled Rust symbol: `__ZN…17h<16 hex digits>E`, with any vendor suffix.
fn legacy_rust(name: &str) -> bool {
    let Some(hash) = name.rfind("17h").and_then(|at| name.get(at + 3..)) else {
        return false;
    };
    let digit = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    let digits = hash.bytes().take_while(digit).count();
    let rest = &hash[digits..];
    name.starts_with("__ZN") && digits == 16 && (rest == "E" || rest.starts_with("E."))
}

/// The forbidden-object gate of LLP 1190 C8 over a release link's map, written before
/// stripping. It charges a forbidden crate with:
///
/// - each link input that is the crate's object or archive member;
/// - the bytes of each live symbol the crate defines: the root of the symbol's path, or of
///   the impl that holds it, read by the mangling's grammar, apart from the crate that
///   instantiated a generic;
/// - the bytes of each other live symbol instantiated over one of the crate's functions
///   or closures, as a generic argument or a self type. This is the evidence of inlining a
///   link map holds: such an instance exists only where that function or closure is used
///   and is its body wherever the optimizer inlined it. The map does not say how many of
///   the symbol's bytes those are, so the whole symbol is charged;
/// - a sentinel entry point reached by a live symbol.
///
/// A symbol of another crate that names only the crate's types (glue for a value, a
/// collection of it, a function merged under such a name) is reported and not charged:
/// its instructions are its own crate's. What the map cannot show is code inlined into a
/// function that is not instantiated over it: that leaves no name, in a symbol that
/// names the crate's types or in one that names nothing of it. A Rust symbol the gate
/// cannot read refuses the link. Dead-stripped symbols are not in the link and are not
/// read.
pub fn forbidden(map: &[u8]) -> Forbidden {
    let map = String::from_utf8_lossy(map);
    let mut out = Forbidden::default();
    let mut held: BTreeMap<(&str, &str), [u64; 3]> = BTreeMap::new();
    let mut reached = vec![0usize; SENTINELS.len()];
    for (section, line) in link_map_rows(&map) {
        if section == "Object files:" {
            let path = line.split_once(']').map_or("", |(_, path)| path.trim());
            if let Some((group, name)) = object_crate(path).and_then(forbidden_crate) {
                out.objects
                    .push(format!("object of {group}: {name} in {path}"));
            }
            continue;
        }
        if section != "Symbols:" {
            continue;
        }
        let mut fields = line.splitn(3, '\t');
        let (Some(_), Some(size), Some(rest)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let size = u64::from_str_radix(size.trim().trim_start_matches("0x"), 16).unwrap_or(0);
        let name = rest.split_once(']').map_or(rest, |(_, name)| name).trim();
        for (count, (_, fragment)) in reached.iter_mut().zip(SENTINELS) {
            *count += usize::from(name.contains(fragment));
        }
        let read = match v0::read(name) {
            Some(named) => Some(named),
            None if name.starts_with("__R") => None,
            None => match rust_crate(name) {
                Some(defined) => Some(v0::Named {
                    defined,
                    ..Default::default()
                }),
                None if legacy_rust(name) => None,
                None => continue,
            },
        };
        let Some(named) = read else {
            let (count, bytes, _) = out.unread.get_or_insert((0, 0, name.to_owned()));
            *count += 1;
            *bytes += size;
            continue;
        };
        // A symbol is charged once: to the crate that defines it, else to the first
        // forbidden crate it is instantiated over, else reported for the first it names.
        let class = [
            forbidden_crate(named.defined),
            named.over.iter().copied().find_map(forbidden_crate),
            named.types.iter().copied().find_map(forbidden_crate),
        ];
        if let Some((at, key)) = class.iter().enumerate().find_map(|(i, k)| Some((i, (*k)?))) {
            held.entry(key).or_insert([0; 3])[at] += size;
        }
    }
    out.crates = held
        .into_iter()
        .map(|((group, name), [owned, inlined, named])| Held {
            group,
            name,
            owned,
            inlined,
            named,
        })
        .collect();
    let reached = reached.iter().zip(SENTINELS).filter(|(&n, _)| n > 0);
    out.sentinels = reached
        .map(|(n, (group, fragment))| {
            format!("sentinel of {group}: {fragment} in {n} live symbols")
        })
        .collect();
    out
}

/// The executable's share of a ledger: everything but its resources.
pub fn executable_bytes(ledger: &Ledger) -> u64 {
    ledger
        .iter()
        .filter(|(group, _)| !group.starts_with(RESOURCE))
        .map(|(_, bytes)| bytes)
        .sum()
}

/// Sum the Swift modules into the Swift ceiling while retaining the raw link attribution.
pub fn components(ledger: &Ledger) -> Ledger {
    let mut groups = Ledger::new();
    for (name, bytes) in ledger {
        let group = if name.starts_with("swift:") {
            "swift"
        } else {
            name
        };
        *groups.entry(group.to_string()).or_default() += bytes;
    }
    groups
}

/// Check coarse ceilings and require the measured groups to account for the whole product.
pub fn check(
    app: &str,
    measured: &Ledger,
    recorded: &Ledger,
    executable: u64,
    bundle: u64,
) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, now) in components(measured) {
        match recorded.get(&name) {
            Some(&ceiling) if now > ceiling => failures.push(format!(
                "{app} {name}: measured {now} bytes exceeds ceiling {ceiling} bytes. Remove bytes."
            )),
            None => failures.push(format!(
                "{app} {name}: unrecorded group of {now} bytes. Attribute it in apple/ledger.toml."
            )),
            _ => {}
        }
    }
    let measured_executable = executable_bytes(measured);
    let measured_bundle = measured.values().sum::<u64>();
    if measured_executable != executable || measured_bundle != bundle {
        failures.push(format!(
            "{app}'s measured groups sum to {measured_executable} and {measured_bundle} bytes, expected {executable} and {bundle}. Fix the attribution."
        ));
    }
    failures
}

/// Read the live names, including non-UTF-8 literals, before the dead-stripped section.
pub fn live_symbols(map: &[u8]) -> Result<Vec<&[u8]>> {
    let mut lines = map.split(|&byte| byte == b'\n');
    if !lines.any(|line| line == b"# Symbols:") {
        return Err("link map lacks live symbols. Rebuild the device product.".into());
    }
    let mut names = Vec::new();
    for line in lines
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .skip_while(|line| line.starts_with(b"# Address"))
        .take_while(|line| !line.starts_with(b"# "))
    {
        let name = line
            .splitn(3, |&byte| byte == b'\t')
            .nth(2)
            .filter(|field| field.starts_with(b"["))
            .and_then(|field| {
                let close = field.iter().position(|&byte| byte == b']')?;
                field[close + 1..].strip_prefix(b" ")
            })
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!(
                    "invalid live symbol row: {:?}. Rebuild the device product.",
                    String::from_utf8_lossy(line)
                )
            })?;
        names.push(name);
    }
    if names.is_empty() {
        return Err("link map has no live symbols. Rebuild the device product.".into());
    }
    Ok(names)
}

pub fn product_link_map(product: &crate::build::Product) -> Result<Vec<u8>> {
    let directory = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    let path = directory.join("link.map");
    fs::read(&path)
        .map_err(|error| format!("read {}: {error}; rebuild the product", path.display()).into())
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
