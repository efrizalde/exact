//! Windows presentation trial (LLP 1197 D1 and D4). One engine per window.
pub use display::paint::{Effect, Quad};
pub use display::{Frame, Held, Host};
use std::{collections::HashMap, time::Duration};

#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub use win32::run;
#[cfg(all(windows, feature = "quads"))]
pub use win32::run_animated;

mod offsets;
use offsets::Effects;

type Sample = dyn FnMut(&Host, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
    + Send
    + std::panic::UnwindSafe;

/// A window samples its animation on the engine thread. The next deadline
/// and displayed commands change together after successful presentation.
pub struct Animation {
    sample: Option<Box<Sample>>,
    next: Option<Duration>,
    projected: Option<u64>,
    effects: HashMap<u32, Effect>,
    pending: Vec<Quad>,
}

impl Animation {
    /// Each sample receives the live scene and elapsed window time. Use current
    /// node ids only. Return the next absolute sample time or None to sleep
    /// until the scene changes. Late samples skip directly to the current time.
    pub fn new(
        sample: impl FnMut(&Host, Duration, &mut HashMap<u32, Effect>) -> Result<Option<Duration>, String>
            + Send
            + std::panic::UnwindSafe
            + 'static,
    ) -> Self {
        Self {
            sample: Some(Box::new(sample)),
            next: Some(Duration::ZERO),
            projected: None,
            effects: HashMap::new(),
            pending: Vec::new(),
        }
    }

    /// Use the engine clock and its committed offsets for passive keyed leaves.
    pub fn from_contract(host: &mut Host) -> Option<Self> {
        host.project_positions()?;
        Some(Self {
            sample: None,
            next: Some(Duration::ZERO),
            projected: Some(0),
            effects: HashMap::new(),
            pending: Vec::new(),
        })
    }

    pub fn deadline(&self) -> Option<Duration> {
        self.next
    }

    pub fn dispatch(
        &mut self,
        host: &mut Host,
        input: Input,
        now: Duration,
        spare: &mut Vec<u32>,
        batch: &mut Vec<Quad>,
        show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
    ) -> Result<bool, String> {
        dispatch_frame::<false>(host, input, spare, Some(batch), Some((self, now)), show)
    }
}

pub enum Input {
    Size(u32, u32),
    Down(i32, i32),
    Up(i32, i32),
    Cancel,
    Wheel(i32, i32, f32),
    Stroke(&'static str, Held, bool),
    Expose,
    Tick,
    Close,
}

pub fn dispatch(
    host: &mut Host,
    input: Input,
    show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_reusing(host, input, &mut Vec::new(), show)
}

/// Reuse at most one retired allocation per engine, up to eight MiB.
pub fn dispatch_reusing(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    mut show: impl FnMut(Frame) -> Result<Frame, String>,
) -> Result<bool, String> {
    dispatch_layers(host, input, spare, None, |frame, quads| {
        show(frame).map(|frame| (frame, quads))
    })
}

/// Retain the commands belonging to the displayed frame across expose events.
pub fn dispatch_layers(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    batch: Option<&mut Vec<Quad>>,
    show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<false>(host, input, spare, batch, None, show)
}

/// A hardware presenter clears its target before drawing a nonempty batch.
/// Only frames with no commands carry a pixel buffer.
pub fn dispatch_composed(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    batch: &mut Vec<Quad>,
    animation: Option<(&mut Animation, Duration)>,
    show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    dispatch_frame::<true>(host, input, spare, Some(batch), animation, show)
}

fn dispatch_frame<const HARDWARE: bool>(
    host: &mut Host,
    input: Input,
    spare: &mut Vec<u32>,
    mut batch: Option<&mut Vec<Quad>>,
    mut animation: Option<(&mut Animation, Duration)>,
    mut show: impl FnMut(Frame, Vec<Quad>) -> Result<(Frame, Vec<Quad>), String>,
) -> Result<bool, String> {
    let revision = animation
        .as_ref()
        .and_then(|(a, _)| a.projected)
        .and_then(|_| host.presentation_offsets().map(|p| p.0));
    if let Some((a, _)) = animation.as_mut() {
        if a.projected != revision {
            a.next = Some(Duration::ZERO);
        }
    }
    let expose = matches!(input, Input::Expose);
    match input {
        Input::Size(w, h) => {
            if w != 0 && h != 0 && (w, h) != host.size() {
                host.resize((w, h))?;
            }
        }
        Input::Down(x, y) => host.pointer_down(x as f32, y as f32)?,
        Input::Up(x, y) => host.pointer_up(x as f32, y as f32)?,
        Input::Cancel => host.pointer_leave(),
        Input::Wheel(x, y, dy) => host.wheel(x as f32, y as f32, dy)?,
        Input::Stroke(key, held, repeat) => {
            if host.stroke(key, held, repeat)? != display::After::Stay {
                return Ok(false);
            }
        }
        Input::Close => return Ok(false),
        Input::Expose | Input::Tick => (),
    }
    let mut due = animation
        .as_ref()
        .is_some_and(|(a, now)| a.next.is_some_and(|t| t <= *now));
    if expose && !host.stale() && !due {
        if let Some(previous) = host.presented() {
            show(
                previous.frame.clone(),
                batch.as_deref().cloned().unwrap_or_default(),
            )?;
        }
    }
    // Acknowledging a frame can release a queued revision. Show that one
    // before sleeping for the next input, too.
    while host.stale() || due {
        due = false;
        const LIMIT: usize = 2 * 1024 * 1024;
        let (width, height) = host.size();
        let count = width as usize * height as usize;
        let limit = LIMIT.min(count.saturating_mul(2));
        let mut pixels = std::mem::take(spare);
        if pixels.capacity() > limit {
            pixels = Vec::new();
        } else if pixels.capacity() != 0 && pixels.capacity() < count && count <= LIMIT {
            pixels = Vec::with_capacity(count.next_power_of_two());
        }
        let mut next = None;
        let mut painted = if let Some((a, now)) = animation.as_mut() {
            a.effects.clear();
            let effects = if let Some(sample) = &mut a.sample {
                next = sample(host, *now, &mut a.effects)?;
                if next.is_some_and(|t| t <= *now) {
                    return Err("request an animation deadline after the sample time".into());
                }
                Effects::Indexed(&a.effects)
            } else {
                let rows = host
                    .presentation_offsets()
                    .map(|(_, rows)| rows)
                    .unwrap_or_default();
                Effects::rows(rows, &mut a.effects)
            };
            host.stage_layers::<HARDWARE>(pixels, &mut a.pending, |id| effects.get(id))
        } else if let Some(quads) = batch.as_deref_mut() {
            host.stage_static_layers::<HARDWARE>(pixels, quads)
        } else {
            host.stage_in(pixels, |_, _, _| false)
        };
        if !painted.has_only_readonly_rows()
            && painted.controls.iter().any(|control| {
                host.snapshot()
                    .item(control.node)
                    .is_some_and(|item| item.node.flags & exact_scene::flag::EDITABLE != 0)
            })
        {
            return Err(
                "this Windows trial has no text services yet; use a page without fields".into(),
            );
        }
        let quads = match animation.as_mut() {
            Some((a, _)) => std::mem::take(&mut a.pending),
            None => batch.as_deref_mut().map(std::mem::take).unwrap_or_default(),
        };
        let (frame, quads) = show(painted.frame, quads)?;
        if let Some(current) = batch.as_deref_mut() {
            let previous = std::mem::replace(current, quads);
            if let Some((a, _)) = animation.as_mut() {
                a.pending = previous;
                a.next = next;
            }
        }
        painted.frame = frame;
        let retired = host.present_recycling(painted)?;
        if retired.capacity() <= limit {
            *spare = retired;
        }
    }
    if let Some((a, _)) = animation {
        a.projected = revision;
    }
    Ok(true)
}
