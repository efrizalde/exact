//! Offscreen Canvas 2D on the GTK session worker (LLP 1231.000 D30).
use super::{api, worker, CanvasDrawing, Factory, Render};
use exact_canvas::list::{Op, Writer};
use exact_canvas_painter::Context;
use exact_gpu_device::{
    Capabilities, Command, Device, Format, Frame, Handle, Kind, Reply, ReplyBody, SampleCount,
    ShaderKey, Size, SubmissionId, TextureDesc, TextureUsage,
};
use exact_gpu_painter::{Painter, Progress, Replay};
use exact_gpu_vulkan::{PhysicalDeviceType, VulkanDevice};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const SHADERS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/canvas.exm"));

pub(super) fn verify() -> Result<(), String> {
    VulkanDevice::check_manifest(SHADERS)
}

const WAIT: Duration = Duration::from_secs(2);

fn draw_limit(adapter: PhysicalDeviceType, first_batch: bool) -> Duration {
    // A software adapter can compile the painter during its first submission.
    if first_batch && adapter == PhysicalDeviceType::CPU {
        Duration::from_secs(8)
    } else {
        WAIT
    }
}

type Shared = Rc<RefCell<Option<Gpu>>>;

pub(super) fn factory() -> Result<Factory, String> {
    let shared = Rc::new(RefCell::new(Some(Gpu::open()?)));
    Ok(Box::new(move |size| {
        let [width, height] = size;
        worker::dimensions(width as i32, height as i32)?;
        let gpu = shared.clone();
        let index = access(&gpu, |g| g.create(size))?;
        let target = Target { gpu, index, size };
        let mut context = Context::new(size).map_err(|e| format!("{e:?}"))?;
        let mut scale = None;
        let render: Render = Box::new(move |drawing| {
            access(&target.gpu, |gpu| {
                gpu.draw(&target, &mut context, &mut scale, drawing)
            })
        });
        Ok(render)
    }))
}

// Translation and replay may both have advanced when a read fails. No
// recorder can use that device again, even if the caller retains a closure.
fn access<T>(
    shared: &Shared,
    action: impl FnOnce(&mut Gpu) -> Result<T, String>,
) -> Result<T, String> {
    let mut state = shared.borrow_mut();
    let result = action(state.as_mut().ok_or("Vulkan canvas session has ended")?);
    if result.is_err() {
        *state = None;
    }
    result
}

struct Target {
    gpu: Shared,
    index: u32,
    size: [u32; 2],
}

impl Drop for Target {
    fn drop(&mut self) {
        let _ = access(&self.gpu, |gpu| {
            let h = Handle::new(self.index, gpu.device.generation());
            let commands = vec![
                Command::Destroy(Kind::TextureView, h),
                Command::Destroy(Kind::Texture, h),
            ];
            gpu.execute(commands, None, Instant::now() + WAIT)?;
            gpu.pixels -= self.size[0] * self.size[1];
            Ok(())
        });
    }
}

struct Gpu {
    device: VulkanDevice,
    painter: Painter,
    first_batch: bool,
    next_texture: u32,
    sequence: u64,
    pixels: u32,
}

impl Gpu {
    fn open() -> Result<Self, String> {
        let mut device = VulkanDevice::for_readback(Capabilities::default())
            .map_err(|e| format!("Canvas 2D requires a Vulkan adapter. {e}"))?;
        device.register_manifest(SHADERS)?;
        let paint = ShaderKey(*include_bytes!(concat!(env!("OUT_DIR"), "/paint.key")));
        let dest = ShaderKey(*include_bytes!(concat!(
            env!("OUT_DIR"),
            "/destination.key"
        )));
        let painter = Painter::new(paint, 0, SubmissionId(1))
            .with_target_format(Format::Rgba8Unorm)
            .with_destination(dest);
        Ok(Self {
            device,
            painter,
            first_batch: true,
            // Reserve the low indices for the painter. Destroyed handles
            // cannot be reused in the same device generation.
            next_texture: 1 << 31,
            sequence: 0,
            pixels: 0,
        })
    }

    fn create(&mut self, [width, height]: [u32; 2]) -> Result<u32, String> {
        let total = self.pixels + width * height;
        if total > worker::PIXEL_LIMIT as u32 {
            return Err("Linux canvases exceed the 16 megapixel limit".into());
        }
        let index = self.next_texture;
        self.next_texture = index
            .checked_add(1)
            .ok_or("Canvas texture handles exhausted")?;
        let generation = self.device.generation();
        let texture = Handle::new(index, generation);
        let desc = TextureDesc {
            size: Size { width, height },
            layers: 0,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
            samples: SampleCount::One,
        };
        let commands = vec![
            Command::CreateTexture(texture, desc),
            Command::CreateTextureView(Handle::new(index, generation), texture),
        ];
        self.execute(commands, None, Instant::now() + WAIT)?;
        self.pixels = total;
        Ok(index)
    }

    fn next(&mut self) -> Result<SubmissionId, String> {
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Canvas submissions exhausted")?;
        Ok(SubmissionId(self.sequence))
    }

    fn execute(
        &mut self,
        commands: Vec<Command>,
        size: Option<[u32; 2]>,
        end: Instant,
    ) -> Result<Vec<u8>, String> {
        let id = self.next()?;
        let frame = Frame {
            commands,
            bytes: Vec::new(),
        };
        let read = size.map(|[w, h]| (1, Format::Rgba8Unorm, w, h));
        let replies = submit(&mut self.device, id, &frame, read, end)?;
        Ok(replies
            .into_iter()
            .find_map(|reply| match reply.body {
                ReplyBody::Readback { bytes, .. } => Some(bytes),
                _ => None,
            })
            .unwrap_or_default())
    }

    fn draw(
        &mut self,
        target: &Target,
        context: &mut Context,
        scale: &mut Option<f64>,
        drawing: &CanvasDrawing,
    ) -> Result<api::Raster, String> {
        let end = Instant::now() + draw_limit(self.device.device_type(), self.first_batch);
        let [width, height] = target.size;
        let s = drawing.scale;
        if !s.is_finite() || s <= 0. || scale.is_some_and(|old| old != s) {
            return Err("Canvas scale changed without a reset".into());
        }
        let initial;
        let mut lists = Vec::new();
        if scale.is_none() {
            let mut matrix = Writer::new();
            matrix.op(Op::SetTransform, &[s, 0., 0., s, 0., 0.]);
            initial = matrix.finish();
            lists.push(initial.as_slice());
            *scale = Some(s);
        }
        lists.extend(drawing.list.lists.iter().map(Vec::as_slice));
        let paint = context
            .translate(&lists)
            .map_err(|e| format!("Canvas 2D drawing failed. {e:?}"))?;
        let generation = self.device.generation();
        let texture = Handle::new(target.index, generation);
        let view = Handle::new(target.index, generation);
        let mut replay = Replay::new(texture, view, width, height, &paint);
        loop {
            let mut frame = Frame {
                commands: vec![],
                bytes: vec![],
            };
            let (progress, submission) =
                self.painter
                    .encode_step(generation, &mut replay, &mut frame)?;
            if progress == Progress::Complete {
                break;
            }
            let old = submission.ok_or("Canvas painter stalled after completion")?;
            let id = self.next()?;
            self.painter
                .rebind_external_submission(old, id, &mut replay, &mut frame);
            // Each painter batch signals GPU completion with a one-texel read.
            let done = Some((id.0, Format::R8Unorm, 1, 1));
            let replies = submit(&mut self.device, id, &frame, done, end)?;
            self.first_batch = false;
            self.painter.observe_replies(replies)?;
            self.painter.take_other_replies();
        }
        let read = Command::ReadTexture { texture, into: 1 };
        let mut rgba = self.execute(vec![read], Some(target.size), end)?;
        for pixel in rgba.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            if alpha == 0 {
                pixel.fill(0);
            } else if alpha < 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        Ok(api::Raster {
            width,
            height,
            rgba,
        })
    }
}

type Read = (u64, Format, u32, u32);

fn submit(
    device: &mut VulkanDevice,
    id: SubmissionId,
    frame: &Frame,
    read: Option<Read>,
    end: Instant,
) -> Result<Vec<Reply>, String> {
    let generation = device.generation();
    if Instant::now() >= end {
        return Err("Vulkan canvas timed out before submission".into());
    }
    device.submit(id, frame);
    collect(id, generation, read, end, || device.poll())
}

fn collect(
    id: SubmissionId,
    generation: u32,
    mut read: Option<Read>,
    end: Instant,
    mut poll: impl FnMut() -> Vec<Reply>,
) -> Result<Vec<Reply>, String> {
    let mut replies = Vec::new();
    let mut committed = false;
    loop {
        if Instant::now() >= end {
            return Err("Vulkan canvas timed out waiting for the GPU".into());
        }
        for reply in poll() {
            if matches!(reply.body, ReplyBody::DeviceLost { .. }) {
                return Err("Vulkan device lost while drawing a canvas".into());
            }
            if reply.generation != generation || reply.submission != id {
                return Err("Unexpected Vulkan canvas reply".into());
            }
            match &reply.body {
                ReplyBody::Committed if !committed => committed = true,
                ReplyBody::PipelineReady(_) | ReplyBody::PassTime { .. } => continue,
                ReplyBody::Readback {
                    id,
                    format,
                    width,
                    height,
                    bytes,
                } => {
                    let channels = if *format == Format::R8Unorm { 1 } else { 4 };
                    if read.take() != Some((*id, *format, *width, *height))
                        || bytes.len() != (*width * *height * channels) as usize
                    {
                        return Err("Invalid Vulkan canvas readback".into());
                    }
                }
                ReplyBody::Fault { reason, .. } => return Err(reason.clone()),
                ReplyBody::Refused(message) => return Err(message.reason.clone()),
                _ => return Err("Unexpected Vulkan canvas completion".into()),
            }
            replies.push(reply);
        }
        if committed && read.is_none() {
            return Ok(replies);
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/vulkan.rs"]
mod tests;
