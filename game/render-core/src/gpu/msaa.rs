//! Multisampled attachments, kept for the views that drew through them.
//!
//! An attachment of a size and format counts the views that acquired it, and
//! each view lists what it acquired, depth included. A view's final retirement
//! releases all it acquired, and the retirement of a target it replaced what it
//! acquired at that target's size; an attachment no view holds is destroyed,
//! whatever other targets of its size and format remain. When a view acquires
//! an attachment, and when one of its named targets retires, it releases the
//! colour it acquired at a size and format it keeps no named target of, and no
//! presentation target has: a replaced named target's colour goes with it,
//! whatever the view still holds at the replacement's size. An attachment also
//! goes when no target of its size is left; a view's record of it then names a
//! texture no attachment holds, and matches nothing.

use super::*;
use crate::{frame::Plan, PassTarget, Renderer, ScheduledPass};

/// A multisampled attachment, and the views that acquired it.
struct Sampled {
    format: Format,
    attachment: Attachment,
    views: u32,
}

/// What a view acquired: an attachment's size and format, and its texture.
type Acquired = ([u32; 2], Format, Handle<Texture>);

/// Releases what a view acquired, or what it acquired at one size; the seeded
/// faults keep every attachment, or depth.
type Release = fn(&mut Msaa, &mut Writer, u32, Option<[u32; 2]>, [bool; 2]);

/// What multisampling does, installed with it alone, so a renderer without it
/// links none.
pub(crate) struct Ops {
    attach: fn(&mut Gpu, &mut Writer, u32, [u32; 2], Format) -> Handle<TextureView>,
    release: Release,
    /// Follows a target of a size retiring, a named target of a view when one
    /// is given: see [`retired`].
    pub(super) retired: fn(&mut Gpu, &mut Writer, [u32; 2], Option<u32>),
    /// Even an unused pointer to the lit depth resolver links the WGSL lexer.
    /// A web delivery with no post list keeps the pass's declared depth.
    post_depth: PostDepth,
    /// This multisampling made empty for the next generation.
    renew: fn(&Msaa) -> Box<Msaa>,
}

type PostDepth =
    fn(&mut Renderer, &[ScheduledPass], &[Vec<Plan>]) -> Option<(usize, Option<PassTarget>)>;

static OPS: Ops = Ops {
    attach,
    release,
    retired,
    post_depth: match Gpu::NO_POST {
        true => |_, _, _| None,
        false => crate::phases::resolved_post_depth,
    },
    renew: |msaa| Msaa::new(msaa.samples, msaa.ops),
};

pub(crate) struct Msaa {
    samples: SampleCount,
    /// Bounded by the sizes and formats views drew multisampled.
    targets: KeyMap<[u32; 2], Vec<Sampled>>,
    kept: crate::phases::DepthKept,
    /// Bounded by the attachments each attached view drew through.
    acquired: KeyMap<u32, Vec<Acquired>>,
    pub(super) ops: &'static Ops,
    /// Attachments and acquisitions examined, in development builds.
    #[cfg(debug_assertions)]
    visits: u64,
}

impl Msaa {
    fn new(samples: SampleCount, ops: &'static Ops) -> Box<Msaa> {
        Box::new(Msaa {
            samples,
            targets: KeyMap::new(),
            kept: Default::default(),
            acquired: KeyMap::new(),
            ops,
            #[cfg(debug_assertions)]
            visits: 0,
        })
    }

    fn holds(&self, (size, _, texture): &Acquired) -> bool {
        let row = self.targets.get(*size);
        row.is_some_and(|row| row.iter().any(|kept| kept.attachment.0 == *texture))
    }
}

fn attach(
    gpu: &mut Gpu,
    w: &mut Writer,
    view: u32,
    size: [u32; 2],
    format: Format,
) -> Handle<TextureView> {
    let scan = gpu.fault(RenderFault::MsaaScansViews);
    let msaa = gpu.msaa.as_deref_mut().expect("MSAA is enabled");
    let row = msaa.targets.get(size).map_or(&[][..], Vec::as_slice);
    let at = row.iter().position(|kept| kept.format == format);
    #[cfg(debug_assertions)]
    {
        msaa.visits += at.map_or(row.len(), |at| at + 1) as u64;
    }
    let kept = at.map(|at| &row[at]);
    let (texture, made) = match kept {
        Some(kept) => kept.attachment,
        None => {
            let samples = msaa.samples;
            let usage = if gpu.transient {
                TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT
            } else {
                TextureUsage::RENDER_ATTACHMENT
            };
            let attachment = gpu.make_texture_sampled::<false>(w, size, format, usage, samples, 1);
            let targets = &mut gpu.msaa.as_deref_mut().expect("MSAA is enabled").targets;
            let sampled = Sampled {
                format,
                attachment,
                views: 0,
            };
            match targets.get_mut(size) {
                Some(row) => row.push(sampled),
                None => targets.set(size, vec![sampled]),
            }
            attachment
        }
    };
    let msaa = gpu.msaa.as_deref_mut().expect("MSAA is enabled");
    let mut examined = 0;
    let held = if scan {
        // The seed: every view's acquisitions are searched for this one's.
        let all = msaa
            .acquired
            .iter()
            .flat_map(|(at, held)| held.iter().map(move |a| (at, a)));
        all.inspect(|_| examined += 1)
            .any(|(at, acquired)| at == view && acquired.2 == texture)
    } else {
        let held = msaa.acquired.get(view).map_or(&[][..], Vec::as_slice);
        held.iter()
            .inspect(|_| examined += 1)
            .any(|acquired| acquired.2 == texture)
    };
    #[cfg(debug_assertions)]
    {
        msaa.visits += examined;
    }
    let _ = examined;
    if held {
        return made;
    }
    let_go_untargeted(gpu, w, view, Some((size, format)));
    let msaa = gpu.msaa.as_deref_mut().expect("MSAA is enabled");
    let mut held = msaa.acquired.remove(view).unwrap_or_default();
    held.push((size, format, texture));
    msaa.acquired.set(view, held);
    let row = msaa
        .targets
        .get_mut(size)
        .expect("an attachment of this size");
    let at = row.iter().position(|kept| kept.attachment.0 == texture);
    row[at.expect("the attachment found or made")].views += 1;
    made
}

fn release(
    msaa: &mut Msaa,
    w: &mut Writer,
    view: u32,
    at: Option<[u32; 2]>,
    [all, depth]: [bool; 2],
) {
    if all {
        return;
    }
    let held = msaa.acquired.remove(view).unwrap_or_default();
    let (gone, kept) = held
        .into_iter()
        .partition::<Vec<_>, _>(|(size, ..)| at.is_none_or(|at| at == *size));
    if !kept.is_empty() {
        msaa.acquired.set(view, kept);
    }
    for (size, format, texture) in gone {
        if depth && format == Format::Depth32Float {
            continue;
        }
        let_go(msaa, w, size, texture);
    }
}

/// Lets go of the colour `view` acquired, other than at `drawing`, at a size
/// and format it keeps no named target of and no presentation target has, and
/// forgets what no attachment holds any more.
fn let_go_untargeted(
    gpu: &mut Gpu,
    w: &mut Writer,
    view: u32,
    drawing: Option<([u32; 2], Format)>,
) {
    let untargeted = if gpu.fault(RenderFault::MsaaKeptBySize) {
        Vec::new()
    } else {
        untargeted(gpu, view, drawing)
    };
    let msaa = gpu.msaa.as_deref_mut().expect("MSAA is enabled");
    let Some(mut held) = msaa.acquired.remove(view) else {
        return;
    };
    held.retain(|acquired| msaa.holds(acquired) && !untargeted.contains(acquired));
    for (size, _, texture) in untargeted {
        let_go(msaa, w, size, texture);
    }
    if !held.is_empty() {
        msaa.acquired.set(view, held);
    }
}

/// When a named target of `view` retires, lets go of the colour the view
/// keeps no target of; and destroys every attachment of `size` once no target
/// of it is left. The presentation's and the named targets' size releases share
/// this one call, so a renderer without multisampling has no other.
fn retired(gpu: &mut Gpu, w: &mut Writer, size: [u32; 2], view: Option<u32>) {
    if let Some(view) = view {
        let_go_untargeted(gpu, w, view, None);
    }
    if gpu.attachments.get(size).is_none() {
        unsize(gpu.msaa.as_deref_mut().expect("MSAA is enabled"), w, size);
    }
}

/// The colour `view` acquired, other than at `drawing`, at a size and format
/// it keeps no named target of and no presentation target has.
fn untargeted(gpu: &Gpu, view: u32, drawing: Option<([u32; 2], Format)>) -> Vec<Acquired> {
    let msaa = gpu.msaa.as_deref().expect("MSAA is enabled");
    let held = msaa.acquired.get(view).map_or(&[][..], Vec::as_slice);
    let named = gpu.named.as_deref().and_then(|named| named.views.get(view));
    let presented = |size| {
        let row = gpu.attachments.get(size);
        row.is_some_and(|row| row.users[0] > 0)
    };
    let targeted = |&(size, format, _): &Acquired| {
        Some((size, format)) == drawing
            || format == Format::Depth32Float
            || (format == gpu.target_format && presented(size))
            || named.is_some_and(|targets| {
                targets
                    .values()
                    .any(|target| target.size == size && target.format == format)
            })
    };
    held.iter()
        .filter(|held| !targeted(held))
        .copied()
        .collect()
}

/// One view's release of an attachment, destroyed when no view holds it.
fn let_go(msaa: &mut Msaa, w: &mut Writer, size: [u32; 2], texture: Handle<Texture>) {
    let Some(row) = msaa.targets.get_mut(size) else {
        return;
    };
    let Some(at) = row.iter().position(|kept| kept.attachment.0 == texture) else {
        return;
    };
    row[at].views -= 1;
    if row[at].views > 0 {
        return;
    }
    let (texture, made) = row.swap_remove(at).attachment;
    w.destroy(Kind::TextureView, made);
    w.destroy(Kind::Texture, texture);
    if row.is_empty() {
        msaa.targets.erase(size);
    }
}

fn unsize(msaa: &mut Msaa, w: &mut Writer, size: [u32; 2]) {
    for kept in msaa.targets.remove(size).unwrap_or_default() {
        w.destroy(Kind::TextureView, kept.attachment.1);
        w.destroy(Kind::Texture, kept.attachment.0);
    }
}

impl Gpu {
    /// The multisample attachment of a size and format, made when absent, which
    /// `view` acquires.
    #[inline(never)]
    pub fn msaa_attachment(
        &mut self,
        w: &mut Writer,
        view: u32,
        size: [u32; 2],
        format: Format,
    ) -> Handle<TextureView> {
        let ops = self.msaa.as_deref().expect("MSAA is enabled").ops;
        (ops.attach)(self, w, view, size, format)
    }

    /// Releases what `view` acquired: at its final retirement all of it, and
    /// when a target it replaced retires, what it acquired at that target's
    /// size. An attachment no view holds is destroyed.
    pub fn release_msaa(&mut self, w: &mut Writer, view: u32, size: Option<[u32; 2]>) {
        let faults = [
            self.fault(RenderFault::MsaaKeptBySize),
            self.fault(RenderFault::MsaaDepthKept),
        ];
        if let Some(msaa) = self.msaa.as_deref_mut() {
            (msaa.ops.release)(msaa, w, view, size, faults);
        }
    }

    pub fn set_samples(&mut self, samples: SampleCount) {
        self.msaa = (samples != SampleCount::One).then(|| Msaa::new(samples, &OPS));
    }

    /// This generation's multisampling, made empty for the next.
    pub fn next_samples(&self) -> Option<Box<Msaa>> {
        let msaa = self.msaa.as_deref();
        msaa.map(|msaa| (msaa.ops.renew)(msaa))
    }

    /// Takes the multisampling [`Gpu::next_samples`] made.
    pub fn keep_samples(&mut self, msaa: Option<Box<Msaa>>) {
        self.msaa = msaa;
    }

    pub(crate) fn kept(&mut self) -> &mut crate::phases::DepthKept {
        &mut self.msaa.as_mut().expect("enabled multisampling").kept
    }

    /// How the encoded pass after a lit post finds its depth, with
    /// multisampling installed.
    pub(crate) fn post_depth(&self) -> Option<PostDepth> {
        self.msaa.as_deref().map(|msaa| msaa.ops.post_depth)
    }

    pub fn samples(&self) -> SampleCount {
        self.msaa.as_ref().map_or(SampleCount::One, |m| m.samples)
    }

    /// Only a web delivery has a schema that can rule out post at compile time.
    pub(super) const NO_POST: bool = cfg!(target_arch = "wasm32")
        && matches!(option_env!("EXACT_GAME_WEB_POST"), Some(v) if matches!(v.as_bytes(), b"0"));
}

#[cfg(debug_assertions)]
impl crate::Renderer {
    /// Multisampled attachments and acquisitions examined while drawing through
    /// them, in development builds.
    #[doc(hidden)]
    pub fn msaa_visits(&self) -> u64 {
        self.gpu.msaa.as_ref().map_or(0, |msaa| msaa.visits)
    }

    /// Pipelines asked whether they can draw in the encoded pass after a lit
    /// post, in development builds.
    #[doc(hidden)]
    pub fn msaa_encoded_probes(&self) -> u64 {
        self.gpu.msaa.as_ref().map_or(0, |msaa| msaa.kept.probes)
    }
}
