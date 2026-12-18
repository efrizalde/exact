//! The mixer: a stream of commands rendered to samples and a timeline.
//!
//! The mixer plays one history at a time, on a clock: the history's tick rate, and
//! the tick and the sample it began at. A tick of the history starts as many samples
//! after the history's first as the ticks between them span, counted from tick zero
//! and rounded down ([`crate::command::first_sample`]). A command applies at its
//! instant: its tick's first sample plus its offset. One pushed for an instant
//! already rendered applies at the next render's first sample and is reported late,
//! by how many samples. Sounds are summed in the order of their keys, so what plays,
//! and not the order it started in, decides every sample's bits.
//!
//! Every start, stop and cut fades over the boundary fade but one: a rebuild stops at
//! once a voice that a restore abandoned, so that what follows is what a run without
//! it renders. Such a voice was heard only for ticks rendered before the restore.

mod admit;

use crate::refusal;
use crate::sound::{Distance, Filter, Heard};
use crate::voice::{self, spatial, Hearing, Memory, Poles, Prepared, Ramp, Segment, Slot, Through};
use crate::{Audio, AudioCommand, AudioKind, BusId, Fault, Refused, SoundId, VoiceKey, VoiceState};
use exact_game_core::data::Hasher;
use exact_game_core::math::{sqrt, Quat, Vec3};
use exact_game_core::{CueKey, Tick, Track};
use std::ops::Range;

/// Sounds that may play at once.
const SLOTS: usize = 256;
/// Frames mixed at a time.
const BLOCK: usize = 256;
/// A peak below this is silence: 2^-20, about −120 dB.
const SILENT: f32 = 1.0 / 1_048_576.0;
/// The most bytes a render's samples, or one bus's levels, take: what a buffer can
/// hold on a 32-bit target, so a range is taken or refused by its length alike on
/// every architecture. Samples take 8 bytes a frame: 2^28 frames, over an hour and a
/// half at 48 kHz. Every other buffer is refused only if it cannot be allocated.
const BYTES: u64 = i32::MAX as u64;

/// What a mixer links to hear its sounds besides their sources: filters and distance
/// models, or, made for a bank that sets neither, the code of neither.
#[derive(Clone, Copy)]
struct Ear {
    poles: fn(&Filter, u32, Option<Fault>) -> Option<Poles>,
    gain: fn(&Distance, f32) -> f32,
    run: fn(&mut Mixer, Range<Tick>),
}

const FULL: Ear = Ear {
    poles: Poles::new,
    gain: Distance::gain,
    run: Mixer::run::<true>,
};

/// No filter, the default model's gain, and the loop that reads no filter.
const PLAIN: Ear = Ear {
    poles: |_, _, _| None,
    gain: |_, d| 1.0 / d.max(1.0),
    run: Mixer::run::<false>,
};

/// What a span in the timeline is: a voice, or a one-shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SoundKey {
    Voice(VoiceKey),
    OneShot(CueKey),
}

/// One sound on one bus, in stereo frames from the start of the mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub key: SoundKey,
    pub sound: SoundId,
    pub bus: BusId,
    /// The frame when the sound began, regardless of bus.
    pub onset: u64,
    /// The first frame on this bus, at onset or when the sound moved here.
    pub from: u64,
    /// The first frame when the sound no longer plays on this bus.
    /// `None` if it was still playing here at the end of the render.
    pub end: Option<u64>,
}

/// A bus's level over one tick, of both channels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
    /// Number of samples whose magnitude exceeded one before clamping.
    pub clipped: u32,
    /// The peak is below 2^-20, about −120 dB.
    pub silent: bool,
}

/// A command applied after its instant: at a render's first sample, for a tick
/// rendered before it was pushed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Late {
    /// Its sequence in its history.
    pub sequence: u64,
    /// Samples after its instant.
    pub by: u64,
}

/// A render: interleaved stereo samples, and the timeline of what made them.
#[derive(Clone, Debug, Default)]
pub struct Rendered {
    pub rate: u32,
    pub ticks: Range<Tick>,
    /// Index of the first stereo frame from the start of the mix.
    pub first: u64,
    /// Left then right, frame by frame. [`Mixer::render`] clamps each sample
    /// to ±1. [`Mixer::render_unclamped`] preserves values beyond that range.
    pub samples: Vec<f32>,
    /// Each bus's level for each tick, the master first, in registration order.
    pub levels: Vec<(BusId, Vec<Level>)>,
    /// A span for each sound on each bus it played on in the range: those playing
    /// when it began, in the order of their keys, then each as it began or moved.
    pub sounds: Vec<Span>,
    /// Commands pushed since the last render and dropped: their sequence was taken
    /// already, or they start a one-shot whose key plays.
    pub repeated: u32,
    /// Starts refused because every slot played, by key. A later command may start
    /// the key: nothing remembers it.
    pub dropped: Vec<SoundKey>,
    /// Commands applied after their instant.
    pub late: Vec<Late>,
}

impl Rendered {
    /// A bus's levels, tick by tick.
    ///
    /// # Panics
    /// When the bus is not registered.
    pub fn bus(&self, bus: BusId) -> &[Level] {
        let found = self.levels.iter().find(|(id, _)| *id == bus);
        &found.expect("the bus is registered with `Audio::bus`").1
    }

    pub fn master(&self) -> &[Level] {
        self.bus(BusId::MASTER)
    }

    /// The hash of every sample's bits.
    pub fn digest(&self) -> u64 {
        let mut hash = Hasher::new();
        let bits = self.samples.iter().map(|s| s.to_bits() as u64);
        bits.for_each(|b| hash.u64(b));
        hash.finish()
    }
}

struct Bus {
    id: BusId,
    target: f32,
    last: f32,
    ramp: Ramp,
}

impl Bus {
    fn next(&mut self) -> f32 {
        self.last = self.ramp.apply([self.target; 2])[0];
        self.last
    }
}

/// A level being measured over one tick.
#[derive(Clone, Copy, Default)]
struct Meter {
    peak: f32,
    squares: f64,
    clipped: u32,
    samples: u32,
}

impl Meter {
    fn add(&mut self, x: f32) {
        let a = x.abs();
        self.peak = if a > self.peak { a } else { self.peak };
        self.squares += x as f64 * x as f64;
        self.clipped += (a > 1.0) as u32;
        self.samples += 1;
    }

    fn take(&mut self) -> Level {
        let mean = self.squares / self.samples.max(1) as f64;
        let level = Level {
            peak: self.peak,
            rms: sqrt(mean as f32),
            clipped: self.clipped,
            silent: self.peak < SILENT,
        };
        *self = Meter::default();
        level
    }
}

/// Where the mixer is in the history it plays.
#[derive(Clone, Copy, Debug, Default)]
struct Clock {
    /// `None` until the first history begins.
    history: Option<u64>,
    hz: u32,
    /// The tick the history began at, and the sample it began at.
    origin: u64,
    sample: u64,
    /// The tick the next render starts at.
    next: u64,
    /// The sequence of the next command to take.
    expected: u64,
    /// Samples every tick not yet rendered moves by ([`Mixer::shift`]).
    shift: i64,
}

impl Clock {
    /// The signed sample a tick of the history starts at, before clamping.
    fn start_signed(&self, rate: u32, tick: u128) -> i128 {
        let at = |t: u128| crate::command::first_sample(t, rate, self.hz) as i128;
        self.sample as i128 + at(tick) - at(self.origin as u128) + self.shift as i128
    }

    /// The sample a tick of the history starts at.
    fn start(&self, rate: u32, tick: u64) -> u64 {
        self.start_signed(rate, tick as u128)
            .clamp(0, u64::MAX as i128) as u64
    }

    /// Frames from a command's instant to the end of the ticks rendered, at the
    /// history's tick lengths whatever shifts moved: how late one for a rendered tick is.
    fn behind(&self, rate: u32, command: &AudioCommand) -> u64 {
        let at = |t: u64| crate::command::first_sample(t as u128, rate, self.hz);
        at(self.next)
            .saturating_sub(at(command.at.0))
            .saturating_sub(command.offset as u128)
            .min(u64::MAX as u128) as u64
    }
}

/// Renders the stream of commands for a game's sounds, with no device.
///
/// It holds up to 256 sounds at once and refuses a start past them, reported in the
/// render by key. It renders into a buffer of its own and swaps it with the one the
/// caller hands it, so after the first render of a given size into each buffer it
/// is handed, rendering allocates nothing.
pub struct Mixer {
    rate: u32,
    /// The boundary fade, in samples.
    fade: u64,
    /// Each sound's id, name, source and how it is heard, in the order of their ids.
    sounds: Vec<(SoundId, String, Prepared, Hearing)>,
    buses: Vec<Bus>,
    /// Every slot a sound has had, up to 256: one is used first when the free list
    /// hands it out, so it is pushed then, into room reserved when the mixer is made.
    slots: Vec<Slot>,
    /// Each slot's filter memory, by its place among the slots: none for a bank that
    /// filters no sound, so a dry sound's slot carries none.
    memory: Vec<Memory>,
    /// The playing slots in the order of their keys, a key's replaced slots after it.
    active: Vec<u16>,
    free: Vec<u16>,
    /// Commands and their sequences in the order of their instants; those before
    /// `taken` are applied.
    pending: Vec<(u64, AudioCommand)>,
    taken: usize,
    clock: Clock,
    /// The sample the next render starts at.
    cursor: u64,
    listener: (Vec3, Quat),
    rebuilding: bool,
    /// The last tag a replaced slot was given.
    replaced: u64,
    repeated: u32,
    /// Each bus's frames for the segment being mixed.
    scratch: Vec<f32>,
    meters: Vec<Meter>,
    out: Rendered,
    mixed: u64,
    filter_reads: u64,
    ear: Ear,
    seed: Option<Fault>,
    clamp_output: bool,
}

impl Mixer {
    /// A mixer at a rate in frames a second, for a game's sounds and buses.
    ///
    /// # Panics
    /// When the rate is zero.
    pub fn new(rate: u32, audio: &Audio) -> Mixer {
        Mixer::with(rate, audio, None, FULL).filtering()
    }

    /// A mixer for a bank that sets no filter and no distance model, as
    /// [`Audio::decode_plain`] gives one, which links the code of neither.
    ///
    /// # Panics
    /// When the rate is zero, or a sound sets a filter or a distance model.
    pub fn plain(rate: u32, audio: &Audio) -> Mixer {
        if let Some((id, ..)) = audio.sounds.iter().find(|(.., heard)| heard.is_set()) {
            refusal::raise(refusal::sound_heard_plain(id.0));
        }
        Mixer::with(rate, audio, None, PLAIN)
    }

    /// A mixer broken by a seeded failure. A distance model's is this mixer's gain,
    /// so the mixer that plays no model links none of them.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seeded(rate: u32, audio: &Audio, seed: Fault) -> Mixer {
        let gain: fn(&Distance, f32) -> f32 = match seed {
            Fault::DistanceDefault => |m, d| m.seeded(d, Fault::DistanceDefault),
            Fault::LinearUnclamped => |m, d| m.seeded(d, Fault::LinearUnclamped),
            Fault::DefaultByFormula => |m, d| m.seeded(d, Fault::DefaultByFormula),
            Fault::RatioInSingle => |m, d| m.seeded(d, Fault::RatioInSingle),
            _ => Distance::gain,
        };
        Mixer::with(rate, audio, Some(seed), Ear { gain, ..FULL }).filtering()
    }

    /// Gives each slot room for filter memory if a sound has a filter.
    fn filtering(mut self) -> Mixer {
        let (sounds, reads) = (&self.sounds, &mut self.filter_reads);
        if sounds.iter().any(|(.., h)| h.poles(reads).is_some()) {
            self.memory = vec![Memory::default(); SLOTS];
        }
        self
    }

    fn with(rate: u32, audio: &Audio, seed: Option<Fault>, ear: Ear) -> Mixer {
        if rate == 0 {
            refusal::raise(refusal::no_rate());
        }
        let fade = match seed {
            Some(Fault::NoFade) => 1,
            _ => voice::fade(rate),
        };
        let prepare = |(id, name, source, heard): &(SoundId, String, _, Heard)| {
            let hearing = Hearing::new(
                || (ear.poles)(heard.filter(), rate, seed),
                *heard.distance(),
            );
            (
                *id,
                name.clone(),
                Prepared::new(source, rate, fade),
                hearing,
            )
        };
        let mut sounds: Vec<_> = audio.sounds.iter().map(prepare).collect();
        by_key(&mut sounds, |(id, ..)| *id);
        let bus = |(id, _): &(BusId, String)| Bus {
            id: *id,
            target: 1.0,
            last: 1.0,
            ramp: Ramp::default(),
        };
        let buses: Vec<Bus> = audio.buses.iter().map(bus).collect();
        Mixer {
            rate,
            fade,
            sounds,
            scratch: vec![0.0; buses.len() * BLOCK * 2],
            meters: vec![Meter::default(); buses.len()],
            buses,
            slots: Vec::with_capacity(SLOTS),
            memory: Vec::new(),
            active: Vec::with_capacity(SLOTS),
            free: (0..SLOTS as u16).rev().collect(),
            pending: Vec::new(),
            taken: 0,
            clock: Clock::default(),
            cursor: 0,
            listener: (Vec3::ZERO, Quat::IDENTITY),
            rebuilding: false,
            replaced: 0,
            repeated: 0,
            out: Rendered::default(),
            mixed: 0,
            filter_reads: 0,
            ear,
            seed,
            clamp_output: true,
        }
    }

    fn fault(&self, seed: Fault) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// Renders a range of ticks at `hz` ticks a second, continuing where the last
    /// render ended, into the mixer's own buffer, and swaps that with `out`: `out`
    /// holds the render, and the mixer renders into what `out` held next time.
    ///
    /// Refused, with nothing rendered and nothing changed: before the first history;
    /// when `hz` is not the history's (a new tick rate begins a new history); when
    /// the range does not start where the last render ended; and when one of its
    /// buffers would hold more than 2^31 − 1 bytes, or cannot be allocated.
    pub fn render(
        &mut self,
        ticks: Range<Tick>,
        hz: u32,
        out: &mut Rendered,
    ) -> Result<(), Refused> {
        let (c, (from, to)) = (self.clock, (ticks.start.0, ticks.end.0));
        let (now, next) = (c.hz, c.next);
        let why = if c.history.is_none() {
            refusal::no_history()
        } else if hz != c.hz && !self.fault(Fault::AnyRate) {
            refusal::render_rate(now, hz)
        } else if from != next || to < from {
            refusal::render_from(next, from, to)
        } else if let Err(why) = self.reserve(&ticks) {
            if self.fault(Fault::RefusalMovesClock) {
                self.clock.next = to;
            }
            why
        } else {
            if self.fault(Fault::FilterForgets) {
                self.memory.fill(Memory::default());
            }
            (self.ear.run)(self, ticks);
            std::mem::swap(out, &mut self.out);
            return Ok(());
        };
        Err(why)
    }

    /// Renders `ticks` like [`Self::render`] without clamping `out.samples` to
    /// `[-1.0, 1.0]`, enabling opt-in pre-clamp music mixing (LLP 1183.024).
    /// Callers combining this with an external master gain keep `BusId::MASTER`
    /// at unity (`1.0`) so master gain is applied once before the final clamp.
    ///
    /// [`Self::render`] measures peaks before clamping. To locate a clipped
    /// peak, keep the unclamped samples. Each pair is one stereo frame.
    /// [`Span`] counts frames from the start of the mix.
    ///
    /// In the second 800-frame tick the right channel reaches the same
    /// negative peak at offsets 500 and 550. List the sounds playing at
    /// the first peak. One tap ends at that frame and another starts later.
    ///
    /// ```
    /// use exact_game_audio::{AudioFacts, Rendered};
    /// use exact_game_core::Tick;
    /// # use exact_game_audio::{Audio, AudioCommand, AudioKind, BusId, Gain, Mixer, Pitch, Play,
    /// #     Samples, SoundId, Source, Stream, PLAY};
    /// # use exact_game_core::CueKey;
    /// # let mut samples = [0, -18_432].repeat(200);
    /// # samples[2 * 100 + 1] = -24_576;
    /// # let hit = Source::Samples(Samples::stereo(48_000, samples));
    /// # let bank = Audio::new()
    /// #     .sound("tap", hit.clone())
    /// #     .sound("drum", hit.clone())
    /// #     .sound("bell", hit);
    /// # let mut mixer = Mixer::new(48_000, &bank);
    /// # let mut stream = Stream::begin(1, Tick(0), 48_000, 60);
    /// # let play = |name, n, offset| AudioCommand {
    /// #     at: Tick(1), offset, kind: AudioKind::Play {
    /// #         key: CueKey { tick: Tick(1), kind: PLAY.id, source: None, n },
    /// #         play: Play { sound: SoundId::named(name), bus: BusId::MASTER, gain: Gain::UNITY,
    /// #             pitch: Pitch::UNITY, place: None },
    /// #     },
    /// # };
    /// # let hits = [
    /// #     play("tap", 0, 300), play("drum", 1, 400),
    /// #     play("bell", 2, 450), play("tap", 3, 700),
    /// # ];
    /// # mixer.push(&stream.batch(hits)).unwrap();
    /// # mixer.render(Tick(0)..Tick(1), 60, &mut Rendered::default()).unwrap();
    ///
    /// let mut mix = Rendered::default();
    /// mixer.render_unclamped(Tick(1)..Tick(2), 60, &mut mix).unwrap();
    /// let facts = AudioFacts::from_rendered(&mix);
    /// assert!(facts.clipped_samples > 0);
    ///
    /// let peak = mix.samples.iter()
    ///     .position(|x| x.abs() == facts.peak_linear)
    ///     .unwrap();
    /// let frame = mix.first + (peak / 2) as u64;
    /// assert_eq!(frame, 800 + 500);
    ///
    /// let active: Vec<_> = mix.sounds.iter()
    ///     .filter(|s| s.from <= frame && s.end.is_none_or(|end| frame < end))
    ///     .map(|s| bank.sound_name(s.sound).unwrap())
    ///     .collect();
    /// assert_eq!(active, ["drum", "bell"]);
    /// ```
    pub fn render_unclamped(
        &mut self,
        ticks: Range<Tick>,
        hz: u32,
        out: &mut Rendered,
    ) -> Result<(), Refused> {
        self.clamp_output = false;
        let res = self.render(ticks, hz, out);
        self.clamp_output = true;
        res
    }

    /// Reserves, before a thread that must not allocate renders, room for
    /// `commands` commands pushed and not yet applied, and for renders of up to
    /// `ticks` ticks and `frames` frames, in the mixer's own buffer and in `spare`,
    /// the one it is handed back: pushing and rendering within them allocates nothing.
    pub fn make_room(
        &mut self,
        commands: usize,
        ticks: usize,
        frames: usize,
        spare: &mut Rendered,
    ) {
        self.pending
            .reserve(commands.saturating_sub(self.pending.len()));
        for out in [&mut self.out, spare] {
            out.samples.reserve(frames * 2);
            let empty = (BusId::MASTER, Vec::new());
            out.levels.resize(self.buses.len(), empty);
            out.levels.iter_mut().for_each(|(_, l)| l.reserve(ticks));
            out.sounds.reserve(SLOTS + commands);
            out.dropped.reserve(SLOTS + commands);
            out.late.reserve(SLOTS + commands);
        }
    }

    /// Commands pushed and not yet applied.
    pub fn queued(&self) -> usize {
        self.pending.len() - self.taken
    }

    /// Makes the mixer's buffer ready for a range, or refuses it, changing nothing,
    /// when a buffer would pass [`BYTES`] or cannot be allocated.
    fn reserve(&mut self, ticks: &Range<Tick>) -> Result<(), Refused> {
        let frames = self.until(ticks.end.0) - self.cursor;
        let n = ticks.end.0 - ticks.start.0;
        let levels = n.saturating_mul(size_of::<Level>() as u64);
        let bytes = frames.saturating_mul(8).max(levels);
        if bytes > BYTES && !self.fault(Fault::AnySize) {
            return Err(refusal::render_size(frames, bytes, BYTES));
        }
        let size = |x: u64| usize::try_from(x).unwrap_or(usize::MAX);
        let panics = self.fault(Fault::PanicOnAlloc);
        let fail = |e| {
            assert!(!panics, "a render's buffers are reserved: {e}");
            refusal::render_alloc(frames)
        };
        // Each command opens a span, a late entry or a drop at most.
        let room = SLOTS + self.pending.len() - self.taken;
        let out = &mut self.out;
        (out.rate, out.ticks, out.first) = (self.rate, ticks.clone(), self.cursor);
        out.samples.clear();
        let samples = size(frames.saturating_mul(2));
        out.samples.try_reserve_exact(samples).map_err(fail)?;
        out.levels
            .resize(self.buses.len(), (BusId::MASTER, Vec::new()));
        for ((id, levels), bus) in out.levels.iter_mut().zip(&self.buses) {
            *id = bus.id;
            levels.clear();
            levels.try_reserve_exact(size(n)).map_err(fail)?;
        }
        out.sounds.clear();
        out.sounds.try_reserve(room).map_err(fail)?;
        out.dropped.clear();
        out.dropped.try_reserve(room).map_err(fail)?;
        out.late.clear();
        out.late.try_reserve(room).map_err(fail)
    }

    /// Renders a range, through each sound's filter if `FILTERS`, and through none
    /// otherwise, linking no filter.
    fn run<const FILTERS: bool>(&mut self, ticks: Range<Tick>) {
        let (rate, first) = (self.rate, self.cursor);
        let end = self.until(ticks.end.0);
        self.out.repeated = std::mem::take(&mut self.repeated);
        if self.fault(Fault::AllocatePerRender) {
            std::hint::black_box(vec![0u8; 64]);
        }
        for &index in &self.active {
            let slot = &mut self.slots[index as usize];
            slot.span = self.out.sounds.len();
            self.out.sounds.push(span(slot, &self.sounds, &self.buses));
        }
        // Frames a shift held before the first tick, even of an empty range.
        let mut at = first;
        let held = self.clock.start(rate, ticks.start.0).min(end);
        self.segments::<FILTERS>(&mut at, held, ticks.start.0);
        for tick in ticks.start.0..ticks.end.0 {
            self.segments::<FILTERS>(&mut at, self.clock.start(rate, tick + 1), tick);
            for (meter, (_, levels)) in self.meters.iter_mut().zip(&mut self.out.levels) {
                levels.push(meter.take());
            }
        }
        (self.cursor, self.clock.next) = (end, ticks.end.0);
    }

    /// Mixes from `at` up to `end` in one tick, a segment at each command's instant.
    fn segments<const FILTERS: bool>(&mut self, at: &mut u64, end: u64, tick: u64) {
        while *at < end {
            self.apply(*at);
            let next = self.pending.get(self.taken);
            let next = next.map(|(_, c)| self.instant(c));
            let stop = end.min(next.unwrap_or(u64::MAX)).min(*at + BLOCK as u64);
            self.mix::<FILTERS>(*at, stop, tick);
            *at = stop;
        }
    }

    /// Voice frames mixed since the mixer was made: each slot's frames, counted as a
    /// segment visits it. A release build counts nothing.
    pub fn frames_mixed(&self) -> u64 {
        self.mixed
    }

    /// Times a sound was asked whether it has a filter, and frames filtered, since the
    /// mixer was made. A release build counts nothing.
    pub fn filter_reads(&self) -> u64 {
        self.filter_reads
    }

    /// Moves the start of every tick not yet rendered by `frames` samples: later, so
    /// the next render begins with frames that continue what plays and start nothing;
    /// or earlier, so the next tick is that much shorter. A host's clock stretches
    /// and shrinks ticks by it to follow another clock. Its commands' instants move
    /// with it, and none is late for it.
    ///
    /// Refused, changing nothing, before the first history, and when the next tick
    /// would end at or before where the last render ended.
    pub fn shift(&mut self, frames: i64) -> Result<(), Refused> {
        let mut moved = self.clock;
        moved.shift = moved.shift.saturating_add(frames);
        let checked = moved.history.is_some() || self.fault(Fault::ShiftUnchecked);
        let end = |m: Clock| {
            m.start_signed(self.rate, m.next as u128 + 1)
                .clamp(0, u64::MAX as i128)
        };
        if !checked || end(moved) - (self.cursor as i128) < 1 {
            return Err(refusal::shift_short());
        }
        self.clock = moved;
        Ok(())
    }

    /// Where a render up to a tick ends: never before the cursor, so an empty render
    /// after a shrink moves nothing back.
    fn until(&self, tick: u64) -> u64 {
        let end = self.clock.start(self.rate, tick);
        if self.fault(Fault::ShiftUnchecked) {
            return end;
        }
        end.max(self.cursor)
    }

    /// A command's instant: its tick's start plus its offset; for a tick already
    /// rendered, the next render's first frame, however a shift moves the ticks.
    fn instant(&self, command: &AudioCommand) -> u64 {
        if command.at.0 < self.clock.next && !self.fault(Fault::LateFollowsShift) {
            return self.cursor;
        }
        let sample =
            self.clock.start_signed(self.rate, command.at.0 as u128) + command.offset as i128;
        sample.clamp(0, u64::MAX as i128) as u64
    }

    fn ramp(&self) -> u32 {
        (self.rate / self.clock.hz).max(1)
    }

    /// Applies every command whose instant is at or before `at`, then releases the
    /// voices a rebuild among them did not restate.
    fn apply(&mut self, at: u64) {
        while let Some(&(sequence, command)) = self.pending.get(self.taken) {
            let instant = self.instant(&command);
            if instant > at {
                break;
            }
            self.taken += 1;
            // Only a tick rendered before is late: a tick a shift began early is not.
            let rendered = command.at.0 < self.clock.next;
            let early = instant < at && self.fault(Fault::LateByInstant);
            let shifted = self.fault(Fault::LateFollowsShift);
            if rendered && (instant < at || !shifted) || early {
                if self.fault(Fault::DropLate) {
                    continue;
                }
                let by = if rendered && !shifted {
                    self.clock
                        .behind(self.rate, &command)
                        .saturating_add(at - instant)
                } else {
                    at - instant
                };
                self.out.late.push(Late { sequence, by });
            }
            self.execute(command, at);
        }
        if std::mem::take(&mut self.rebuilding) {
            for i in 0..self.active.len() {
                let index = self.active[i] as usize;
                if !self.slots[index].kept {
                    self.release(index, at, false);
                }
            }
        }
    }

    fn execute(&mut self, command: AudioCommand, at: u64) {
        match command.kind {
            AudioKind::Play { key, play } => {
                let voice = VoiceState {
                    sound: play.sound,
                    bus: play.bus,
                    gain: Track::constant(play.gain.to_f32()),
                    pitch: Track::constant(play.pitch.to_f32()),
                    place: play.place,
                };
                self.start(SoundKey::OneShot(key), voice, at);
            }
            AudioKind::Start { key, voice } | AudioKind::Change { key, voice } => {
                self.set(key, voice, at)
            }
            AudioKind::Stop { key } => {
                if let Some(index) = self.find(SoundKey::Voice(key)) {
                    self.release(index, at, false);
                }
            }
            AudioKind::Rebuild => self.rebuild(command.at, at),
            AudioKind::BusGain { bus, gain } => {
                let ramp = self.ramp();
                let bus = self.buses.iter_mut().find(|b| b.id == bus);
                let bus = bus.expect("a pushed command's bus is registered");
                (bus.ramp, bus.target) = (Ramp::new([bus.last; 2], ramp), gain.to_f32());
            }
            AudioKind::Listener { position, rotation } => {
                self.listener = (position, rotation);
                for i in 0..self.active.len() {
                    let index = self.active[i] as usize;
                    let place = self.slots[index].place;
                    self.place(index, place, at);
                }
            }
            AudioKind::Silence => {
                self.fade_all(at);
                self.rebuilding = false;
            }
            AudioKind::History => {}
        }
    }

    /// Stops at once the voices that started after the rebuild's tick, which a
    /// restore abandoned; every other voice is released after this instant unless
    /// it is restated at it. Nothing is rewound: a voice that continues goes on from
    /// the samples already rendered, its phase, its noise and its filter's memory as
    /// they left them.
    fn rebuild(&mut self, tick: Tick, at: u64) {
        let after = self
            .clock
            .start_signed(self.rate, tick.0 as u128 + 1)
            .clamp(0, u64::MAX as i128) as u64;
        let keep = self.fault(Fault::RebuildKeepsStarted);
        let rests = self.fault(Fault::RebuildRestsFilter);
        self.rebuilding = true;
        let mut i = 0;
        while let Some(&index) = self.active.get(i) {
            let slot = &mut self.slots[index as usize];
            if slot.voice && slot.onset >= after && !keep {
                self.end(index as usize, at);
                continue;
            }
            slot.kept = !slot.voice || slot.tag != 0;
            if let Some(memory) = self.memory.get_mut(index as usize).filter(|_| rests) {
                *memory = Memory::default();
            }
            i += 1;
        }
    }

    /// A slot's sort key: its sound's key, then its tag.
    fn order(&self, index: usize) -> (SoundKey, u64) {
        (self.slots[index].key, self.slots[index].tag)
    }

    /// Where a playing slot is among the active, or where its key would go.
    fn position(&self, of: (SoundKey, u64)) -> Result<usize, usize> {
        self.active
            .binary_search_by_key(&of, |i| self.order(*i as usize))
    }

    fn find(&self, key: SoundKey) -> Option<usize> {
        let found = self.position((key, 0)).ok();
        found.map(|i| self.active[i] as usize)
    }

    /// Where a registered sound and bus are among the mixer's.
    fn route(&self, sound: SoundId, bus: BusId) -> Result<(usize, usize), Refused> {
        let found = self.sounds.binary_search_by_key(&sound, |(s, ..)| *s);
        let why = |_| refusal::unknown_sound(sound.0);
        Ok((found.map_err(why)?, self.bus(bus)?))
    }

    /// As [`Mixer::route`], for a command that was checked when it was pushed.
    fn routed(&self, sound: SoundId, bus: BusId) -> (usize, usize) {
        self.route(sound, bus)
            .expect("a pushed command's sound and bus are registered")
    }

    /// Releases a slot's sound at `at`: over its envelope's release, or over the
    /// boundary fade.
    fn release(&mut self, index: usize, at: u64, fade: bool) {
        let slot = &mut self.slots[index];
        let shape = self.sounds[slot.sound].2.shape();
        let length = if fade { self.fade } else { shape.release };
        slot.release(at - slot.onset, length, shape);
    }

    /// Takes a slot from its key: a start of the key gets a slot of its own while
    /// this one sounds out.
    fn detach(&mut self, index: usize) {
        let position = self.position(self.order(index));
        self.active
            .remove(position.expect("a playing slot is active"));
        self.replaced += 1;
        self.slots[index].tag = self.replaced;
        let to = self.position(self.order(index)).unwrap_err();
        self.active.insert(to, index as u16);
    }

    /// Every sound fades out from `at`, and no key finds it again.
    fn fade_all(&mut self, at: u64) {
        for i in 0..self.active.len() {
            let index = self.active[i] as usize;
            self.release(index, at, true);
            if self.slots[index].tag == 0 {
                self.replaced += 1;
                self.slots[index].tag = self.replaced;
            }
        }
        let slots = &self.slots;
        by_key(&mut self.active, |i| {
            (slots[*i as usize].key, slots[*i as usize].tag)
        });
    }

    /// Starts, continues or changes a voice.
    fn set(&mut self, key: VoiceKey, voice: VoiceState, at: u64) {
        let key = SoundKey::Voice(key);
        let (sound, bus) = self.routed(voice.sound, voice.bus);
        let Some(index) = self.find(key) else {
            return self.start(key, voice, at);
        };
        let slot = &self.slots[index];
        if slot.sound != sound || slot.released.is_some() {
            if slot.released.is_none() {
                self.release(index, at, true);
            }
            self.detach(index);
            return self.start(key, voice, at);
        }
        let (ramp, split) = (self.ramp(), !self.fault(Fault::SpanKeepsBus));
        let slot = &mut self.slots[index];
        slot.kept = true;
        let same = (slot.gain, slot.pitch, slot.bus) == (voice.gain, voice.pitch, bus);
        if !same && slot.onset < at {
            slot.ramp = Ramp::new(slot.last, ramp);
        }
        if slot.bus != bus && split {
            let spans = &mut self.out.sounds;
            slot.bus = bus;
            if slot.since == at {
                spans[slot.span].bus = self.buses[bus].id;
            } else {
                spans[slot.span].end = Some(at);
                (slot.since, slot.span) = (at, spans.len());
                spans.push(span(slot, &self.sounds, &self.buses));
            }
        }
        (slot.gain, slot.pitch, slot.bus) = (voice.gain, voice.pitch, bus);
        if slot.place != voice.place {
            self.place(index, voice.place, at);
        }
    }

    /// Moves a slot's sound, reaching its new gains across one tick.
    fn place(&mut self, index: usize, place: Option<Vec3>, at: u64) {
        let distance = (
            &self.sounds[self.slots[index].sound].3.distance,
            self.ear.gain,
        );
        let (pan, ramp) = (
            spatial(place, self.listener, distance, self.seed),
            self.ramp(),
        );
        let slot = &mut self.slots[index];
        if pan != slot.pan && slot.onset < at {
            slot.ramp = Ramp::new(slot.last, ramp);
        }
        (slot.place, slot.pan) = (place, pan);
    }

    fn start(&mut self, key: SoundKey, voice: VoiceState, at: u64) {
        let position = self.position((key, 0));
        let (Err(position), Some(index)) = (position, self.free.last().copied()) else {
            // A key that plays is not started twice; past the slots, nothing starts.
            match position {
                Ok(_) => self.out.repeated += 1,
                Err(_) if self.fault(Fault::DropSilently) => {}
                Err(_) => self.out.dropped.push(key),
            }
            return;
        };
        self.free.pop();
        let (sound, bus) = self.routed(voice.sound, voice.bus);
        let distance = (&self.sounds[sound].3.distance, self.ear.gain);
        let pan = spatial(voice.place, self.listener, distance, self.seed);
        let one_shot = matches!(key, SoundKey::OneShot(_));
        let length = self.sounds[sound].2.length(voice.pitch.value, !one_shot);
        let mut slot = Slot::new(key, (sound, bus), &voice, (at, length), pan);
        slot.span = self.out.sounds.len();
        self.out.sounds.push(span(&slot, &self.sounds, &self.buses));
        // The free list hands out unused slots in order, so an unused one is the next.
        if index as usize == self.slots.len() {
            self.slots.push(slot);
        }
        // The seeded failures: a sound takes the filter memory, the phase or the noise
        // word of its key's sound fading out.
        let before = (self.active.get(position).map(|i| *i as usize))
            .filter(|b| cfg!(debug_assertions) && self.slots[*b].key == key);
        if let Some(before) = before.filter(|_| self.fault(Fault::PhaseOutlivesHistory)) {
            slot.position = self.slots[before].position;
        }
        if let Some(before) = before.filter(|_| self.fault(Fault::NoiseOutlivesHistory)) {
            slot.noise = self.slots[before].noise;
        }
        self.slots[index as usize] = slot;
        let rest = match before.filter(|_| self.fault(Fault::FilterOutlivesHistory)) {
            Some(before) => self.memory.get(before).copied().unwrap_or_default(),
            None => Memory::default(),
        };
        if let Some(memory) = self.memory.get_mut(index as usize) {
            *memory = rest;
        }
        self.active.insert(position, index);
    }

    fn end(&mut self, index: usize, at: u64) {
        let position = self.position(self.order(index));
        self.active.remove(position.expect("an ending slot plays"));
        self.out.sounds[self.slots[index].span].end = Some(at);
        self.free.push(index as u16);
    }

    /// Mixes the frames from `a` up to `b`, all in one tick, into the output.
    fn mix<const FILTERS: bool>(&mut self, a: u64, b: u64, tick: u64) {
        let (n, stride) = ((b - a) as usize, BLOCK * 2);
        for bus in 0..self.buses.len() {
            self.scratch[bus * stride..bus * stride + n * 2].fill(0.0);
        }
        let tick_start = self.clock.start(self.rate, tick);
        let tick_end = self
            .clock
            .start_signed(self.rate, tick as u128 + 1)
            .clamp(0, u64::MAX as i128) as u64;
        let segment = Segment {
            first: a,
            tick,
            tick_start,
            tick_length: tick_end.saturating_sub(tick_start).max(1),
            rate: self.rate,
            gain_per_tick: self.fault(Fault::GainPerTick),
            ramp_enveloped: self.fault(Fault::RampEnveloped),
            filter_as_one: self.fault(Fault::FilterMonoStereo),
            filter_per_sample: self.fault(Fault::FilterPerSample),
        };
        let reverse = self.fault(Fault::ReverseOrder);
        let count = self.active.len();
        let mut ended = false;
        for k in 0..count {
            let k = if reverse { count - 1 - k } else { k };
            let index = self.active[k] as usize;
            let slot = &mut self.slots[index];
            if cfg!(debug_assertions) {
                self.mixed += n as u64;
            }
            let into = &mut self.scratch[slot.bus * stride..][..n * 2];
            let (.., sound, hearing) = &self.sounds[slot.sound];
            let ended_at = match FILTERS {
                true => {
                    let filter = Through {
                        hearing,
                        memory: &mut self.memory,
                        slot: index,
                        reads: &mut self.filter_reads,
                    };
                    voice::render(slot, (sound, filter), into, &segment)
                }
                false => voice::dry(slot, sound, into, &segment),
            };
            if let Some(f) = ended_at {
                slot.ended = Some(a + f as u64);
                ended = true;
            }
        }
        if self.fault(Fault::MixIdleSlots) {
            // The seeded mixer visits every slot, playing or not.
            for &index in &self.free {
                std::hint::black_box(self.slots.get(index as usize));
                self.mixed += n as u64;
            }
        }
        while ended {
            let mut playing = self.active.iter().map(|i| *i as usize);
            let found = playing.find(|i| self.slots[*i].ended.is_some());
            ended = found.is_some();
            if let Some(index) = found {
                let at = self.slots[index].ended.take();
                self.end(index, at.expect("it ended"));
            }
        }
        self.sum(n);
    }

    /// Sums each bus at its gain into the master, and the master into the output.
    fn sum(&mut self, n: usize) {
        let (stride, ignore) = (BLOCK * 2, self.fault(Fault::IgnoreBusGain));
        let (master, rest) = self.scratch.split_at_mut(stride);
        let (meters, buses) = (&mut self.meters, &mut self.buses);
        for (i, bus) in buses.iter_mut().enumerate().skip(1) {
            let input = &rest[(i - 1) * stride..][..n * 2];
            for (into, frame) in master.chunks_exact_mut(2).zip(input.chunks_exact(2)) {
                let gain = if ignore { 1.0 } else { bus.next() };
                for c in 0..2 {
                    let x = frame[c] * gain;
                    meters[i].add(x);
                    into[c] += x;
                }
            }
        }
        for frame in master[..n * 2].chunks_exact(2) {
            let gain = buses[0].next();
            for x in frame {
                let x = x * gain;
                meters[0].add(x);
                self.out.samples.push(if self.clamp_output {
                    x.clamp(-1.0, 1.0)
                } else {
                    x
                });
            }
        }
    }
}

/// Sorts by a key no two items share, in place: the mixer's lists are short, mostly
/// in order already, and one small sort serves them all.
pub(crate) fn by_key<T, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && key(&items[j - 1]) > key(&items[j]) {
            items.swap(j - 1, j);
            j -= 1;
        }
    }
}

fn span(slot: &Slot, sounds: &[(SoundId, String, Prepared, Hearing)], buses: &[Bus]) -> Span {
    Span {
        key: slot.key,
        sound: sounds[slot.sound].0,
        bus: buses[slot.bus].id,
        onset: slot.onset,
        from: slot.since,
        end: None,
    }
}
