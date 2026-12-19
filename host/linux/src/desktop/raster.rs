//! A session shares a decoded image among the nodes that currently name it.
use super::*;
use cairo::{Context, Error, Format, ImageSurface, ImageSurfaceDataOwned, SurfacePattern};
use exact_core_engine::ImageNodeRow;
use exact_image_api::ImageSize;
use exact_plan::RegionKind;
use std::cell::OnceCell;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone)]
enum Asset {
    Pixels(Arc<Decoded>),
    #[cfg(feature = "canvas-trial")]
    Canvas(Arc<api::Raster>),
    Illustration((f32, f32), vector::Graphic),
}

impl Asset {
    fn dimensions(&self) -> (f32, f32) {
        match self {
            Self::Pixels(p) => (p.width as f32, p.height as f32),
            #[cfg(feature = "canvas-trial")]
            Self::Canvas(p) => (p.width as f32, p.height as f32),
            Self::Illustration(size, _) => *size,
        }
    }
}

enum State {
    Pending(u64),
    Ready(Asset),
    Failed,
}

#[derive(Clone)]
pub(super) struct Outcome {
    pub row: ImageNodeRow,
    pub generation: u32,
    pub loaded: bool,
}

pub(super) fn deliver(
    engine: &mut exact_core_engine::CoreEngine,
    results: Vec<Outcome>,
) -> Result<(), String> {
    for event in results {
        engine.terminal_image_result(&event.row, event.generation, event.loaded)?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Opening {
    fixed_tree: bool,
    conditional: HashMap<String, ((u32, u32), Arc<Vec<u8>>)>,
    aliases: HashMap<String, String>,
    pub(super) inputs: api::Images,
    items: HashMap<String, Arc<Decoded>>,
}

impl From<api::Images> for Opening {
    fn from(mut inputs: api::Images) -> Self {
        let mut aliases = HashMap::new();
        if inputs.files.len() > 1 {
            let mut originals = std::collections::BTreeMap::new();
            for (path, bytes) in &inputs.files {
                if path.starts_with("symbol:") || path.ends_with(".svg") {
                    continue;
                }
                let first = originals.entry((bytes.len(), bytes)).or_insert(path);
                if *first != path {
                    aliases.insert(path.clone(), (*first).clone());
                }
            }
            for path in aliases.keys() {
                inputs.files.remove(path);
            }
        }
        Self {
            inputs,
            aliases,
            ..Self::default()
        }
    }
}

impl Opening {
    pub(super) fn prepare(images: api::Images, plan: &exact_plan::Plan, scale: i32) -> Self {
        use exact_core_plan::{direct, literal_value};
        use exact_plan::{BindingKind, BindingsRow, Opcode, StrId};
        use exact_schema::{PropId, StyleId};

        let mut opening = Self::from(images);
        // A command window can revoke its entire cache and restart.
        let single =
            !cfg!(feature = "commands") && plan.router.is_none() && plan.component_uses.is_empty();
        opening.fixed_tree = single && plan.regions.is_empty();
        let inputs = &mut opening.inputs;
        if scale != 1 || inputs.files.is_empty() {
            return opening;
        }
        // A second use can need the original at another size immediately.
        let image =
            |b: &BindingsRow| b.kind == BindingKind::Prop && b.id == PropId::ImageSource as u16;
        let path = |b: BindingsRow| Some(plan.str(StrId(direct(plan.code(b.expr), Opcode::Str)?)));
        let mut seen = std::collections::HashSet::new();
        let repeated = plan.regions.iter().any(|r| r.kind == RegionKind::Each);
        let unique =
            single
                && !repeated
                && opening.aliases.is_empty()
                && plan.bindings.iter().filter(image).all(|b| {
                    path(b).is_some_and(|p| inputs.files.contains_key(p) && seen.insert(p))
                });

        // The paint can still get a different allocation, scale, transform or fit.
        let thumbnail = |node: exact_plan::NodesRow| {
            let bindings = || node.bindings.iter().map(|id| plan.binding(id));
            let path = path(bindings().find(image)?)?;
            let side = |key: StyleId| {
                let b = bindings().find(|b| b.kind == BindingKind::Style && b.id == key as u16)?;
                let n = literal_value(plan, &b)?.as_number()?;
                (n > 0. && n.fract() == 0.).then_some(n as u32)
            };
            let (w, h) = (side(StyleId::Width)?, side(StyleId::Height)?);
            let plain = unique && bindings().filter(|b| b.kind == BindingKind::Style).count() == 2;
            if node.arm.is_some() {
                if plain && !path.ends_with(".svg") && !path.starts_with("symbol:") {
                    let bytes = inputs.files.remove(path)?;
                    opening
                        .conditional
                        .insert(path.to_owned(), ((w, h), Arc::new(bytes)));
                }
                return None;
            }
            let pixels = inputs.take_initial_pixels(path, Some((w, h)), prepare)?;
            let png = opening.fixed_tree && plain && inputs.files[path].len() < pixels.2.len() / 2;
            let image = Decoded::native(pixels);
            let item = image.prepare(Pattern::default(), w as i32, h as i32, png)?;
            Some((path.to_owned(), item))
        };
        opening.items = plan.nodes.iter().filter_map(thumbnail).collect();
        opening
    }
}

pub(super) struct Cache {
    opening: Opening,
    notified: HashMap<u32, Outcome>,
    #[cfg(feature = "commands")]
    imports: forms::files::Store,
    current: HashMap<String, State>,
    displayed: HashMap<(u32, u32), String>,
    events: Sender<Action>,
    serial: u64,
    pending: usize,
}

pub(super) struct Photo {
    asset: Option<Asset>,
    failed: bool,
    fit: u32,
}

// Alias only the stored pixels. Nodes and results keep the source from the plan.
fn raster_key<'a>(aliases: &'a HashMap<String, String>, source: &'a str) -> &'a str {
    aliases.get(source).map_or(source, String::as_str)
}

impl Cache {
    pub fn new(inputs: impl Into<Opening>, events: Sender<Action>) -> Self {
        Self {
            #[cfg(feature = "commands")]
            imports: Default::default(),
            opening: inputs.into(),
            notified: HashMap::new(),
            current: HashMap::new(),
            displayed: HashMap::new(),
            events,
            serial: 0,
            pending: 0,
        }
    }

    #[cfg(feature = "commands")]
    pub fn import(
        &mut self,
        job: forms::files::Request,
        port: Option<&windows::Port>,
        host: &mut impl backend::Backend,
    ) -> Result<bool, String> {
        self.imports.handle(job, &self.events, port, host)
    }

    #[cfg(feature = "commands")]
    pub fn revoke(&mut self) {
        self.imports.revoke();
        // Keep serials and the in-flight count until old callbacks retire.
        self.current.clear();
        self.notified.clear();
        self.displayed.clear();
    }

    pub fn outcomes(
        &mut self,
        scene: &exact_scene::Snapshot,
        rows: &[ImageNodeRow],
        drawings: &HashMap<u32, vector::Graphic>,
    ) -> Vec<Outcome> {
        let mut next = HashMap::new();
        let mut changes = Vec::new();
        for row in rows.iter().filter(|row| row.observes_result) {
            let Some(item) = scene.item(row.node) else {
                continue;
            };
            let generation = item.node.generation;
            let loaded = if row.kind == 2 {
                drawings.contains_key(&row.node)
            } else {
                let source = raster_key(&self.opening.aliases, &row.source);
                match self.current.get(source) {
                    Some(State::Ready(_)) => true,
                    Some(State::Failed) => false,
                    _ => continue,
                }
            };
            let prior = self.notified.remove(&row.node).filter(|old| {
                old.generation == generation
                    && old.row.kind == row.kind
                    && old.row.source == row.source
            });
            let result = prior.unwrap_or_else(|| {
                let outcome = Outcome {
                    row: row.clone(),
                    generation,
                    loaded,
                };
                changes.push(outcome.clone());
                outcome
            });
            next.insert(row.node, result);
        }
        self.notified = next;
        changes
    }

    pub fn finish(&mut self, url: String, serial: u64, image: Option<api::Raster>) {
        self.pending -= 1;
        if matches!(self.current.get(&url),Some(State::Pending(s)) if *s==serial) {
            let state = self.decoded(image.map(Decoded::new));
            self.current.insert(url, state);
        }
    }

    fn decoded(&self, image: Option<Arc<Decoded>>) -> State {
        let mut held = 0;
        for state in self.current.values() {
            if let State::Ready(Asset::Pixels(p)) = state {
                held += p.bytes;
            }
        }
        match image {
            Some(p) if held + p.bytes <= 64 * 1024 * 1024 => State::Ready(Asset::Pixels(p)),
            _ => State::Failed,
        }
    }

    fn permits(&self, url: &str) -> bool {
        #[cfg(feature = "commands")]
        if url.starts_with("app:/") {
            return self.imports.previews.contains_key(url);
        }
        self.opening.inputs.permits(url)
    }

    fn start(&mut self, http: &impl Http, url: &str, scratch: &mut Option<ImageSurface>) {
        let url = raster_key(&self.opening.aliases, url);
        if self.current.contains_key(url) {
            return;
        }
        let initial = self.opening.items.remove(url).or_else(|| {
            self.opening
                .inputs
                .take_initial_pixels(url, None, prepare)
                .map(Decoded::native)
        });
        let state = if let Some(image) = initial {
            let state = self.decoded(Some(image));
            if let (true, State::Ready(Asset::Pixels(p))) = (self.opening.fixed_tree, &state) {
                let bytes = self.opening.inputs.files.remove(url);
                if matches!(*p.ready.lock().unwrap(), Some((None, _))) {
                    *p.pixels.lock().unwrap() = bytes;
                }
            }
            state
        } else if let Some((fit, bytes)) = self.opening.conditional.get(url) {
            let small = Decoded::conditional(bytes, *fit, scratch);
            self.decoded(small.or_else(|| Decoded::installed(bytes)))
        } else if let Some(data) = self.opening.inputs.files.get(url) {
            if url.ends_with(".svg") {
                api::illustration(data).map_or(State::Failed, |(size, record)| {
                    let graphic = vector::Graphic::illustration(record);
                    State::Ready(Asset::Illustration(size, graphic))
                })
            } else {
                self.decoded(Decoded::installed(data))
            }
        } else if self.permits(url) {
            if self.pending >= 4 {
                return;
            }
            self.serial += 1;
            let serial = self.serial;
            let tx = self.events.clone();
            let name = url.to_owned();
            let receive = move |image| {
                let _ = tx.send(Action::Image(name, serial, image));
            };
            #[cfg(feature = "commands")]
            let picked = self.imports.previews.get(url);
            #[cfg(feature = "commands")]
            let started = if let Some(preview) = picked.cloned() {
                thread::Builder::new()
                    .spawn(move || receive(preview.decode()))
                    .is_ok()
            } else {
                http.image(url.to_owned(), Box::new(receive))
            };
            #[cfg(not(feature = "commands"))]
            let started = http.image(url.to_owned(), Box::new(receive));
            if started {
                self.pending += 1;
                State::Pending(serial)
            } else {
                State::Failed
            }
        } else {
            State::Failed
        };
        self.current.insert(url.to_owned(), state);
    }

    pub fn resolve(
        &mut self,
        http: &impl Http,
        scene: &exact_scene::Snapshot,
        rows: &[ImageNodeRow],
        symbol: f32,
    ) -> (HashMap<u32, Photo>, Vec<ImageSize>) {
        let mut held = rows
            .iter()
            .map(|r| raster_key(&self.opening.aliases, &r.source))
            .collect::<std::collections::HashSet<_>>();
        self.displayed.retain(|&(node, generation), _| {
            scene
                .item(node)
                .is_some_and(|it| it.node.generation == generation)
        });
        held.extend(self.displayed.values().map(String::as_str));
        self.current.retain(|url, _| held.contains(url.as_str()));
        let mut displayed = HashMap::new();
        let mut photos = HashMap::new();
        let mut sizes = Vec::new();
        let mut scratch = None;
        for row in rows {
            let Some(item) = scene.item(row.node) else {
                continue;
            };
            let (width, height) = if row.kind == 2 {
                (symbol, symbol)
            } else {
                self.start(http, &row.source, &mut scratch);
                let source = raster_key(&self.opening.aliases, &row.source);
                let state = self.current.get(source);
                let key = (row.node, item.node.generation);
                // Keep the last good picture while its replacement is pending
                // or failed. Never report its dimensions for a different URL.
                let painted = if matches!(state, Some(State::Ready(_))) {
                    Some(source)
                } else {
                    self.displayed.get(&key).map(String::as_str)
                };
                let asset = painted.and_then(|url| match self.current.get(url) {
                    Some(State::Ready(image)) => {
                        displayed.insert(key, url.to_owned());
                        Some(image.clone())
                    }
                    _ => None,
                });
                photos.insert(
                    row.node,
                    Photo {
                        asset,
                        failed: matches!(state, Some(State::Failed)),
                        fit: row.fit,
                    },
                );
                let Some(State::Ready(image)) = state else {
                    continue;
                };
                image.dimensions()
            };
            sizes.push(ImageSize {
                node: row.node,
                generation: item.node.generation,
                session: scene.header.session,
                revision: scene.header.revision,
                source: row.source.clone(),
                width,
                height,
            });
        }
        self.opening.inputs.finish_initial();
        self.opening.items = HashMap::new();
        self.displayed = displayed;
        (photos, sizes)
    }
}

fn prepare(mut data: Vec<u8>) -> Vec<u8> {
    let pixels = data.as_chunks_mut::<4>().0;
    // One transparent pixel should only slow down the nearby pixels.
    for block in pixels.chunks_mut(256) {
        if block.iter().all(|p| p[3] == 255) {
            for pixel in block {
                let [r, g, b, _] = *pixel;
                *pixel = api::Raster::opaque_pixel([r, g, b]);
            }
        } else {
            for pixel in block {
                let [r, g, b, a] = *pixel;
                let scale = |channel: u8| {
                    // Rounded division by 255 for an eight-bit channel product.
                    let t = u16::from(channel) * u16::from(a) + 128;
                    ((t + (t >> 8)) >> 8) as u8
                };
                *pixel = u32::from_be_bytes([a, scale(r), scale(g), scale(b)]).to_ne_bytes();
            }
        }
    }
    data
}

type Prepared = (Option<ImageSurfaceDataOwned>, ImageSurfaceDataOwned);

#[derive(Default)]
struct Decoded {
    width: u32,
    height: u32,
    bytes: usize,
    pixels: Mutex<Option<Vec<u8>>>,
    encoded: Option<Arc<Vec<u8>>>,
    ready: Mutex<Option<Prepared>>,
}

#[derive(Default)]
struct Pattern {
    preview: Cell<Option<ImageSurface>>,
    original: OnceCell<Result<SurfacePattern, Error>>,
    small: OnceCell<Result<ImageSurface, Error>>,
}

impl Decoded {
    fn installed(data: &[u8]) -> Option<Arc<Self>> {
        api::png_pixels(data, api::Raster::opaque_pixel, prepare)
            .ok()
            .map(Self::native)
    }

    fn new(p: api::Raster) -> Arc<Self> {
        Self::native((p.width, p.height, prepare(p.rgba)))
    }

    fn native((width, height, data): (u32, u32, Vec<u8>)) -> Arc<Self> {
        Arc::new(Self {
            width,
            height,
            bytes: data.len(),
            pixels: Mutex::new(Some(data)),
            ..Self::default()
        })
    }

    // Return working pixels and mounted thumbnails to the kernel at last use.
    fn temporary(w: i32, h: i32) -> Result<ImageSurface, Error> {
        let bytes =
            memmap2::MmapMut::map_anon((w * h * 4) as usize).map_err(|_| Error::NoMemory)?;
        ImageSurface::create_for_data(bytes, Format::ARgb32, w, h, 4 * w)
    }

    fn conditional(
        data: &Arc<Vec<u8>>,
        (w, h): (u32, u32),
        scratch: &mut Option<ImageSurface>,
    ) -> Option<Arc<Self>> {
        let mut reader = api::Raster::rgb_rows(data, w, h)?;
        let (width, height) = (reader.info().width, reader.info().height);
        let bytes = (width * height * 4) as usize;
        if bytes < 1024 * 1024 || data.len() >= bytes / 2 {
            return None;
        }
        // Keep one full-size working surface for this resolution pass.
        let shape = (width as i32, height as i32);
        if scratch.as_ref().map(|s| (s.width(), s.height())) != Some(shape) {
            *scratch = Some(Self::temporary(shape.0, shape.1).ok()?);
        }
        let full = scratch.as_mut()?;
        let stride = full.stride() as usize;
        for line in full.data().ok()?.chunks_exact_mut(stride) {
            let row = reader.next_row().ok()??;
            let rgb = row.data().as_chunks::<3>().0;
            if rgb.len() != width as usize {
                return None;
            }
            for (pixel, &source) in line.as_chunks_mut::<4>().0.iter_mut().zip(rgb) {
                *pixel = api::Raster::opaque_pixel(source);
            }
        }
        if reader.next_row().ok()?.is_some() {
            return None;
        }
        reader.finish().ok()?;
        let source = Pattern::default();
        source.original.set(padded(full)).ok()?;
        let image = Self {
            width,
            height,
            bytes,
            encoded: Some(data.clone()),
            ..Self::default()
        };
        Arc::new(image).prepare(source, w as i32, h as i32, true)
    }

    // Only exclusively owned buffers cross threads. A failed preparation leaves
    // the encoded file in the catalogue for normal decoding.
    fn prepare(self: Arc<Self>, source: Pattern, w: i32, h: i32, png: bool) -> Option<Arc<Self>> {
        let small = self.reduce(&source, w, h).ok()?.take_data().ok()?;
        let full = if png {
            None
        } else {
            let original = source.original.into_inner()?.ok()?.surface().ok()?;
            Some(ImageSurface::try_from(original).ok()?.take_data().ok()?)
        };
        *self.ready.lock().unwrap() = Some((full, small));
        Some(self)
    }

    fn pattern(&self) -> Rc<Pattern> {
        let source = Pattern::default();
        if let Some((full, small)) = self.ready.lock().unwrap().take() {
            if let Some(full) = full {
                let _ = source.original.set(padded(&full.into_inner()));
            }
            source.preview.set(Some(small.into_inner()));
        }
        Rc::new(source)
    }

    fn reduce(&self, source: &Pattern, w: i32, h: i32) -> Result<ImageSurface, Error> {
        let surface = if self.encoded.is_some() {
            Self::temporary(w, h)?
        } else {
            ImageSurface::create(Format::ARgb32, w, h)?
        };
        let scaled = Context::new(&surface)?;
        let (w, h) = (f64::from(w), f64::from(h));
        // Only the outer ring can sample beyond the original. Avoid the
        // padding check per sample where it pays for a second draw.
        let split = w >= 32. && h >= 32.;
        let inside = || scaled.rectangle(1., 1., w - 2., h - 2.);
        if split {
            scaled.rectangle(0., 0., w, h);
            inside();
            scaled.set_fill_rule(cairo::FillRule::EvenOdd);
            scaled.clip();
        }
        scaled.scale(w / f64::from(self.width), h / f64::from(self.height));
        let original = self.paint(&scaled, source)?;
        if split {
            scaled.reset_clip();
            scaled.set_source_surface(original.surface()?, 0., 0.)?;
            scaled.identity_matrix();
            inside();
            scaled.fill()?;
        }
        Ok(surface)
    }

    fn thumbnail(
        &self,
        source: &Pattern,
        cr: &Context,
        (w, h): (i32, i32),
        bounds: [f64; 4],
    ) -> bool {
        if w <= 0
            || h <= 0
            || w as u32 > self.width / 4
            || h as u32 > self.height / 4
            || bounds != [0., 0., f64::from(w), f64::from(h)]
            || cr.matrix() != cairo::Matrix::identity()
            || cr.target().device_scale() != (1., 1.)
        {
            return false;
        }
        let fits = |s: &ImageSurface| (s.width(), s.height()) == (w, h);
        let room = |s: &ImageSurface| {
            (s.width() * s.height() + w * h) as u32 <= self.width * self.height / 16
        };
        let mut second = source.preview.take();
        let first = source.small.get_or_init(|| {
            if let Some(image) = second.take_if(|s| fits(s)) {
                return Ok(image);
            }
            second.take_if(|s| !room(s));
            self.reduce(source, w, h)
        });
        if second.is_none() && first.as_ref().is_ok_and(|s| !fits(s) && room(s)) {
            second = self.reduce(source, w, h).ok();
        }
        let paint = |s: &ImageSurface| cr.set_source_surface(s, 0., 0.).and_then(|_| cr.paint());
        let hit = first.iter().chain(second.iter()).find(|s| fits(s));
        let painted = hit.is_some_and(|s| paint(s).is_ok());
        source.preview.set(second);
        painted
    }

    fn paint<'a>(&self, cr: &Context, source: &'a Pattern) -> Result<&'a SurfacePattern, Error> {
        paint_pixels(cr, source, self.width, self.height, || {
            let mut bytes = self.pixels.lock().unwrap().take();
            if let Some(pixels) = bytes.take_if(|p| p.len() == self.bytes) {
                return pixels;
            }
            let png = self.encoded.as_deref().or(bytes.as_ref()).unwrap();
            api::png_pixels(png, api::Raster::opaque_pixel, prepare)
                .expect("checked installed PNG")
                .2
        })
    }
}

// GTK owns these resources in one window. Weak image references keep
// pattern keys unique without keeping the decoded pixels live.
#[derive(Default)]
pub(super) struct Sources {
    images: HashMap<*const Decoded, (Weak<Decoded>, Rc<Pattern>)>,
    caption: Option<(text::Run, pango::AttrList)>,
}

impl Sources {
    // Buttons take read-only references so replacing this entry leaves
    // earlier captions intact.
    pub(super) fn caption(&mut self, c: &Control, run: Option<text::Run>) -> pango::AttrList {
        let Some(run) = run else {
            return text::attrs(c);
        };
        if let Some((previous, attrs)) = &self.caption {
            if *previous == run {
                return attrs.clone();
            }
        }
        let attrs = text::attrs(c);
        self.caption = Some((run, attrs.clone()));
        attrs
    }

    fn for_image(&mut self, image: &Arc<Decoded>) -> Rc<Pattern> {
        self.images
            .entry(Arc::as_ptr(image))
            .or_insert_with(|| (Arc::downgrade(image), image.pattern()))
            .1
            .clone()
    }

    pub(super) fn retire(&mut self) {
        self.images
            .retain(|_, (image, _)| image.strong_count() != 0);
    }
}

fn padded(surface: &ImageSurface) -> Result<SurfacePattern, Error> {
    let pattern = SurfacePattern::create(surface);
    pattern.set_extend(cairo::Extend::Pad);
    pattern.status()?;
    Ok(pattern)
}

fn paint_pixels<'a>(
    cr: &Context,
    source: &'a Pattern,
    width: u32,
    height: u32,
    take: impl FnOnce() -> Vec<u8>,
) -> Result<&'a SurfacePattern, Error> {
    let pattern = source.original.get_or_init(|| {
        let (w, h) = (width as i32, height as i32);
        let surface = ImageSurface::create_for_data(take(), Format::ARgb32, w, h, 4 * w)?;
        padded(&surface)
    });
    let pattern = pattern.as_ref().map_err(|e| *e)?;
    cr.set_source(pattern)?;
    cr.paint()?;
    Ok(pattern)
}

impl Photo {
    #[cfg(feature = "canvas-trial")]
    pub(super) fn canvas(bitmap: Option<Arc<api::Raster>>) -> Self {
        Self {
            asset: bitmap.map(Asset::Canvas),
            failed: false,
            fit: 0,
        }
    }

    pub fn apply(&self, widget: &Widget, control: &Control, sources: &mut Sources) {
        let dark = control.palette.dark;
        let can_zoom = control.meta.has_gesture;
        let area = super::drawing_area(widget);
        let asset = self.asset.clone();
        let source = match &asset {
            Some(Asset::Pixels(p)) => Some(sources.for_image(p)),
            #[cfg(feature = "canvas-trial")]
            Some(Asset::Canvas(_)) => Some(Rc::default()),
            _ => None,
        };
        let (fit, failed) = (self.fit, self.failed);
        area.set_draw_func(move |area, cr, w, h| {
            let Some(image) = &asset else {
                if failed {
                    cr.set_source_color(&area.color());
                    cr.rectangle(1., 1., 14., 12.);
                    cr.move_to(1., 13.);
                    cr.line_to(15., 1.);
                    let _ = cr.stroke();
                }
                return;
            };
            let (iw, ih) = image.dimensions();
            let (iw, ih) = (f64::from(iw), f64::from(ih));
            let bounds = crate::frame::image_box(fit, w, h, iw, ih);
            if let Asset::Pixels(p) = image {
                let source = source.as_ref().unwrap();
                if !can_zoom && area.scale_factor() == 1 && p.thumbnail(source, cr, (w, h), bounds)
                {
                    return;
                }
            }
            let [left, top, width, height] = bounds;
            cr.translate(left, top);
            cr.scale(width / iw, height / ih);
            cr.rectangle(0., 0., iw, ih);
            cr.clip();
            match image {
                Asset::Pixels(p) => {
                    let _ = p.paint(cr, source.as_ref().unwrap());
                }
                #[cfg(feature = "canvas-trial")]
                Asset::Canvas(p) => {
                    let _ = paint_pixels(cr, source.as_ref().unwrap(), p.width, p.height, || {
                        prepare(p.rgba.clone())
                    });
                }
                Asset::Illustration(_, graphic) => {
                    let _ = graphic.draw(cr, iw, ih, dark, area.color());
                }
            }
        });
        area.queue_draw();
    }
}

#[derive(Default)]
pub(super) struct Drawing(Option<Box<(Asset, u32)>>);

impl Drawing {
    pub(super) fn changed(&mut self, photo: &Photo) -> bool {
        let Some(image) = &photo.asset else {
            self.0 = None;
            return true;
        };
        if let Some((shown, fit)) = self.0.as_deref() {
            let same = match (shown, image) {
                (Asset::Pixels(a), Asset::Pixels(b)) => Arc::ptr_eq(a, b),
                #[cfg(feature = "canvas-trial")]
                (Asset::Canvas(a), Asset::Canvas(b)) => Arc::ptr_eq(a, b),
                _ => false,
            };
            if same && *fit == photo.fit {
                return false;
            }
        }
        self.0 = (!matches!(image, Asset::Illustration(..)))
            .then(|| Box::new((image.clone(), photo.fit)));
        true
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/raster.rs"]
mod tests;
