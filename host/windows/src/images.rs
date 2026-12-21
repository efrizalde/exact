//! Image sources for the Windows preview host (fork slice, gap 2).
//!
//! The shared CPU painter already blits a [`Picture`] for each image
//! source the scene holds (`Host::pictures_with`); this module is the
//! provider the Windows host was missing. It decodes, caches, and
//! hands over pictures for:
//!
//! - `data:image/svg+xml` URLs (percent-encoded or base64): parsed by
//!   `exact-svg-file`, lowered to a vector record the same way the
//!   Linux package compiler lowers a bundled illustration
//!   (`host/linux/api` artwork), then rasterized on the CPU here.
//!   SMIL animation is ignored, as the SVG file reader declares.
//! - `data:image/png|jpeg|webp;base64` URLs: decoded with the `image`
//!   crate, the Linux raster pipeline's codec set and limits.
//! - `symbol:<role>` sources: the schema's portable glyph paths,
//!   rasterized in a fixed neutral ink. The ink is coverage only:
//!   the shared painter recolours a symbol to its node's `color`.
//! - `http(s)://` URLs: fetched off the window thread (the carrier's
//!   agent shape: bounded deadlines, platform certificates),
//!   following at most five redirects under the policy
//!   [`redirect_target`] names — http(s) only, no https downgrade,
//!   no userinfo — and decoded by the same raster/SVG routes. The
//!   first ask answers nothing and starts the fetch; completion
//!   wakes the loop, whose next settle asks again and paints it.
//!
//! Inline `svg` subtrees are the other provider here
//! ([`inline_vectors`]): lowered from the plan catalogue and
//! rasterized per mounted root with its resolved paint rows, so
//! `currentColor`, a bound `fill`/`stroke`/`color`, and a theme
//! token paint in the node's colour — as a symbol's tint does —
//! and a bound colour change re-rasterizes and repaints.
//!
//! Anything else (asset paths) decodes to nothing and the box stays
//! empty. A decode or fetch failure is cached too: a broken source
//! is not re-parsed or re-fetched on every settle.

use display::Picture;
use exact_core_engine::{TerminalCompanion, VectorNodeRow};
use exact_kernel_style::{PropValue, StyleValue};
use exact_plan::{asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow};
use exact_svg_file::SvgOp;
use exact_vector::record::{Align, Cap, Dynamic, Geometry, Join, Paint, Record, Seg, Shape};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "images/redirect.rs"]
mod redirect;
use redirect::{redirect_target, MAX_REDIRECTS};

/// A source longer than this is not decoded (daemon images are data
/// URLs; the Linux raster cap is 8 MiB of decoded bytes).
const MAX_SOURCE: usize = 12 * 1024 * 1024;
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Raster side cap, matching the Linux pipeline's 8192/4-megapixel
/// admission in spirit at preview scale.
const MAX_SIDE: u32 = 1024;
const MAX_PIXELS: u32 = 4 * 1024 * 1024;
/// Small artwork (icons) is rasterized up to about this side so the
/// painter's nearest-neighbour fit has pixels to pick from.
const ICON_SIDE: f32 = 96.0;
/// Ink for a symbol glyph and for paint no row resolved: coverage
/// the painter recolours to the node's ink (a mid tone where it
/// does not). Inline drawings resolve their paint instead (see
/// [`Ink`]), so this is not their colour any more.
const NEUTRAL_INK: u32 = 0x8a8f_98ff;
/// Fetches in flight at once; further http(s) sources wait for a
/// completion wake to ask again, so a transcript full of remote
/// images cannot spawn a thread per row.
const MAX_FETCHES: usize = 8;
/// One fetch's whole budget, redirect chain included.
const FETCH_DEADLINE: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Shared {
    cache: HashMap<String, Option<Picture>>,
    pending: HashSet<String>,
}

/// The picture provider: decode once per source, cache hits and
/// misses, clone the cached picture on each ask (the host compares
/// and only repaints on change).
#[derive(Default)]
pub struct Images {
    shared: Arc<Mutex<Shared>>,
    /// Wakes the window loop when a fetch lands, so the settle it
    /// posts asks for the picture again. Absent in tests that poll.
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Images {
    pub fn with_wake(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            shared: Arc::default(),
            wake: Some(wake),
        }
    }

    pub fn picture(&mut self, source: &str) -> Option<Picture> {
        if source.len() > MAX_SOURCE {
            return None;
        }
        let remote = source.starts_with("http://") || source.starts_with("https://");
        {
            let mut shared = self.shared.lock().unwrap();
            if let Some(cached) = shared.cache.get(source) {
                return cached.clone();
            }
            if !remote {
                let picture = decode(source);
                shared.cache.insert(source.to_owned(), picture.clone());
                return picture;
            }
            if shared.pending.contains(source) || shared.pending.len() >= MAX_FETCHES {
                return None;
            }
            shared.pending.insert(source.to_owned());
        }
        let shared = self.shared.clone();
        let wake = self.wake.clone();
        let url = source.to_owned();
        std::thread::spawn(move || {
            let picture = fetch(&url);
            {
                let mut shared = shared.lock().unwrap();
                shared.pending.remove(&url);
                shared.cache.insert(url, picture);
            }
            if let Some(wake) = wake {
                wake();
            }
        });
        None
    }
}

/// One http(s) image: the carrier's agent shape, redirects
/// followed by hand under [`redirect_target`]'s policy (the agent
/// itself follows none, so no hop escapes the caps), one deadline
/// and one body cap across the whole chain, decoded by content
/// sniffing like a data URL. The fetch sends no headers, cookies,
/// or credentials of its own, so a hop to another origin carries
/// nothing from the origin that redirected.
fn fetch(url: &str) -> Option<Picture> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(FETCH_DEADLINE))
        .proxy(None)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let deadline = std::time::Instant::now() + FETCH_DEADLINE;
    let mut url = url.to_owned();
    let mut followed = 0;
    loop {
        let remaining = deadline.checked_duration_since(std::time::Instant::now())?;
        if remaining.is_zero() {
            return None;
        }
        let mut response = agent
            .get(&url)
            .config()
            .timeout_global(Some(remaining))
            .build()
            .call()
            .ok()?;
        if response.status().is_success() {
            let svg = response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.starts_with("image/svg+xml"));
            let bytes = response
                .body_mut()
                .with_config()
                .limit(MAX_BYTES as u64)
                .read_to_vec()
                .ok()?;
            return decode_bytes(&bytes, svg);
        }
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok());
        url = redirect_target(&url, response.status().as_u16(), location, followed)?;
        followed += 1;
    }
}

fn decode_bytes(bytes: &[u8], svg: bool) -> Option<Picture> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok();
    if svg || text.is_some_and(|text| text.trim_start().starts_with('<')) {
        let (size, record) = svg_record(text?).ok()?;
        return Some(rasterize(&record, size, &Ink::coverage()));
    }
    raster(bytes)
}

/// Inline `svg` subtrees, lowered from the plan the way the
/// packager lowers them (`exact_vector::lower::lower_catalogue`).
/// A subtree the lowering refuses (bound geometry it cannot bake)
/// is absent: its box stays empty, named in the fork plan rather
/// than faked.
pub fn inline_vectors(plan: &exact_plan::Plan) -> InlineVectors {
    let (lowered, _refused) = exact_vector::lower::lower_catalogue(plan, None, true);
    InlineVectors {
        drawings: lowered
            .into_iter()
            .map(|drawing| {
                let size = drawing
                    .size
                    .or_else(|| drawing.record.view_box.map(|[_, _, w, h]| (w, h)))
                    .unwrap_or((24., 24.));
                (drawing.site, (drawing.record, size))
            })
            .collect(),
        cache: HashMap::new(),
    }
}

/// The inline drawings of one plan, rasterized per mounted root:
/// the host asks with the root's resolved paint rows each settle,
/// so a bound colour change re-rasterizes (and the host repaints
/// on the changed picture), while an unchanged drawing is served
/// from the cache and authored static colours never move.
pub struct InlineVectors {
    drawings: HashMap<u32, (Record, (f32, f32))>,
    cache: HashMap<(u32, Ink), Picture>,
}

impl InlineVectors {
    pub fn picture(&mut self, site: u32, dark: bool, rows: &[VectorNodeRow]) -> Option<Picture> {
        let (record, size) = self.drawings.get(&site)?;
        let size = *size;
        // The root row carries the site itself; each record row
        // names the plan node whose binding supplies its value.
        let ink = Ink {
            dark,
            current: rows
                .iter()
                .find(|row| row.site == site)
                .map_or((0, 0, 0), |row| row.current),
            rows: record
                .rows
                .iter()
                .map(|row| {
                    let value = rows.iter().find(|part| part.site == row.site);
                    match (row.what, value) {
                        (Dynamic::Color, Some(value)) => value.current,
                        (Dynamic::Fill, Some(value)) => value.fill,
                        (Dynamic::Stroke, Some(value)) => value.stroke,
                        // Bound geometry rows are not paint, and a
                        // part the scene did not report keeps the
                        // neutral ink rather than vanishing.
                        _ => (1, NEUTRAL_INK, NEUTRAL_INK),
                    }
                })
                .collect(),
        };
        if let Some(picture) = self.cache.get(&(site, ink.clone())) {
            return Some(picture.clone());
        }
        let picture = rasterize(record, size, &ink);
        // A colour bound to an animation must not grow the cache
        // without bound; the current picture is reinserted below.
        if self.cache.len() >= 512 {
            self.cache.clear();
        }
        self.cache.insert((site, ink), picture.clone());
        Some(picture)
    }
}

/// What one rasterization paints `currentColor` and bound rows
/// in: the mounted root's resolved colours, `(defined, light,
/// dark)` per value as the engine reports them, and the scheme
/// side to read. The coverage ink a symbol or data-URL drawing
/// rasterizes in is the neutral special case.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Ink {
    current: (u32, u32, u32),
    rows: Vec<(u32, u32, u32)>,
    dark: bool,
}

impl Ink {
    fn coverage() -> Self {
        Ink {
            current: (1, NEUTRAL_INK, NEUTRAL_INK),
            rows: Vec::new(),
            dark: false,
        }
    }

    /// One resolved value as RGBA: an undefined value is the
    /// inherited label colour (the engine reports `currentColor`
    /// with no authored colour, and the label role, that way),
    /// read on the scheme's side like the painter's ink.
    fn resolve(&self, (defined, light, dark): (u32, u32, u32)) -> u32 {
        if defined == 0 {
            TerminalCompanion::neutral_role(exact_scene::ColourRole::CanvasText, self.dark, None)
                .unwrap_or(if self.dark { 0xffff_ffff } else { 0x0000_00ff })
        } else if self.dark {
            dark
        } else {
            light
        }
    }
}

fn decode(source: &str) -> Option<Picture> {
    if let Some(role) = source.strip_prefix("symbol:") {
        return symbol(role);
    }
    let rest = source.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let mut parts = meta.split(';');
    let mime = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let base64 = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
    let bytes = if base64 {
        exact_data_seam::encoding::unbase64(payload.trim())?
    } else {
        percent_decode(payload)
    };
    if bytes.len() > MAX_BYTES {
        return None;
    }
    match mime.as_str() {
        "image/svg+xml" => {
            let text = std::str::from_utf8(&bytes).ok()?;
            let (size, record) = svg_record(text).ok()?;
            Some(rasterize(&record, size, &Ink::coverage()))
        }
        "image/png" | "image/jpeg" | "image/webp" => raster(&bytes),
        _ => None,
    }
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| (hex(bytes[i + 1]), hex(bytes[i + 2])));
        if let Some((Some(hi), Some(lo))) = decoded {
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// PNG/JPEG/WebP bytes to a picture, with the Linux raster limits.
fn raster(bytes: &[u8]) -> Option<Picture> {
    use image::ImageDecoder as _;
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return None;
    }
    let mut decoder = image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
        .into_decoder()
        .ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w.saturating_mul(h) > MAX_PIXELS {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let rgba = image.into_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let pixels = rgba
        .into_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            (u32::from(r) << 24) | (u32::from(g) << 16) | (u32::from(b) << 8) | u32::from(a)
        })
        .collect();
    Some(Picture {
        width: w,
        height: h,
        pixels,
    })
}

/// Roles the schema's portable table does not carry yet, drawn here
/// in the same style (24-unit box, stroked outline) so a plan naming
/// them does not render a blank box on Windows. Fork-local: adding
/// them to the schema table would change the schema digest every
/// plan is checked against.
const FORK_GLYPHS: &[(&str, &str)] = &[
    // Globe: outer circle, equator, and a meridian ellipse.
    (
        "globe",
        "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM3 12h18\
         M16 12a4 9 0 1 1-8 0 4 9 0 0 1 8 0Z",
    ),
    // Timer: a stopwatch — top button and stem, dial, one hand.
    (
        "timer",
        "M10 2h4M12 2v4M20 14a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z\
         M12 14v-4",
    ),
];

/// A `symbol:` role's portable glyph, as the Linux package compiler
/// builds it (`artwork::glyph`), in neutral ink.
fn symbol(role: &str) -> Option<Picture> {
    let art = match exact_schema::symbol_path(role) {
        Some(art) => art,
        None => {
            // The Apple name of a fork glyph is the role itself, so
            // `sf/globe` draws what `globe` draws, as a portable
            // role's Apple name does in the schema table.
            let name = role.strip_prefix("sf/").unwrap_or(role);
            let (_, d) = FORK_GLYPHS.iter().find(|(role, _)| *role == name)?;
            exact_schema::SymbolPath {
                d,
                filled: false,
                even_odd: false,
                view_box: "0 0 24 24",
            }
        }
    };
    let mut record = exact_vector::lower::template(art.view_box, art.d, art.even_odd).ok()?;
    if !art.filled {
        for shape in record
            .nodes
            .iter_mut()
            .filter_map(|node| node.shape.as_mut())
        {
            shape.fill = Paint::None;
            shape.stroke = Paint::Current;
            shape.width = 2.;
            shape.cap = Cap::Round;
            shape.join = Join::Round;
        }
    }
    let size = record.view_box.map_or((24., 24.), |[_, _, w, h]| (w, h));
    Some(rasterize(&record, size, &Ink::coverage()))
}

/// Parse an SVG document and lower it to a static vector record: the
/// same route `host/linux/api` artwork::compile takes for a bundled
/// illustration, minus the package encoding. Dynamic rows (bound
/// paint) refuse, as there.
fn svg_record(text: &str) -> Result<((f32, f32), Record), String> {
    let mut plan = PlanBuilder::new(0, 0);
    let mut bindings = BTreeMap::<u32, Vec<BindingsRow>>::new();
    let mut bind = |node, kind, id, value| {
        let mut code = Asm::new();
        match value {
            PropValue::Bool(b) => code.bool(b),
            PropValue::Str(s) => code.str(plan.str(&s)),
            PropValue::Int(i) => code.number(i as f64),
            PropValue::Float(n) => code.number(n),
        };
        bindings.entry(node).or_default().push(BindingsRow {
            kind,
            id,
            expr: plan.code(code),
            written: true,
        });
    };
    let mut unsupported = None;
    let doc = exact_svg_file::parse_with_styles(text, |node, key, value| {
        let literal = match value {
            StyleValue::Text(s) => PropValue::Str(s.as_ref().into()),
            StyleValue::Number(n) => PropValue::Float(*n),
            _ => {
                unsupported = Some(key);
                return;
            }
        };
        bind(node, BindingKind::Style, key as u16, literal);
    })
    .map_err(|e| e.to_string())?;
    if let Some(key) = unsupported {
        return Err(format!("unsupported SVG length for {key:?}"));
    }
    // Warnings name what the reader dropped (SMIL animation, external
    // references, unknown attributes). A bundled illustration refuses
    // them at package time; a runtime data URL draws the still values,
    // as an <img> does, instead of losing the whole picture.
    let _ = &doc.warnings;
    let mut nodes = BTreeMap::new();
    let mut parents = BTreeMap::new();
    for op in doc.ops {
        match op {
            SvgOp::SetProp { id, prop, value } => bind(id, BindingKind::Prop, prop as u16, value),
            SvgOp::CreateView { id, node_type } if id != doc.root => {
                nodes.insert(id, node_type);
            }
            SvgOp::SetChildren { id, children } if id != doc.root => {
                for (order, child) in children.into_iter().enumerate() {
                    parents.insert(child, (id, order as u32));
                }
            }
            _ => {}
        }
    }
    let mut sites = BTreeMap::new();
    for (id, ty) in nodes {
        let (parent, order) = if id == doc.svg {
            (None, 0)
        } else {
            let (parent, order) = parents.get(&id).ok_or("orphan SVG node")?;
            (
                Some(*sites.get(parent).ok_or("unknown SVG parent")?),
                *order,
            )
        };
        let rows = bindings.remove(&id).unwrap_or_default();
        let site = plan.node(ty as u8, parent, None, order, &rows, &[], None);
        sites.insert(id, site);
    }
    let plan = plan.finish().map_err(|e| format!("{e:?}"))?;
    let (mut pictures, errors) = exact_vector::lower::lower_plan(&plan, None);
    if let Some(err) = errors.first() {
        return Err(err.what.clone());
    }
    if pictures.len() != 1 {
        return Err("expected one SVG root".into());
    }
    let mut record = pictures.remove(0).record;
    let (w, h) = doc.natural.size();
    record.view_box.get_or_insert([0., 0., w, h]);
    if ![w, h].iter().all(|n| *n > 0. && *n <= 8192.) || !record.rows.is_empty() {
        return Err("expected a static SVG up to 8192 pixels per side".into());
    }
    Ok(((w, h), record))
}

/// One affine transform `[a, b, c, d, e, f]`: x' = a*x + c*y + e.
#[derive(Clone, Copy)]
struct Affine([f32; 6]);

impl Affine {
    const IDENTITY: Self = Self([1., 0., 0., 1., 0., 0.]);

    fn then(self, inner: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [g, h, i, j, k, l] = inner.0;
        Self([
            a * g + c * h,
            b * g + d * h,
            a * i + c * j,
            b * i + d * j,
            a * k + c * l + e,
            b * k + d * l + f,
        ])
    }

    fn point(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// Mean axis scale, for stroke widths.
    fn scale(self) -> f32 {
        let [a, b, c, d, _, _] = self.0;
        ((a * a + b * b).sqrt() + (c * c + d * d).sqrt()) / 2.
    }
}

/// Rasterize a static record at its natural size, scaled up for
/// small artwork and capped for large. Fill is scanline coverage
/// (4 sub-rows); stroke is a distance field over the shape's bounds
/// (round caps/joins approximate butt/square/bevel/miter; dashes
/// render solid — both named limits of this slice).
fn rasterize(record: &Record, natural: (f32, f32), ink: &Ink) -> Picture {
    let (nw, nh) = (natural.0.max(1.), natural.1.max(1.));
    let up = (ICON_SIDE / nw.max(nh)).clamp(1., 8.);
    let down = (MAX_SIDE as f32 / (nw.max(nh) * up)).min(1.);
    let factor = up * down;
    let width = ((nw * factor).round() as u32).clamp(1, MAX_SIDE);
    let height = ((nh * factor).round() as u32).clamp(1, MAX_SIDE);
    let mut canvas = Canvas::new(width, height);
    let root = fit(record, width as f32, height as f32);
    // Parents precede children in a record; resolve each node's
    // accumulated transform and opacity in one pass.
    let mut placed: Vec<(Affine, f32)> = Vec::with_capacity(record.nodes.len());
    for node in &record.nodes {
        let (parent, opacity) = node
            .parent
            .and_then(|p| placed.get(p as usize).copied())
            .unwrap_or((root, 1.));
        let own = node.transform.map_or(Affine::IDENTITY, Affine);
        let here = (parent.then(own), opacity * node.opacity.clamp(0., 1.));
        placed.push(here);
        if let Some(shape) = &node.shape {
            canvas.shape(shape, here.0, here.1, ink);
        }
    }
    canvas.picture()
}

/// The viewBox-to-canvas transform (`preserveAspectRatio`).
fn fit(record: &Record, width: f32, height: f32) -> Affine {
    let Some([x, y, w, h]) = record.view_box.filter(|v| v[2] > 0. && v[3] > 0.) else {
        return Affine::IDENTITY;
    };
    match record.align {
        Align::None => Affine([
            width / w,
            0.,
            0.,
            height / h,
            -x * width / w,
            -y * height / h,
        ]),
        Align::Fit(ax, ay) => {
            let scale = if record.slice {
                (width / w).max(height / h)
            } else {
                (width / w).min(height / h)
            };
            let dx = (width - w * scale) * f32::from(ax) / 2. - x * scale;
            let dy = (height - h * scale) * f32::from(ay) / 2. - y * scale;
            Affine([scale, 0., 0., scale, dx, dy])
        }
    }
}

struct Canvas {
    width: u32,
    height: u32,
    /// Straight-alpha RGBA, 0..=1 per channel.
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0.; 4]; (width * height) as usize],
        }
    }

    fn picture(self) -> Picture {
        let pixels = self
            .pixels
            .iter()
            .map(|&[r, g, b, a]| {
                let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
                (byte(r) << 24) | (byte(g) << 16) | (byte(b) << 8) | byte(a)
            })
            .collect();
        Picture {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    fn composite(&mut self, x: u32, y: u32, colour: [f32; 4], coverage: f32) {
        let sa = colour[3] * coverage.clamp(0., 1.);
        if sa <= 0. {
            return;
        }
        let dst = &mut self.pixels[(y * self.width + x) as usize];
        let out_a = sa + dst[3] * (1. - sa);
        if out_a <= 0. {
            return;
        }
        for i in 0..3 {
            dst[i] = (colour[i] * sa + dst[i] * dst[3] * (1. - sa)) / out_a;
        }
        dst[3] = out_a;
    }

    fn shape(&mut self, shape: &Shape, transform: Affine, opacity: f32, ink: &Ink) {
        let paths = flatten(&shape.geometry, transform);
        if let Some(colour) = paint(shape.fill, shape.fill_opacity * opacity, ink) {
            self.fill(&paths, shape.even_odd, colour);
        }
        if shape.width > 0. {
            if let Some(colour) = paint(shape.stroke, shape.stroke_opacity * opacity, ink) {
                self.stroke(&paths, shape.width * transform.scale(), colour);
            }
        }
    }

    /// Scanline fill: 4 sub-rows per pixel row, exact x-overlap per
    /// span, nonzero winding or even-odd by the shape's rule.
    fn fill(&mut self, paths: &[Vec<(f32, f32)>], even_odd: bool, colour: [f32; 4]) {
        const SUB: u32 = 4;
        let mut coverage = vec![0f32; self.width as usize];
        for row in 0..self.height {
            coverage.iter_mut().for_each(|c| *c = 0.);
            for sub in 0..SUB {
                let y = row as f32 + (sub as f32 + 0.5) / SUB as f32;
                let mut crossings: Vec<(f32, i32)> = Vec::new();
                for path in paths {
                    for edge in path.windows(2) {
                        let (x0, y0) = edge[0];
                        let (x1, y1) = edge[1];
                        if (y0 <= y && y < y1) || (y1 <= y && y < y0) {
                            let x = x0 + (y - y0) * (x1 - x0) / (y1 - y0);
                            crossings.push((x, if y1 > y0 { 1 } else { -1 }));
                        }
                    }
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0i32;
                let mut inside_from: Option<f32> = None;
                for (x, dir) in crossings {
                    let was = if even_odd {
                        winding % 2 != 0
                    } else {
                        winding != 0
                    };
                    winding += dir;
                    let now = if even_odd {
                        winding % 2 != 0
                    } else {
                        winding != 0
                    };
                    match (was, now, inside_from) {
                        (false, true, _) => inside_from = Some(x),
                        (true, false, Some(from)) => {
                            add_span(&mut coverage, from, x, 1. / SUB as f32);
                            inside_from = None;
                        }
                        _ => {}
                    }
                }
            }
            for (x, &cov) in coverage.iter().enumerate() {
                if cov > 0. {
                    self.composite(x as u32, row, colour, cov);
                }
            }
        }
    }

    /// Stroke as a distance field over the paths' bounds, 2x2
    /// sub-samples per pixel for the edge.
    fn stroke(&mut self, paths: &[Vec<(f32, f32)>], width: f32, colour: [f32; 4]) {
        let half = width / 2.;
        let mut bounds = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in paths.iter().flatten() {
            bounds.0 = bounds.0.min(x);
            bounds.1 = bounds.1.min(y);
            bounds.2 = bounds.2.max(x);
            bounds.3 = bounds.3.max(y);
        }
        if bounds.0 > bounds.2 {
            return;
        }
        let x0 = ((bounds.0 - half - 1.).floor().max(0.) as u32).min(self.width);
        let y0 = ((bounds.1 - half - 1.).floor().max(0.) as u32).min(self.height);
        let x1 = ((bounds.2 + half + 1.).ceil().max(0.) as u32).min(self.width);
        let y1 = ((bounds.3 + half + 1.).ceil().max(0.) as u32).min(self.height);
        let segments: Vec<((f32, f32), (f32, f32))> = paths
            .iter()
            .flat_map(|path| path.windows(2).map(|e| (e[0], e[1])))
            .collect();
        for y in y0..y1 {
            for x in x0..x1 {
                let mut hits = 0;
                for sy in 0..2 {
                    for sx in 0..2 {
                        let p = (
                            x as f32 + (sx as f32 + 0.5) / 2.,
                            y as f32 + (sy as f32 + 0.5) / 2.,
                        );
                        if segments.iter().any(|&s| distance(p, s) <= half) {
                            hits += 1;
                        }
                    }
                }
                if hits > 0 {
                    self.composite(x, y, colour, hits as f32 / 4.);
                }
            }
        }
    }
}

fn add_span(coverage: &mut [f32], from: f32, to: f32, weight: f32) {
    let start = from.floor().max(0.) as i64;
    let end = to.ceil().min(coverage.len() as f32) as i64;
    for x in start..end {
        let overlap = (to.min(x as f32 + 1.) - from.max(x as f32)).clamp(0., 1.);
        coverage[x as usize] += overlap * weight;
    }
}

fn distance(p: (f32, f32), (a, b): ((f32, f32), (f32, f32))) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0. {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0., 1.)
    } else {
        0.
    };
    let (qx, qy) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    (qx * qx + qy * qy).sqrt()
}

/// A paint as straight RGBA with `opacity` folded into alpha.
/// `currentColor` and bound (`Row`) paint read the mounted root's
/// resolved colours from `ink`; an authored colour reads its
/// scheme side, so a theme token or `light-dark()` pair follows
/// the scheme and a fixed colour is itself on both.
fn paint(paint: Paint, opacity: f32, ink: &Ink) -> Option<[f32; 4]> {
    let rgba = match paint {
        Paint::None => return None,
        Paint::Current => ink.resolve(ink.current),
        Paint::Row(id) => ink
            .rows
            .get(id as usize)
            .map_or(NEUTRAL_INK, |value| ink.resolve(*value)),
        Paint::Color { light, dark } => {
            if ink.dark {
                dark
            } else {
                light
            }
        }
    };
    let channel = |shift: u32| ((rgba >> shift) & 0xff) as f32 / 255.;
    Some([
        channel(24),
        channel(16),
        channel(8),
        channel(0) * opacity.clamp(0., 1.),
    ])
}

/// Geometry to device-space polylines, cubics flattened, subpaths
/// closed for fill (the closing edge is a real segment for stroke
/// only where the path itself closes; fill closes implicitly in the
/// scanline by wrapping, so append the start point always — a
/// degenerate closing segment does not change stroke distance).
fn flatten(geometry: &Geometry, transform: Affine) -> Vec<Vec<(f32, f32)>> {
    let mut paths: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut current: Vec<(f32, f32)> = Vec::new();
    let mut start = (0., 0.);
    let mut at = (0., 0.);
    let finish = |current: &mut Vec<(f32, f32)>, paths: &mut Vec<Vec<(f32, f32)>>| {
        if current.len() > 1 {
            current.push(current[0]);
            paths.push(std::mem::take(current));
        } else {
            current.clear();
        }
    };
    for seg in geometry.segments() {
        match seg {
            Seg::Move(x, y) => {
                finish(&mut current, &mut paths);
                at = transform.point(x, y);
                start = at;
                current.push(at);
            }
            Seg::Line(x, y) => {
                at = transform.point(x, y);
                current.push(at);
            }
            Seg::Cubic(x1, y1, x2, y2, x, y) => {
                let (p0, p3) = (at, transform.point(x, y));
                let (p1, p2) = (transform.point(x1, y1), transform.point(x2, y2));
                const STEPS: u32 = 24;
                for i in 1..=STEPS {
                    let t = i as f32 / STEPS as f32;
                    let u = 1. - t;
                    current.push((
                        u * u * u * p0.0
                            + 3. * u * u * t * p1.0
                            + 3. * u * t * t * p2.0
                            + t * t * t * p3.0,
                        u * u * u * p0.1
                            + 3. * u * u * t * p1.1
                            + 3. * u * t * t * p2.1
                            + t * t * t * p3.1,
                    ));
                }
                at = p3;
            }
            Seg::Close => {
                current.push(start);
                at = start;
            }
        }
    }
    finish(&mut current, &mut paths);
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(picture: &Picture, x: u32, y: u32) -> u32 {
        picture.pixels[(y * picture.width + x) as usize]
    }

    /// A Koko icon-pack shaped glyph: percent-encoded, path + rect +
    /// circle + SMIL, viewBox 24. The folder fill must land, the
    /// corner must stay clear, and the size must scale up for icons.
    #[test]
    fn an_svg_data_url_icon_rasterizes() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>\
            <g><animateTransform attributeName='transform' type='translate' \
            values='0 0;0 -0.7;0 0' dur='2.8s' repeatCount='indefinite'/>\
            <path d='M3 6.5A1.5 1.5 0 0 1 4.5 5h4l2 2.5h9A1.5 1.5 0 0 1 21 9v8.5\
            a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z' fill='#ffb340' \
            stroke='#26303c' stroke-width='1.5' stroke-linejoin='round'/></g></svg>";
        let encoded: String = svg
            .bytes()
            .map(|b| match b {
                b'#' => "%23".into(),
                b'<' => "%3C".into(),
                b'>' => "%3E".into(),
                b' ' => "%20".into(),
                b';' => "%3B".into(),
                _ => (b as char).to_string(),
            })
            .collect();
        let mut images = Images::default();
        let picture = images
            .picture(&format!("data:image/svg+xml,{encoded}"))
            .expect("svg icon decodes");
        assert_eq!((picture.width, picture.height), (96, 96));
        // Centre of the folder body: the anime fill, opaque.
        let centre = pixel(&picture, 48, 56);
        assert_eq!(centre & 0xff, 0xff, "centre opaque: {centre:08x}");
        assert!(
            (centre >> 24) > 0xd0 && ((centre >> 8) & 0xff) < 0x80,
            "centre is the orange fill: {centre:08x}"
        );
        // Top-left corner is outside the folder: fully clear.
        assert_eq!(pixel(&picture, 1, 1), 0);
        // Cached: the second ask returns the same picture.
        let again = images
            .picture(&format!("data:image/svg+xml,{encoded}"))
            .expect("cached");
        assert_eq!(again, picture);
    }

    #[test]
    fn base64_svg_and_raster_data_urls_decode() {
        // Red 24x24 rect as base64 SVG.
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'>\
                   <rect x='0' y='0' width='24' height='24' fill='#ff0000'/></svg>";
        let mut images = Images::default();
        let picture = images
            .picture(&format!(
                "data:image/svg+xml;base64,{}",
                exact_data_seam::encoding::base64(svg.as_bytes())
            ))
            .expect("base64 svg decodes");
        assert_eq!(pixel(&picture, 48, 48), 0xff00_00ff);

        // 1x1 opaque red PNG.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
        let picture = images
            .picture(&format!("data:image/png;base64,{png}"))
            .expect("png decodes");
        assert_eq!((picture.width, picture.height), (1, 1));
        assert_eq!(pixel(&picture, 0, 0) & 0xff, 0xff);
        assert!((pixel(&picture, 0, 0) >> 24) > 0xf0);

        // 2x2 red JPEG and lossless WebP.
        for (mime, data) in [
            ("image/jpeg", "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAACAAIDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDi6KKK+ZP3E//Z"),
            ("image/webp", "UklGRhwAAABXRUJQVlA4TA8AAAAvAUAAAAcQ/Y/+ByKi/wEA"),
        ] {
            let picture = images
                .picture(&format!("data:{mime};base64,{data}"))
                .unwrap_or_else(|| panic!("{mime} decodes"));
            assert_eq!((picture.width, picture.height), (2, 2), "{mime}");
            assert!((pixel(&picture, 0, 0) >> 24) > 0xd0, "{mime} red");
        }
    }

    #[test]
    fn a_symbol_role_rasterizes_in_neutral_ink() {
        let mut images = Images::default();
        let picture = images.picture("symbol:search").expect("symbol decodes");
        assert_eq!((picture.width, picture.height), (96, 96));
        assert!(
            picture.pixels.iter().any(|p| p & 0xff > 0x80),
            "glyph has ink"
        );
        assert!(images.picture("symbol:no-such-role").is_none());
        assert!(images.picture("asset:icon.png").is_none());
        assert!(images.picture("data:image/gif;base64,R0lGODlh").is_none());
    }

    /// The fork-local glyphs (settings machines/background icons)
    /// rasterize with real ink, not a blank box: ink on the outline
    /// and interior strokes, clear corners, and `sf/` spellings draw
    /// the same picture as the bare role.
    #[test]
    fn fork_glyphs_globe_and_timer_have_ink() {
        let mut images = Images::default();
        for role in ["globe", "timer"] {
            let picture = images
                .picture(&format!("symbol:{role}"))
                .unwrap_or_else(|| panic!("symbol:{role} decodes"));
            assert_eq!((picture.width, picture.height), (96, 96), "{role}");
            let ink = picture.pixels.iter().filter(|p| *p & 0xff > 0x80).count();
            assert!(ink > 200, "{role} glyph has ink: {ink} pixels");
            assert_eq!(pixel(&picture, 1, 1) & 0xff, 0, "{role} corner clear");
            let sf = images
                .picture(&format!("symbol:sf/{role}"))
                .unwrap_or_else(|| panic!("symbol:sf/{role} decodes"));
            assert_eq!(sf, picture, "{role} sf/ spelling matches");
        }
        // Globe interior: the equator crosses the centre.
        let globe = images.picture("symbol:globe").expect("globe decodes");
        assert!(pixel(&globe, 48, 48) & 0xff > 0x80, "globe equator ink");
        // Timer interior: the hand rises from the dial centre
        // (12, 14 in the 24 box is 48, 56 at this scale).
        let timer = images.picture("symbol:timer").expect("timer decodes");
        assert!(pixel(&timer, 48, 48) & 0xff > 0x80, "timer hand ink");
        assert!(pixel(&timer, 48, 10) & 0xff > 0x80, "timer stem ink");
    }

    /// An http(s) source fetches off-thread: the first ask is empty,
    /// completion wakes the loop, and the next ask paints the decoded
    /// picture from cache without re-fetching. A 404 caches as empty.
    #[test]
    fn an_http_image_fetches_then_caches() {
        use std::io::{Read as _, Write as _};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let png = exact_data_seam::encoding::unbase64(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==",
        )
        .expect("png fixture");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let requests = Arc::new(AtomicUsize::new(0));
        let served = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                served.fetch_add(1, Ordering::SeqCst);
                let mut request = [0u8; 1024];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]);
                let (status, mime, body): (&str, &str, &[u8]) = if request.contains("/red.png") {
                    ("200 OK", "image/png", &png)
                } else if request.contains("/icon.svg") {
                    (
                            "200 OK",
                            "image/svg+xml",
                            b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><rect x='0' y='0' width='24' height='24' fill='#00ff00'/></svg>",
                        )
                } else {
                    ("404 Not Found", "text/plain", b"no")
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: {mime}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = wakes.clone();
        let mut images = Images::with_wake(Arc::new(move || {
            woken.fetch_add(1, Ordering::SeqCst);
        }));
        let mut landed = |images: &mut Images, url: &str| {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(picture) = images.picture(url) {
                    return Some(picture);
                }
                if std::time::Instant::now() > deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let red = format!("http://{addr}/red.png");
        assert!(images.picture(&red).is_none(), "first ask starts the fetch");
        let picture = landed(&mut images, &red).expect("fetched png decodes");
        assert_eq!((picture.width, picture.height), (1, 1));
        assert!((pixel(&picture, 0, 0) >> 24) > 0xf0, "red pixel");
        assert!(
            wakes.load(Ordering::SeqCst) >= 1,
            "completion woke the loop"
        );
        let before = requests.load(Ordering::SeqCst);
        assert_eq!(images.picture(&red), Some(picture), "cached picture");
        assert_eq!(requests.load(Ordering::SeqCst), before, "no re-fetch");

        let icon =
            landed(&mut images, &format!("http://{addr}/icon.svg")).expect("fetched svg decodes");
        assert_eq!(pixel(&icon, 48, 48), 0x00ff_00ff);

        // A missing image settles empty and stays cached empty: the
        // wake fires, and later asks neither paint nor re-fetch.
        let missing = format!("http://{addr}/missing.png");
        let wakes_before = wakes.load(Ordering::SeqCst);
        assert!(images.picture(&missing).is_none());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while wakes.load(Ordering::SeqCst) == wakes_before {
            assert!(std::time::Instant::now() < deadline, "404 fetch landed");
            std::thread::sleep(Duration::from_millis(10));
        }
        let before = requests.load(Ordering::SeqCst);
        assert!(images.picture(&missing).is_none());
        assert_eq!(
            requests.load(Ordering::SeqCst),
            before,
            "404 not re-fetched"
        );
    }

    /// End to end over a local server: a relative redirect chain
    /// lands the picture, a loop stops at the hop cap, and a
    /// `file:` hop is never dialed. The redirected request
    /// carries no cookie or authorization header — the fetch
    /// sends none, so none can leak to the next origin.
    #[test]
    fn an_http_image_follows_redirects_within_caps() {
        use std::io::{Read as _, Write as _};
        let png = exact_data_seam::encoding::unbase64(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==",
        )
        .expect("png fixture");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let served = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                served.lock().unwrap().push(request);
                let (head, body): (String, &[u8]) = match path.as_str() {
                    "/redir.png" => (
                        "HTTP/1.1 302 Found\r\nlocation: /hop.png\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into(),
                        b"",
                    ),
                    "/hop.png" => (
                        "HTTP/1.1 307 Temporary Redirect\r\nlocation: red.png\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into(),
                        b"",
                    ),
                    "/red.png" => (
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            png.len()
                        ),
                        &png,
                    ),
                    "/loop.png" => (
                        "HTTP/1.1 302 Found\r\nlocation: /loop.png\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into(),
                        b"",
                    ),
                    "/escape.png" => (
                        "HTTP/1.1 302 Found\r\nlocation: file:///etc/passwd\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into(),
                        b"",
                    ),
                    _ => (
                        "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .into(),
                        b"",
                    ),
                };
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        let picture = fetch(&format!("http://{addr}/redir.png")).expect("chain lands");
        assert_eq!((picture.width, picture.height), (1, 1));
        assert!((pixel(&picture, 0, 0) >> 24) > 0xf0, "red pixel");
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 3, "two hops then the picture: {seen:?}");
            for request in seen.iter() {
                let lower = request.to_ascii_lowercase();
                assert!(
                    !lower.contains("cookie:") && !lower.contains("authorization:"),
                    "no credential headers on any hop: {request}"
                );
            }
        }
        assert!(
            fetch(&format!("http://{addr}/loop.png")).is_none(),
            "loop stops"
        );
        assert_eq!(
            seen.lock().unwrap().len(),
            3 + MAX_REDIRECTS + 1,
            "the loop is dialed once plus the capped hops"
        );
        assert!(
            fetch(&format!("http://{addr}/escape.png")).is_none(),
            "file: hop refused"
        );
        assert_eq!(
            seen.lock().unwrap().len(),
            3 + MAX_REDIRECTS + 2,
            "the escape target is never dialed"
        );
    }

    /// End to end: a plan whose image source is an SVG data URL is
    /// admitted and the presented frame carries the
    /// decoded pixels, not an empty box.
    #[test]
    fn a_plan_image_shows_its_svg_data_url_in_the_frame() {
        let source = "component App\n  view\n    column\n      image \"data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20viewBox='0%200%2024%2024'%3E%3Crect%20x='0'%20y='0'%20width='24'%20height='24'%20fill='%23ff0000'/%3E%3C/svg%3E\" width=24 height=24 aria-label=\"Red\"\n";
        let plan = contract::compile(source).expect("contract compiles");
        let mut display = crate::Display::boot(plan, (64, 64), 96).expect("plan admitted");
        let mut shown = None;
        display
            .dispatch(crate::Input::Expose, |frame, _| {
                shown = Some(frame.clone());
                Ok(frame)
            })
            .expect("dispatch");
        let frame = shown.expect("a frame was presented");
        assert_eq!(frame.pixel(12, 12), Some(0xffff_0000), "red image centre");
        assert_eq!(frame.pixel(40, 40), Some(0xffff_ffff), "ground outside");
    }

    /// Inline paint resolves per mounted root: `currentColor`
    /// reads the root's bound colour, a bound fill/stroke reads
    /// its row, a `light-dark()` pair reads the scheme side, and
    /// an authored fixed colour is itself throughout. Changing
    /// the resolved rows changes the picture; asking again with
    /// the same rows serves the cached one.
    #[test]
    fn inline_bound_paint_resolves_and_static_colours_stay() {
        let plan = contract::compile(
            r##"component App
  state on = false
  view
    svg width=24 height=24 viewBox="0 0 24 24" color=(on ? "#0000ff" : "#ff0000")
      rect x=0 y=0 width=8 height=24 fill="currentColor"
      rect x=8 y=0 width=8 height=24 fill=(on ? "#00ff00" : "#ffff00") stroke=(on ? "#ff00ff" : "#00ffff") stroke-width=2
      rect x=16 y=0 width=8 height=12 fill="#123456"
      rect x=16 y=12 width=8 height=12 fill="light-dark(#111111, #eeeeee)"
"##,
        )
        .unwrap();
        let mut vectors = inline_vectors(&plan);
        assert_eq!(vectors.drawings.len(), 1, "one inline drawing");
        let site = *vectors.drawings.keys().next().unwrap();
        let record_rows = vectors.drawings[&site].0.rows.clone();
        assert!(!record_rows.is_empty(), "bound paint is rows");
        // Rows as the engine reports them: the root's current and
        // each part's fill/stroke, resolved to the node's colour.
        let rows = |current, fill, stroke| {
            let mut rows = vec![VectorNodeRow {
                node: 0,
                site,
                current,
                fill: (0, 0, 0),
                stroke: (0, 0, 0),
            }];
            for row in &record_rows {
                rows.push(VectorNodeRow {
                    node: 1,
                    site: row.site,
                    current,
                    fill,
                    stroke,
                });
            }
            rows
        };
        let red = (1, 0xff00_00ff, 0xff00_00ff);
        let first = vectors
            .picture(
                site,
                false,
                &rows(
                    red,
                    (1, 0xffff_00ff, 0xffff_00ff),
                    (1, 0x00ff_ffff, 0x00ff_ffff),
                ),
            )
            .expect("drawing rasterizes");
        assert_eq!((first.width, first.height), (96, 96));
        assert_eq!(
            pixel(&first, 16, 48),
            0xff00_00ff,
            "currentColor is the bound colour"
        );
        assert_eq!(pixel(&first, 48, 48), 0xffff_00ff, "bound fill");
        assert_eq!(pixel(&first, 32, 48), 0x00ff_ffff, "bound stroke");
        assert_eq!(pixel(&first, 80, 24), 0x1234_56ff, "authored static colour");
        assert_eq!(pixel(&first, 80, 72), 0x1111_11ff, "light side of the pair");

        let blue = (1, 0x0000_ffff, 0x0000_ffff);
        let changed = rows(
            blue,
            (1, 0x00ff_00ff, 0x00ff_00ff),
            (1, 0xff00_ffff, 0xff00_ffff),
        );
        let second = vectors
            .picture(site, true, &changed)
            .expect("drawing re-rasterizes");
        assert_ne!(second, first, "a bound colour change is a new picture");
        assert_eq!(pixel(&second, 16, 48), 0x0000_ffff, "currentColor followed");
        assert_eq!(pixel(&second, 48, 48), 0x00ff_00ff, "bound fill followed");
        assert_eq!(pixel(&second, 32, 48), 0xff00_ffff, "bound stroke followed");
        assert_eq!(
            pixel(&second, 80, 24),
            0x1234_56ff,
            "static colour unchanged"
        );
        assert_eq!(pixel(&second, 80, 72), 0xeeee_eeff, "dark side of the pair");
        assert_eq!(
            vectors.picture(site, true, &changed),
            Some(second),
            "unchanged rows serve the cached picture"
        );
    }
}
