//! Plan font families for DirectWrite labels.
//!
//! A plan names its families and fallback stacks (`font "Geist"`,
//! `"Geist", system-ui, sans-serif`); the face files ship beside the
//! executable in a `fonts` directory, or in the directory
//! `EXACT_WINDOWS_FONTS` names. Those files form one custom
//! DirectWrite collection, and each plan stack resolves to its first
//! member that is loaded or installed, else the Windows face for its
//! generic member. Without shipped files the generic faces stand:
//! Segoe UI, Consolas for monospace, Georgia and Times New Roman for
//! serif. A family that fails to load never fails a frame.

use exact_plan::{Plan, StackMemberKind};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::Graphics::DirectWrite::*,
};

/// One resolved face: a family name and whether it lives in the
/// custom collection rather than the system collection.
#[derive(Clone, PartialEq)]
pub(super) struct Choice {
    name: Vec<u16>,
    custom: bool,
}

impl Choice {
    fn new(name: &str, custom: bool) -> Self {
        Self {
            name: name.encode_utf16().chain([0]).collect(),
            custom,
        }
    }

    fn system(name: &str) -> Self {
        Self::new(name, false)
    }

    pub(super) fn pcwstr(&self) -> PCWSTR {
        PCWSTR(self.name.as_ptr())
    }

    pub(super) fn custom(&self) -> bool {
        self.custom
    }

    pub(super) fn label(&self) -> String {
        String::from_utf16_lossy(&self.name[..self.name.len() - 1])
    }
}

pub(super) struct Fonts {
    collection: Option<IDWriteFontCollection>,
    families: Vec<String>,
    /// One choice per plan stack; empty without a plan.
    stacks: Vec<Choice>,
    sans: Choice,
    mono: Choice,
    // In-memory font data and its loader back the collection for as
    // long as any layout measured or painted from it lives.
    _bytes: Vec<Vec<u8>>,
    _loader: Option<IDWriteInMemoryFontFileLoader>,
}

impl Fonts {
    /// System faces only, for callers without a plan.
    pub(super) fn system() -> Self {
        Self {
            collection: None,
            families: Vec::new(),
            stacks: Vec::new(),
            sans: Choice::system("Segoe UI"),
            mono: Choice::system("Consolas"),
            _bytes: Vec::new(),
            _loader: None,
        }
    }

    /// Shipped font files plus the plan's stacks.
    pub(super) fn load(factory: &IDWriteFactory, plan: &Plan) -> Self {
        Self::from_dirs(factory, Some(plan), &font_dirs())
    }

    pub(super) fn from_dirs(
        factory: &IDWriteFactory,
        plan: Option<&Plan>,
        dirs: &[PathBuf],
    ) -> Self {
        let (collection, families, bytes, loader) = match load_collection(factory, dirs) {
            Some((collection, families, bytes, loader)) => {
                (Some(collection), families, bytes, Some(loader))
            }
            None => (None, Vec::new(), Vec::new(), None),
        };
        // Generic stacks prefer a shipped face: the app that ships
        // Geist means Geist where it says system-ui, and Geist Mono
        // where it says monospace.
        let sans = default_family(&families, "Geist", false)
            .map(|name| Choice::new(name, true))
            .unwrap_or_else(|| Choice::system("Segoe UI"));
        let mono = default_family(&families, "Geist Mono", true)
            .map(|name| Choice::new(name, true))
            .unwrap_or_else(|| Choice::system("Consolas"));
        let stacks = plan
            .map(|plan| resolve(factory, plan, &families, &sans, &mono))
            .unwrap_or_default();
        Self {
            collection,
            families,
            stacks,
            sans,
            mono,
            _bytes: bytes,
            _loader: loader,
        }
    }

    pub(super) fn choice(&self, stack: u16) -> &Choice {
        if let Some(choice) = self.stacks.get(usize::from(stack)) {
            return choice;
        }
        // The eight generic stacks keep ids 0-7 in every plan; an
        // unknown stack reads as the default sans.
        match stack {
            5 | 6 => &self.mono,
            _ => &self.sans,
        }
    }

    pub(super) fn collection(&self) -> Option<&IDWriteFontCollection> {
        self.collection.as_ref()
    }

    #[cfg(test)]
    pub(super) fn families(&self) -> &[String] {
        &self.families
    }
}

/// Where shipped faces live: `EXACT_WINDOWS_FONTS` first so it can
/// override, then a `fonts` directory beside the executable.
fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("EXACT_WINDOWS_FONTS").filter(|dir| !dir.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("fonts"));
        }
    }
    dirs
}

/// Font files under each directory, a few levels deep so both a flat
/// `fonts` directory and an app tree (`assets/fonts/...`) work.
fn font_files(dirs: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, seen: &mut HashSet<PathBuf>, files: &mut Vec<PathBuf>) {
        if depth > 4 || files.len() >= 512 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, depth + 1, seen, files);
            } else if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("ttf")
                        || ext.eq_ignore_ascii_case("otf")
                        || ext.eq_ignore_ascii_case("ttc")
                })
                && seen.insert(path.clone())
            {
                files.push(path);
            }
        }
    }
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for dir in dirs {
        walk(dir, 0, &mut seen, &mut files);
    }
    files
}

type Loaded = (
    IDWriteFontCollection,
    Vec<String>,
    Vec<Vec<u8>>,
    IDWriteInMemoryFontFileLoader,
);

/// Build the custom collection from the shipped files. Any failure
/// leaves the system faces in place; one bad file skips only itself.
fn load_collection(factory: &IDWriteFactory, dirs: &[PathBuf]) -> Option<Loaded> {
    let files = font_files(dirs);
    if files.is_empty() {
        return None;
    }
    let factory5 = factory.cast::<IDWriteFactory5>().ok()?;
    unsafe {
        let loader = factory5.CreateInMemoryFontFileLoader().ok()?;
        factory.RegisterFontFileLoader(&*loader).ok()?;
        let builder = factory5.CreateFontSetBuilder().ok()?;
        let mut bytes = Vec::new();
        let mut added = 0usize;
        for file in &files {
            let Ok(data) = std::fs::read(file) else {
                continue;
            };
            if data.is_empty() || data.len() > u32::MAX as usize {
                continue;
            }
            bytes.push(data);
            let data = bytes.last().unwrap();
            let reference = loader.CreateInMemoryFontFileReference(
                factory,
                data.as_ptr().cast(),
                data.len() as u32,
                None::<&windows::core::IUnknown>,
            );
            match reference.and_then(|font_file| builder.AddFontFile(&font_file)) {
                Ok(()) => added += 1,
                Err(error) => {
                    eprintln!("exact-windows: font {} skipped: {error}", file.display())
                }
            }
        }
        if added == 0 {
            return None;
        }
        let set = builder.CreateFontSet().ok()?;
        // The typographic family model groups Geist Medium and Geist
        // SemiBold under Geist, so weight 500/600 select their faces
        // instead of the nearest legacy family. Older Windows keeps
        // the font set's own grouping.
        let collection = match factory.cast::<IDWriteFactory6>() {
            Ok(factory6) => factory6
                .CreateFontCollectionFromFontSet(&set, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)
                .ok()?
                .cast::<IDWriteFontCollection>()
                .ok()?,
            Err(_) => factory5
                .CreateFontCollectionFromFontSet(&set)
                .ok()?
                .cast::<IDWriteFontCollection>()
                .ok()?,
        };
        let families = family_names(&collection);
        if families.is_empty() {
            return None;
        }
        eprintln!(
            "exact-windows: loaded {} font families: {}",
            families.len(),
            families.join(", ")
        );
        Some((collection, families, bytes, loader))
    }
}

/// The collection's family names, English where a family offers it.
fn family_names(collection: &IDWriteFontCollection) -> Vec<String> {
    let mut families = Vec::new();
    unsafe {
        for index in 0..collection.GetFontFamilyCount() {
            let Ok(family) = collection.GetFontFamily(index) else {
                continue;
            };
            let Ok(names) = family.GetFamilyNames() else {
                continue;
            };
            if names.GetCount() == 0 {
                continue;
            }
            let mut at = 0u32;
            let mut exists = windows::core::BOOL::default();
            if names
                .FindLocaleName(windows::core::w!("en-us"), &mut at, &mut exists)
                .is_err()
                || !exists.as_bool()
            {
                at = 0;
            }
            let Ok(length) = names.GetStringLength(at) else {
                continue;
            };
            let mut buffer = vec![0u16; length as usize + 1];
            if names.GetString(at, &mut buffer).is_err() {
                continue;
            }
            let name = String::from_utf16_lossy(&buffer[..length as usize]);
            if !name.is_empty() && !families.contains(&name) {
                families.push(name);
            }
        }
    }
    families
}

/// The shipped family a generic stack prefers: the named family when
/// present, else a monospace family for monospace stacks and a
/// non-monospace family otherwise.
fn default_family<'a>(families: &'a [String], preferred: &str, mono: bool) -> Option<&'a str> {
    if let Some(name) = families
        .iter()
        .find(|name| name.eq_ignore_ascii_case(preferred))
    {
        return Some(name);
    }
    families
        .iter()
        .find(|name| name.to_ascii_lowercase().contains("mono") == mono)
        .map(String::as_str)
}

/// Resolve every plan stack: the first member that is shipped or
/// installed wins; a generic member ends the walk with its Windows
/// face (or the shipped default for sans and monospace).
fn resolve(
    factory: &IDWriteFactory,
    plan: &Plan,
    loaded: &[String],
    sans: &Choice,
    mono: &Choice,
) -> Vec<Choice> {
    let system = unsafe {
        let mut collection = None;
        factory
            .GetSystemFontCollection(&mut collection, false)
            .ok()
            .and(collection)
    };
    let installed = |name: &str| -> bool {
        let Some(collection) = &system else {
            return false;
        };
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut index = 0u32;
        let mut exists = windows::core::BOOL::default();
        unsafe {
            collection
                .FindFamilyName(PCWSTR(wide.as_ptr()), &mut index, &mut exists)
                .is_ok()
                && exists.as_bool()
        }
    };
    plan.stacks
        .iter()
        .map(|stack| {
            for member_id in stack.members.iter() {
                let member = plan.stack_member(member_id);
                match member.kind {
                    StackMemberKind::Family => {
                        let Some(family) = member.family else {
                            continue;
                        };
                        let name = plan.str(plan.familie(family).name);
                        if let Some(actual) = loaded
                            .iter()
                            .find(|loaded| loaded.eq_ignore_ascii_case(name))
                        {
                            return Choice::new(actual, true);
                        }
                        if installed(name) {
                            return Choice::system(name);
                        }
                    }
                    StackMemberKind::UiSerif => return Choice::system("Georgia"),
                    StackMemberKind::Serif => return Choice::system("Times New Roman"),
                    StackMemberKind::UiMonospace | StackMemberKind::Monospace => {
                        return mono.clone()
                    }
                    _ => return sans.clone(),
                }
            }
            sans.clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labels::{Measurer, Style};
    use exact_plan::builder::{Face, PlanBuilder};
    use exact_scene::text::WhiteSpace;

    /// A plan declaring one family, in a stack after the eight
    /// generic stacks, falling back to sans-serif.
    fn plan_declaring(family: &str) -> Plan {
        let mut builder = PlanBuilder::new(0xdead_beef, 0x1234);
        let declared = builder.font_family(
            family,
            &[Face {
                source: "assets/fonts/InterVariable.ttf",
                weight: [400, 400],
                stretch: [1000, 1000],
                italic: false,
            }],
        );
        let stack = builder.font_stack(&[
            (StackMemberKind::Family, Some(declared)),
            (StackMemberKind::SansSerif, None),
        ]);
        assert_eq!(stack.0, 8);
        builder.finish().unwrap()
    }

    fn style(family: u16) -> Style {
        Style {
            size: 16.,
            weight: 400,
            italic: false,
            underline: false,
            strike: false,
            rtl: false,
            space: WhiteSpace::Normal,
            family,
            line_height: None,
            spacing: 0.,
            leading: 0.,
            clamp: 0,
        }
    }

    fn family_name(measure: &Measurer, stack: u16) -> String {
        let format = measure.format(&style(stack)).unwrap();
        unsafe {
            let length = format.GetFontFamilyNameLength() as usize;
            let mut buffer = vec![0u16; length + 1];
            format.GetFontFamilyName(&mut buffer).unwrap();
            String::from_utf16_lossy(&buffer[..length])
        }
    }

    fn width(measure: &Measurer, stack: u16) -> f32 {
        let layout = measure
            .layout(
                "The quick brown fox jumps over the lazy dog 0123456789",
                &style(stack),
                (16_777_216., 16_777_216.),
            )
            .unwrap();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics).unwrap() };
        metrics.width
    }

    #[test]
    fn shipped_font_file_resolves_and_measures() {
        // The workflow names the fixture directory through
        // EXACT_WINDOWS_FONTS, exercising discovery; a local run
        // points at the same fixture directly.
        let plan = plan_declaring("Inter Variable");
        let measure = if std::env::var_os("EXACT_WINDOWS_FONTS").is_some() {
            Measurer::with_plan(&plan).unwrap()
        } else {
            let fixtures =
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/tests/fixtures");
            Measurer::with_font_dirs(&plan, &[fixtures]).unwrap()
        };
        assert!(
            measure
                .fonts
                .families()
                .iter()
                .any(|name| name == "Inter Variable"),
            "loaded families: {:?}",
            measure.fonts.families()
        );
        assert_eq!(family_name(&measure, 8), "Inter Variable");
        assert_eq!(measure.fonts.choice(8).label(), "Inter Variable");
        // Measuring with the shipped face differs from the Segoe UI
        // fallback the same stack gets without shipped files.
        let system = Measurer::new().unwrap();
        assert_eq!(family_name(&system, 8), "Segoe UI");
        let (shipped, fallback) = (width(&measure, 8), width(&system, 8));
        assert!(
            (shipped - fallback).abs() > 0.5,
            "Inter Variable width {shipped} vs Segoe UI {fallback}"
        );
        // No monospace face shipped: the generic stack keeps Consolas.
        assert_eq!(family_name(&measure, 5), "Consolas");
    }

    #[test]
    fn missing_fonts_fall_back_to_system_faces() {
        let plan = plan_declaring("No Such Family");
        let measure =
            Measurer::with_font_dirs(&plan, &[PathBuf::from("no-such-fonts-dir")]).unwrap();
        assert!(measure.fonts.families().is_empty());
        // The declared family is neither shipped nor installed, so
        // the stack's sans-serif member stands.
        assert_eq!(family_name(&measure, 8), "Segoe UI");
        assert_eq!(family_name(&measure, 0), "Segoe UI");
        assert_eq!(family_name(&measure, 6), "Consolas");
        assert_eq!(family_name(&measure, 4), "Times New Roman");
    }
}
