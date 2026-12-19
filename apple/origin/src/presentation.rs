//! The origin's selected entries feed the same revision applier as any other product.
#[cfg(test)]
use super::clock::Seed;
use crate::attempt::Certified;
#[cfg(feature = "startup-probe")]
use crate::probe::{EditDoor, Probe, ProbeWake};
#[cfg(feature = "startup-probe")]
use crate::OriginEngine;
use exact_apple_session::identifiers::{self, Cursor, Receive};
use exact_engine_api::{Engine, Event, Verdict, Viewport};
use exact_scene::{Acknowledgement, Observation, Target};
#[cfg(any(test, feature = "timer"))]
use std::collections::VecDeque;
#[cfg(feature = "startup-probe")]
use std::sync::Arc;
use std::{ffi::c_void, ptr, slice};

pub(super) struct Presentation {
    #[cfg(not(feature = "startup-probe"))]
    started: Certified,
    #[cfg(feature = "startup-probe")]
    started: exact_origin_start::Started<OriginEngine, EditDoor>,
    error: String,
    output: String,
    #[cfg(any(test, feature = "timer"))]
    clock: HostClock,
    #[cfg(feature = "startup-probe")]
    pub(crate) probe: Arc<Probe>,
}

/// A timed origin's live clock: the host's monotonic reading it lends, and the host reading
/// where the session clock reads zero, which turns a deadline into host time and a wake's
/// host reading back. Only a product whose plan schedules a timer compiles it.
#[cfg(any(test, feature = "timer"))]
#[derive(Default)]
struct HostClock {
    now: Option<extern "C" fn() -> f64>,
    base: f64,
    /// What the host posted since the last deferred run, in arrival order. The input entries
    /// only record; the deferred run moves the clock to each arrival before posting it.
    waiting: VecDeque<Arrival>,
    /// The calibration fault a kept test seeds; the product compiles none.
    #[cfg(test)]
    seed: Option<Seed>,
}

/// One posted arrival, at its session-clock reading.
#[cfg(any(test, feature = "timer"))]
enum Arrival {
    /// A press or text on its displayed target.
    Input {
        at: f64,
        target: Target,
        input: Event,
    },
    /// A scroll report that arrived behind waiting input.
    Scroll {
        at: f64,
        record: Observation,
        value: Vec<u8>,
    },
    /// A wake behind waiting input: the cutoff it reached, not an interval from a reading
    /// the input before it will move.
    Wake(f64),
    /// The seed: a wake's interval, measured when it arrived.
    #[cfg(test)]
    Interval(f64),
}

impl Presentation {
    pub(super) fn new(
        started: Certified,
        #[cfg(feature = "startup-probe")] probe: Arc<Probe>,
        #[cfg(feature = "startup-probe")] probe_wake: ProbeWake,
    ) -> *mut c_void {
        #[cfg(feature = "startup-probe")]
        let started = {
            let answers = started.answers();
            started.with_door(|writer| EditDoor::new(writer, answers, probe_wake))
        };
        Box::into_raw(Box::new(Self {
            started,
            error: String::new(),
            output: String::new(),
            #[cfg(any(test, feature = "timer"))]
            clock: HostClock::default(),
            #[cfg(feature = "startup-probe")]
            probe,
        }))
        .cast()
    }

    /// The opener's elapsed sampler and the host reading where it reads zero: the lent host
    /// clock on a timed origin, so its deadlines and wakes share one zero.
    #[cfg(any(test, feature = "timer"))]
    fn sampler(&self) -> Result<(f64, impl FnMut() -> f64 + 'static), String> {
        let now = (self.clock.now).ok_or("lend the host clock before opening a timed origin")?;
        let zero = now();
        Ok((zero, move || (now() - zero).max(0.)))
    }

    #[cfg(not(any(test, feature = "timer")))]
    fn sampler(&self) -> Result<(f64, impl FnMut() -> f64 + 'static), String> {
        Ok((0., super::clock::monotonic()))
    }

    /// Keep the host reading where an opened session's clock reads zero.
    fn opened(&mut self, opened: Option<(f64, Option<f64>)>) -> bool {
        #[cfg(any(test, feature = "timer"))]
        if let Some((zero, Some(offset))) = opened {
            self.clock.base = zero - offset;
            #[cfg(test)]
            if self.clock.seed == Some(Seed::IgnoredOffset) {
                self.clock.base = zero;
            }
        }
        opened.is_some()
    }

    /// The session clock's reading of an arrival now, on a timed origin with a lent clock.
    #[cfg(any(test, feature = "timer"))]
    fn arrival(&self) -> Option<f64> {
        self.clock.now.map(|now| now() - self.clock.base)
    }

    /// The deferred run: each waiting arrival in order, the clock first reaching it so a timer
    /// due by then runs before it however late the host's own wake fired. A refused arrival
    /// keeps its error and the later ones still run.
    #[cfg(any(test, feature = "timer"))]
    fn settle(&mut self) -> bool {
        if self.clock.waiting.is_empty() {
            return self.run();
        }
        let mut settled = true;
        let mut first_error = None;
        while let Some(arrival) = self.clock.waiting.pop_front() {
            if !self.arrive(arrival) {
                settled = false;
                first_error.get_or_insert_with(|| std::mem::take(&mut self.error));
                #[cfg(test)]
                if self.clock.seed == Some(Seed::StopAtRefusal) {
                    self.clock.waiting.clear();
                }
            }
        }
        if let Some(error) = first_error {
            self.error = error;
        }
        settled
    }

    /// The clock reaches the arrival, then its input runs. A refused timer turn keeps its
    /// error, and the input behind it still runs.
    #[cfg(any(test, feature = "timer"))]
    fn arrive(&mut self, arrival: Arrival) -> bool {
        let clocked = match &arrival {
            Arrival::Input { at, .. } | Arrival::Scroll { at, .. } | Arrival::Wake(at) => {
                self.clock_to(*at)
            }
            #[cfg(test)]
            Arrival::Interval(by_ms) => self.post_clock(*by_ms),
        };
        let error = std::mem::take(&mut self.error);
        let posted = match arrival {
            Arrival::Input { target, input, .. } => self.post_input(target, input) && self.run(),
            Arrival::Scroll { record, value, .. } => self.post_scroll(record, value),
            Arrival::Wake(_) => true,
            #[cfg(test)]
            Arrival::Interval(_) => true,
        };
        if !clocked {
            self.error = error;
        }
        clocked && posted
    }

    /// Whether a text edit for this field waits for the deferred run.
    #[cfg(any(test, feature = "timer"))]
    fn holds_text(&self, node: u32, generation: u32) -> bool {
        self.clock.waiting.iter().any(|arrival| {
            matches!(arrival, Arrival::Input { target, input: Event::Text { .. }, .. }
                if target.node == node && target.generation == generation)
        })
    }

    /// Settle every timer due by `elapsed` independently of what the live clock reads now,
    /// preserving the first refusal while finishing eligible firings through `elapsed`.
    #[cfg(any(test, feature = "timer"))]
    fn clock_to(&mut self, elapsed: f64) -> bool {
        let engine = &self.started.engine.0;
        let due = engine
            .is_open()
            .then(|| engine.timer_deadline().map(|(due, _)| due))
            .flatten();
        if !due.is_some_and(|due| due <= elapsed) {
            return true;
        }
        let from = engine.now_ms();
        #[cfg(test)]
        if self.clock.seed == Some(Seed::IntervalClock) {
            return self.post_clock((elapsed - from).max(0.));
        }
        let _ = from;
        let ran = self.verdict(
            "advance the clock to the arrival",
            |engine| engine.clock_to(elapsed),
            &[Verdict::Accepted, Verdict::Idle],
        );
        self.prune();
        ran
    }

    #[cfg(test)]
    fn post_clock(&mut self, by_ms: f64) -> bool {
        let sent = self.verdict(
            "post the clock against an open origin session",
            |engine| engine.post(Event::Clock { by_ms: Some(by_ms) }),
            &[Verdict::Queued],
        );
        sent && self.run()
    }

    pub(super) fn pump(&mut self) {
        let _settled = self.started.pump();
        #[cfg(feature = "startup-probe")]
        self.probe.settle(_settled);
        self.prune();
    }

    pub(super) fn post_released(&mut self) {
        self.started.post_released();
    }

    #[cfg(test)]
    pub(super) fn runner_slot(&self, name: &str) -> Option<&exact_plan::Value> {
        self.started.engine.0.slot(name)
    }

    /// Post a press or text. A timed origin records it with its arrival for the deferred run.
    fn input(&mut self, target: Target, input: Event) -> bool {
        #[cfg(any(test, feature = "timer"))]
        if let Some(at) = self.arrival() {
            self.clock
                .waiting
                .push_back(Arrival::Input { at, target, input });
            return true;
        }
        self.post_input(target, input)
    }

    fn post_input(&mut self, target: Target, input: Event) -> bool {
        self.verdict(
            "post input against its displayed target",
            |engine| {
                engine.post(match input {
                    // AppKit activation already carries its displayed target.
                    #[cfg(all(exact_native, exact_host_appkit))]
                    Event::Native {
                        kind: exact_scene::NativeEvent::Activate,
                        ..
                    } => input,
                    _ => Event::Shown {
                        revision: target.revision,
                        generation: target.generation,
                        input: Box::new(input),
                    },
                })
            },
            &[Verdict::Queued],
        )
    }

    #[cfg(feature = "startup-probe")]
    pub(crate) fn probe_engine(&self) -> &exact_engine_origin::Collecting {
        &self.started.engine.0
    }

    #[cfg(feature = "startup-probe")]
    pub(crate) fn probe_door(&self) -> &EditDoor {
        self.started.door()
    }

    fn post_scroll(&mut self, record: Observation, value: Vec<u8>) -> bool {
        let sent = self.verdict(
            "check the displayed scroll target",
            |engine| engine.post(Event::Observed { record, value }),
            &[Verdict::Queued],
        );
        sent && self.run()
    }

    fn run(&mut self) -> bool {
        let ran = self.verdict(
            "inspect the engine record",
            Engine::run,
            &[Verdict::Accepted, Verdict::Idle, Verdict::Dropped],
        );
        self.prune();
        ran
    }

    fn prune(&mut self) {
        let engine = &mut self.started.engine.0;
        engine.forget_turns(engine.next_turn_index());
    }

    fn call<T>(
        &mut self,
        f: impl FnOnce(&mut exact_engine_origin::Collecting) -> Result<T, String>,
    ) -> Option<T> {
        let result = f(&mut self.started.engine.0);
        self.post_released();
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.error = error;
                None
            }
        }
    }

    fn verdict(
        &mut self,
        remedy: &str,
        f: impl FnOnce(&mut exact_engine_origin::Collecting) -> Verdict,
        accepted: &[Verdict],
    ) -> bool {
        self.call(|engine| {
            let verdict = f(engine);
            accepted
                .contains(&verdict)
                .then_some(())
                .ok_or_else(|| format!("{verdict:?}; {remedy}"))
        })
        .is_some()
    }
}

fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    let bytes = if len == 0 {
        &[]
    } else {
        // The applier lends this buffer for the duration of the entry.
        unsafe { slice::from_raw_parts(bytes, len) }
    };
    std::str::from_utf8(bytes).map_err(|e| format!("{e}; supply UTF-8"))
}

macro_rules! entry {
    ($name:ident($owner:ident $(, $argument:ident : $type:ty)*) -> $out:ty $body:block) => {
        // The applier calls on main with a live, exclusive session and readable inputs.
        #[no_mangle]
        pub(super) unsafe extern "C" fn $name(raw: *mut c_void, $($argument: $type),*) -> $out {
            let $owner = &mut *raw.cast::<Presentation>();
            $body
        }
    };
}

fn location<'a>(url: *const u8, len: usize) -> Result<std::borrow::Cow<'a, str>, String> {
    let url = read(url, len)?;
    Ok(exact_apple_session::strip_app_scheme(url))
}

entry!(exact_origin_view_open(s, url: *const u8, len: usize) -> bool {
    s.call(|engine| super::clock::open_location(engine, &location(url, len)?)).is_some()
});

#[cfg(target_os = "macos")]
entry!(exact_origin_view_refresh_wall_clock(s) -> bool {
    s.call(|engine| {
        let (zone, _) = exact_apple_session::device_place();
        super::clock::refresh_wall(engine, std::time::SystemTime::now, zone)
    }).is_some()
});

entry!(exact_origin_view_open_wall(s, url: *const u8, len: usize) -> bool {
    s.call(|engine| {
        super::clock::open_wall(engine, &location(url, len)?, || (std::time::SystemTime::now(), 0.))
    })
    .is_some()
});

entry!(exact_origin_view_open_clocked(s, url: *const u8, len: usize) -> bool {
    let sampled = s.sampler();
    #[cfg(test)]
    let seed = s.clock.seed;
    let opened = s.call(|engine| {
        let (zero, sampler) = sampled?;
        let wall = std::time::SystemTime::now;
        let opened = super::clock::open_clocked(
            engine,
            &location(url, len)?,
            sampler,
            wall,
            #[cfg(test)]
            seed,
        )?;
        Ok((zero, opened.1))
    });
    s.opened(opened)
});

entry!(exact_origin_view_open_monotonic(s, url: *const u8, len: usize) -> bool {
    let sampled = s.sampler();
    #[cfg(test)]
    let seed = s.clock.seed;
    let opened = s.call(|engine| {
        let (zero, sampler) = sampled?;
        let opened = super::clock::open_monotonic(
            engine,
            &location(url, len)?,
            sampler,
            #[cfg(test)]
            seed,
        )?;
        Ok((zero, opened.1))
    });
    s.opened(opened)
});

#[cfg(any(test, feature = "timer"))]
entry!(exact_origin_view_live_clock(s, now: extern "C" fn() -> f64) -> bool {
    s.clock.now = Some(now);
    if !s.started.engine.0.is_open() {
        return true;
    }
    let start = s.started.engine.0.now_ms();
    // An open session keeps its reading: the host's reading now is where it reads `start`.
    let base = now() - start;
    s.clock.base = base;
    s.verdict(
        "lend the clock to an open origin session",
        |engine| engine.live_clock(Box::new(move || now() - base)),
        &[Verdict::Accepted],
    )
});

#[cfg(any(test, feature = "timer"))]
entry!(exact_origin_view_deadline(s, now: f64, at: *mut f64, leeway: *mut f64) -> bool {
    let Some((due, tolerance)) = s
        .started
        .engine
        .0
        .is_open()
        .then(|| s.started.engine.0.timer_deadline())
        .flatten()
    else {
        return false;
    };
    let when = s.clock.base + due;
    let wait = (when - now).max(0.);
    (*at, *leeway) = (when, tolerance.max(wait / 10.));
    true
});

// A wake behind waiting input waits with it, at the cutoff it reached.
#[cfg(any(test, feature = "timer"))]
entry!(exact_origin_view_wake(s, now: f64) -> bool {
    let cutoff = now - s.clock.base;
    if s.clock.waiting.is_empty() {
        return s.clock_to(cutoff);
    }
    s.clock.waiting.push_back(Arrival::Wake(cutoff));
    true
});

entry!(exact_origin_view_resize(s, width: f32, height: f32, font: f32) -> bool {
    s.verdict(
        "supply positive finite viewport and body font",
        |engine| engine.resize(Viewport { width, height, font }),
        &[Verdict::Accepted],
    )
});

#[cfg(any(test, feature = "timer"))]
entry!(exact_origin_view_run(s) -> bool { s.settle() });

#[cfg(not(any(test, feature = "timer")))]
entry!(exact_origin_view_run(s) -> bool { s.run() });

entry!(exact_origin_view_take(s) -> *mut c_void {
    s.call(Engine::take_revision)
        .flatten()
        .map_or(ptr::null_mut(), |revision| Box::into_raw(Box::new(revision)).cast())
});

entry!(exact_origin_view_take_delivery_check(s) -> bool {
    s.started.engine.0.take_delivery_check()
});

entry!(exact_origin_view_delivery_checked(s, status: u8, seq: u64, staged: bool) -> bool {
    s.verdict("check the delivery state", |engine| engine.delivery_checked(status, seq, staged), &[Verdict::Accepted])
});

entry!(exact_origin_view_take_haptics(s, context: *mut c_void, emit: exact_apple_session::HapticEmit) -> () {
    if let Some(emit) = emit {
        s.started.engine.0.take_haptics(|kind| emit(context, kind));
    }
});

entry!(exact_origin_view_identifiers(s, cursor: *mut Cursor, context: *mut c_void, receive: Receive) -> *mut Cursor {
    let engine = &s.started.engine.0;
    if engine.is_open() {
        identifiers::read_test_identifiers(
            |since, emit| engine.engine().test_identifiers(since, |s, i, n| emit(s, i, n)),
            cursor,
            context,
            receive,
        )
    } else {
        cursor
    }
});

entry!(exact_origin_view_error(s, len: *mut usize) -> *const u8 {
    s.output = std::mem::take(&mut s.error);
    *len = s.output.len();
    s.output.as_ptr()
});

entry!(exact_origin_view_acknowledge(s, ack: *const Acknowledgement) -> bool {
    s.verdict("acknowledge the revision presented", |engine| engine.acknowledge(*ack), &[Verdict::Accepted])
});

entry!(exact_origin_view_refuse(s, ack: *const Acknowledgement) -> bool {
    s.verdict("refuse the revision in flight", |engine| engine.refuse(*ack), &[Verdict::Accepted])
});

entry!(exact_origin_view_scroll_quiet(s, node: u32, min: *mut f64, max: *mut f64) -> bool {
    let engine = &s.started.engine.0;
    if !engine.is_open() {
        return false;
    }
    let Some((lo, hi)) = engine.engine().scroll_quiet_interval(node) else {
        return false;
    };
    (*min, *max) = (lo, hi);
    true
});

// As on the account path, this core neither distinguishes interactive reports
// nor rebinds a row in place. Keep both callbacks on the origin session.
entry!(exact_origin_view_scroll_interactive(s, active: bool) -> () {
    let _ = (s, active);
});

entry!(exact_origin_view_take_renewed(s, context: *mut c_void, emit: extern "C" fn(*mut c_void, u32)) -> () {
    let _ = (s, context, emit);
});

entry!(exact_origin_view_scrolled(s, session: u64, generation: u32, target: *const Target, offset: f64, maximum: f64, completed: bool) -> bool {
    let (record, value) =
        exact_engine_api::scroll_observation(session, generation, *target, offset, maximum, completed);
    // A timed origin's scroll waits behind waiting input; alone, it runs after the clock
    // reaches its arrival.
    #[cfg(any(test, feature = "timer"))]
    if let Some(at) = s.arrival() {
        let scroll = Arrival::Scroll { at, record, value };
        if s.clock.waiting.is_empty() {
            return s.arrive(scroll);
        }
        s.clock.waiting.push_back(scroll);
        return true;
    }
    s.post_scroll(record, value)
});

entry!(exact_origin_view_press(s, target: *const Target) -> bool {
    let target = *target;
    s.input(target, Event::Press { node: target.node })
});

entry!(exact_origin_view_text(s, target: *const Target, bytes: *const u8, len: usize) -> bool {
    let target = *target;
    match read(bytes, len) {
        Ok(text) => s.input(target, Event::Text { node: target.node, text: text.into() }),
        Err(error) => {
            s.error = error;
            false
        }
    }
});

entry!(exact_origin_view_field_edit_queued(s, node: u32, generation: u32) -> bool {
    #[cfg(any(test, feature = "timer"))]
    if s.holds_text(node, generation) {
        return true;
    }
    s.started.engine.0.engine().field_edit_queued(Target::new(0, node, generation))
});

#[cfg(exact_native)]
entry!(exact_origin_view_native(
    s,
    target: *const Target,
    kind: u32,
    request: u64,
    bytes: *const u8,
    len: usize
) -> bool {
    let target = *target;
    let Some(kind) = exact_scene::NativeEvent::of(kind) else {
        s.error = format!("unknown native event kind {kind}");
        return false;
    };
    let value = match read(bytes, len) {
        Ok(text) => text.to_owned(),
        Err(error) => {
            s.error = error;
            return false;
        }
    };
    s.input(
        target,
        Event::Native {
            target,
            kind,
            request,
            value,
        },
    )
});

#[cfg(exact_native)]
entry!(exact_origin_view_native_decision(s, out: *mut exact_scene::NativeDecision) -> bool {
    if out.is_null() {
        return false;
    }
    *out = s.started.engine.0.native_decision();
    true
});

#[cfg(exact_native)]
entry!(exact_origin_view_acknowledge_dialogs(
    s,
    ack: *const Acknowledgement,
    context: *mut c_void,
    receive: extern "C" fn(*mut c_void, u32, bool)
) -> bool {
    match s.started.engine.0.acknowledge_dialogs(*ack) {
        Ok(commands) => {
            for cmd in commands {
                if matches!(
                    cmd.action,
                    exact_engine_api::DialogAction::ShowModal
                        | exact_engine_api::DialogAction::Close
                ) {
                    receive(
                        context,
                        cmd.target,
                        cmd.action == exact_engine_api::DialogAction::ShowModal,
                    );
                }
            }
            true
        }
        Err(verdict) => {
            s.error = format!("dialog acknowledgement {verdict:?}; acknowledge the applied revision");
            false
        }
    }
});

#[cfg(exact_native)]
entry!(exact_origin_view_set_presented_dialogs(s, nodes: *const u32, count: usize) -> () {
    let open = if count == 0 || nodes.is_null() {
        &[]
    } else {
        slice::from_raw_parts(nodes, count)
    };
    s.started.engine.0.set_presented_dialogs(open);
});

#[cfg(exact_canvas_images)]
entry!(exact_origin_view_image_sizes(
    s,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize
) -> bool {
    if n == 0 {
        return true;
    }
    if records.is_null() || (arena.is_null() && len != 0) {
        s.error = "image size records and source arena must be present; report the shown source".into();
        return false;
    }
    let recs = slice::from_raw_parts(records, n);
    let bytes = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(arena, len)
    };
    let mut decoded = Vec::with_capacity(n);
    for r in recs {
        let Some(source) = bytes
            .get(r.source_offset as usize..)
            .and_then(|b| b.get(..r.source_count as usize))
            .and_then(|b| std::str::from_utf8(b).ok())
        else {
            s.error = "image size source is outside its UTF-8 arena; report the shown source".into();
            return false;
        };
        decoded.push(exact_image_api::ImageSize {
            session: r.session,
            revision: r.revision,
            node: r.node,
            generation: r.generation,
            width: r.width,
            height: r.height,
            source: source.into(),
        });
    }
    s.verdict(
        "report natural image sizes against an open origin session",
        |engine| engine.image_sizes(&decoded),
        &[Verdict::Accepted, Verdict::Idle, Verdict::Dropped],
    )
});

/// # Safety
/// The applier owns the session, transfers it once and performs no further calls.
#[no_mangle]
pub(super) unsafe extern "C" fn exact_origin_view_free(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Presentation>()));
}

#[cfg(test)]
#[path = "../tests/support/identifiers.rs"]
mod identifier_tests;

#[cfg(all(test, not(feature = "startup-probe")))]
#[path = "../tests/support/timer.rs"]
mod timer_tests;
