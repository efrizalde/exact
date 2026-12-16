use crate::{
    blur::{BLUR_SAMPLES, blur_samples},
    encode::{BatchQueue, EncodeState, encode},
    glyph::{
        ClippedGlyph, GlyphAtlasCache, GlyphKey, GlyphRasterizer, PreparedGlyph,
        clip_glyph_to_mask, prepare_doc,
    },
    gpu_blur::{BlurOp, BlurTile, plan_tiles, premul_color},
    resources::{ADD_COLOUR, BLENDS, DIMINISH, HANDLE_STRIDE, MIB, Resources},
    shaders::STRIDE,
    *,
};
use exact_gpu_device::{
    self as d, Command, Device, Format, Frame, Handle, Reply, ReplyBody, ShaderKey, SubmissionId,
    Texture, TextureView,
};
use std::collections::VecDeque;
use std::sync::Arc;

pub const PAINTER_MEMORY_CAP_BYTES: u64 = 12 * 1024 * 1024;
/// What one submission's uploads, at most 1 MiB, can make an executor hold
/// until that submission completes: on the reference executor a belt run of
/// 2 MiB for its buffer writes and wgpu's own staging for its coverage write,
/// at most 1 MiB; on Metal one belt chunk of the 1 MiB it requests.
pub const SUBMISSION_STAGING_BYTES: u64 = 3 * 1024 * 1024;
pub(crate) const ATLAS_DIM: u32 = 2048;
pub(crate) const SOLID: u32 = u32::MAX;

/// Per-pixel premultiplied colour for a shaded draw, sampled at the pixel's
/// integer coordinates.
pub trait Shade: std::fmt::Debug + Send + Sync {
    fn sample(&self, x: u32, y: u32) -> [f32; 4];
}

/// A draw's premultiplied colour: one for every pixel, or one sampled per
/// covered pixel, which costs one instance a pixel.
#[derive(Clone, Debug)]
pub enum Ink {
    Solid([f32; 4]),
    Shaded(std::sync::Arc<dyn Shade>),
    /// A premultiplied 8-bit colour and its alpha byte, drawn `source-over`
    /// as an 8-bit store blends it, `s + ⌊d × (256 − a) / 256⌋` in each
    /// channel: one draw scales the destination by `1 − a / 256` and lowers
    /// it by just under half a step, so it rounds to the floor; a second
    /// adds the colour. Any other operator draws it as [`Ink::Solid`].
    Floored([u8; 4]),
}
impl Ink {
    fn solid(color: Color, alpha: f32) -> Self {
        let a = color.a as f32 / 255. * alpha.clamp(0., 1.);
        Self::Solid([
            color.r as f32 / 255. * a,
            color.g as f32 / 255. * a,
            color.b as f32 / 255. * a,
            a,
        ])
    }
    pub(crate) fn sample(&self, x: u32, y: u32) -> [f32; 4] {
        match self {
            Self::Solid(color) => *color,
            Self::Shaded(shade) => shade.sample(x, y),
            Self::Floored(c) => c.map(|v| f32::from(v) / 255.),
        }
    }
    fn transparent(&self) -> bool {
        match self {
            Self::Solid(c) => c[3] <= 0.,
            Self::Floored(c) => c[3] == 0,
            Self::Shaded(_) => false,
        }
    }
}

pub(crate) struct Batch {
    pub spans: std::vec::IntoIter<RowSpan>,
    pub leading: u32,
    pub ink: Ink,
    pub pipeline: u32,
    pub scissor: d::Rect,
    /// The blend constant the pipeline reads, if it reads one.
    pub constant: Option<[f32; 4]>,
    /// The canvas regions copied into the scratch before the batch draws.
    pub copies: Vec<d::Rect>,
    /// The instance and atlas bytes this batch and the rest of its group
    /// need in one submission, which it starts only where they fit.
    pub group: Option<(u32, u32)>,
    /// Optional positioned glyph quads rendered via the dual-atlas glyph shaders.
    pub glyphs: Option<BatchQueue<PreparedGlyph>>,
    /// Optional GPU two-pass separable Gaussian blur tiles.
    pub blur_tiles: Option<BatchQueue<BlurTile>>,
}

impl Batch {
    pub(crate) fn is_empty(&self) -> bool {
        self.spans.as_slice().is_empty()
            && self.glyphs.as_ref().is_none_or(BatchQueue::is_empty)
            && self.blur_tiles.as_ref().is_none_or(BatchQueue::is_empty)
    }
}

/// Whether `instances` instance bytes and `atlas` coverage bytes fit one
/// submission's staging and atlas half after what it holds.
pub(crate) fn fits(instances: u32, atlas: u32) -> bool {
    instances + STRIDE <= MIB / 2 && atlas <= atlas_capacity(instances + STRIDE)
}

/// The coverage bytes a submission's staging holds beside `used` instance and glyph upload bytes.
pub(crate) fn atlas_capacity(used: u32) -> u32 {
    let dim = ATLAS_DIM;
    let Some(reserved) = used
        .checked_add(16)
        .and_then(|v| v.checked_next_multiple_of(16384))
    else {
        return 0;
    };
    (MIB.saturating_sub(reserved) / dim.max(256) * dim.max(256)).min(dim * dim / 2)
}

/// `spans` split into the runs of full coverage, which carry no bytes, and
/// the runs of fractional coverage.
fn by_coverage(spans: Vec<RowSpan>) -> (Vec<RowSpan>, Vec<RowSpan>) {
    let (mut full, mut part) = (vec![], vec![]);
    for s in spans {
        if s.bytes.is_empty() {
            full.push(s);
            continue;
        }
        let mut i = 0;
        while i < s.bytes.len() {
            let whole = s.bytes[i] == 255;
            let j = (i..s.bytes.len())
                .find(|&j| (s.bytes[j] == 255) != whole)
                .unwrap_or(s.bytes.len());
            let piece = RowSpan {
                x: s.x + i as u32,
                y: s.y,
                width: (j - i) as u32,
                bytes: match whole {
                    true => vec![],
                    false => s.bytes[i..j].to_vec(),
                },
            };
            match whole {
                true => full.push(piece),
                false => part.push(piece),
            }
            i = j;
        }
    }
    (full, part)
}

/// Prepared CPU spans, glyph runs, and GPU blur tiles for one canvas update.
/// Keep its surface private until completion.
pub struct Replay {
    pub(crate) batches: VecDeque<Batch>,
    pub(crate) canvas: Handle<Texture>,
    pub(crate) view: Handle<TextureView>,
    /// Whether a batch reads the destination through the scratch.
    pub(crate) reads: bool,
    /// Whether a batch renders glyph runs through the dual-atlas glyph shaders.
    pub(crate) uses_glyphs: bool,
    /// Whether a batch runs GPU two-pass separable Gaussian blurs.
    pub(crate) uses_blur: bool,
    /// What the list's destination reads cost, which its tests read.
    #[cfg(test)]
    pub(crate) copies: crate::destination::Budget,
    /// Descriptor-consumption moves accumulated across glyph and blur batches (tests only).
    #[cfg(test)]
    pub(crate) glyph_moves: u64,
    #[cfg(test)]
    pub(crate) blur_moves: u64,
    pub(crate) size: d::Size,
    last: Option<SubmissionId>,
    /// Why the list cannot be drawn, found before any of it was rasterised
    /// past the refused command; the first step returns it.
    pub(crate) refused: Option<String>,
}

/// One overlay at a time, kept on its original texture through the last submission.
#[derive(Default)]
pub struct OverlayReadback {
    strokes: stroke::StrokeCache,
    pending: Option<Replay>,
}

impl OverlayReadback {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Accept the same commands as [Replay::new_overlay].
    pub fn begin(
        &mut self,
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        [width, height]: [u32; 2],
        list: &PaintList,
        rasterizer: &mut dyn GlyphRasterizer,
    ) -> Result<(), String> {
        if self.pending() {
            return Err("finish the pending overlay first".into());
        }
        self.pending = Some(Replay::build::<true>(
            canvas,
            view,
            width,
            height,
            list,
            Some(rasterizer),
            |path, style, t, w, h| self.strokes.coverage(path, style, t, w, h),
        ));
        Ok(())
    }

    /// On true, submit the frame and deliver its completion to the painter
    /// before stepping again. On false, the texture is ready to read.
    pub fn step(
        &mut self,
        painter: &mut Painter,
        generation: u32,
        out: &mut Frame,
    ) -> Result<bool, String> {
        let Some(replay) = &mut self.pending else {
            return Ok(false);
        };
        match painter.encode_step(generation, replay, out)?.0 {
            Progress::Submitted => Ok(true),
            Progress::Complete => {
                self.pending = None;
                Ok(false)
            }
            Progress::Pending => Err("missing painter completion".into()),
        }
    }
}

impl Replay {
    pub fn new(
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        width: u32,
        height: u32,
        list: &PaintList,
    ) -> Self {
        Self::build::<false>(canvas, view, width, height, list, None, stroke::coverage)
    }

    /// Prepare `list` with a host/game-provided glyph rasterizer for `PainterCommand::GlyphRuns`.
    pub fn new_with_rasterizer(
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        width: u32,
        height: u32,
        list: &PaintList,
        rasterizer: &mut dyn GlyphRasterizer,
    ) -> Self {
        Self::build::<false>(
            canvas,
            view,
            width,
            height,
            list,
            Some(rasterizer),
            stroke::coverage,
        )
    }

    /// Prepare an unclipped list of source-over fills and strokes, glyph runs
    /// and blur rectangles. The first encode step refuses any other command
    /// before writing to the frame.
    pub fn new_overlay(
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        width: u32,
        height: u32,
        list: &PaintList,
        rasterizer: &mut dyn GlyphRasterizer,
    ) -> Self {
        Self::build::<true>(
            canvas,
            view,
            width,
            height,
            list,
            Some(rasterizer),
            stroke::coverage,
        )
    }

    fn build<const OVERLAY: bool>(
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        width: u32,
        height: u32,
        list: &PaintList,
        mut rasterizer: Option<&mut dyn GlyphRasterizer>,
        mut stroke: impl FnMut(&Path, StrokeStyle, Transform, u32, u32) -> SparseStripMask,
    ) -> Self {
        assert_eq!(canvas.generation, view.generation);
        let mut batches = VecDeque::new();
        let mut clips = ClipStack::new(width, height);
        let (mut blur_left, mut refused) = (BLUR_SAMPLES, None);
        let mut plan = crate::destination::Copies::default();
        let mut uses_glyphs = false;
        let mut uses_blur = false;
        let full_scissor = d::Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let mut raster_cache =
            std::collections::HashMap::<GlyphKey, Option<Arc<GlyphBitmap>>>::new();

        for cmd in &list.0 {
            let clip = if OVERLAY {
                &ClipState::Unclipped
            } else {
                &clips.current
            };
            let scissor = match clip {
                ClipState::ScissorRect(r) => r.clone(),
                _ => full_scissor.clone(),
            };
            let apply_clip = |shape| if OVERLAY { shape } else { clips.apply(shape) };
            let (shape, ink, op) = match cmd {
                PainterCommand::Save if !OVERLAY => {
                    clips.save();
                    continue;
                }
                PainterCommand::Restore if !OVERLAY => {
                    clips.restore();
                    continue;
                }
                PainterCommand::Draw {
                    path,
                    rule,
                    ink,
                    op,
                } if !OVERLAY => (
                    rasterize(path, *rule, Transform::identity(), width, height),
                    ink.clone(),
                    *op,
                ),
                PainterCommand::Clip {
                    path,
                    rule,
                    transform,
                } if !OVERLAY => {
                    clips.clip(path, *rule, *transform);
                    continue;
                }
                PainterCommand::Blurred {
                    path,
                    rule,
                    ink,
                    sigma,
                } if !OVERLAY => {
                    match blur_samples(path, *sigma, width, height) {
                        Some(n) if n <= blur_left => blur_left -= n,
                        _ => {
                            refused = Some(format!(
                                "a list's shadow blurs exceed the painter's {BLUR_SAMPLES} samples; \
                                 draw smaller blurs"
                            ));
                            break;
                        }
                    }
                    let blurred = crate::blur::blur(path, *rule, *sigma, width, height);
                    (blurred, ink.clone(), CompositeOp::SourceOver)
                }
                PainterCommand::Fill {
                    path,
                    rule,
                    transform,
                    color,
                    alpha,
                    op,
                } if !OVERLAY || *op == CompositeOp::SourceOver => {
                    if path.verbs().is_empty() {
                        continue;
                    }
                    (
                        rasterize(path, *rule, *transform, width, height),
                        Ink::solid(*color, *alpha),
                        *op,
                    )
                }
                PainterCommand::Stroke {
                    path,
                    style,
                    transform,
                    color,
                    alpha,
                    op,
                } if !OVERLAY || *op == CompositeOp::SourceOver => {
                    if path.verbs().is_empty() {
                        continue;
                    }
                    (
                        stroke(path, *style, *transform, width, height),
                        Ink::solid(*color, *alpha),
                        *op,
                    )
                }
                PainterCommand::GlyphRuns {
                    origin,
                    doc,
                    default_color,
                } => {
                    plan.close();
                    if scissor.width == 0 || scissor.height == 0 {
                        continue;
                    }
                    let Some(rast) = rasterizer.as_deref_mut() else {
                        refused = Some(
                            "a list contains GlyphRuns without a glyph rasterizer; \
                             fix: construct Replay::new_with_rasterizer"
                                .into(),
                        );
                        break;
                    };
                    let (prepared, decos) =
                        prepare_doc(*origin, doc, *default_color, rast, &mut raster_cache);
                    if !prepared.is_empty() {
                        if let ClipState::Mask(clip_mask) = clip {
                            for g in &prepared {
                                match clip_glyph_to_mask(g, clip_mask, width, height) {
                                    Some(ClippedGlyph::Alpha { mask, color }) => {
                                        batches.push_back(Batch {
                                            spans: mask.spans.into_iter(),
                                            leading: 0,
                                            ink: Ink::Solid(color),
                                            pipeline: CompositeOp::SourceOver as u32,
                                            scissor: scissor.clone(),
                                            constant: None,
                                            copies: vec![],
                                            group: None,
                                            glyphs: None,
                                            blur_tiles: None,
                                        });
                                    }
                                    Some(ClippedGlyph::Color { mask, shade }) => {
                                        batches.push_back(Batch {
                                            spans: mask.spans.into_iter(),
                                            leading: 0,
                                            ink: Ink::Shaded(shade),
                                            pipeline: CompositeOp::SourceOver as u32,
                                            scissor: scissor.clone(),
                                            constant: None,
                                            copies: vec![],
                                            group: None,
                                            glyphs: None,
                                            blur_tiles: None,
                                        });
                                    }
                                    None => {}
                                }
                            }
                        } else {
                            uses_glyphs = true;
                            batches.push_back(Batch {
                                spans: Vec::new().into_iter(),
                                leading: 0,
                                ink: Ink::Solid([1.0; 4]),
                                pipeline: 0,
                                scissor: scissor.clone(),
                                constant: None,
                                copies: vec![],
                                group: None,
                                glyphs: Some(BatchQueue::new(prepared)),
                                blur_tiles: None,
                            });
                        }
                    }
                    // Emit underline and line-through solid rects via the existing solid path.
                    for deco in decos {
                        let mask = apply_clip(rasterize(
                            &Path::rect(deco.x, deco.y, deco.w, deco.h),
                            FillRule::NonZero,
                            Transform::identity(),
                            width,
                            height,
                        ));
                        if !mask.spans.is_empty() {
                            batches.push_back(Batch {
                                spans: mask.spans.into_iter(),
                                leading: 0,
                                ink: Ink::Solid(deco.color),
                                pipeline: CompositeOp::SourceOver as u32,
                                scissor: scissor.clone(),
                                constant: None,
                                copies: vec![],
                                group: None,
                                glyphs: None,
                                blur_tiles: None,
                            });
                        }
                    }
                    continue;
                }
                PainterCommand::BlurRect {
                    x,
                    y,
                    width: bw,
                    height: bh,
                    sigma,
                    tint,
                } => {
                    plan.close();
                    if !sigma.is_finite() || *sigma < 0.0 {
                        refused = Some("BlurRect sigma must be finite and non-negative".into());
                        break;
                    }
                    let clip_mask = match clip {
                        ClipState::Mask(mask) => Some(mask.as_ref()),
                        _ => None,
                    };
                    let op = BlurOp {
                        region: d::Rect {
                            x: *x,
                            y: *y,
                            width: *bw,
                            height: *bh,
                        },
                        sigma: *sigma,
                        tint: tint.map(premul_color),
                        scissor: scissor.clone(),
                        clip_mask,
                    };
                    let tiles = plan_tiles(&op, width, height);
                    if !tiles.is_empty() {
                        uses_blur = true;
                        batches.push_back(Batch {
                            spans: Vec::new().into_iter(),
                            leading: 0,
                            ink: Ink::Solid([1.0; 4]),
                            pipeline: 0,
                            scissor,
                            constant: None,
                            copies: vec![],
                            group: None,
                            glyphs: None,
                            blur_tiles: Some(BatchQueue::new(tiles)),
                        });
                    }
                    continue;
                }
                PainterCommand::Save
                | PainterCommand::Restore
                | PainterCommand::Draw { .. }
                | PainterCommand::Clip { .. }
                | PainterCommand::Blurred { .. }
                | PainterCommand::Fill { .. }
                | PainterCommand::Stroke { .. } => {
                    refused = Some(
                        "Overlays accept source-over fills and strokes, glyphs and blur rectangles. \
                         Use Replay::new_with_rasterizer for other commands".into(),
                    );
                    break;
                }
            };

            // The overlay match above admits only source-over. Specialize the
            // shared blend planner so the other operators can be discarded.
            let op = if OVERLAY { CompositeOp::SourceOver } else { op };
            let fractional = matches!(clip, ClipState::Mask(_));
            if (op.reads_destination() && !ink.transparent())
                || (op.unbounded() && op != CompositeOp::Copy && fractional)
            {
                let shape = clips.apply(shape).spans;
                let extent = op.unbounded().then(|| clips.extent().spans);
                let planned = crate::destination::batches(
                    op,
                    shape,
                    extent,
                    ink,
                    scissor,
                    &mut plan,
                    &mut batches,
                );
                if let Err(refusal) = planned {
                    refused = Some(refusal);
                    break;
                }
                continue;
            }
            // A draw that does not read the destination may change what a
            // later one reads, so it closes the open group of copies.
            plan.close();
            let mut push_with = |m: SparseStripMask, ink, pipeline, constant| {
                if !m.spans.is_empty() {
                    batches.push_back(Batch {
                        scissor: scissor.clone(),
                        spans: m.spans.into_iter(),
                        leading: 0,
                        ink,
                        pipeline,
                        constant,
                        copies: vec![],
                        group: None,
                        glyphs: None,
                        blur_tiles: None,
                    })
                }
            };
            let mut push = |m, ink, pipeline| push_with(m, ink, pipeline, None);
            let erase = CompositeOp::DestinationOut as u32;
            if op == CompositeOp::Copy {
                push(clips.extent(), Ink::Solid([1.; 4]), erase);
            }
            let shape = apply_clip(shape);
            if op.unbounded() && op != CompositeOp::Copy {
                // Where the clip admits and the shape does not, the source is
                // transparent, so the destination is erased by the clip.
                push(outside(&clips.extent(), &shape), Ink::Solid([1.; 4]), erase);
            }
            match ink {
                Ink::Floored(c) if op == CompositeOp::SourceOver && c[3] < 255 => {
                    if c[3] > 0 {
                        let k = f32::from(c[3]) / 256.;
                        // Just under half a step, so the store rounds to the floor.
                        let e = (0.5 - 1. / 512.) / 255.;
                        let added = Ink::Solid(c.map(|v| f32::from(v) / 255.));
                        let lower = Some([0., 0., 0., e / k]);
                        let (full, part) = by_coverage(shape.spans);
                        let mask = |spans| SparseStripMask {
                            spans,
                            stats: Default::default(),
                        };
                        push_with(
                            mask(part),
                            added.clone(),
                            CompositeOp::SourceOver as u32,
                            None,
                        );
                        push_with(
                            mask(full.clone()),
                            Ink::Solid([e, e, e, k]),
                            DIMINISH,
                            lower,
                        );
                        push_with(mask(full), added, ADD_COLOUR, None);
                    }
                }
                _ if op.reads_destination() => {}
                _ if op.unbounded() || !ink.transparent() => push(shape, ink, op as u32),
                _ => {}
            }
        }
        // A list reads the destination only if a batch it emits does.
        let reads = batches.iter().any(|b| {
            b.glyphs.is_none() && b.blur_tiles.is_none() && b.pipeline >= BLENDS.len() as u32
        });
        Self {
            batches,
            canvas,
            view,
            reads,
            uses_glyphs,
            uses_blur,
            #[cfg(test)]
            copies: plan.spent,
            #[cfg(test)]
            glyph_moves: 0,
            #[cfg(test)]
            blur_moves: 0,
            size: d::Size { width, height },
            last: None,
            refused,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    Submitted,
    Pending,
    Complete,
}

/// Optional subsystems allocated by a submission in flight, undone if refused.
#[derive(Clone, Copy, Default)]
struct Created {
    pipelines: u64,
    scratch: bool,
    glyph: bool,
    blur: bool,
}

/// Share one painter across the session's canvases. Reserve its handle indices starting
/// at `first_handle` (`HANDLE_STRIDE` fresh indices per trim cycle) and its submission ID range.
pub struct Painter {
    key: ShaderKey,
    target_format: Format,
    base: u32,
    next: u64,
    resources: Option<Resources>,
    /// The pipelines `resources` has made, a bit for each (`u64` covers blends, destination,
    /// glyph, and blur pipelines).
    pipelines: u64,
    /// Opt-in shaders registered by the host (`P9`: zero GPU cost when unused).
    destination: Option<ShaderKey>,
    glyph_shader: Option<ShaderKey>,
    blur_shader: Option<ShaderKey>,
    /// Whether `resources` holds the destination scratch, glyph atlases, or blur ping-pong textures.
    scratch: bool,
    glyph_ready: bool,
    blur_ready: bool,
    /// Dual-atlas shelf-packing glyph cache (alpha R8 + color RGBA8).
    glyph_cache: GlyphAtlasCache,
    /// Resources made by a submission in flight, undone if refused.
    making: Vec<(SubmissionId, Created)>,
    slots: [Option<SubmissionId>; 2],
    peak: u64,
    other: Vec<Reply>,
    trimming: bool,
    creating: Option<SubmissionId>,
    retiring: Option<SubmissionId>,
    fatal: bool,
    fault: Option<String>,
}

impl Painter {
    pub fn new(key: ShaderKey, first_handle: u32, first_submission: SubmissionId) -> Self {
        Self {
            key,
            target_format: Format::Bgra8Unorm,
            base: first_handle,
            next: first_submission.0,
            resources: None,
            pipelines: 0,
            destination: None,
            glyph_shader: None,
            blur_shader: None,
            scratch: false,
            glyph_ready: false,
            blur_ready: false,
            glyph_cache: GlyphAtlasCache::default(),
            making: vec![],
            slots: [None; 2],
            peak: 0,
            other: vec![],
            trimming: false,
            creating: None,
            retiring: None,
            fatal: false,
            fault: None,
        }
    }

    /// Configure the canvas/render-target format (default `Format::Bgra8Unorm`; set
    /// `Format::Rgba8Unorm` for Android Vulkan or RGBA offscreen canvases).
    pub fn with_target_format(mut self, format: Format) -> Self {
        self.target_format = format;
        self
    }

    pub fn target_format(&self) -> Format {
        self.target_format
    }

    /// Draw the operators that read the destination with `key`, the baked
    /// `DESTINATION_WGSL` the host registered; without it a list that reads
    /// the destination is refused by name before anything is submitted.
    pub fn with_destination(mut self, key: ShaderKey) -> Self {
        self.destination = Some(key);
        self
    }

    /// Enable dual-atlas glyph rendering (`PainterCommand::GlyphRuns`) with `key`,
    /// the baked `GLYPH_WGSL` the host registered (`P9`: zero cost when unused).
    pub fn with_glyph_shader(mut self, key: ShaderKey) -> Self {
        self.glyph_shader = Some(key);
        self
    }

    /// Enable tiled GPU two-pass separable Gaussian blur (`PainterCommand::BlurRect`)
    /// with `key`, the baked `BLUR_WGSL` the host registered (`P9`: zero cost when unused).
    pub fn with_blur_shader(mut self, key: ShaderKey) -> Self {
        self.blur_shader = Some(key);
        self
    }

    /// Configure a custom glyph atlas dimension (default `GLYPH_ATLAS_DIM = 256`; clamped
    /// to `16..=GLYPH_ATLAS_DIM` to stay inside `PAINTER_MEMORY_CAP_BYTES`).
    pub fn with_glyph_atlas_dim(mut self, dim: u32) -> Self {
        let clamped = dim.clamp(16, crate::glyph::GLYPH_ATLAS_DIM);
        self.glyph_cache = GlyphAtlasCache::new(clamped);
        self
    }

    pub fn glyph_cache(&self) -> &GlyphAtlasCache {
        &self.glyph_cache
    }

    pub fn charged_bytes(&self) -> u64 {
        if self.resources.is_none() {
            return 0;
        }
        // Coverage atlas (4 MiB) + instance buffer (1 MiB) + 1 MiB reserve covering
        // uniform/completion storage, destination scratch (256 KiB), opt-in glyph atlases
        // (64 + 256 = 320 KiB), opt-in blur ping-pong + halos (288 KiB), and page rounding,
        // plus two in-flight staging slots (2 × 3 MiB) = 12 MiB cap.
        u64::from(ATLAS_DIM).pow(2) + u64::from(MIB) * 2 + 2 * SUBMISSION_STAGING_BYTES
    }

    pub fn peak_charged_bytes(&self) -> u64 {
        self.peak
    }

    pub fn take_other_replies(&mut self) -> Vec<Reply> {
        std::mem::take(&mut self.other)
    }

    fn id(&mut self) -> SubmissionId {
        let id = self.next;
        self.next = id.checked_add(1).expect("submission ID exhausted");
        SubmissionId(id)
    }

    fn on_device_lost(&mut self) {
        self.resources = None;
        self.pipelines = 0;
        self.scratch = false;
        self.glyph_ready = false;
        self.blur_ready = false;
        self.slots = [None; 2];
        self.making.clear();
        self.glyph_cache.clear();
        self.trimming = false;
        self.creating = None;
        self.retiring = None;
        self.fatal = true;
        self.fault = Some("device lost; rebuild the painter".into());
    }

    fn undo_making(&mut self, submission: SubmissionId) {
        if let Some(k) = self.making.iter().position(|m| m.0 == submission) {
            let (_, created) = self.making.remove(k);
            self.pipelines &= !created.pipelines;
            self.scratch &= !created.scratch;
            if created.glyph {
                self.glyph_ready = false;
                self.glyph_cache.clear();
            }
            self.blur_ready &= !created.blur;
        }
    }

    /// Process replies from an external executor (for `Frame`-producing callers such as
    /// `game/` `World::replies` that do not pass `&mut impl Device` to `Painter`).
    pub fn observe_replies(
        &mut self,
        replies: impl IntoIterator<Item = Reply>,
    ) -> Result<(), String> {
        for reply in replies {
            if matches!(reply.body, ReplyBody::DeviceLost { .. }) {
                self.on_device_lost();
            }
            if let Some(k) = self.making.iter().position(|m| m.0 == reply.submission) {
                match reply.body {
                    ReplyBody::Refused(_) => self.undo_making(reply.submission),
                    ReplyBody::Committed => {
                        self.making.remove(k);
                    }
                    _ => {}
                }
            }
            let slot = self
                .slots
                .iter()
                .position(|id| *id == Some(reply.submission));
            let retiring = self.retiring == Some(reply.submission);
            if slot.is_none() && !retiring && self.creating != Some(reply.submission) {
                self.other.push(reply);
                continue;
            }
            match reply.body {
                ReplyBody::Readback { id, .. } if id == reply.submission.0 => {
                    if let Some(i) = slot {
                        self.slots[i] = None;
                    }
                }
                ReplyBody::Refused(e) => {
                    if let Some(i) = slot {
                        self.slots[i] = None;
                    }
                    if self.creating == Some(reply.submission) {
                        self.resources = None;
                        self.glyph_cache.clear();
                        self.creating = None;
                    }
                    if retiring {
                        self.fatal = true;
                        self.retiring = None;
                    }
                    self.fault = Some(e.reason);
                }
                ReplyBody::Committed if self.creating == Some(reply.submission) => {
                    self.creating = None;
                }
                ReplyBody::Fault { reason, .. } => {
                    self.fatal = true;
                    self.fault = Some(reason);
                }
                ReplyBody::Committed if retiring => {
                    self.retiring = None;
                    self.trimming = false;
                    self.resources = None;
                    self.glyph_cache.clear();
                    self.base = self.base.saturating_add(HANDLE_STRIDE);
                }
                _ => {}
            }
        }
        self.fault.clone().map_or(Ok(()), Err)
    }

    fn poll(&mut self, d: &mut impl Device) -> Result<(), String> {
        let replies = d.poll();
        self.observe_replies(replies)
    }

    /// Encode at most one submission's worth of commands from `replay` into `out`,
    /// without requiring `&mut impl Device` (matching `game/` `World::frame` embedding).
    ///
    /// Returns:
    /// - `Ok((Progress::Submitted, Some(id)))`: commands were appended to `out`; submit `out`
    ///   with submission ID `id` (or pass `id` if the caller wraps it, ensuring replies carry `id`)
    ///   and feed resulting replies back to [`Painter::observe_replies`].
    /// - `Ok((Progress::Pending, None))`: waiting for an in-flight slot or trim to complete.
    /// - `Ok((Progress::Complete, None))`: every batch in `replay` has finished on the GPU.
    pub fn encode_step(
        &mut self,
        generation: u32,
        replay: &mut Replay,
        out: &mut Frame,
    ) -> Result<(Progress, Option<SubmissionId>), String> {
        if let Some(fault) = &self.fault {
            return Err(fault.clone());
        }
        if let Some(refusal) = &replay.refused {
            return Err(refusal.clone());
        }
        if replay.reads && self.destination.is_none() {
            return Err(
                "a list reads the destination and the painter has no destination \
                 shader; fix: register DESTINATION_WGSL and make the painter with_destination"
                    .into(),
            );
        }
        if replay.uses_glyphs && self.glyph_shader.is_none() {
            return Err("a list draws glyphs and the painter has no glyph shader; \
                 fix: register GLYPH_WGSL and make the painter with_glyph_shader"
                .into());
        }
        if replay.uses_blur && self.blur_shader.is_none() {
            return Err("a list uses BlurRect and the painter has no blur shader; \
                 fix: register BLUR_WGSL and make the painter with_blur_shader"
                .into());
        }
        if self.trimming || self.creating.is_some() {
            return Ok((Progress::Pending, None));
        }
        if replay.batches.is_empty() {
            return Ok((
                if replay.last.is_some() && self.slots.contains(&replay.last) {
                    Progress::Pending
                } else {
                    Progress::Complete
                },
                None,
            ));
        }
        if replay.view.generation != generation {
            return Err("stale canvas generation".into());
        }
        let Some(slot) = self.slots.iter().position(Option::is_none) else {
            return Ok((Progress::Pending, None));
        };
        if self.resources.is_none() && self.base > u32::MAX - HANDLE_STRIDE {
            return Err("painter handle range exhausted".into());
        }
        let in_flight: Vec<u64> = self.slots.iter().filter_map(|s| s.map(|id| id.0)).collect();
        let next_id = SubmissionId(self.next);
        let start_cmds = out.commands.len();
        let start_bytes = out.bytes.len();

        let creating_now = self.resources.is_none();
        let r = if let Some(r) = self.resources {
            r
        } else {
            let r = Resources {
                base: self.base,
                generation,
            };
            r.setup(out, self.key, ATLAS_DIM);
            r
        };

        let (prev_pipelines, prev_scratch, prev_glyph, prev_blur) = if creating_now {
            (0u64, false, false, false)
        } else {
            (
                self.pipelines,
                self.scratch,
                self.glyph_ready,
                self.blur_ready,
            )
        };
        let mut pipelines = prev_pipelines;
        let mut scratch = prev_scratch;
        let mut glyph_ready = prev_glyph;
        let mut blur_ready = prev_blur;

        if let Some(key) = self.destination
            && replay.reads
            && !scratch
        {
            r.create_scratch(out, key, self.target_format);
            scratch = true;
        }
        if let Some(key) = self.glyph_shader
            && replay.uses_glyphs
            && !glyph_ready
        {
            r.create_glyph_resources(out, key, self.glyph_cache.dim());
            glyph_ready = true;
        }
        if let Some(key) = self.blur_shader
            && replay.uses_blur
            && !blur_ready
        {
            r.create_blur_resources(out, key, self.target_format);
            blur_ready = true;
        }

        let mut enc_state = EncodeState {
            frame: out,
            r,
            dim: ATLAS_DIM,
            slot: slot as u32,
            submission: next_id.0,
            in_flight: &in_flight,
            target_format: self.target_format,
            pipelines: &mut pipelines,
            scratch,
            glyph_ready,
            glyph_cache: &mut self.glyph_cache,
        };
        let encoded = encode(&mut enc_state, replay);
        if !encoded {
            // Nothing could be encoded. Either every remaining glyph was dropped as TooLarge
            // (so batches is now empty -> complete/pending cleanly), or glyph atlas shelves
            // are pinned by an active in-flight submission (-> Pending).
            out.commands.truncate(start_cmds);
            out.bytes.truncate(start_bytes);
            if replay.batches.is_empty() {
                return Ok((
                    if replay.last.is_some() && self.slots.contains(&replay.last) {
                        Progress::Pending
                    } else {
                        Progress::Complete
                    },
                    None,
                ));
            }
            if in_flight.is_empty() {
                return Err(
                    "glyph atlas cannot fit glyph batch even with zero submissions in flight"
                        .into(),
                );
            }
            return Ok((Progress::Pending, None));
        }

        let id = self.id();
        debug_assert_eq!(id, next_id);
        if creating_now {
            self.creating = Some(id);
            self.resources = Some(r);
        }
        self.pipelines = pipelines;
        self.scratch = scratch;
        self.glyph_ready = glyph_ready;
        self.blur_ready = blur_ready;
        self.slots[slot] = Some(id);
        self.peak = self.peak.max(self.charged_bytes());
        assert!(self.peak <= PAINTER_MEMORY_CAP_BYTES);

        let created = Created {
            pipelines: self.pipelines & !prev_pipelines,
            scratch: self.scratch && !prev_scratch,
            glyph: self.glyph_ready && !prev_glyph,
            blur: self.blur_ready && !prev_blur,
        };
        if created.pipelines != 0 || created.scratch || created.glyph || created.blur {
            self.making.push((id, created));
        }

        // A one-texel readback carries GPU completion. Committed only acknowledges submission.
        out.commands.push(Command::ReadTexture {
            texture: r.h(1),
            into: id.0,
        });
        replay.last = Some(id);
        Ok((Progress::Submitted, Some(id)))
    }

    /// Rebind an externally assigned submission ID after [`Self::encode_step`] when a host
    /// (such as `exact-game-mount`) assigns its own monotonic submission IDs rather than
    /// submitting with the `SubmissionId` returned by `encode_step`.
    ///
    /// Matches `old_id` across `creating`, `making`, `slots`, and `replay.last`, and
    /// rewrites the matching `Command::ReadTexture { into: old_id.0 }` in `frame` so
    /// [`Self::observe_replies`] retires the flight slot accurately on GPU completion.
    pub fn rebind_external_submission(
        &mut self,
        old_id: SubmissionId,
        new_id: SubmissionId,
        replay: &mut Replay,
        frame: &mut Frame,
    ) {
        if self.creating == Some(old_id) {
            self.creating = Some(new_id);
        }
        if self.retiring == Some(old_id) {
            self.retiring = Some(new_id);
        }
        for (id, _) in &mut self.making {
            if *id == old_id {
                *id = new_id;
            }
        }
        for slot in &mut self.slots {
            if *slot == Some(old_id) {
                *slot = Some(new_id);
            }
        }
        self.glyph_cache.rebind_submission(old_id.0, new_id.0);
        if replay.last == Some(old_id) {
            replay.last = Some(new_id);
        }
        for cmd in frame.commands.iter_mut().rev() {
            if let Command::ReadTexture { into, .. } = cmd
                && *into == old_id.0
            {
                *into = new_id.0;
                break;
            }
        }
    }

    /// Observe replies when embedded in a host (`exact-game-mount`) that assigns its own
    /// monotonic `SubmissionId`s. Completes any flight slot whose `ReadTexture { into }` tag
    /// matches a `ReplyBody::Readback { id, .. }` (even when `reply.submission != id`), and
    /// settles `creating` / `making` / `retiring` only for matching submission IDs.
    pub fn observe_embedded_replies(&mut self, replies: &[Reply]) -> Result<(), String> {
        for reply in replies {
            if matches!(reply.body, ReplyBody::DeviceLost { .. }) {
                self.on_device_lost();
                continue;
            }
            let sub = reply.submission;
            match &reply.body {
                ReplyBody::Readback { id, .. } => {
                    let tag = SubmissionId(*id);
                    if let Some(i) = self
                        .slots
                        .iter()
                        .position(|s| *s == Some(tag) || *s == Some(sub))
                    {
                        self.slots[i] = None;
                    }
                    if self.creating == Some(tag) || self.creating == Some(sub) {
                        self.creating = None;
                    }
                    if let Some(k) = self.making.iter().position(|m| m.0 == tag || m.0 == sub) {
                        self.making.remove(k);
                    }
                }
                ReplyBody::Committed => {
                    if self.creating == Some(sub) {
                        self.creating = None;
                    }
                    if let Some(k) = self.making.iter().position(|m| m.0 == sub) {
                        self.making.remove(k);
                    }
                    if self.retiring == Some(sub) {
                        self.retiring = None;
                        self.trimming = false;
                        self.resources = None;
                        self.glyph_cache.clear();
                        self.base = self.base.saturating_add(HANDLE_STRIDE);
                    }
                }
                ReplyBody::Refused(e) => {
                    let slot = self.slots.iter().position(|s| *s == Some(sub));
                    let retiring = self.retiring == Some(sub);
                    let creating = self.creating == Some(sub);
                    let making = self.making.iter().any(|m| m.0 == sub);
                    if slot.is_none() && !retiring && !creating && !making {
                        continue;
                    }
                    self.undo_making(sub);
                    if let Some(i) = slot {
                        self.slots[i] = None;
                    }
                    if creating {
                        self.resources = None;
                        self.glyph_cache.clear();
                        self.creating = None;
                    }
                    if retiring {
                        self.fatal = true;
                        self.retiring = None;
                    }
                    self.fault = Some(e.reason.clone());
                }
                ReplyBody::Fault { reason, .. } => {
                    self.fatal = true;
                    self.fault = Some(reason.clone());
                }
                _ => {}
            }
        }
        self.fault.clone().map_or(Ok(()), Err)
    }

    /// Reset internal GPU resource tracking after device recovery into a fresh generation.
    pub fn reset_for_generation(&mut self) {
        self.resources = None;
        self.pipelines = 0;
        self.scratch = false;
        self.glyph_ready = false;
        self.blur_ready = false;
        self.glyph_cache.clear();
        self.making.clear();
        self.slots = [None; 2];
        self.other.clear();
        self.trimming = false;
        self.creating = None;
        self.retiring = None;
        self.fatal = false;
        self.fault = None;
    }

    /// Return `true` when at least one flight slot is free and no resource creation or trim
    /// is pending, so [`Self::encode_step`] can immediately encode commands.
    pub fn can_encode(&self) -> bool {
        self.fault.is_none()
            && !self.trimming
            && self.creating.is_none()
            && self.slots.iter().any(Option::is_none)
    }

    /// Encode trim/destroy commands into `out` without requiring `&mut impl Device`.
    pub fn encode_trim_step(
        &mut self,
        out: &mut Frame,
    ) -> Result<(Progress, Option<SubmissionId>), String> {
        if self.fatal
            && let Some(fault) = &self.fault
        {
            return Err(fault.clone());
        }
        let Some(r) = self.resources else {
            self.fault = None;
            self.trimming = false;
            return Ok((Progress::Complete, None));
        };
        self.trimming = true;
        if self.slots.iter().any(Option::is_some) || self.retiring.is_some() {
            return Ok((Progress::Pending, None));
        }
        let id = self.id();
        self.retiring = Some(id);
        let destroy = r.destroy(
            self.pipelines,
            self.scratch,
            self.glyph_ready,
            self.blur_ready,
        );
        out.commands.extend(destroy.commands);
        out.bytes.extend(destroy.bytes);
        Ok((Progress::Submitted, Some(id)))
    }

    pub fn step(
        &mut self,
        device: &mut impl Device,
        replay: &mut Replay,
    ) -> Result<Progress, String> {
        self.poll(device)?;
        let mut frame = Frame {
            bytes: vec![],
            commands: vec![],
        };
        let (progress, id) = self.encode_step(device.generation(), replay, &mut frame)?;
        if let Some(id) = id {
            device.submit(id, &frame);
        }
        Ok(progress)
    }

    /// Replay `list` whole, waiting on this thread for its completion. A
    /// browser's device completes work only after the caller returns to its
    /// event loop, so on the web a caller drives [`Painter::step`] once a turn.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn replay(
        &mut self,
        d: &mut impl Device,
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        width: u32,
        height: u32,
        list: &PaintList,
    ) -> Result<(), String> {
        let mut replay = Replay::new(canvas, view, width, height, list);
        while self.step(d, &mut replay)? != Progress::Complete {
            std::thread::yield_now()
        }
        Ok(())
    }

    /// Replay `list` whole using a host/game glyph rasterizer.
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    pub fn replay_with_rasterizer(
        &mut self,
        d: &mut impl Device,
        canvas: Handle<Texture>,
        view: Handle<TextureView>,
        width: u32,
        height: u32,
        list: &PaintList,
        rasterizer: &mut dyn GlyphRasterizer,
    ) -> Result<(), String> {
        let mut replay = Replay::new_with_rasterizer(canvas, view, width, height, list, rasterizer);
        while self.step(d, &mut replay)? != Progress::Complete {
            std::thread::yield_now()
        }
        Ok(())
    }

    /// After a refusal, discard the affected replay and trim before submitting a fresh list.
    pub fn trim_step(&mut self, d: &mut impl Device) -> Result<Progress, String> {
        let result = self.poll(d);
        if self.fatal {
            result?;
        }
        let mut frame = Frame {
            bytes: vec![],
            commands: vec![],
        };
        let (progress, id) = self.encode_trim_step(&mut frame)?;
        if let Some(id) = id {
            d.submit(id, &frame);
        }
        Ok(progress)
    }

    /// Trim, waiting on this thread; on the web drive [`Painter::trim_step`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn trim(&mut self, d: &mut impl Device) -> Result<(), String> {
        while self.trim_step(d)? != Progress::Complete {
            std::thread::yield_now()
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
