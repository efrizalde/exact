//! Mach-O `xcrun nm` symbol classifier for feature and marker audits.
//! Separates C entry points, Objective-C classes/selectors, and Swift declarations
//! from the app's `-module-name` prefix using `xcrun swift-demangle --expand`.
use std::collections::HashSet;
use std::io::Write;
use std::process::Stdio;

pub struct SymbolIndex<'a> {
    c_symbols: HashSet<&'a str>,
    objc_classes: HashSet<&'a str>,
    objc_selectors: HashSet<&'a str>,
    swift_decls: HashSet<String>,
}

impl<'a> SymbolIndex<'a> {
    pub fn parse(symbols: &'a str) -> crate::Result<Self> {
        let mut index = Self {
            c_symbols: HashSet::new(),
            objc_classes: HashSet::new(),
            objc_selectors: HashSet::new(),
            swift_decls: HashSet::new(),
        };
        let mut swift_syms = Vec::new();
        for sym in symbols.lines().filter_map(nm_symbol) {
            if let Some(cls) = sym
                .strip_prefix("_OBJC_CLASS_$_")
                .or_else(|| sym.strip_prefix("_OBJC_METACLASS_$_"))
            {
                index.objc_classes.insert(cls);
                if let Some(decl) = cls.strip_prefix("_TtC").and_then(swift_ttc_decl) {
                    index.swift_decls.insert(decl.to_owned());
                }
            } else if let Some(rest) = sym
                .strip_prefix("__DATA__TtC")
                .or_else(|| sym.strip_prefix("__METACLASS_DATA__TtC"))
            {
                if let Some(decl) = swift_ttc_decl(rest) {
                    index.swift_decls.insert(decl.to_owned());
                }
            } else if sym.starts_with("-[") || sym.starts_with("+[") {
                if let Some((_, sel)) = sym.split_once(' ') {
                    index.objc_selectors.extend(
                        sel.trim_end_matches(']')
                            .split(':')
                            .filter(|s| !s.is_empty()),
                    );
                }
            } else if let Some(mangled) = swift_mangled_name(sym) {
                swift_syms.push(mangled);
            } else if let Some(c_name) = sym.strip_prefix('_') {
                index.c_symbols.insert(c_name);
            }
        }
        if !swift_syms.is_empty() {
            let mut cmd = crate::tool_command("xcrun");
            cmd.args(["swift-demangle", "--expand"]);
            let expanded = run_demangler(&mut cmd, &swift_syms)?;
            parse_demangled_identifiers(&expanded, &mut index.swift_decls);
        }
        Ok(index)
    }

    pub fn has_c_symbol(&self, name: &str) -> bool {
        self.c_symbols.contains(name)
    }

    pub fn has_c_suffix(&self, suffix: &str) -> bool {
        self.c_symbols.iter().any(|sym| sym.ends_with(suffix))
    }

    pub fn has_root(&self, name: &str) -> bool {
        self.c_symbols.contains(name)
            || self.objc_classes.contains(name)
            || self.objc_selectors.contains(name)
            || self.swift_decls.contains(name)
    }

    pub fn matching<'b>(&self, names: &[&'b str]) -> Vec<&'b str> {
        names.iter().copied().filter(|n| self.has_root(n)).collect()
    }

    pub fn image_roots(&self) -> Vec<&'static str> {
        let mut out = self.matching(&[
            "SceneImageView",
            "ImageLoader",
            "ImageDecodeScheduler",
            "ImageDiskCache",
            "ImagePixels",
            "exact_images_snapshot_source",
        ]);
        if self.c_symbols.iter().any(|sym| {
            *sym == "exact_images_clock_shown_create"
                || sym.starts_with("exact_images_clock_shown_create_")
        }) {
            out.push("exact_images_clock_shown_create");
        }
        out
    }
}

fn nm_symbol(line: &str) -> Option<&str> {
    let (first, rest) = line.trim_start().split_once(char::is_whitespace)?;
    let rest = rest.trim_start();
    if first.len() == 1 && first.bytes().all(|b| b.is_ascii_alphabetic()) {
        return (!rest.is_empty()).then_some(rest);
    }
    let sym = rest.split_once(char::is_whitespace)?.1.trim_start();
    (!sym.is_empty()).then_some(sym)
}

fn take_len_ident(s: &str) -> Option<(&str, &str)> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let len: usize = s[..digits].parse().ok().filter(|&n| n > 0)?;
    let rest = &s[digits..];
    Some((rest.get(..len)?, &rest[len..]))
}

fn swift_ttc_decl(rest: &str) -> Option<&str> {
    Some(take_len_ident(take_len_ident(rest)?.1)?.0)
}

fn swift_mangled_name(sym: &str) -> Option<String> {
    if sym.starts_with("_$s") || sym.starts_with("_$S") {
        Some(sym.to_owned())
    } else if let Some(body) = sym
        .strip_prefix("l_$s")
        .or_else(|| sym.strip_prefix("_objc_classes_$s"))
    {
        Some(format!("_$s{body}"))
    } else {
        None
    }
}

pub(crate) fn run_demangler(
    cmd: &mut std::process::Command,
    swift_syms: &[String],
) -> crate::Result<String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            crate::Failure::environment(format!(
                "cannot start xcrun swift-demangle: {e}; install Xcode or check EXACT_APPLE_TOOLS"
            ))
        })?;
    let stdin = child.stdin.take();
    let (writer_res, output_res) = std::thread::scope(|scope| {
        let writer = stdin.map(|mut stdin| {
            scope.spawn(move || -> std::io::Result<()> {
                for sym in swift_syms {
                    writeln!(stdin, "{sym}")?;
                }
                stdin.flush()
            })
        });
        let output = child.wait_with_output();
        let written = match writer {
            Some(handle) => handle
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("swift-demangle writer panicked"))),
            None => Ok(()),
        };
        (written, output)
    });
    let output = output_res.map_err(|e| {
        crate::Failure::environment(format!(
            "xcrun swift-demangle failed to finish: {e}; check Xcode"
        ))
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(crate::Failure::environment(format!(
            "xcrun swift-demangle exited with {}: {}; install Xcode or check EXACT_APPLE_TOOLS",
            output.status,
            stderr.trim()
        )));
    }
    if let Err(e) = writer_res {
        return Err(crate::Failure::Internal(format!(
            "xcrun swift-demangle closed stdin before reading all symbols: {e}"
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(crate) fn parse_demangled_identifiers(expanded: &str, out: &mut HashSet<String>) {
    let mut skip_indent: Option<usize> = None;
    for line in expanded.lines() {
        let indent = line.bytes().take_while(|&b| b == b' ').count();
        let trimmed = &line[indent..];
        if let Some(level) = skip_indent {
            if indent > level {
                continue;
            }
            skip_indent = None;
        }
        if trimmed == "kind=LabelList" {
            skip_indent = Some(indent);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("kind=Identifier, text=\"") {
            if let Some(ident) = rest.strip_suffix('"') {
                out.insert(ident.to_owned());
            }
        }
    }
}
