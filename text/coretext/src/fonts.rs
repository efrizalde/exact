//! A session's font catalogue over Core Text: a `FontId` is a face's index
//! and a CSS pixel size, and a face Core Text substitutes joins the catalogue
//! by its PostScript name.
use crate::{
    certify::{cmap_ascii_mask, cmap_gid, FaceCert},
    ffi::*,
};
use exact_layout::{FontId, FontMetrics, Lang};
use std::collections::HashMap;

struct Face {
    name: String,
    /// Any size of the face; other sizes are copies of it.
    font: CtFont,
    /// Cached OpenType table certification & glyph overhang flags for this face.
    cert: Option<FaceCert>,
    /// Lazily fetched raw `cmap` table bytes retained via Core Foundation handle.
    cmap: Option<Option<CfData>>,
    /// Lazily parsed 128-bit coverage mask for printable ASCII (`0x20..=0x7E`).
    ascii_cmap: Option<Option<[u64; 2]>>,
}

impl Face {
    fn new(name: String, font: CtFont) -> Self {
        Self {
            name,
            font,
            cert: None,
            cmap: None,
            ascii_cmap: None,
        }
    }
}

// Core Text's normalized traits for the nine native named weights. Each
// named value has Float32 precision even on a 64-bit host.
fn weight_trait(css: u16) -> f64 {
    const STOPS: [f32; 9] = [-0.8, -0.6, -0.4, 0., 0.23, 0.3, 0.4, 0.56, 0.62];
    let p = f64::from(css) / 100. - 1.;
    let i = p as usize;
    let from = f64::from(STOPS[i]);
    from + (f64::from(STOPS[(i + 1).min(8)]) - from) * p.fract()
}

/// One bundled font face declared on a custom family (`LLP 1019`, `Wave 5a B6`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundledFaceSpec {
    pub source: String,
    pub weight: u16,
    pub weight_max: u16,
    pub italic: bool,
}

/// One entry of a plan-declared custom font stack passed to CoreText (`LLP 1019`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StackMember {
    /// A declared or installed font family / PostScript name.
    Family(String),
    /// A generic CSS fallback (`0`=sans/system-ui, `1`=serif, `2`=monospace, `3`=rounded).
    Generic(u8),
}

pub struct Fonts {
    faces: Vec<Face>,
    /// System faces keyed by CSS weight and italic. Regular upright is face zero.
    system_faces: HashMap<(u16, bool), u32>,
    /// Lazily interned generic `(family: 0..4, italic: 0..2, bold: 0..2)` face indices.
    generic_faces: [Option<u32>; 16],
    /// Custom font stacks keyed by plan stack index (`>= 8`).
    custom_stacks: HashMap<u16, Vec<StackMember>>,
    /// Bundled font face sources keyed by declared family alias name (`Wave 5a B6`).
    bundled_families: HashMap<String, Vec<BundledFaceSpec>>,
    /// Lazily loaded bundled font files keyed by relative resource path.
    bundled_face_ids: HashMap<String, Option<u32>>,
    /// Lazily resolved `(stack_idx, italic, weight)` face indices for custom stacks.
    custom_resolved: HashMap<(u16, bool, u16), u32>,
    sized: HashMap<FontId, CtFont>,
    /// Cached Core Text attribute dictionaries keyed by `(FontId, Lang)`.
    attrs_cache: HashMap<(FontId, Lang), CfDictionary>,
    /// Cached metrics per sized `FontId`.
    metrics_cache: HashMap<FontId, FontMetrics>,
    /// The fonts Core Text has reported for runs, by address.
    met: HashMap<usize, (CtFont, FontId)>,
    langs: Vec<(String, CfString)>,
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl Fonts {
    /// A catalogue whose face 0 is the system font.
    pub fn new() -> Self {
        let font = CtFont::system(16.);
        let name = font.postscript_name();
        Self {
            faces: vec![Face::new(name, font)],
            system_faces: HashMap::new(),
            generic_faces: [None; 16],
            custom_stacks: HashMap::new(),
            bundled_families: HashMap::new(),
            bundled_face_ids: HashMap::new(),
            custom_resolved: HashMap::new(),
            sized: HashMap::new(),
            attrs_cache: HashMap::new(),
            metrics_cache: HashMap::new(),
            met: HashMap::new(),
            langs: vec![],
        }
    }
    /// The face with this PostScript name, at the initial size, or `None`
    /// when the host has no such face.
    pub fn named(&mut self, name: &str) -> Option<FontId> {
        if let Some(i) = self.faces.iter().position(|f| f.name == name) {
            return Some(FontId(i as u32));
        }
        let font = CtFont::named(&CfString::of(name), 16.)?;
        // Core Text answers an unknown name with another face.
        (font.postscript_name() == name).then(|| self.push(name.into(), font))
    }
    /// A BCP 47 tag as a `Lang`; the default `Lang` names no language.
    pub fn lang(&mut self, tag: &str) -> Lang {
        let i = self
            .langs
            .iter()
            .position(|l| l.0 == tag)
            .unwrap_or_else(|| {
                self.langs.push((tag.into(), CfString::of(tag)));
                self.langs.len() - 1
            });
        Lang(i as u32 + 1)
    }
    pub(crate) fn lang_tag(&self, lang: Lang) -> Option<&CfString> {
        self.langs
            .get((lang.0 as usize).wrapping_sub(1))
            .map(|l| &l.1)
    }
    /// The Core Text font of a catalogue face at its size.
    pub fn font(&mut self, id: FontId) -> &CtFont {
        self.font_and_lang(id, Lang(0)).0
    }
    /// Register a plan-declared custom font stack (`stack >= 8`) for session-local resolution.
    pub fn register_custom_stack(&mut self, stack: u16, members: Vec<StackMember>) {
        self.custom_stacks.insert(stack, members);
        self.custom_resolved.retain(|&(s, _, _), _| s != stack);
    }

    /// Register bundled `.ttf`/`.otf` face files for a declared custom family alias (`Wave 5a B6`).
    pub fn register_bundled_family(&mut self, alias: String, faces: Vec<BundledFaceSpec>) {
        self.bundled_families.insert(alias, faces);
        self.custom_resolved.clear();
    }

    fn resolve_bundled_family(&mut self, alias: &str, weight: u16, italic: bool) -> Option<FontId> {
        let specs = self.bundled_families.get(alias)?;
        let want_w = if weight == 0 { 400 } else { weight };
        let best = specs.iter().min_by_key(|f| {
            let slant_penalty: u32 = if f.italic == italic { 0 } else { 1000 };
            let dist: u32 = if want_w >= f.weight && want_w <= f.weight_max {
                0
            } else if want_w < f.weight {
                u32::from(f.weight - want_w)
            } else {
                u32::from(want_w - f.weight_max)
            };
            slant_penalty + dist
        })?;
        let source = best.source.clone();
        if let Some(cached) = self.bundled_face_ids.get(&source) {
            return cached.map(FontId);
        }
        let loaded = CtFont::main_bundle_resources_dir().and_then(|res| {
            let rel = source.trim_start_matches("./").trim_start_matches('/');
            let full = res.join(rel);
            let bytes = std::fs::read(&full).ok()?;
            let font = CtFont::from_bytes(&bytes, 16.)?;
            let ps = font.postscript_name();
            let id = self.push(if ps.is_empty() { source.clone() } else { ps }, font);
            Some(id.0)
        });
        self.bundled_face_ids.insert(source, loaded);
        loaded.map(FontId)
    }

    /// Match a font by PostScript or family name via Core Text, returning its catalogue `FontId`
    /// only when Core Text actually matched that name rather than substituting the default face.
    fn named_or_family(&mut self, name: &str, bold: bool, italic: bool) -> Option<FontId> {
        let compact: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        let mut bases = vec![name];
        if compact != name && !compact.is_empty() {
            bases.push(compact.as_str());
        }
        let mut tries: Vec<String> = Vec::with_capacity(8);
        for base in &bases {
            match (bold, italic) {
                (true, true) => {
                    tries.push(format!("{base}-BoldItalic"));
                    tries.push(format!("{base}-BoldOblique"));
                    tries.push(format!("{base}-Bold"));
                }
                (true, false) => {
                    tries.push(format!("{base}-Bold"));
                    tries.push(format!("{base}-Heavy"));
                    tries.push(format!("{base}-Semibold"));
                }
                (false, true) => {
                    tries.push(format!("{base}-Italic"));
                    tries.push(format!("{base}-Oblique"));
                }
                (false, false) => {}
            }
            tries.push((*base).to_owned());
        }
        for candidate in &tries {
            if let Some(id) = self.named(candidate) {
                return Some(id);
            }
        }
        // Core Text also accepts display/family names in `CTFontCreateWithName` (e.g. "Avenir Next"
        // or a bundled font whose PostScript name differs by hyphens/spaces). Reject Core Text's
        // default fallback faces (`.SFNS...` / `Helvetica`) unless explicitly requested.
        let sys_ps = self.faces.first().map(|f| f.name.as_str()).unwrap_or("");
        let norm = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect()
        };
        let want = norm(name);
        if want.is_empty() {
            return None;
        }
        let font = CtFont::named(&CfString::of(name), 16.)?;
        let ps = font.postscript_name();
        if ps == sys_ps || (ps == "Helvetica" && want != "helvetica") {
            return None;
        }
        let got = norm(&ps);
        if got == want
            || (want.len() >= 4 && got.starts_with(&want))
            || (got.len() >= 4 && want.starts_with(&got))
        {
            if let Some(i) = self.faces.iter().position(|f| f.name == ps) {
                return Some(FontId(i as u32));
            }
            return Some(self.push(ps, font));
        }
        None
    }

    fn system_face(&mut self, weight: u16, italic: bool) -> FontId {
        let weight = weight.clamp(100, 900);
        if weight == 400 && !italic {
            return FontId(0);
        }
        if let Some(&index) = self.system_faces.get(&(weight, italic)) {
            return FontId(index);
        }
        let font = self.faces[0].font.with_traits(weight_trait(weight), italic);
        let id = self.intern(&font);
        self.system_faces.insert((weight, italic), id.0);
        id
    }

    /// Resolve a portable face or a registered stack before measuring and painting.
    pub(crate) fn resolve_font(&mut self, base: FontId, size: f32, weight: u16) -> FontId {
        let weight = if weight == 0 { 400 } else { weight };
        if base.0 == 0 {
            return self.system_face(weight, false).at_size(size);
        }
        let bold = weight >= 600;
        if let Some((stack, italic)) = base.custom_stack_spec() {
            let key = (stack, italic, weight);
            if let Some(&idx) = self.custom_resolved.get(&key) {
                return FontId(idx).at_size(size);
            }
            let members = self.custom_stacks.get(&stack).cloned().unwrap_or_default();
            let mut resolved_idx: Option<u32> = None;
            for member in &members {
                match member {
                    StackMember::Family(name) => {
                        if let Some(id) = self
                            .resolve_bundled_family(name, weight, italic)
                            .or_else(|| self.named_or_family(name, bold, italic))
                        {
                            resolved_idx = Some(id.0);
                            break;
                        }
                    }
                    StackMember::Generic(fam) => {
                        let id = self.resolve_font(FontId::generic(*fam, italic), size, weight);
                        resolved_idx = Some(id.0);
                        break;
                    }
                }
            }
            let idx = resolved_idx.unwrap_or_else(|| self.system_face(weight, italic).0);
            self.custom_resolved.insert(key, idx);
            return FontId(idx).at_size(size);
        }
        if let Some((family, italic)) = base.generic_spec() {
            if family == 0 {
                return self.system_face(weight, italic).at_size(size);
            }
            let fam = (family as usize).min(3);
            let slot = (fam << 2) | (usize::from(italic) << 1) | usize::from(bold);
            if let Some(idx) = self.generic_faces[slot] {
                return FontId(idx).at_size(size);
            }
            let candidates: &[&str] = match (fam, italic, bold) {
                (1, false, false) => &["Georgia", "TimesNewRomanPSMT"],
                (1, false, true) => &["Georgia-Bold", "TimesNewRomanPS-BoldMT"],
                (1, true, false) => &["Georgia-Italic", "TimesNewRomanPS-ItalicMT"],
                (1, true, true) => &["Georgia-BoldItalic", "TimesNewRomanPS-BoldItalicMT"],
                (2, false, false) => &["Menlo-Regular", "CourierNewPSMT"],
                (2, false, true) => &["Menlo-Bold", "CourierNewPS-BoldMT"],
                (2, true, false) => &["Menlo-Italic", "CourierNewPS-ItalicMT"],
                (2, true, true) => &["Menlo-BoldItalic", "CourierNewPS-BoldItalicMT"],
                (3, false, false) => &["AvenirNext-Regular", "HelveticaNeue"],
                (3, false, true) => &["AvenirNext-DemiBold", "HelveticaNeue-Bold"],
                (3, true, false) => &["AvenirNext-Italic", "HelveticaNeue-Italic"],
                _ => &["AvenirNext-DemiBoldItalic", "HelveticaNeue-BoldItalic"],
            };
            let Some(id) = candidates.iter().find_map(|name| self.named(name)) else {
                return self.system_face(weight, italic).at_size(size);
            };
            self.generic_faces[slot] = Some(id.0);
            return id.at_size(size);
        }
        base.at_size(size)
    }
    /// Clears cached sized handles, attribute dictionaries, and metrics on host
    /// typography environment changes (Dynamic Type, Bold Text, locale, fonts).
    pub(crate) fn clear_environment_caches(&mut self) {
        self.sized.clear();
        self.attrs_cache.clear();
        self.metrics_cache.clear();
        self.met.clear();
        self.generic_faces = [None; 16];
        self.custom_resolved.clear();
        let sys = CtFont::system(16.);
        for (&(weight, italic), &idx) in &self.system_faces {
            let font = sys.with_traits(weight_trait(weight), italic);
            self.faces[idx as usize] = Face::new(font.postscript_name(), font);
        }
        self.faces[0] = Face::new(sys.postscript_name(), sys);
    }
    /// Resolves a generic or custom-stack font handle to its concrete
    /// catalogue `FontId` when callers query `metrics` or `font` directly before `fallback`.
    #[inline]
    fn concrete_id(&mut self, id: FontId) -> FontId {
        if id.generic_spec().is_some() || id.custom_stack_spec().is_some() {
            self.resolve_font(id, id.size(), 400)
        } else {
            id
        }
    }
    /// A face at its size and a language's tag, for one attributed string.
    pub(crate) fn font_and_lang(&mut self, id: FontId, lang: Lang) -> (&CtFont, Option<&CfString>) {
        let id = self.concrete_id(id);
        if !self.sized.contains_key(&id) {
            let size = f64::from(id.size());
            let sized = if id.0 == 0 {
                CtFont::system(size)
            } else {
                self.faces
                    .get(id.0 as usize)
                    .map_or_else(|| CtFont::system(size), |f| f.font.sized(size))
            };
            // A variable face can acquire a new PostScript name at another
            // optical size. Keep the identity of the exact font handed to Core Text.
            self.met.insert(sized.address(), (sized.clone(), id));
            self.sized.insert(id, sized);
        }
        (&self.sized[&id], self.lang_tag(lang))
    }
    /// Returns a cached Core Text attributes dictionary for `(id, lang)`.
    pub(crate) fn attributes(&mut self, id: FontId, lang: Lang) -> &CfDictionary {
        let id = self.concrete_id(id);
        if !self.attrs_cache.contains_key(&(id, lang)) {
            let dict = {
                let (font, tag) = self.font_and_lang(id, lang);
                CfDictionary::text_attributes(font, tag)
            };
            self.attrs_cache.insert((id, lang), dict);
        }
        &self.attrs_cache[&(id, lang)]
    }
    /// Returns the lazily parsed 128-bit printable-ASCII `cmap` coverage mask for `id`.
    pub(crate) fn ascii_cmap_mask(&mut self, id: FontId) -> Option<[u64; 2]> {
        let id = self.concrete_id(id);
        let face = self.faces.get_mut(id.0 as usize)?;
        if let Some(mask) = face.ascii_cmap {
            return mask;
        }
        let data = face.cmap.get_or_insert_with(|| face.font.table(*b"cmap"));
        let mask = data.as_ref().and_then(|d| cmap_ascii_mask(d.bytes()));
        face.ascii_cmap = Some(mask);
        mask
    }
    /// Returns `true` when `ch` maps to a non-zero glyph ID in `id`'s `cmap` table.
    pub(crate) fn covers_char(&mut self, id: FontId, ch: char) -> bool {
        let id = self.concrete_id(id);
        let Some(face) = self.faces.get_mut(id.0 as usize) else {
            return false;
        };
        let data = face.cmap.get_or_insert_with(|| face.font.table(*b"cmap"));
        data.as_ref()
            .and_then(|d| cmap_gid(d.bytes(), ch as u32))
            .is_some()
    }
    /// Returns `true` when every byte of `text` is printable ASCII (`0x20..=0x7E`)
    /// and mapped to a non-zero glyph ID in the face's OpenType `cmap` table.
    pub(crate) fn covers_printable_ascii(&mut self, id: FontId, text: &str) -> bool {
        let Some(mask) = self.ascii_cmap_mask(id) else {
            return false;
        };
        text.bytes().all(|b| {
            (0x20..=0x7E).contains(&b)
                && (mask[(b as usize) >> 6] & (1u64 << ((b as usize) & 63))) != 0
        })
    }
    /// The catalogue id of a font Core Text reports for a run. The
    /// catalogue retains it.
    pub(crate) fn intern(&mut self, font: &CtFont) -> FontId {
        // A font met before is known by its address, which stays its own
        // while the catalogue holds it.
        if let Some(known) = self.met.get(&font.address()) {
            return known.1;
        }
        let size = font.size() as f32;
        let name = font.postscript_name();
        let face = match self.faces.iter().position(|f| f.name == name) {
            Some(i) => FontId(i as u32),
            None => self.push(name, font.clone()),
        };
        let id = face.at_size(size);
        self.met.insert(font.address(), (font.clone(), id));
        id
    }
    fn push(&mut self, name: String, font: CtFont) -> FontId {
        self.faces.push(Face::new(name, font));
        FontId(self.faces.len() as u32 - 1)
    }
    /// Returns the face's cached certification state alongside a `CtFont` handle
    /// for lazy glyph overhang queries.
    pub(crate) fn face_cert(&mut self, id: FontId) -> (&mut FaceCert, &CtFont) {
        let id = self.concrete_id(id);
        let idx = (id.0 as usize).min(self.faces.len() - 1);
        let face = &mut self.faces[idx];
        let font = &face.font;
        let cert = face.cert.get_or_insert_with(|| FaceCert::analyze(font));
        (cert, font)
    }
    pub fn metrics(&mut self, id: FontId) -> FontMetrics {
        let id = self.concrete_id(id);
        if let Some(&cached) = self.metrics_cache.get(&id) {
            return cached;
        }
        let [ascent, descent, leading, x_height] = self.font(id).metrics();
        let metrics = FontMetrics {
            ascent: ascent as f32,
            descent: descent as f32,
            line_gap: leading as f32,
            x_height: x_height as f32,
            alphabetic_baseline: 0.,
            ideographic_baseline: -descent as f32,
            hanging_baseline: ascent as f32,
        };
        self.metrics_cache.insert(id, metrics);
        metrics
    }
}
