//! Package images and network origins. Picked images stay in the live session.
use super::*;
use exact_core_plan::direct;
use exact_plan::{Opcode, TypeKind};
use image::{ImageDecoder, ImageFormat};
use std::collections::{BTreeMap, BTreeSet};

const MIB: usize = 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Images {
    #[cfg(feature = "transfers")]
    #[serde(skip)]
    pub photos: photos::Photos,
    /// Installed from the binary section before checking the plan.
    #[serde(skip)]
    pub files: BTreeMap<String, Vec<u8>>,
    #[serde(skip)]
    first: Option<Box<FirstFrame>>,
    urls: BTreeSet<String>,
    origins: BTreeSet<String>,
}

type FirstFrame = BTreeMap<String, std::sync::OnceLock<Checked>>;

#[derive(Clone, Debug)]
struct Checked {
    digest: [u8; 32],
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    native: bool,
}

/// Only a single desktop window consumes pixels at admission. A command
/// presenter can clone its catalogue for additional windows.
pub fn open_window<const MOTION: bool, const DATA: bool>(
    bytes: &[u8],
) -> Result<(App, Plan), String> {
    let (mut header, plan) = unpack_plan(bytes)?;
    header.app.images.first = (!header.app.images.files.is_empty()
        && plan.router.is_none()
        && plan.component_uses.is_empty()
        && header.app.provider(&plan).base() != Provider::Commands)
        .then(Box::default);
    Ok((validate_header::<MOTION, DATA>(header, &plan)?, plan))
}

pub fn origin(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?']).next()?;
    Some(&url[..scheme.len() + 3 + authority.len()])
}

// Prove the whole domain of a direct row.field over a fixed list. The
// publication fold emits the same literal records as a Contract derive.
fn row_images(
    p: &Plan,
    node: &exact_plan::NodesRow,
    b: &exact_plan::BindingsRow,
) -> Option<BTreeSet<String>> {
    use exact_plan::{
        bytecode::instructions,
        Opcode::{Bool, Field, List, LoadDerive, LoadItem, Number, Record, Return, Str, Unit},
    };
    let mut expr = instructions(p.code(b.expr));
    let load = expr.next()?.ok()?;
    let field = expr.next()?.ok()?;
    let ops = (load.op, field.op, expr.next()?.ok()?.op);
    if ops != (LoadItem, Field, Return) || load.args[0] != 0 || expr.next().is_some() {
        return None;
    }
    let region = p.region(p.arm(node.arm?).region);
    let subject = (region.kind == exact_plan::RegionKind::Each).then(|| p.code(region.subject))?;
    // Picked.path can name an import without authorizing any network or package source.
    #[cfg(feature = "commands")]
    if let Some(slot) = direct(subject, Opcode::LoadSlot) {
        let list = p.type_(p.slots.get(slot as usize)?.ty);
        let record = p.type_(list.elem?);
        return (list.kind == TypeKind::List
            && record.kind == TypeKind::Record
            && p.str(record.name) == "Picked"
            && field.args[0] == 0
            && p.str(p.field(record.fields.iter().next()?).name) == "path"
            && exact_core_plan::file_inputs(p).next().is_some())
        .then(BTreeSet::new);
    }
    let id = direct(subject, LoadDerive)?;
    let d = p
        .derives
        .get(id as usize)
        .filter(|d| d.owner.is_none() && !d.unsettled)?;
    let ty = p.type_(d.ty).elem?;
    let fields = p.type_(ty).fields;
    let index = field.args[0] as usize;
    if p.type_(d.ty).kind != TypeKind::List
        || p.type_(ty).kind != TypeKind::Record
        || p.type_(p.field(fields.iter().nth(index)?).ty).kind != TypeKind::String
    {
        return None;
    }
    let mut values = BTreeSet::new();
    let mut ops = instructions(p.code(d.body));
    let mut rows = 0;
    loop {
        let mut op = ops.next()?.ok()?;
        if op.op == List {
            return (op.args[0] == rows && ops.next()?.ok()?.op == Return && ops.next().is_none())
                .then_some(values);
        }
        for i in 0..fields.len as usize {
            if i == index {
                if op.op != Str {
                    return None;
                }
                values.insert(p.str(exact_plan::StrId(op.args[0] as u32)).to_owned());
            } else if !matches!(op.op, Str | Number | Bool | Unit | Opcode::None) {
                return None;
            }
            op = ops.next()?.ok()?;
        }
        if op.op != Record || op.args[0] != u64::from(ty.0) {
            return None;
        }
        rows += 1;
    }
}

fn charge(remaining: &mut usize, name: &str, len: usize) -> Result<(), String> {
    if len > 8 * MIB {
        return Err(format!("{name} exceeds 8 MiB"));
    }
    *remaining = remaining.checked_sub(len).ok_or("images exceed 16 MiB")?;
    Ok(())
}

impl Images {
    fn checked(&mut self, path: &str, fit: Option<(u32, u32)>) -> Option<Checked> {
        if let Some((w, h)) = fit {
            let image = self.first.as_ref()?.get(path)?.get()?;
            if !thumbnail_fits(w, h, image.width, image.height) {
                return None;
            }
        }
        // Embedders can edit the catalogue after admission.
        let checked = self.first.as_mut()?.remove(path)?.into_inner()?;
        let digest: [u8; 32] = Sha256::digest(self.files.get(path)?).into();
        (checked.digest == digest).then_some(checked)
    }

    pub fn has_initial(&self) -> bool {
        self.first
            .as_ref()
            .is_some_and(|slots| slots.values().any(|slot| slot.get().is_some()))
    }

    pub fn take_initial(&mut self, path: &str) -> Option<Raster> {
        Some(self.checked(path, None)?.raster())
    }

    pub fn take_initial_fit(&mut self, path: &str, w: u32, h: u32) -> Option<Raster> {
        Some(self.checked(path, Some((w, h)))?.raster())
    }

    /// Hand off native opaque pixels. Only alpha-bearing PNGs need premultiplication.
    pub fn take_initial_pixels(
        &mut self,
        path: &str,
        fit: Option<(u32, u32)>,
        alpha: impl FnOnce(Vec<u8>) -> Vec<u8>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        let image = self.checked(path, fit)?;
        let pixels = if image.native {
            image.pixels
        } else {
            alpha(image.pixels)
        };
        Some((image.width, image.height, pixels))
    }

    pub fn finish_initial(&mut self) {
        self.first = None;
    }

    pub(super) fn index(&self) -> Result<Vec<(String, usize)>, String> {
        let mut remaining = 16 * MIB;
        let mut files = Vec::with_capacity(self.files.len());
        for (name, bytes) in &self.files {
            charge(&mut remaining, name, bytes.len())?;
            files.push((name.clone(), bytes.len()));
        }
        Ok(files)
    }

    pub(super) fn install<'a>(
        &mut self,
        files: Vec<(String, usize)>,
        mut body: &'a [u8],
    ) -> Result<&'a [u8], String> {
        let mut remaining = 16 * MIB;
        if !files.is_sorted_by(|a, b| a.0 < b.0) {
            return Err("unordered Linux image paths".into());
        }
        for (name, len) in &files {
            charge(&mut remaining, name, *len)?;
        }
        for (name, len) in files {
            let (data, tail) = body.split_at_checked(len).ok_or("truncated Linux image")?;
            self.files.insert(name, data.to_vec());
            body = tail;
        }
        Ok(body)
    }

    pub fn remote(&self) -> bool {
        !self.urls.is_empty() || !self.origins.is_empty()
    }

    pub fn permits(&self, url: &str) -> bool {
        read_url(url)
            && (self.urls.contains(url) || origin(url).is_some_and(|o| self.origins.contains(o)))
    }

    pub fn empty(&self) -> bool {
        self.files.is_empty() && !self.remote()
    }

    fn required(plan: &Plan, mut first: Option<&mut FirstFrame>) -> Result<Self, String> {
        let mut images = Self::default();
        for node in plan.nodes.iter() {
            for item in node.bindings.iter().map(|id| plan.binding(id)) {
                if item.kind != BindingKind::Prop || item.id != PropId::ImageSource as u16 {
                    continue;
                }
                if let Some(id) = direct(plan.code(item.expr), Opcode::Str) {
                    let path = plan.str(exact_plan::StrId(id));
                    images.require(path, true)?;
                    if let Some(slots) = first.as_deref_mut() {
                        if node.arm.is_none() && images.files.contains_key(path) {
                            slots.entry(path.into()).or_default();
                        }
                    }
                    continue;
                }
                let mut values = BTreeSet::new();
                let closed = exact_core_plan::closed_string_words(plan, &item, |s| {
                    values.insert(s.to_owned());
                });
                let domain = (closed && !values.is_empty())
                    .then_some(values)
                    .or_else(|| row_images(plan, &node, &item));
                let remote = |keys: &BTreeSet<String>| keys.iter().any(|s| read_url(s));
                if domain.as_ref().is_none_or(remote) {
                    // Only an authored fetch can authorize a computed URL.
                    let urls = plan.fetches.iter().map(|f| plan.str(f.url));
                    for url in urls.filter(|url| read_url(url)) {
                        images.origins.insert(origin(url).unwrap().to_owned());
                    }
                    if images.origins.is_empty() {
                        let reason = "Linux needs a declared data origin for dynamic image URLs";
                        return Err(reason.into());
                    }
                }
                for value in domain.into_iter().flatten() {
                    images.require(&value, false)?;
                }
            }
        }
        Ok(images)
    }

    fn require(&mut self, value: &str, direct: bool) -> Result<(), String> {
        let allowed =
            !direct && read_url(value) && origin(value).is_some_and(|o| self.origins.contains(o));
        if symbol(value).is_some() || allowed {
            return Ok(());
        }
        let local = if let Some(name) = value.strip_prefix("symbol:") {
            exact_schema::symbol_path(name).is_some()
        } else {
            let image =
                value.ends_with(".png") || value.ends_with(".svg") || photo_format(value).is_some();
            image
                && value.starts_with("assets/")
                && value.split('/').all(|s| !matches!(s, "" | ".." | "."))
        };
        if local {
            self.files.entry(value.to_owned()).or_default();
        } else if direct && read_url(value) {
            self.urls.insert(value.to_owned());
        } else {
            return Err(format!("unsupported Linux Image source {value:?}"));
        }
        Ok(())
    }

    fn baked(plan: &Plan) -> Result<Self, String> {
        let mut images = Self::required(plan, None)?;
        let mut remaining = 16 * MIB;
        for (key, data) in &mut images.files {
            if let Some(name) = key.strip_prefix("symbol:") {
                *data = artwork::glyph(name)?;
                remaining = remaining
                    .checked_sub(data.len())
                    .ok_or("icons exceed 16 MiB")?;
            }
        }
        Ok(images)
    }

    /// Embedded trials supply a plan without a project directory.
    pub fn symbols(plan: &Plan) -> Result<Self, String> {
        let mut images = Self::baked(plan)?;
        if images.remote() || images.files.keys().any(|key| !key.starts_with("symbol:")) {
            return Err("the world HUD requires self-contained symbols".into());
        }
        images.check(plan)?;
        Ok(images)
    }

    /// A source drawing trial reads the same files as the packager.
    pub fn bundled(root: &Path, plan: &Plan) -> Result<Self, String> {
        let mut images = Self::collect(root, plan)?;
        if images.remote() {
            return Err("Use only bundled images in a Linux drawing.".into());
        }
        images.check(plan)?;
        Ok(images)
    }

    pub(super) fn collect(root: &Path, plan: &Plan) -> Result<Self, String> {
        let mut images = Self::baked(plan)?;
        #[cfg(feature = "transfers")]
        {
            images.photos = photos::Photos::collect(root, plan)?;
        }
        if !images.files.is_empty() {
            let base = root.canonicalize().map_err(|e| e.to_string())?;
            let mut remaining = 16 * MIB;
            let mut source_budget = 16 * MIB;
            for (source, bytes) in &mut images.files {
                if source.starts_with("symbol:") {
                    continue;
                }
                let file = base.join(source.as_str());
                let path = file.canonicalize().map_err(|e| format!("{source}: {e}"))?;
                let meta = path.metadata().map_err(|e| e.to_string())?;
                if path != file || !meta.is_file() || meta.len() > source_budget.min(8 * MIB) as u64
                {
                    return Err(format!(
                        "expected a project image within the image budget at {source}"
                    ));
                }
                *bytes = fs::read(path).map_err(|e| e.to_string())?;
                source_budget = source_budget
                    .checked_sub(bytes.len())
                    .ok_or("image sources exceed 16 MiB")?;
                if source.ends_with(".svg") {
                    *bytes = artwork::compile(bytes).map_err(|e| format!("{source}: {e}"))?;
                } else if let Some(format) = photo_format(source) {
                    *bytes = bake_photo(bytes, format).map_err(|e| format!("{source}: {e}"))?;
                }
                charge(&mut remaining, source, bytes.len())?;
            }
        }
        Ok(images)
    }

    pub(super) fn check(&mut self, plan: &Plan) -> Result<(), String> {
        let required = Self::required(plan, self.first.as_deref_mut())?;
        let same_keys = self.files.keys().eq(required.files.keys());
        if !same_keys || self.urls != required.urls || self.origins != required.origins {
            return Err("image catalogue does not match the Linux plan".into());
        }
        // A lone hidden PNG can finish validation with the open reader.
        self.first.take_if(|slots| slots.is_empty());
        let mut counts = BTreeMap::new();
        // At most 32 large images can pass the pixel budget. Queue only byte
        // slices so each worker holds just one open reader at a time.
        let mut large = Vec::new();
        let mut pixels = 8 * MIB;
        let mut remaining = 16 * MIB;
        for (name, data) in &self.files {
            charge(&mut remaining, name, data.len())?;
            if name.starts_with("symbol:") {
                let glyph = exact_vector::record::decode_runtime(data)?;
                if !glyph.rows.is_empty() || glyph.nodes.is_empty() {
                    return Err("expected a static symbol".into());
                }
                continue;
            }
            if name.ends_with(".svg") {
                illustration(data).map_err(|e| format!("{name}: {e}"))?;
                continue;
            }
            // Equal bytes prove the same rows, but every path spends its own pixel budget.
            let key = (data.len(), data);
            let count = if let Some(&count) = counts.get(&key) {
                count
            } else {
                let reader = png_reader(data).map_err(|e| format!("{name}: {e}"))?;
                let count = (reader.info().width * reader.info().height) as usize;
                if count >= 256 * 1024 && (self.files.len() > 1 || self.first.is_some()) {
                    large.push((name.as_str(), data.as_slice()));
                } else {
                    finish(reader).map_err(|e| format!("{name}: {e}"))?;
                }
                if self.files.len() > 1 {
                    counts.insert(key, count);
                }
                count
            };
            pixels = pixels
                .checked_sub(count)
                .ok_or("bundled images exceed 8 megapixels")?;
        }
        let check = |files: &[(&str, &[u8])]| {
            files.iter().try_for_each(|(name, data)| {
                if let Some(slot) = self.first.as_ref().and_then(|m| m.get(*name)) {
                    let mut native = true;
                    let (width, height, pixels) = png_pixels(data, Raster::opaque_pixel, |rgba| {
                        native = false;
                        rgba
                    })
                    .map_err(|e| format!("{name}: {e}"))?;
                    slot.set(Checked {
                        digest: Sha256::digest(data).into(),
                        width,
                        height,
                        pixels,
                        native,
                    })
                    .map_err(|_| format!("{name}: repeated initial image"))?;
                    return Ok(());
                }
                png_reader(data)
                    .and_then(finish)
                    .map_err(|e| format!("{name}: {e}"))
            })
        };
        let (left, right) = large.split_at(large.len() / 2);
        if left.is_empty() {
            return check(right);
        }
        std::thread::scope(|scope| {
            let Ok(first) = std::thread::Builder::new().spawn_scoped(scope, || check(left)) else {
                return check(&large);
            };
            let last = check(right);
            first.join().unwrap().and(last)
        })
    }
}

#[derive(Clone, Debug)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Raster {
    /// Accept only contiguous, opaque rows at an eligible reduction.
    pub fn rgb_rows(bytes: &[u8], w: u32, h: u32) -> Option<PngReader<'_>> {
        let reader = png_reader(bytes).ok()?;
        let info = reader.info();
        (!info.interlaced
            && reader.output_color_type().0 == png::ColorType::Rgb
            && thumbnail_fits(w, h, info.width, info.height))
        .then_some(reader)
    }

    pub fn opaque_pixel([r, g, b]: [u8; 3]) -> [u8; 4] {
        u32::from_be_bytes([255, r, g, b]).to_ne_bytes()
    }
}

impl Checked {
    fn raster(mut self) -> Raster {
        if self.native {
            for pixel in self.pixels.as_chunks_mut::<4>().0 {
                let [a, r, g, b] = u32::from_ne_bytes(*pixel).to_be_bytes();
                *pixel = [r, g, b, a];
            }
        }
        Raster {
            width: self.width,
            height: self.height,
            rgba: self.pixels,
        }
    }
}

fn photo_format(source: &str) -> Option<ImageFormat> {
    match source.rsplit_once('.')?.1 {
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

// Only the CLI and the network worker need the photographic codecs.
// Local presenters keep the existing installed PNG representation.
fn bake_photo(bytes: &[u8], format: ImageFormat) -> Result<Vec<u8>, String> {
    if image::guess_format(bytes).ok() != Some(format) {
        return Err("image format does not match extension".into());
    }
    let photo = raster(bytes)?;
    let mut data = vec![];
    let mut encoder = png::Encoder::new(&mut data, photo.width, photo.height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&photo.rgba)
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(data)
}

/// Decode static response bytes independently of URL suffix and metadata.
pub fn raster(bytes: &[u8]) -> Result<Raster, String> {
    if bytes.len() > 8 * MIB {
        return Err("image exceeds 8 MiB".into());
    }
    let input = std::io::Cursor::new(bytes);
    match image::guess_format(bytes).ok() {
        Some(ImageFormat::Png) => png(bytes),
        Some(ImageFormat::Jpeg) if bytes.ends_with(&[0xff, 0xd9]) => {
            photograph(image::codecs::jpeg::JpegDecoder::new(input).map_err(|e| e.to_string())?)
        }
        Some(ImageFormat::WebP)
            if bytes.len() >= 12
                && u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize
                    == bytes.len() - 8 =>
        {
            let webp = image::codecs::webp::WebPDecoder::new(input).map_err(|e| e.to_string())?;
            if webp.has_animation() {
                return Err("expected a static WebP".into());
            }
            photograph(webp)
        }
        _ => Err("expected a complete PNG, JPEG or WebP".into()),
    }
}

fn photograph(mut decoder: impl ImageDecoder) -> Result<Raster, String> {
    let (w, h) = decoder.dimensions();
    if !valid_dimensions(w, h) {
        return Err("expected an image within 8192 pixels per side and 4 megapixels".into());
    }
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut pixels = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    pixels.apply_orientation(orientation);
    Ok(Raster {
        width: pixels.width(),
        height: pixels.height(),
        rgba: pixels.into_rgba8().into_raw(),
    })
}

fn valid_dimensions(width: u32, height: u32) -> bool {
    (1..=8192).contains(&width) && (1..=8192).contains(&height) && width * height <= 4 * MIB as u32
}

type PngReader<'a> = png::Reader<std::io::Cursor<&'a [u8]>>;

fn png_reader(bytes: &[u8]) -> Result<PngReader<'_>, String> {
    if bytes.len() > 8 * MIB {
        return Err("PNG exceeds 8 MiB".into());
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_limits(png::Limits { bytes: 32 * MIB });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    if info.animation_control.is_some() || !valid_dimensions(info.width, info.height) {
        return Err("expected a static PNG within 8192 pixels per side and 4 megapixels".into());
    }
    Ok(reader)
}

fn thumbnail_fits(w: u32, h: u32, width: u32, height: u32) -> bool {
    w > 0 && h > 0 && w <= width / 4 && h <= height / 4 && w * height == h * width
}

fn finish(mut reader: PngReader<'_>) -> Result<(), String> {
    // Admission must decompress every scanline, including all interlace passes.
    while reader.next_row().map_err(|e| e.to_string())?.is_some() {}
    reader.finish().map_err(|e| e.to_string())
}

fn frame(reader: &mut PngReader<'_>) -> Result<Vec<u8>, String> {
    let mut data = vec![0; reader.output_buffer_size().ok_or("invalid PNG size")?];
    reader.next_frame(&mut data).map_err(|e| e.to_string())?;
    Ok(data)
}

fn expand<const N: usize>(
    reader: &mut PngReader<'_>,
    pixel: impl Fn([u8; N]) -> [u8; 4],
) -> Result<Vec<u8>, String> {
    let mut rgba = Vec::with_capacity((reader.info().width * reader.info().height) as usize);
    let mut append = |bytes: &[u8]| {
        rgba.extend(bytes.as_chunks::<N>().0.iter().copied().map(&pixel));
    };
    // Interlace passes scatter samples across rows. Let the decoder place them first.
    if reader.info().interlaced {
        append(&frame(reader)?);
    } else {
        while let Some(row) = reader.next_row().map_err(|e| e.to_string())? {
            append(row.data());
        }
    }
    Ok(rgba.into_flattened())
}

pub fn png(bytes: &[u8]) -> Result<Raster, String> {
    let (width, height, rgba) =
        png_pixels(bytes, |[r, g, b]| [r, g, b, 255], std::convert::identity)?;
    Ok(Raster {
        width,
        height,
        rgba,
    })
}

/// Expand opaque rows in the destination layout. Only images with alpha
/// need a conversion pass over four-channel samples.
pub fn png_pixels(
    bytes: &[u8],
    opaque: impl Fn([u8; 3]) -> [u8; 4],
    alpha: impl FnOnce(Vec<u8>) -> Vec<u8>,
) -> Result<(u32, u32, Vec<u8>), String> {
    use png::ColorType::*;
    let mut reader = png_reader(bytes)?;
    let pixels = match reader.output_color_type().0 {
        Rgba => alpha(frame(&mut reader)?),
        Rgb => expand(&mut reader, opaque)?,
        Grayscale => expand(&mut reader, |[v]| opaque([v; 3]))?,
        GrayscaleAlpha => alpha(expand(&mut reader, |[v, a]| [v, v, v, a])?),
        Indexed => return Err("PNG palette was not expanded".into()),
    };
    reader.finish().map_err(|e| e.to_string())?;
    Ok((reader.info().width, reader.info().height, pixels))
}
