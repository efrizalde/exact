//! A game session on a host-owned frame thread (LLP 1187.000 E2). A native
//! host's adapter: a page runs its session through the web host instead.
#![cfg(not(target_arch = "wasm32"))]
#![forbid(unsafe_code)]

mod envelope;
#[cfg(feature = "dev-observer")]
mod observer;
mod publications;

pub use exact_game_host;
pub use exact_game_session::DeviceEvent;
#[cfg(all(debug_assertions, feature = "dev-observer"))]
pub use observer::WorkCounters;
#[cfg(feature = "dev-observer")]
pub use observer::{FrameTimingLog, FrameTimingSample, TickSample, MAX_TIMING_SAMPLES};
pub use publications::Field;

use exact_game_host::{
    AudioPull, Event, Failed, Format, Frame, FrameAnswer, FrameClock, HostTime, Input, InputQueue,
    Level, Made, Message, Next, Origin, RecordAnswer, Refusal, RegisterBundle, RenderScale, Reply,
    ViewFacts, WallTime, World, WorldHaptic, MAX_PENDING_HAPTICS, PAUSE_HIDDEN, PAUSE_INTERRUPTED,
};
use exact_game_render_core::{ShaderKeys, TARGET_FORMAT};
use exact_game_session::{
    core::{data, Inbound, InputEvent, InputKind, Insets, Player, Sim, Tick, ViewId},
    Clock, Pad, Session, CAP,
};
use exact_gpu_device::{
    Command, Handle, Lifecycle, PresentTarget, Presentation, ReplyBody, Scalar, Size, Texture,
};
use std::{cell::Cell, collections::VecDeque, num::NonZeroU32};

/// The one view a mount serves.
pub const VIEW: ViewId = ViewId(0);

/// Canonical topic used when delivering accrued wall-clock absence nanoseconds
/// to a game that did not install a custom absence translator.
pub const ABSENCE_TOPIC: &str = "exact.absence";

/// Topic of a post recorded as posted, its origin mark included, at the tick
/// that admits it and ahead of the game's message (LLP 1187.000 A6).
pub const POST_TOPIC: &str = "exact.post";

/// The largest device travel a sample may carry: integers stay exact to here.
const MAX_TRAVEL: f64 = (1u64 << 53) as f64;

/// Validate an authored command and translate it to the game's canonical message.
pub type Post = fn(Origin, &str) -> Result<Inbound, Refusal>;

/// Translate accrued wall-clock absence nanoseconds into a game message
/// delivered on the first resumed tick.
pub type Absence = fn(u64) -> Inbound;

/// Optional host-supplied surface record producer reading the simulation or session.
type RecordFn = Box<dyn FnMut(&mut Session) -> Result<Option<String>, exact_game_session::Refusal>>;

/// Opt-in game-registered pressure observer receiving `(memory, thermal, render_scale)`
/// without linking `exact-game-post` or `exact-game-3d` into `exact-game-hosted` (`P9`).
type PressureHook = Box<dyn FnMut(Level, Level, RenderScale)>;

const HOSTED_RATE_CEILING_HZ: u32 = 120;

/// Opt-in game-registered haptic cue producer drained after ticks advance (`LLP 1226.002 D3`).
type HapticsFn = Box<dyn FnMut(&mut Session) -> Vec<WorldHaptic>>;
/// Opt-in host-installed sink receiving drained haptic cues (`LLP 1226.002 D3`, 0 B when unused).
type HapticSink = Box<dyn FnMut(&[WorldHaptic])>;
/// Opt-in frame-thread sound batch sink (`LLP 1226.002 D4`, `LLP 1183 D10`): encodes
/// `exact_game_audio::Batch` packets for `Player` without mixing PCM on the frame thread.
type SoundSink = Box<dyn FnMut(&mut Session)>;

/// Opt-in frame-thread GPU overlay hook invoked after the session renders into
/// the mounted picture texture and before `Mount` appends `Command::Present`
/// (`LLP 1239`, `P9`: zero cost when unconfigured).
pub trait FrameOverlay {
    /// Called once when `World::shaders` binds a device generation and target format.
    /// `keys` holds the decoded `EXGSKEY1` selection table when a baked bundle was provided.
    fn on_shaders(
        &mut self,
        _format: Format,
        _generation: u32,
        _keys: Option<&ShaderKeys>,
    ) -> Result<(), Refusal> {
        Ok(())
    }

    /// Called after the session encodes its view into `picture` (extent `pixels`) and
    /// before presentation. Implementations may append compute passes, indirect draws,
    /// and 2D GPU painter passes targeting `picture`.
    fn on_frame(
        &mut self,
        sim: &Sim,
        picture: Handle<Texture>,
        pixels: [u32; 2],
        generation: u32,
        format: Format,
        frame: &mut Frame,
    ) -> Result<(), Refusal>;

    /// After completion, append another submission for the same picture, if needed.
    fn continue_frame(&mut self, _generation: u32, _out: &mut Frame) -> Result<bool, Refusal> {
        Ok(false)
    }

    /// Forward host replies for this live mount so the overlay can retire in-flight
    /// flight slots or track readbacks.
    fn on_replies(&mut self, _replies: &[Reply]) {}

    /// Return `true` when the overlay animates continuously across frames even if the
    /// underlying session's registered looks did not change (e.g. GPU-driven simulations).
    fn wants_continuous_frames(&self) -> bool {
        false
    }

    /// Installs an optional host-provided session-scoped OS text shaping and glyph
    /// rasterization bridge (e.g. Android `TextRunShaper` + `Canvas.drawGlyphs` over JNI).
    fn set_os_text_bridge(&mut self, _bridge: std::sync::Arc<dyn exact_game_host::OsTextBridge>) {}
}

/// A made session, bridged to a mount. Only the frame thread calls it.
pub struct HostedWorld {
    session: Session,
    queue: InputQueue<DeviceEvent>,
    lifecycle: Lifecycle,
    shaders: Option<u32>,
    target_format: Format,
    bundle: Option<Vec<u8>>,
    expected_bundle_sha256: Option<[u8; 32]>,
    facts: Option<ViewFacts>,
    render_scale: RenderScale,
    applied_render_scale: RenderScale,
    internal_pixels: Option<[u32; 2]>,
    clock: Clock,
    hz: NonZeroU32,
    max_hz: NonZeroU32,
    owed: bool,
    detached: bool,
    focused: bool,
    away: Option<WallTime>,
    returning: Option<u64>,
    last_absence: Option<u64>,
    last_save: Option<WallTime>,
    post: Option<Post>,
    absence: Option<Absence>,
    record_fn: Option<RecordFn>,
    pressure_hook: Option<PressureHook>,
    haptics_fn: Option<HapticsFn>,
    haptic_sink: Option<HapticSink>,
    sound_sink: Option<SoundSink>,
    frame_overlay: Option<Box<dyn FrameOverlay>>,
    os_text_bridge: Option<std::sync::Arc<dyn exact_game_host::OsTextBridge>>,
    audio_output: Option<std::sync::Arc<dyn AudioPull>>,
    pending_haptics: VecDeque<WorldHaptic>,
    record_seq: u64,
    least_origin: Origin,
    publications: publications::Publications,
    #[cfg(feature = "dev-observer")]
    dev: observer::Dev,
}

impl HostedWorld {
    /// Adopt a fresh, made session at generation zero, with its producers, bindings,
    /// and optional asset catalogue installed. A bundle needs shader selections
    /// recorded on the session before make.
    pub fn new(mut session: Session, bundle: Option<Vec<u8>>) -> Result<Self, Refusal> {
        let hz = session
            .sim()
            .and_then(|sim| NonZeroU32::new(sim.world().hz()))
            .ok_or_else(|| refusal("make a healthy session before hosting it"))?;
        if session.device_bindings().is_none() {
            session
                .devices(Default::default())
                .map_err(session_refusal)?;
        }
        Ok(Self {
            session,
            queue: InputQueue::default(),
            lifecycle: Lifecycle::new(0),
            shaders: None,
            target_format: TARGET_FORMAT,
            bundle,
            expected_bundle_sha256: None,
            facts: None,
            render_scale: RenderScale::Full,
            applied_render_scale: RenderScale::Full,
            internal_pixels: None,
            clock: Clock::live(hz.get(), CAP),
            hz,
            max_hz: NonZeroU32::new(HOSTED_RATE_CEILING_HZ).unwrap(),
            owed: true,
            detached: false,
            focused: true,
            away: None,
            returning: None,
            last_absence: None,
            last_save: None,
            post: None,
            absence: None,
            record_fn: None,
            pressure_hook: None,
            haptics_fn: None,
            haptic_sink: None,
            sound_sink: None,
            frame_overlay: None,
            os_text_bridge: None,
            audio_output: None,
            pending_haptics: VecDeque::new(),
            record_seq: 0,
            least_origin: Origin::App,
            publications: publications::Publications::default(),
            #[cfg(feature = "dev-observer")]
            dev: Default::default(),
        })
    }

    /// Require the complete shader bundle (`EXGSKEY1` table + manifest) to match
    /// `expected` before decoding `EXGSKEY1` or registering its manifest (LLP 1225.000 D3).
    pub fn with_bundle_sha256(mut self, expected: [u8; 32]) -> Self {
        self.expected_bundle_sha256 = Some(expected);
        self
    }

    /// Require the complete shader bundle to match a 64-character hex SHA-256
    /// digest before decoding `EXGSKEY1` or registering its manifest (LLP 1225.000 D3).
    pub fn with_bundle_sha256_hex(self, hex: &str) -> Result<Self, Refusal> {
        Ok(self.with_bundle_sha256(decode_sha256_hex(hex)?))
    }

    /// Commands are enabled by the game's registration. Silent mounts leave this unset.
    pub fn with_posts(mut self, post: Post) -> Self {
        self.post = Some(post);
        self
    }

    /// Translate accrued wall-clock absence nanoseconds into a custom game
    /// message delivered before the first resumed tick.
    pub fn with_absence(mut self, absence: Absence) -> Self {
        self.absence = Some(absence);
        self
    }

    /// Supply a custom bounded JSON surface record producer (e.g. a Contract HUD
    /// snapshot read directly from the simulation, LLP 1221.000 D4.3).
    pub fn with_record(mut self, mut record: impl FnMut(&Sim) -> Option<String> + 'static) -> Self {
        self.record_fn = Some(Box::new(move |session: &mut Session| {
            session.read(|sim| record(sim))
        }));
        self
    }

    /// Supply a session-aware surface record producer that can drain unread
    /// outbound cues (e.g. derived toast/refusal notes) beside reading `&Sim`
    /// without mutating saved simulation state (LLP 1225.003 D1).
    pub fn with_session_record(
        mut self,
        record: impl FnMut(&mut Session) -> Result<Option<String>, exact_game_session::Refusal>
            + 'static,
    ) -> Self {
        self.record_fn = Some(Box::new(record));
        self
    }

    /// The game's declarations give the shape of the fields that leave this world.
    pub fn with_fields(mut self, fields: impl IntoIterator<Item = Field>) -> Self {
        self.publications = publications::Publications::new(fields);
        self
    }

    /// Read-only access to the hosted session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The least privileged origin of a command admitted at a completed tick.
    pub fn post_origin(&self) -> Origin {
        self.least_origin
    }

    /// The last accepted host facts, in upright coordinates.
    pub fn view_facts(&self) -> Option<ViewFacts> {
        self.facts
    }

    /// Current quantized internal render scale (LLP 1226.000 D1).
    pub fn render_scale(&self) -> RenderScale {
        self.render_scale
    }

    /// Sets the quantized internal session render scale without altering the
    /// physical surface extent returned by [`World::view`]. No-op when unchanged (P1).
    pub fn set_render_scale(&mut self, scale: RenderScale) {
        if self.render_scale != scale {
            self.render_scale = scale;
            self.owed = true;
        }
    }

    /// Installs an opt-in pressure observer called on [`World::pressure`] after
    /// updating `max_hz` and internal [`RenderScale`] (`LLP 1226.002 D2`, `P9`).
    pub fn with_pressure_hook(
        mut self,
        hook: impl FnMut(Level, Level, RenderScale) + 'static,
    ) -> Self {
        self.pressure_hook = Some(Box::new(hook));
        self
    }

    /// Installs an opt-in haptic cue producer polled after ticks advance (`LLP 1226.002 D3`).
    pub fn with_haptics(
        mut self,
        produce: impl FnMut(&mut Session) -> Vec<WorldHaptic> + 'static,
    ) -> Self {
        self.haptics_fn = Some(Box::new(produce));
        self
    }

    /// Installs an opt-in host haptic sink receiving drained cues (`LLP 1226.002 D3`).
    /// When installed, drained cues flush directly to the sink (bounded at
    /// [`MAX_PENDING_HAPTICS`]); otherwise they remain queued for [`Self::take_haptics`].
    pub fn set_haptic_sink(&mut self, sink: impl FnMut(&[WorldHaptic]) + 'static) {
        self.haptic_sink = Some(Box::new(sink));
        self.flush_haptics();
    }

    /// Installs an opt-in frame-thread sound batch sink invoked after ticks advance
    /// (`LLP 1226.002 D4`, `P9`: 0 bytes of audio crates linked when unused).
    pub fn with_sound_sink(mut self, sink: impl FnMut(&mut Session) + 'static) -> Self {
        self.sound_sink = Some(Box::new(sink));
        self
    }

    /// Replaces or installs the opt-in frame-thread sound batch sink on a live world.
    pub fn set_sound_sink(&mut self, sink: impl FnMut(&mut Session) + 'static) {
        self.sound_sink = Some(Box::new(sink));
    }

    /// A readback host finishes a split overlay before it samples the picture.
    /// Feed the previous submission's completion to `replies` first. The clock,
    /// simulation and public record advance only in `frame`.
    pub fn continue_overlay(&mut self, out: &mut Frame) -> Result<bool, Refusal> {
        self.healthy()?;
        match self.frame_overlay.as_mut() {
            Some(overlay) => overlay.continue_frame(self.lifecycle.generation(), out),
            None => Ok(false),
        }
    }

    /// Installs an opt-in frame-thread GPU overlay (`FrameOverlay`) invoked after
    /// `session.frame` renders into the mounted picture texture (`LLP 1239`, `P9`: 0 B
    /// when unused).
    pub fn with_frame_overlay(mut self, mut overlay: impl FrameOverlay + 'static) -> Self {
        if let Some(bridge) = self.os_text_bridge.as_ref() {
            overlay.set_os_text_bridge(std::sync::Arc::clone(bridge));
        }
        self.frame_overlay = Some(Box::new(overlay));
        self
    }

    /// Installs a session-scoped host OS text shaping & glyph rasterization bridge
    /// and forwards it to any configured [`FrameOverlay`].
    pub fn set_os_text_bridge(
        &mut self,
        bridge: std::sync::Arc<dyn exact_game_host::OsTextBridge>,
    ) {
        if let Some(overlay) = self.frame_overlay.as_mut() {
            overlay.set_os_text_bridge(std::sync::Arc::clone(&bridge));
        }
        self.os_text_bridge = Some(bridge);
    }

    /// Attaches an opt-in OS audio output pull handle (`LLP 1227 D1`, `P9`: zero
    /// audio crate dependencies linked by `exact-game-hosted`).
    pub fn with_audio_output(mut self, audio: std::sync::Arc<dyn AudioPull>) -> Self {
        self.audio_output = Some(audio);
        self
    }

    /// Returns the attached OS audio output handle, if this world produces audio.
    pub fn audio_output(&self) -> Option<std::sync::Arc<dyn AudioPull>> {
        self.audio_output.clone()
    }

    /// Pushes one haptic cue into the bounded FIFO queue (capped at [`MAX_PENDING_HAPTICS`]).
    pub fn push_haptic(&mut self, cue: WorldHaptic) {
        if self.pending_haptics.len() < MAX_PENDING_HAPTICS {
            self.pending_haptics.push_back(cue);
        }
    }

    /// Drains all pending haptic cues in FIFO order.
    pub fn take_haptics(&mut self) -> Vec<WorldHaptic> {
        self.pending_haptics.drain(..).collect()
    }

    fn flush_haptics(&mut self) {
        if let Some(produce) = self.haptics_fn.as_mut() {
            let cues = produce(&mut self.session);
            for cue in cues {
                if self.pending_haptics.len() < MAX_PENDING_HAPTICS {
                    self.pending_haptics.push_back(cue);
                }
            }
        }
        if !self.pending_haptics.is_empty() {
            if let Some(sink) = self.haptic_sink.as_mut() {
                let batch: Vec<WorldHaptic> = self.pending_haptics.drain(..).collect();
                sink(&batch);
            }
        }
    }

    /// Last applied internal session render target extent in pixels (`<= surface_pixels`).
    pub fn internal_pixels(&self) -> Option<[u32; 2]> {
        self.internal_pixels
    }

    fn apply_internal_scale(&mut self, facts: ViewFacts) -> Result<(), Refusal> {
        let (scaled, internal_px) = self.render_scale.scale_view_facts(facts)?;
        let safe = Insets {
            top: scaled.safe[0],
            right: scaled.safe[1],
            bottom: scaled.safe[2],
            left: scaled.safe[3],
        };
        let session_px = self
            .session
            .resize_with_safe_area(VIEW, scaled.points, scaled.scale, safe)
            .map_err(session_refusal)?;
        self.applied_render_scale = self.render_scale;
        self.internal_pixels = Some(session_px);
        debug_assert_eq!(session_px, internal_px);
        self.owed = true;
        Ok(())
    }

    /// Wall nanoseconds credited to the most recent return, after its first tick.
    pub fn last_absence(&self) -> Option<u64> {
        self.last_absence
    }

    /// Return a fresh world and its refused envelope's diagnosis when it cannot load.
    pub fn into_made(
        self,
        kept: Option<&[u8]>,
        now: WallTime,
    ) -> Result<Made<DeviceEvent>, Refusal> {
        self.into_made_with(kept, now, |world| world)
    }

    /// Return a fresh world wrapped by `wrap` and its refused envelope's
    /// diagnosis when it cannot load (LLP 1221.000 D4.2).
    pub fn into_made_with<E, W>(
        mut self,
        kept: Option<&[u8]>,
        now: WallTime,
        wrap: impl FnOnce(Self) -> W,
    ) -> Result<Made<E>, Refusal>
    where
        W: World<E> + 'static,
    {
        if let Some(bytes) = kept {
            if let Err(why) = self.load_on_mount(bytes, now) {
                self.session.healthy().map_err(session_refusal)?;
                return Ok(Made::SetAside {
                    occupancy: self.queue.occupancy(),
                    fresh: Box::new(wrap(self)),
                    why,
                });
            }
        }
        Ok(Made::Ready {
            occupancy: self.queue.occupancy(),
            world: Box::new(wrap(self)),
        })
    }

    fn healthy(&self) -> Result<(), Refusal> {
        if self.detached {
            return Err(refusal("world is detached; mount a new world"));
        }
        self.session.healthy().map_err(session_refusal)
    }

    fn release(&mut self) -> Result<(), Refusal> {
        self.session.resume_live().map_err(session_refusal)?;
        self.queue.release_devices(|_| true);
        // The releases of held controls run at the next tick, as after a cold
        // restore, so a resting world wakes for them (LLP 1187.000 A14).
        if self
            .session
            .sim()
            .is_some_and(|sim| !sim.holding().is_empty())
        {
            self.session.wake();
            self.owed = true;
        }
        Ok(())
    }

    fn deliver_inputs(
        session: &mut Session,
        mut focused: bool,
        mut least_origin: Origin,
        post: Option<Post>,
        batch: &[(HostTime, Message<DeviceEvent>)],
    ) -> Result<(bool, Origin), Refusal> {
        for (_, message) in batch {
            match message {
                Message::Device {
                    event: DeviceEvent::Pad(index, pad),
                    released,
                } if matches!(pad, Pad::Joined(_) | Pad::Left) || (focused && !released) => {
                    session.host_pad(*index, *pad).map_err(session_refusal)?;
                }
                Message::Device {
                    event,
                    released: false,
                } if focused => {
                    session.device(event.clone()).map_err(session_refusal)?;
                }
                Message::Device { .. } => {}
                Message::Focus(on) => {
                    session
                        .device(DeviceEvent::Focus(*on))
                        .map_err(session_refusal)?;
                    focused = *on;
                }
                Message::Post(text) => {
                    let (origin, message) = command(post, text)?;
                    least_origin = least_origin.min(origin);
                    let posted = Inbound {
                        topic: POST_TOPIC.into(),
                        payload: data::encode(&text.to_string()),
                    };
                    let at = next_tick(session)?;
                    for message in [posted, message] {
                        session
                            .input(InputEvent {
                                at,
                                player: Player(0),
                                kind: InputKind::Message(message),
                            })
                            .map_err(session_refusal)?;
                    }
                }
            }
        }
        Ok((focused, least_origin))
    }
}

fn command(post: Option<Post>, text: &str) -> Result<(Origin, Inbound), Refusal> {
    let parse = post
        .ok_or_else(|| refusal("unsupported post; remove the command or register its handler"))?;
    let (origin, body) = Origin::read(text);
    Ok((origin, parse(origin, body)?))
}

fn next_tick(session: &Session) -> Result<Tick, Refusal> {
    session
        .next_tick()
        .ok_or_else(|| refusal("remount the failed session"))
}

fn decode_sha256_hex(hex: &str) -> Result<[u8; 32], Refusal> {
    let bytes = hex.trim().as_bytes();
    if bytes.len() != 64 {
        return Err(refusal(
            "expected a 64-character hex SHA-256 digest for shader bundle pin",
        ));
    }
    let nibble = |b: u8| -> Result<u8, Refusal> {
        match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            b'A'..=b'F' => Ok(b - b'A' + 10),
            _ => Err(refusal(
                "invalid hex character in shader bundle SHA-256 pin",
            )),
        }
    };
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = (nibble(bytes[i * 2])? << 4) | nibble(bytes[i * 2 + 1])?;
    }
    Ok(out)
}

fn refusal(message: &str) -> Refusal {
    Refusal(message.into())
}

fn session_refusal(why: exact_game_session::Refusal) -> Refusal {
    Refusal(why.to_string())
}

impl World<DeviceEvent> for HostedWorld {
    fn shaders(
        &mut self,
        format: Format,
        generation: u32,
        register: &mut RegisterBundle<'_>,
    ) -> Result<(), Refusal> {
        self.healthy()?;
        if !matches!(format, Format::Rgba8Unorm | Format::Bgra8Unorm) {
            return Err(refusal(
                "unsupported target format; supply RGBA8 or BGRA8 unorm",
            ));
        }
        let first = self.shaders.is_none();
        // The mount states its surface's format once (LLP 1187.000 A13).
        if !first && self.target_format != format {
            return Err(refusal(
                "the target format is the mount's for its lifetime; mount a new world for another",
            ));
        }
        if self.lifecycle.state().lost || (!first && self.lifecycle.generation() != generation) {
            return Err(refusal(
                "recover the device before binding its shader generation",
            ));
        }
        if self.shaders == Some(generation) {
            return Ok(());
        }
        // Enforce complete-bundle digest pinning before decoding `EXGSKEY1` or
        // handing the manifest to the device, including across recovery (LLP 1225.000 D3).
        if let Some(expected) = self.expected_bundle_sha256 {
            let Some(bundle) = &self.bundle else {
                return Err(refusal(
                    "shader bundle SHA-256 is pinned, but no shader bundle was supplied",
                ));
            };
            if exact_gpu_manifest::sha256(bundle) != expected {
                return Err(refusal(
                    "shader bundle SHA-256 mismatch; rebake or load the matching bundle",
                ));
            }
        }
        // Check the table while the first renderer still holds no device objects.
        // On recovery rebuild keeps the same keys; only the new device needs the manifest.
        let mut decoded_keys: Option<ShaderKeys> = None;
        if let Some(bundle) = &self.bundle {
            let (keys, manifest) = ShaderKeys::decode(bundle).map_err(Refusal)?;
            if self.frame_overlay.is_some() {
                decoded_keys = Some(keys.clone());
            }
            let prepared = first
                .then(|| self.session.prepare_shader_keys(keys))
                .transpose()
                .map_err(Refusal)?;
            register(manifest).map_err(Refusal)?;
            if let Some(prepared) = prepared {
                self.session.commit_shader_keys(prepared);
            }
        }
        if generation != 0 {
            self.session
                .rebuild_for(generation, format)
                .map_err(Refusal)?;
        } else {
            self.session.set_target_format(format).map_err(Refusal)?;
        }
        if let Some(overlay) = self.frame_overlay.as_mut() {
            overlay.on_shaders(format, generation, decoded_keys.as_ref())?;
        }
        if first {
            self.lifecycle = Lifecycle::new(generation);
        }
        self.target_format = format;
        self.shaders = Some(generation);
        self.owed = true;
        Ok(())
    }

    fn view(&mut self, facts: ViewFacts) -> Result<[u32; 2], Refusal> {
        self.healthy()?;
        if self.shaders.is_none() {
            return Err(refusal("bind the device before attaching a view"));
        }
        let pixels = facts.pixels()?;
        if self.facts == Some(facts) && self.applied_render_scale == self.render_scale {
            return Ok(pixels);
        }
        let attach = self.facts.is_none();
        let size = Size {
            width: pixels[0],
            height: pixels[1],
        };
        let scale = Scalar::new(facts.scale);
        let mut lifecycle = self.lifecycle.clone();
        lifecycle
            .apply(if attach {
                Event::Attach(size, scale)
            } else {
                Event::Resize(size, scale)
            })
            .map_err(Refusal)?;
        let (scaled, internal_px) = self.render_scale.scale_view_facts(facts)?;
        let safe = Insets {
            top: scaled.safe[0],
            right: scaled.safe[1],
            bottom: scaled.safe[2],
            left: scaled.safe[3],
        };
        let session_px = if attach {
            self.session
                .attach_with_safe_area(VIEW, scaled.points, scaled.scale, safe)
                .map_err(session_refusal)?
        } else {
            self.session
                .resize_with_safe_area(VIEW, scaled.points, scaled.scale, safe)
                .map_err(session_refusal)?
        };
        debug_assert_eq!(session_px, internal_px);
        self.lifecycle = lifecycle;
        self.facts = Some(facts);
        self.applied_render_scale = self.render_scale;
        self.internal_pixels = Some(session_px);
        self.owed = true;
        Ok(pixels)
    }

    fn admit(&mut self, input: Input<'_, DeviceEvent>) -> Result<(), Refusal> {
        self.healthy()?;
        let state = self.lifecycle.state();
        match &input {
            Input::Device {
                event: DeviceEvent::Pad(_, Pad::Axis(_, value)),
                ..
            } if !value.is_finite() => {
                return Err(refusal("supply finite gamepad axis values"));
            }
            Input::Device {
                event: DeviceEvent::Focus(_),
                ..
            } => {
                return Err(refusal("send focus as stamped Input::Focus"));
            }
            Input::Device { event, .. }
                if match event {
                    DeviceEvent::Pointer(at) => Some(at),
                    #[cfg(exact_game_two_contacts)]
                    DeviceEvent::Contact(_, at) => Some(at),
                    _ => None,
                }
                .is_some_and(|at| {
                    at.view != VIEW
                        || at.ratio <= 0.
                        || !at.ratio.is_finite()
                        || at.at.iter().chain(&at.origin).any(|p| !p.is_finite())
                }) =>
            {
                return Err(refusal(
                    "supply finite pointer coordinates and scale for the mounted view",
                ));
            }
            Input::Device {
                event: DeviceEvent::Motion(delta) | DeviceEvent::Wheel(delta),
                ..
            } if delta.iter().any(|d| !(0.0..=MAX_TRAVEL).contains(&d.abs())) => {
                return Err(refusal("supply finite device travel within 2^53"));
            }
            Input::Post { text, .. } => {
                if text.len() > exact_game_host::MAX_POST_BYTES - self.queue.occupancy().post_bytes
                {
                    return Err(refusal("post bytes full; shorten or retry after a tick"));
                }
                command(self.post, text)?;
            }
            _ => {}
        }
        if let Input::Device { at, event } = input {
            if state.hidden || state.interrupted {
                return self.queue.admit_released(at, event);
            }
            return self.queue.admit(Input::Device { at, event });
        }
        self.queue.admit(input)?;
        Ok(())
    }

    fn frame(&mut self, c: FrameClock, out: &mut Frame) -> Result<FrameAnswer, Failed> {
        #[cfg(feature = "dev-observer")]
        let frame_started = std::time::Instant::now();
        self.healthy()?;
        let mut answer = FrameAnswer {
            next: Next::Rest,
            inputs: Default::default(),
            occupancy: self.queue.occupancy(),
            picture: None,
            max_hz: self.max_hz,
        };
        if !self.lifecycle.may_submit() {
            return Ok(answer);
        }
        if self.shaders != Some(self.lifecycle.generation()) {
            return Err(refusal("bind shaders for the recovered generation before drawing").into());
        }
        if c.period == 0 {
            return Err(refusal("supply a positive display period").into());
        }
        if !self.session.arrived() {
            self.session.advance(0).map_err(session_refusal)?;
            *out = self.session.upload().map_err(session_refusal)?;
            answer.next = Next::Frame;
            return Ok(answer);
        }

        let paused = self.session.sim().is_some_and(Sim::is_paused);
        let (ticks, phase) = if paused {
            self.clock.stop();
            (0, 0.0)
        } else {
            self.clock.due(c.target.0)
        };
        let session = &mut self.session;
        let post = self.post;
        let absence = self.absence;
        let focus = &mut self.focused;
        let origin = &mut self.least_origin;
        let returning = &mut self.returning;
        let last_absence = &mut self.last_absence;
        #[cfg(feature = "dev-observer")]
        let dev = &mut self.dev;
        // A tick that pauses the game ends the reading: later ticks' inputs wait.
        let pausing = Cell::new(false);
        #[cfg(feature = "dev-observer")]
        let ticks_executed = Cell::new(0u32);
        let tick = |_, batch: &[_]| {
            let (focus_after, origin_after) =
                Self::deliver_inputs(session, *focus, *origin, post, batch)?;
            if let Some(duration) = *returning {
                let message = match absence {
                    Some(translate) => translate(duration),
                    None => Inbound {
                        topic: ABSENCE_TOPIC.into(),
                        payload: data::encode(&duration),
                    },
                };
                session
                    .input(InputEvent {
                        at: next_tick(session)?,
                        player: Player(0),
                        kind: InputKind::Message(message),
                    })
                    .map_err(session_refusal)?;
            }
            let before = session.next_tick();
            #[cfg(feature = "dev-observer")]
            let duration_ns = dev.advance(session)?;
            #[cfg(not(feature = "dev-observer"))]
            session.advance(1).map_err(session_refusal)?;
            *focus = focus_after;
            *origin = origin_after;
            if session.next_tick() != before {
                if let Some(duration) = returning.take() {
                    *last_absence = Some(duration);
                }
                if !session.reading() {
                    session.discard_confirmed().map_err(session_refusal)?;
                }
                #[cfg(feature = "dev-observer")]
                {
                    ticks_executed.set(ticks_executed.get().saturating_add(1));
                    dev.observe(session, duration_ns)?;
                }
            }
            pausing.set(session.sim().is_some_and(Sim::is_paused));
            Ok(())
        };
        answer.inputs = self
            .queue
            .run_until(c.began, self.hz, ticks as u8, tick, || pausing.get())?;
        answer.occupancy = self.queue.occupancy();
        self.flush_haptics();
        if let Some(sink) = self.sound_sink.as_mut() {
            sink(&mut self.session);
        }
        #[cfg(all(debug_assertions, feature = "dev-observer"))]
        self.dev.report(ticks, &mut answer.occupancy);

        let frame_refusal = |why| Failed {
            inputs: answer.inputs,
            why: session_refusal(why),
        };
        if self.render_scale != self.applied_render_scale {
            if let Some(facts) = self.facts {
                self.apply_internal_scale(facts).map_err(|why| Failed {
                    inputs: answer.inputs,
                    why,
                })?;
            }
        }
        let overlay_wants = self
            .frame_overlay
            .as_deref()
            .is_some_and(FrameOverlay::wants_continuous_frames);
        let session = &mut self.session;
        let wants = overlay_wants || session.wants_frame(VIEW).map_err(frame_refusal)?;
        if self.owed || wants {
            let (mut frame, _) = session.frame(VIEW, phase).map_err(frame_refusal)?;
            #[cfg(all(debug_assertions, feature = "dev-observer"))]
            self.dev.encoded();
            // The session finishes its view; the mount owns the actual surface
            // and appends the single present after checking the drawable's size.
            let Some(Command::Present {
                target: PresentTarget::Surface { texture, .. },
            }) = frame.commands.pop()
            else {
                return Err(Failed {
                    inputs: answer.inputs,
                    why: refusal("finish the view with its mounted picture texture"),
                });
            };
            if let Some(overlay) = self.frame_overlay.as_mut() {
                if let (Some(sim), Some(pixels)) = (session.sim(), self.internal_pixels) {
                    overlay
                        .on_frame(
                            sim,
                            texture,
                            pixels,
                            self.lifecycle.generation(),
                            self.target_format,
                            &mut frame,
                        )
                        .map_err(|why| Failed {
                            inputs: answer.inputs,
                            why,
                        })?;
                }
            }
            *out = frame;
            answer.picture = Some(texture);
            self.owed = false;
        }
        let wait = self.clock.until_next().as_nanos() as u64;
        let paused_after = session.sim().is_some_and(Sim::is_paused);
        answer.next = if paused_after || (!overlay_wants && session.rest(!self.queue.is_empty())) {
            self.clock.stop();
            Next::Rest
        } else if !overlay_wants
            && wait > c.period
            && !session.wants_frame(VIEW).map_err(frame_refusal)?
        {
            Next::Sleep(HostTime(c.target.0.saturating_add(wait)))
        } else {
            Next::Frame
        };
        #[cfg(feature = "dev-observer")]
        self.dev.record_frame(
            frame_started.elapsed().as_nanos() as u64,
            ticks_executed.get(),
            self.render_scale,
        );
        Ok(answer)
    }

    fn record(&mut self, out: &mut String) -> Result<RecordAnswer, Refusal> {
        self.healthy()?;
        if let Some(record_fn) = self.record_fn.as_mut() {
            let next = record_fn(&mut self.session).map_err(session_refusal)?;
            return if let Some(json) = next {
                if json.len() > exact_game_host::MAX_RECORD_BYTES {
                    return Err(refusal("surface record exceeds MAX_RECORD_BYTES"));
                }
                self.record_seq += 1;
                out.clear();
                out.push_str(&json);
                Ok(RecordAnswer {
                    sequence: Some(self.record_seq),
                    refused: Vec::new(),
                })
            } else {
                Ok(RecordAnswer {
                    sequence: None,
                    refused: Vec::new(),
                })
            };
        }
        self.publications.record(&mut self.session, out)
    }

    fn state(&mut self, event: Event, at: WallTime) -> Result<(), Refusal> {
        self.healthy()?;
        if matches!(event, Event::Attach(..) | Event::Resize(..)) {
            return Err(refusal("supply view facts to attach or resize"));
        }
        let mut lifecycle = self.lifecycle.clone();
        lifecycle.apply(event).map_err(Refusal)?;
        if matches!(event, Event::Hide | Event::Interrupt | Event::Detach) {
            self.release()?;
            self.away.get_or_insert(at);
        }
        let state = lifecycle.state();
        if let Some(audio) = &self.audio_output {
            audio.set_pause_bit(
                PAUSE_HIDDEN,
                state.hidden || state.lost || event == Event::Detach,
            );
            audio.set_pause_bit(PAUSE_INTERRUPTED, state.interrupted);
        }
        if matches!(event, Event::Show | Event::Restore) && !state.hidden && !state.interrupted {
            if let Some(since) = self.away.take() {
                let elapsed = at.0.saturating_sub(since.0);
                self.returning = Some(self.returning.unwrap_or(0).saturating_add(elapsed));
                self.session.wake();
            }
        }
        if !lifecycle.may_submit() {
            self.clock.stop();
        }
        if event == Event::Restore {
            self.publications.whole();
        }
        self.lifecycle = lifecycle;
        self.owed = true;
        self.detached = event == Event::Detach;
        Ok(())
    }

    fn pressure(&mut self, memory: Level, thermal: Level) {
        #[cfg(feature = "dev-observer")]
        {
            self.dev.memory_pressure = memory;
            self.dev.thermal_pressure = thermal;
        }
        self.max_hz = exact_game_host::pressure_max_hz(
            memory,
            thermal,
            NonZeroU32::new(HOSTED_RATE_CEILING_HZ).unwrap(),
        );
        let scale = RenderScale::from_thermal(thermal);
        self.set_render_scale(scale);
        if let Some(hook) = self.pressure_hook.as_mut() {
            hook(memory, thermal, scale);
        }
    }

    fn replies(&mut self, replies: &[Reply]) {
        if let Some(overlay) = self.frame_overlay.as_mut() {
            overlay.on_replies(replies);
        }
        let skipped = replies.iter().any(|r| {
            Some(r.generation) == self.shaders
                && r.body.presentation_outcome() == Some(Presentation::PresentSkipped)
        });
        #[cfg(feature = "dev-observer")]
        if skipped {
            self.dev.last_present_skipped = true;
        }
        self.owed |= skipped
            || replies.iter().any(|r| {
                Some(r.generation) == self.shaders && matches!(r.body, ReplyBody::Fault { .. })
            });
    }

    fn save(&mut self, at: WallTime) -> Result<Vec<u8>, Refusal> {
        self.healthy()?;
        if self.last_save.is_some_and(|last| at.0 < last.0) {
            return Err(refusal(
                "save predates the last capture; retain the newer envelope",
            ));
        }
        let sim = self.session.save_whole().map_err(session_refusal)?;
        let queue = self.queue.snapshot()?;
        let settings = self.session.settings().encode();
        let record = self.publications.snapshot()?;
        let bytes = envelope::write(
            self.away.unwrap_or(at),
            self.returning,
            self.least_origin,
            self.focused,
            [&sim, &settings, &queue, &record],
        )?;
        self.release()?;
        self.last_save = Some(at);
        Ok(bytes)
    }
}
