//! A silent world on the frame thread (LLP 1187.000). Main posts inputs and takes
//! the newest whole record. The executor owns pacing and presentation.
#![forbid(unsafe_code)]

mod anchors;
mod audio;
mod output;
pub use output::{MobileAudioController, INITIAL_AUDIO_BACKOFF, MAX_AUDIO_BACKOFF};
mod placement;
mod queue;
mod record;
mod scale;
mod text;
mod view;
const ROUNDING_BIAS: f32 = 0.5;
pub use anchors::{project_world_anchor, AnchorTable, WorldAnchor};
pub use audio::{
    AudioPull, MobileAudioStream, MAX_AUDIO_SAMPLE_RATE, MIN_AUDIO_SAMPLE_RATE, PAUSE_HIDDEN,
    PAUSE_INTERRUPTED, PAUSE_OS_AUDIO, PAUSE_WORLD,
};
pub use exact_gpu_device::{Event, Format, Frame, Handle, Reply, Texture};
pub use placement::place;
pub use queue::*;
pub use record::{BoundedText, Record};
pub use scale::{
    negotiate_capabilities, pressure_max_hz, RenderScale, WorldHaptic, HAPTIC_IMPACT_HEAVY,
    HAPTIC_IMPACT_LIGHT, HAPTIC_IMPACT_MEDIUM, HAPTIC_NOTIFY_ERROR, HAPTIC_NOTIFY_SUCCESS,
    HAPTIC_NOTIFY_WARNING, HAPTIC_SELECTION, MAX_PENDING_HAPTICS,
};
pub use text::OsTextBridge;
pub use view::ViewFacts;

/// Monotonic nanoseconds for inputs and frames. Absence uses the host's wall clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostTime(pub u64);

/// Unix nanoseconds at launch plus elapsed monotonic time including sleep. Across
/// processes, a negative wall-time difference contributes zero absence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTime(pub u64);

/// A terminal frame refusal. Only inputs of earlier, completed ticks committed.
/// Their stamp order can differ from FIFO order. Retire the mount and its stamp queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub inputs: Counts,
    pub why: Refusal,
}
impl From<Refusal> for Failed {
    fn from(why: Refusal) -> Self {
        Self {
            inputs: Counts::default(),
            why,
        }
    }
}

/// A whole accepted snapshot can accompany named field refusals in the same poll.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RecordAnswer {
    pub sequence: Option<u64>,
    pub refused: Vec<Refusal>,
}

/// Advance at the display target. Place inputs relative to began at the simulation rate.
/// The observed display period is in nanoseconds. Zero means it is still unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameClock {
    pub began: HostTime,
    pub target: HostTime,
    pub period: u64,
}

/// When the host should ask again. Sleep is an absolute deadline (target plus
/// the wait). Rest wakes on external work such as input or a skipped present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Frame,
    Sleep(HostTime),
    Rest,
}

/// Pair the oldest `inputs.admitted` live stamps once with this picture's shown time.
/// Carry them across command-only frames, skips and loss to the next shown submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameAnswer {
    pub next: Next,
    pub inputs: Counts,
    /// The whole queue after this frame, restored input included. A host sets its reservation from this and adds each
    /// input it admits until the next frame; `inputs.admitted` counts live stamps only, so subtracting it is wrong after a restore.
    pub occupancy: Occupancy,
    pub picture: Option<Handle<Texture>>,
    /// Upper display rate requested by the governor, in frames per second.
    pub max_hz: std::num::NonZeroU32,
}

/// Host pressure on one of memory and temperature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Nominal,
    Fair,
    Serious,
    Critical,
}

/// An actionable reason to deliver once to the mount's capability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

/// Maximum UTF-8 bytes in the whole JSON object of LLP 1183.011 §2.
pub const MAX_RECORD_BYTES: usize = 65_536;

/// A bundle callback on the frame thread. Its error describes a device refusal.
pub type RegisterBundle<'a> = dyn FnMut(&[u8]) -> Result<(), String> + 'a;

/// The frame thread creates a device on first mount and drops it on last unmount.
/// One world owns its entire resource-index namespace. A later mount gets a new device.
/// Construct and drop the world on this thread. Retire cancelled mounts silently.
pub trait World<E> {
    /// Register bundles and install their keys at mount and recovery, at the device generation.
    /// Keep the initial Rgba8Unorm or Bgra8Unorm format. Expose readbacks as RGBA.
    fn shaders(
        &mut self,
        format: Format,
        generation: u32,
        register: &mut RegisterBundle<'_>,
    ) -> Result<(), Refusal>;
    /// Attach on first use, then resize. Answer the dimensions for the layer.
    fn view(&mut self, facts: ViewFacts) -> Result<[u32; 2], Refusal>;
    /// Take one input atomically or refuse it. The host retains a stamp only on success.
    fn admit(&mut self, input: Input<'_, E>) -> Result<(), Refusal>;
    /// Read background state and apply pending size before asking for a frame. Submit
    /// every nonempty success, appending a present for a picture. A notice arriving
    /// after take waits for the next update. On failure discard output and retire.
    fn frame(&mut self, clock: FrameClock, out: &mut Frame) -> Result<FrameAnswer, Failed>;
    /// Poll once per frame. Replace the HUD slot with whole UTF-8 JSON on change, attach,
    /// restore or load, even for "{}". No sequence leaves out intact. Omit absent fields,
    /// emit null for a published None, and use finite numbers and integers within ±(2^53−1).
    /// Name each oversized field and retain its last value (LLP 1183.011 §2, B8).
    fn record(&mut self, out: &mut String) -> Result<RecordAnswer, Refusal>;
    /// Use the notification's own time, sampled at delivery. Hide and Interrupt stop time
    /// and release holds independently. Record their shared absence once on resume.
    /// View owns attach/resize. Detach ends a mount in any attached state.
    fn state(&mut self, event: Event, at: WallTime) -> Result<(), Refusal>;
    /// Supply both current pressure levels. The next answer carries the rate cap.
    fn pressure(&mut self, memory: Level, thermal: Level);
    /// Feed replies for this live mount and generation back. The host reports executor
    /// failures. PresentSkipped means the commands ran and the picture is owed.
    /// If the buffer was refused whole, Lose, Recover and shaders rebuild all resources.
    fn replies(&mut self, replies: &[Reply]);
    /// Version the envelope. Preserve accepted inputs awaiting a tick in delivery order,
    /// the state for the first whole record, and the wall mark for any open absence.
    /// Release physical holds. The host supplies fresh physical state after remount.
    fn save(&mut self, at: WallTime) -> Result<Vec<u8>, Refusal>;
}

/// A refused envelope still belongs to the host. Set its original bytes aside
/// before installing or saving the fresh world. Constructor failure returns Err.
pub enum Made<E> {
    Ready {
        world: Box<dyn World<E>>,
        occupancy: Occupancy,
    },
    SetAside {
        fresh: Box<dyn World<E>>,
        occupancy: Occupancy,
        why: Refusal,
    },
}

/// Construct from the mount's JSON argument object and the stored envelope verbatim.
pub type Make<E> = fn(&str, Option<&[u8]>, WallTime) -> Result<Made<E>, Refusal>;

/// One surface in the app's generated registry. The host calls make once per mount.
pub struct Registered<E> {
    pub surface: &'static str,
    pub make: Make<E>,
}

/// A post's cause, least privileged first, using the runner's world message protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    Device,
    Wake,
    Tool,
    #[default]
    App,
}

impl Origin {
    /// Read the mark before parsing words. Unknown marks have device privilege;
    /// a malformed prefix remains ordinary text. Use the minimum over a world's run.
    pub fn read(text: &str) -> (Self, &str) {
        let marked = text.strip_prefix("\u{1}origin:");
        let Some((word, body)) = marked.and_then(|s| s.split_once('\u{1}')) else {
            return (Self::App, text);
        };
        let origin = match word {
            "tool" => Self::Tool,
            "wake" => Self::Wake,
            _ => Self::Device,
        };
        (origin, body)
    }
}

/// Normalize RGBA8 or BGRA8 in place. Refuse other formats and partial pixels atomically.
pub fn rgba_readback(format: Format, bytes: &mut [u8]) -> Result<(), Refusal> {
    if !matches!(format, Format::Rgba8Unorm | Format::Bgra8Unorm) || !bytes.len().is_multiple_of(4)
    {
        return Err(Refusal("supply whole RGBA8 or BGRA8 unorm pixels".into()));
    }
    if format == Format::Bgra8Unorm {
        for p in bytes.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
    }
    Ok(())
}

fn elapsed_periods(age: u64, hz: std::num::NonZeroU32) -> u128 {
    u128::from(age) * u128::from(hz.get()) / 1_000_000_000
}

#[cfg(all(test, debug_assertions))]
#[path = "../tests/mutations/mod.rs"]
mod mutations;
