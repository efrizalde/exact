//! The Apple session drives only the engine interface (LLP 1172.005).
#![cfg_attr(exact_core_no_std, no_std)]
#[cfg(all(exact_core_product, exact_apple_canvas))]
compile_error!("exact_core_product does not admit exact_apple_canvas");
extern crate alloc;
mod boot_bytes;
#[doc(hidden)]
pub use boot_bytes::BootBytes;
#[cfg(feature = "clipboard-writer")]
extern crate exact_pkg_clipboard;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use alloc::{
    borrow::ToOwned,
    boxed::Box,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
#[cfg(exact_core_no_std)]
mod no_std_rt;
use alloc::borrow::Cow;
#[cfg(not(exact_core_no_std))]
use alloc::collections::BTreeMap;
use core::{ffi::c_void, ptr, slice};
use exact_engine_api::*;
use exact_engine_selected::Interim;
#[cfg(not(exact_core_no_std))]
use exact_loader::Exchange;
use exact_loader::{faults::Faults, Loaded};
use exact_scene::{Array, Header, Metrics, Revision, Target};
#[cfg(not(exact_core_no_std))]
mod text;
#[cfg(not(exact_core_no_std))]
pub use exact_image_api::ImageSize;
#[cfg(not(exact_core_no_std))]
pub use text::*;
#[cfg(not(exact_core_product))]
pub mod accessibility;
#[cfg(not(exact_core_no_std))]
mod drive;
#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub mod identifiers;
#[cfg(not(exact_core_product))]
#[doc(hidden)]
pub mod links;
mod revision;
#[cfg(all(
    target_vendor = "apple",
    any(not(exact_core_product), exact_root_settings, exact_core_dynamic),
    not(exact_core_no_std)
))]
mod settings;
mod snapshot;
#[cfg(not(exact_core_no_std))]
pub mod window;
pub use exact_core_plan::NativeBand;
pub use revision::*;
pub use snapshot::*;
#[cfg(not(exact_core_no_std))]
pub use {drive::*, window::*};
pub const BODY_CEILING: usize = 1_048_576;
pub type SessionLoader<E> = Loaded<E, fn(&E) -> usize>;
#[derive(Clone, Copy)]
enum TurnRetention {
    Forgetting,
    #[cfg(not(exact_core_no_std))]
    Reading,
    Keeping,
}

impl TurnRetention {
    /// Runs the session's hook; a forgetting session then leaves the engine its newest record.
    fn settle<E: Engine>(self, loaded: &mut SessionLoader<E>, hook: fn(&mut SessionLoader<E>)) {
        hook(loaded);
        if matches!(self, Self::Forgetting) {
            loaded.forget_turns(loaded.next_turn_index());
        }
    }
}

pub type Measure = unsafe extern "C" fn(*const u8, usize, f32, f32, *mut Metrics);
pub struct PlatformMeasure(pub Measure);
impl Platform for PlatformMeasure {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let mut m = Metrics {
            width: f32::NAN,
            height: f32::NAN,
            baseline: f32::NAN,
        };
        // The platform lends the callback until the session closes.
        unsafe { (self.0)(text.as_ptr(), text.len(), size, width, &mut m) };
        m
    }
}

#[cfg(feature = "app-modules")]
#[doc(hidden)]
pub mod app_modules;

pub struct SessionState<E: Engine> {
    #[cfg(feature = "app-modules")]
    modules: Option<app_modules::Pending<E::Capability>>,
    engine: Option<SessionLoader<E>>,
    error: String,
    // What a driver step holds of an exchange until a later step answers it.
    #[cfg(not(exact_core_no_std))]
    carried: BTreeMap<String, Exchange>,
    #[cfg(not(exact_core_no_std))]
    pub(crate) window_io: window::WindowIo,
    #[cfg(not(exact_core_no_std))]
    clock_origin: Option<std::time::Instant>,
    #[cfg(all(feature = "ibex-carrier", not(exact_core_no_std)))]
    uptime_at_zero: Option<f64>,
    output: String,
    settle: fn(&mut SessionLoader<E>),
    turns: TurnRetention,
    #[cfg(exact_apple_canvas)]
    canvas: Option<canvas::SessionDrawing>,
}

pub type Session = SessionState<Interim>;

/// The location of a URL the system hands the app (LLP 1038 D8). The system hands an app only
/// URLs in schemes it registers (`exact3`, its own `exact3-<slug>`, and those it declares), so
/// every scheme but http and https names this app, and `location_of` reads what follows it with
/// an authority as the first segment: `lab://links?from=sim` opens `/links?from=sim`. A web URL
/// and a location without a scheme stay as they are.
pub fn strip_app_scheme(original: &str) -> Cow<'_, str> {
    match original.split_once(':') {
        Some((scheme, _))
            if !scheme.contains('/')
                && !scheme.eq_ignore_ascii_case("http")
                && !scheme.eq_ignore_ascii_case("https") =>
        {
            Cow::Owned(exact_engine_api::location_of(original))
        }
        _ => Cow::Borrowed(original),
    }
}

/// Validate a host monotonic clock reading before mutating session state (P13).
#[inline]
pub fn validate_live_clock_sample(sample: f64) -> Result<f64, &'static str> {
    sample
        .is_finite()
        .then_some(sample)
        .ok_or("live clock returned a non-finite timestamp; supply finite monotonic milliseconds")
}

impl<E: Engine> SessionState<E> {
    #[doc(hidden)]
    pub fn prepared<const OPEN: bool>(engine: E) -> Result<Self, String> {
        Self::prepare(engine, OPEN)
    }

    #[doc(hidden)]
    pub fn prepare(engine: E, open: bool) -> Result<Self, String> {
        Self::prepare_with_url(engine, open.then_some("/"))
    }

    #[doc(hidden)]
    pub fn prepare_with_url(engine: E, open_url: Option<&str>) -> Result<Self, String> {
        #[cfg(not(exact_core_no_std))]
        let clock_origin = {
            #[cfg(feature = "ibex-carrier")]
            {
                Some(std::time::Instant::now())
            }
            #[cfg(not(feature = "ibex-carrier"))]
            {
                None
            }
        };
        let mut engine: SessionLoader<E> =
            Loaded::with_turn_count(engine, Faults::default(), BODY_CEILING, |engine| {
                engine.next_turn_index() as usize
            });
        if let Some(url) = open_url {
            engine.open(url).map_err(|e| format!("{e:?}"))?;
        }
        Ok(Self {
            engine: Some(engine),
            error: String::new(),
            #[cfg(not(exact_core_no_std))]
            carried: BTreeMap::new(),
            #[cfg(feature = "app-modules")]
            modules: None,
            #[cfg(not(exact_core_no_std))]
            window_io: window::WindowIo::default(),
            #[cfg(not(exact_core_no_std))]
            clock_origin,
            #[cfg(all(feature = "ibex-carrier", not(exact_core_no_std)))]
            uptime_at_zero: None,
            output: String::new(),
            settle: |_| {},
            turns: TurnRetention::Forgetting,
            #[cfg(exact_apple_canvas)]
            canvas: None,
        })
    }

    #[doc(hidden)]
    pub fn failed(error: String) -> Self {
        Self {
            engine: None,
            error,
            #[cfg(not(exact_core_no_std))]
            carried: BTreeMap::new(),
            #[cfg(feature = "app-modules")]
            modules: None,
            #[cfg(not(exact_core_no_std))]
            window_io: window::WindowIo::default(),
            #[cfg(not(exact_core_no_std))]
            clock_origin: None,
            #[cfg(all(feature = "ibex-carrier", not(exact_core_no_std)))]
            uptime_at_zero: None,
            output: String::new(),
            settle: |_| {},
            turns: TurnRetention::Forgetting,
            #[cfg(exact_apple_canvas)]
            canvas: None,
        }
    }

    /// Borrow the loaded engine without mutating it.
    #[cfg(all(feature = "tier2-text", exact_core_product, exact_tier2_text))]
    pub(crate) fn engine_ref(&self) -> Option<&SessionLoader<E>> {
        self.engine.as_ref()
    }

    /// A platform adapter lends its reply bytes until the next session output.
    pub fn output(&mut self, value: String) -> &[u8] {
        self.output = value;
        self.output.as_bytes()
    }

    /// The image catalogue's refusal slot, read by exact_session_error.
    pub fn image_error(&mut self) -> &mut String {
        &mut self.error
    }

    #[cfg(not(exact_core_no_std))]
    #[doc(hidden)]
    pub fn window_io(&mut self) -> &mut window::WindowIo {
        &mut self.window_io
    }

    /// Advance the session's live `Loaded` monotonic clock lazily (`LLP 1240.001` D3).
    /// Only linked by transport callers (`carrier.rs` / `captured.rs`), costing `hello` 0 B (`P9`).
    #[cfg(not(exact_core_no_std))]
    #[doc(hidden)]
    pub fn advance_live_clock(&mut self) {
        let origin = *self
            .clock_origin
            .get_or_insert_with(std::time::Instant::now);
        if let Some(engine) = self.engine.as_mut() {
            engine.set_now(origin.elapsed().as_millis() as u64);
        }
    }

    /// Apple schedules timers against uptime. Bundled app time starts near zero
    /// because its wall clock already includes all time before launch.
    #[inline]
    pub fn resolve_uptime_anchor(
        &self,
        _sample: impl FnOnce() -> f64,
        _engine_now: f64,
    ) -> Result<f64, String> {
        #[cfg(all(feature = "ibex-carrier", not(exact_core_no_std)))]
        {
            let sample = validate_live_clock_sample(_sample())?;
            if let Some(base) = self.uptime_at_zero {
                return Ok(base);
            }
            let elapsed = self
                .clock_origin
                .map_or(0., |origin| origin.elapsed().as_secs_f64() * 1000.)
                .max(if _engine_now.is_finite() {
                    _engine_now
                } else {
                    0.
                });
            Ok(sample - elapsed)
        }
        #[cfg(not(all(feature = "ibex-carrier", not(exact_core_no_std))))]
        {
            Ok(0.)
        }
    }

    #[inline]
    pub fn commit_uptime_anchor(&mut self, _base: f64) {
        #[cfg(all(feature = "ibex-carrier", not(exact_core_no_std)))]
        {
            self.clock_origin
                .get_or_insert_with(std::time::Instant::now);
            self.uptime_at_zero.get_or_insert(_base);
        }
    }

    #[inline]
    pub fn uptime_at_zero(&self) -> f64 {
        #[cfg(all(feature = "ibex-carrier", not(exact_core_no_std)))]
        {
            self.uptime_at_zero.unwrap_or(0.)
        }
        #[cfg(not(all(feature = "ibex-carrier", not(exact_core_no_std))))]
        {
            0.
        }
    }

    /// Borrow the session engine exclusively for one platform turn.
    pub fn engine(&mut self) -> Result<&mut SessionLoader<E>, String> {
        let fallback = if self.error.is_empty() {
            "session did not boot; recreate it with a valid plan".into()
        } else {
            self.error.clone()
        };
        self.engine.as_mut().ok_or(fallback)
    }

    #[cfg(any(exact_mac_store, feature = "ibex-carrier"))]
    fn ordinary_calls(&mut self) -> Result<Vec<Call<E::Capability>>, String>
    where
        E: Calls,
    {
        #[cfg(feature = "app-modules")]
        if let Some(modules) = self.modules.as_mut() {
            return Ok(std::mem::take(&mut modules.ordinary));
        }
        Ok(self.engine()?.engine.take_calls())
    }

    pub fn resize(&mut self, width: f32, height: f32, font: f32) -> Result<(), String> {
        let v = self.engine()?.resize(Viewport {
            width,
            height,
            font,
        });
        if v == Verdict::Accepted {
            Ok(())
        } else {
            Err(format!(
                "resize {v:?}; supply positive finite viewport and body font"
            ))
        }
    }

    pub fn open(&mut self, original: &str) -> bool {
        let settle = self.settler();
        let url = strip_app_scheme(original);
        let result = self.engine().and_then(|e| {
            e.open(&url)
                .map_err(|e| format!("unknown location {original}: {e:?}; open exact3:///"))?;
            settle(e);
            Ok(())
        });
        self.record(result)
    }

    /// # Safety
    /// `url` is readable for `len` bytes when non-null.
    #[doc(hidden)]
    pub unsafe fn open_bytes(&mut self, url: *const u8, len: usize) -> bool {
        match read(url, len) {
            Ok(url) => self.open(url),
            Err(e) => self.record(Err(e)),
        }
    }

    #[doc(hidden)]
    pub fn settler(&self) -> impl FnOnce(&mut SessionLoader<E>) + use<E> {
        let (turns, hook) = (self.turns, self.settle);
        move |loaded| turns.settle(loaded, hook)
    }

    #[doc(hidden)]
    pub fn run(&mut self) -> bool {
        let settle = self.settler();
        let result = self.engine().and_then(|e| {
            let verdict = e.run();
            settle(e);
            match verdict {
                Verdict::Accepted | Verdict::Idle | Verdict::Dropped => Ok(()),
                v => Err(format!("turn {v:?}; inspect the engine record")),
            }
        });
        self.record(result)
    }

    #[doc(hidden)]
    pub fn keep_turns(&mut self) {
        self.turns = TurnRetention::Keeping;
    }

    #[cfg(not(exact_core_no_std))]
    #[doc(hidden)]
    pub fn read_turns(&mut self) {
        if !matches!(self.turns, TurnRetention::Keeping) {
            self.turns = TurnRetention::Reading;
        }
    }

    #[cfg(not(exact_core_no_std))]
    #[doc(hidden)]
    pub fn finish_reading_turns(&mut self) {
        if matches!(self.turns, TurnRetention::Reading) {
            self.turns = TurnRetention::Forgetting;
        }
    }

    pub fn record(&mut self, result: Result<(), String>) -> bool {
        let (accepted, error) = match result {
            Ok(()) => (true, String::new()),
            Err(error) => (false, error),
        };
        self.error = error;
        accepted
    }

    #[doc(hidden)]
    pub fn record_acknowledgement(&mut self, result: Result<(), String>) -> bool {
        #[cfg(not(exact_core_no_std))]
        if result.is_err() {
            self.finish_reading_turns();
        }
        self.record(result)
    }

    #[doc(hidden)]
    pub fn acknowledge_revision(&mut self, ack: Acknowledgement) -> bool {
        let r = self.engine().and_then(|e| match e.acknowledge(ack) {
            Verdict::Accepted => Ok(()),
            v => Err(format!(
                "acknowledgement {v:?}; acknowledge the revision presented"
            )),
        });
        self.record_acknowledgement(r)
    }

    #[doc(hidden)]
    pub fn refuse_revision(&mut self, ack: Acknowledgement) -> bool {
        let r = self.engine().and_then(|e| match e.refuse(ack) {
            Verdict::Accepted => Ok(()),
            v => Err(format!("refusal {v:?}; refuse the revision in flight")),
        });
        self.record(r)
    }

    #[doc(hidden)]
    pub fn dismiss_modal(&mut self, modal_root_visit: u64, count: u32) -> bool {
        #[cfg(exact_core_product)]
        {
            let _ = count;
            self.post(Event::DismissModal { modal_root_visit })
        }
        #[cfg(not(exact_core_product))]
        {
            if count <= 1 {
                return self.post(Event::DismissModal { modal_root_visit });
            }
            for _ in 0..count {
                if !self.post(Event::Back) {
                    return false;
                }
            }
            true
        }
    }

    #[doc(hidden)]
    pub fn error_output(&mut self) -> &[u8] {
        self.output = core::mem::take(&mut self.error);
        self.output.as_bytes()
    }

    pub fn take(&mut self) -> Option<Revision> {
        match self.engine().and_then(Engine::take_revision) {
            Ok(r) => r,
            Err(e) => {
                self.error = e;
                None
            }
        }
    }

    pub fn post(&mut self, event: Event) -> bool {
        let result = self.engine().and_then(|e| {
            let v = e.post(event);
            if v == Verdict::Queued {
                Ok(())
            } else {
                Err(format!("post {v:?}; retry input when the queue has room"))
            }
        });
        self.record(result)
    }
}

impl Session {
    #[cfg(not(exact_core_product))]
    pub fn boot<const OPEN: bool>(
        bytes: &[u8],
        id: u64,
        width: f32,
        height: f32,
        font: f32,
        measure: Box<dyn Platform>,
    ) -> Result<Self, String> {
        Self::boot_inputs::<OPEN, true>(bytes, id, width, height, font, measure)
    }
    #[cfg(not(exact_core_product))]
    pub fn boot_inputs<const OPEN: bool, const INPUTS: bool>(
        bytes: &[u8],
        id: u64,
        width: f32,
        height: f32,
        font: f32,
        measure: Box<dyn Platform>,
    ) -> Result<Self, String> {
        #[cfg(exact_apple_canvas)]
        {
            let _ = (bytes, id, width, height, font, measure);
            Err("create this product with its selected canvas constructor".into())
        }
        #[cfg(not(exact_apple_canvas))]
        Self::boot_core(
            bytes,
            id,
            Viewport {
                width,
                height,
                font,
            },
            measure,
            OPEN,
        )
    }

    /// The session of a product on the incremental core: the engine the product's links
    /// select, built for the plan it owns, at the column this host's sessions show, with
    /// its root opened here or left for its host to open.
    #[cfg(not(exact_apple_canvas))]
    #[doc(hidden)]
    pub fn boot_core(
        bytes: &[u8],
        id: u64,
        viewport: Viewport,
        measure: Box<dyn Platform>,
        open: bool,
    ) -> Result<Self, String> {
        let column = core_product::COLUMN;
        let engine = core_product::engine(bytes, id, measure, viewport, column)?;
        Self::prepare(engine, open)
    }

    #[cfg(all(not(exact_apple_canvas), not(exact_core_no_std)))]
    #[doc(hidden)]
    pub fn boot_core_styled(
        bytes: &[u8],
        id: u64,
        viewport: Viewport,
        measure: Box<dyn StyledPlatform>,
        open: bool,
    ) -> Result<Self, String> {
        let column = core_product::COLUMN;
        let engine = core_product::engine_styled(bytes, id, measure, viewport, column)?;
        Self::prepare(engine, open)
    }

    #[cfg(not(exact_core_product))]
    fn boot_selected<const INPUTS: bool>(
        bytes: &[u8],
        id: u64,
        viewport: Viewport,
        measure: Box<dyn Platform>,
        links: crate::links::Registry,
    ) -> Result<Self, String> {
        #[cfg(exact_apple_canvas)]
        {
            let _ = (bytes, id, viewport, measure, links);
            Err("create this product with its selected canvas constructor".into())
        }
        #[cfg(not(exact_apple_canvas))]
        {
            #[cfg(not(exact_core_no_std))]
            links.check_session_bytes(bytes)?;
            let column = core_product::COLUMN;
            #[allow(unused_mut)]
            let mut engine = core_product::engine(bytes, id, measure, viewport, column)?;
            #[cfg(not(target_os = "android"))]
            links.configure::<true>(&mut engine);
            Self::prepare(engine, links.open_at_creation)
        }
    }
}

/// # Safety
/// Bytes are readable for len; the callback remains callable until free.
/// Links is an owned selection from exact_links_create, transferred exactly once.
pub unsafe fn create<const INPUTS: bool>(
    (bytes, len): (*const u8, usize),
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    measure: Option<Measure>,
    links: *mut c_void,
) -> *mut c_void {
    // A product on the core has no registry: its links are compiled into its engine. What
    // its host passes in a registry's place is never read: null asks for the root opened
    // here, and anything else leaves the first open to the host.
    #[cfg(exact_core_product)]
    let open = links.is_null();
    #[cfg(not(exact_core_product))]
    let links = links::Registry::take(links);
    let result = if bytes.is_null() || len == 0 {
        Err("empty plan; embed a compiled plan".into())
    } else if let Some(m) = measure {
        let plan = slice::from_raw_parts(bytes, len);
        let viewport = Viewport {
            width,
            height,
            font,
        };
        #[cfg(exact_core_product)]
        {
            Session::boot_core(plan, id, viewport, Box::new(PlatformMeasure(m)), open)
        }
        #[cfg(not(exact_core_product))]
        Session::boot_selected::<INPUTS>(plan, id, viewport, Box::new(PlatformMeasure(m)), links)
    } else {
        Err("missing text measurer; supply the platform callback".into())
    };
    Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
}

unsafe fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    if len == 0 {
        return Ok("");
    }
    if bytes.is_null() {
        return Err("missing UTF-8 bytes; supply a string".into());
    }
    core::str::from_utf8(slice::from_raw_parts(bytes, len)).map_err(|e| e.to_string())
}

/// # Safety
/// Session and target are live. This queues only, without running a handler.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_press(raw: *mut c_void, target: *const Target) -> bool {
    let t = *target;
    (*raw.cast::<Session>()).post(Event::Shown {
        revision: t.revision,
        generation: t.generation,
        input: Box::new(Event::Press { node: t.node }),
    })
}

/// # Safety
/// Session and target are live; text is readable for len. This posts without running a handler.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_text(
    raw: *mut c_void,
    target: *const Target,
    bytes: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let t = *target;
    match read(bytes, len).map(str::to_owned) {
        Ok(text) => s.post(Event::Shown {
            revision: t.revision,
            generation: t.generation,
            input: Box::new(Event::Text { node: t.node, text }),
        }),
        Err(error) => s.record(Err(error)),
    }
}

/// # Safety
/// The session is live and exclusive for this call.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_take_delivery_check(raw: *mut Session) -> bool {
    (*raw)
        .engine
        .as_mut()
        .is_some_and(|s| s.engine.take_delivery_check())
}

/// # Safety
/// The session is live and exclusive for this call.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_delivery_checked(
    raw: *mut Session,
    status: u8,
    seq: u64,
    staged: bool,
) -> bool {
    let session = &mut *raw;
    let settle = session.settler();
    let result = session.engine().and_then(|loaded| {
        if loaded.engine.delivery_checked(status, seq, staged) != Verdict::Accepted {
            return Err("delivery state refused by exactDelivery()".into());
        }
        settle(loaded);
        Ok(())
    });
    session.record(result)
}

pub type ClipboardEmit = Option<extern "C" fn(*mut c_void, *const u8, usize)>;

/// # Safety
/// The session is live and exclusive. Text belongs to the call; the receiver
/// must copy it before returning and must not reenter the session.
#[cfg(all(feature = "clipboard-writer", not(exact_apple_canvas)))]
#[cfg_attr(not(feature = "captured-archive"), no_mangle)]
pub unsafe extern "C" fn exact_session_take_clipboard(
    raw: *mut Session,
    context: *mut c_void,
    emit: ClipboardEmit,
) {
    if let (Some(loaded), Some(emit)) = (raw.as_mut().and_then(|s| s.engine.as_mut()), emit) {
        loaded
            .engine
            .take_clipboard_writes(|s| emit(context, s.as_ptr(), s.len()));
    }
}

/// The session's committed wake result, which an Apple host reads after each take
/// (LLP 1172.008.001 D2). `incarnation` and `revision` order deliveries, so the host can
/// skip intermediate ones and drop stale or repeated ones.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WakeRecord {
    pub incarnation: u64,
    pub revision: u64,
    pub held: bool,
}

#[cfg(all(any(exact_wakelock, test), not(exact_apple_canvas)))]
impl WakeRecord {
    pub fn read(engine: &CoreEngine) -> Self {
        let state = engine.wakelock();
        Self {
            incarnation: state.incarnation,
            revision: state.revision,
            held: state.held,
        }
    }
}

/// # Safety
/// The session is live and `out` is writable. Returns false, leaving `out` as it was,
/// where the session has no engine.
#[cfg(all(any(exact_wakelock, test), not(exact_apple_canvas)))]
#[cfg_attr(not(feature = "captured-archive"), no_mangle)]
pub unsafe extern "C" fn exact_session_wakelock(raw: *const Session, out: *mut WakeRecord) -> bool {
    let (Some(loaded), Some(out)) = (raw.as_ref().and_then(|s| s.engine.as_ref()), out.as_mut())
    else {
        return false;
    };
    *out = WakeRecord::read(&loaded.engine);
    true
}

/// A scene supplies its allowed directions and actual interface orientation together.
/// Zero is an unknown observation. All masks use the plan's orientation bit order.
#[repr(C)]
pub struct OrientationSample {
    pub manifest: u8,
    pub platform: u8,
    pub natural: u8,
    pub observed: u8,
}

#[cfg(any(exact_orientationlock, test))]
pub use exact_core_engine::orientation::Orientation as OrientationRecord;

/// # Safety
/// The session is live and exclusive and `out` is writable. An invalid sample
/// or an unopened session leaves the caller's record unchanged.
#[cfg(all(any(exact_orientationlock, test), not(exact_apple_canvas)))]
#[cfg_attr(not(feature = "captured-archive"), no_mangle)]
pub unsafe extern "C" fn exact_session_orientationlock(
    raw: *mut Session,
    sample: OrientationSample,
    out: *mut OrientationRecord,
) -> bool {
    let (Some(loaded), Some(out)) = (raw.as_mut().and_then(|s| s.engine.as_mut()), out.as_mut())
    else {
        return false;
    };
    let Some(state) = loaded.engine.observe_orientation(
        sample.manifest,
        sample.platform,
        sample.natural,
        sample.observed,
    ) else {
        return false;
    };
    *out = state;
    true
}

/// A synchronous receiver for indices into `exact_plan::HAPTIC_KINDS`.
pub type HapticEmit = Option<extern "C" fn(*mut c_void, u8)>;

/// # Safety
/// The session is live and exclusive. The callback may write to its supplied
/// context and must not reenter the session.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_take_haptics(
    raw: *mut Session,
    context: *mut c_void,
    emit: HapticEmit,
) {
    let (Some(session), Some(emit)) = (raw.as_mut(), emit) else {
        return;
    };
    if let Some(loaded) = session.engine.as_mut() {
        loaded.engine.take_haptics(|kind| emit(context, kind));
    }
}

/// The captured archive exports these operations with its own prefix. Rust
/// callers still use the plain entries. Canvas also needs the plain C symbols
/// for its drawing session.
#[doc(hidden)]
#[macro_export]
macro_rules! session_entries {
    ($prefix:literal, $session:ty, $export:meta) => {
        /// # Safety
        /// The session is live and exclusive. The URL is readable for `len` bytes.
        #[cfg_attr($export, export_name = concat!($prefix, "open"))]
        pub unsafe extern "C" fn exact_session_open(
            raw: *mut c_void,
            url: *const u8,
            len: usize,
        ) -> bool {
            (*raw.cast::<$session>()).open_bytes(url, len)
        }

        /// # Safety
        /// Session is live and exclusive.
        #[cfg_attr($export, export_name = concat!($prefix, "resize"))]
        pub unsafe extern "C" fn exact_session_resize(
            raw: *mut c_void,
            width: f32,
            height: f32,
            font: f32,
        ) -> bool {
            let s = &mut *raw.cast::<$session>();
            let r = s.resize(width, height, font);
            s.record(r)
        }

        /// # Safety
        /// Session is live and exclusive. Called only after a completed platform pop.
        #[cfg_attr($export, export_name = concat!($prefix, "back"))]
        pub unsafe extern "C" fn exact_session_back(raw: *mut c_void) -> bool {
            (*raw.cast::<$session>()).post(Event::Back)
        }

        /// # Safety
        /// The session is live and exclusive. Call once for the entire dismissed
        /// stack, starting at `modal_root_visit` (LLP 1212.000 D3).
        #[cfg_attr($export, export_name = concat!($prefix, "dismiss_modal"))]
        pub unsafe extern "C" fn exact_session_dismiss_modal(
            raw: *mut c_void,
            modal_root_visit: u64,
            count: u32,
        ) -> bool {
            (*raw.cast::<$session>()).dismiss_modal(modal_root_visit, count)
        }

        /// # Safety
        /// Session is live and exclusive. The posted turn is separate from the control's action.
        #[cfg_attr($export, export_name = concat!($prefix, "run"))]
        pub unsafe extern "C" fn exact_session_run(raw: *mut c_void) -> bool {
            (*raw.cast::<$session>()).run()
        }

        /// # Safety
        /// Session is live and exclusive. Call before the first development drive.
        #[cfg_attr($export, export_name = concat!($prefix, "keep_turns"))]
        pub unsafe extern "C" fn exact_session_keep_turns(raw: *mut c_void) {
            (*raw.cast::<$session>()).keep_turns();
        }

        /// # Safety
        /// The session is live and exclusive. The acknowledgement is readable.
        #[cfg_attr($export, export_name = concat!($prefix, "acknowledge"))]
        pub unsafe extern "C" fn exact_session_acknowledge(
            raw: *mut c_void,
            ack: *const Acknowledgement,
        ) -> bool {
            (*raw.cast::<$session>()).acknowledge_revision(*ack)
        }

        /// # Safety
        /// The session is exclusive and `len` is writable. The returned refusal
        /// is borrowed until the next output.
        #[cfg_attr($export, export_name = concat!($prefix, "error"))]
        pub unsafe extern "C" fn exact_session_error(
            raw: *mut c_void,
            len: *mut usize,
        ) -> *const u8 {
            let bytes = (*raw.cast::<$session>()).error_output();
            *len = bytes.len();
            bytes.as_ptr()
        }

        /// # Safety
        /// Session is live and exclusive. Release each nonnull revision once.
        #[cfg_attr($export, export_name = concat!($prefix, "take"))]
        pub unsafe extern "C" fn exact_session_take(raw: *mut c_void) -> *mut c_void {
            (*raw.cast::<$session>())
                .take()
                .map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
        }

        /// # Safety
        /// Session is null or an unfreed pointer from create.
        #[cfg_attr($export, export_name = concat!($prefix, "free"))]
        pub unsafe extern "C" fn exact_session_free(raw: *mut c_void) {
            if !raw.is_null() {
                drop(Box::from_raw(raw.cast::<$session>()));
            }
        }

        /// # Safety
        /// The session is live and exclusive. The acknowledgement is readable.
        #[cfg_attr($export, export_name = concat!($prefix, "refuse"))]
        pub unsafe extern "C" fn exact_session_refuse(
            raw: *mut c_void,
            ack: *const Acknowledgement,
        ) -> bool {
            (*raw.cast::<$session>()).refuse_revision(*ack)
        }
    };
}

session_entries!(
    "exact_session_",
    Session,
    any(not(feature = "captured-archive"), exact_apple_canvas)
);

#[cfg(test)]
mod snapshot_tests;
// The current engine's sessions, made through its link registry.
#[cfg(all(test, not(exact_core_product)))]
mod tests;

#[cfg(not(exact_core_no_std))]
mod observation;

#[macro_export]
macro_rules! input_constructors {
    ($name:ident, $inputs:literal) => {
        /// # Safety
        /// Plan, callback and links have the ownership required by exact_session_create.
        #[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
        pub unsafe extern "C" fn $name(
            bytes: *const u8,
            len: usize,
            id: u64,
            width: f32,
            height: f32,
            font: f32,
            measure: Option<$crate::Measure>,
            links: *mut ::core::ffi::c_void,
        ) -> *mut ::core::ffi::c_void {
            $crate::create::<$inputs>((bytes, len), id, width, height, font, measure, links)
        }
    };
}
input_constructors!(exact_session_create, false);

#[cfg(all(exact_host_appkit, not(exact_core_no_std)))]
mod mac_markdown;
#[cfg(exact_native)]
mod native;
mod viewport;
pub use exact_engine_api::{
    ContentOwnerId, LayoutRegions, NavigationClearance, OwnerSample, ScrollClearance,
    ScrollMeasurement, ScrollTerms, ViewportSample,
};
pub use viewport::*;

#[cfg(exact_button_metrics)]
pub mod button_metrics;
#[path = "core_product.rs"]
mod core_product;
#[cfg(not(exact_apple_canvas))]
use core_product as exact_engine_selected;
#[cfg(all(target_os = "macos", not(exact_core_product)))]
pub use core_product::clock_place::device as device_place;
#[cfg(exact_apple_canvas)]
#[path = "../canvas/session.rs"]
pub mod canvas;
#[cfg(exact_apple_canvas)]
#[path = "../canvas/commands.rs"]
mod canvas_commands;
#[cfg(exact_apple_canvas)]
use canvas as exact_engine_selected;

/// Only the immutable bundle can lend bytes past the constructor call.
/// A delivered plan or a temporary copy still needs its own storage.
#[doc(hidden)]
pub fn bundled_plan(bytes: &[u8]) -> Option<&'static [u8]> {
    #[cfg(any(
        all(test, not(exact_core_product)),
        all(exact_host_appkit, exact_core_product, not(exact_core_no_std))
    ))]
    {
        unsafe extern "C" {
            fn exact_mac_bundled_plan(count: &mut usize) -> *const u8;
        }
        let mut count = 0;
        // SAFETY: The host fills count and returns either null or its permanent
        // immutable buffer. Borrow from that pointer only on a complete match.
        let base = unsafe { exact_mac_bundled_plan(&mut count) };
        if base == bytes.as_ptr() && count == bytes.len() {
            return Some(unsafe { slice::from_raw_parts(base, count) });
        }
    }
    let _ = bytes;
    None
}

#[doc(hidden)]
pub type CoreEngine = core_product::Interim;
#[cfg(exact_host_appkit)]
pub use core_product::PAGE_LINKED;

/// # Safety
/// The caller owns the live AppKit session exclusively for this turn.
#[cfg(exact_host_appkit)]
#[no_mangle]
pub unsafe extern "C" fn exact_mac_text_scale(raw: *mut c_void, scale: f32) -> i32 {
    let session = &mut *raw.cast::<SessionState<CoreEngine>>();
    let settle = session.settler();
    let result = session.engine().and_then(|loaded| {
        let verdict = loaded.engine.set_text_scale(scale);
        settle(loaded);
        match verdict {
            Verdict::Idle | Verdict::Accepted => Ok(()),
            v => Err(format!("text scale refused ({v:?})")),
        }
    });
    i32::from(session.record(result))
}

/// # Safety
/// The caller owns the live AppKit session exclusively for this turn.
#[cfg(exact_host_appkit)]
#[no_mangle]
pub unsafe extern "C" fn exact_mac_window_page(
    raw: *mut c_void,
    focused: bool,
    kept: bool,
    restores: u16,
) -> i32 {
    let session = &mut *raw.cast::<SessionState<CoreEngine>>();
    let result = session.engine().and_then(|loaded| {
        match loaded.engine.set_window_page(focused, kept, restores) {
            Verdict::Accepted => Ok(()),
            v => Err(format!("window page refused ({v:?})")),
        }
    });
    i32::from(session.record(result) && session.run())
}
#[cfg(not(target_os = "android"))]
#[doc(hidden)]
pub use exact_core_engine::RowPairConfig;
#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub use exact_core_engine::{ImageNodeRow, VectorNodeRow};

/// Default Apple list row-pair matcher callback (`LLP 1251.000`).
#[cfg(not(target_os = "android"))]
#[doc(hidden)]
pub fn default_row_pairs() -> RowPairConfig {
    RowPairConfig::DEFAULT
}

/// Whether `plan` declares any `List` node (`LLP 1251.000`).
#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub fn plan_has_list(plan: &exact_plan::Plan) -> bool {
    plan.nodes
        .iter()
        .any(|node| node.node_type == exact_schema::NodeType::List as u8)
}

#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub fn core_engine(
    bytes: &[u8],
    id: u64,
    measure: Box<dyn Platform>,
    viewport: Viewport,
) -> Result<CoreEngine, String> {
    core_product::engine(bytes, id, measure, viewport, core_product::COLUMN)
}

#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub fn core_styled_engine(
    bytes: &[u8],
    id: u64,
    measure: Box<dyn StyledPlatform>,
    viewport: Viewport,
) -> Result<CoreEngine, String> {
    core_product::engine_styled(bytes, id, measure, viewport, core_product::COLUMN)
}

/// Report host-decoded natural image sizes to a CoreEngine session (used by Core products
/// with `exact_canvas_images` and `CORE_IMAGE_SHIMS`).
///
/// # Safety
/// Session, records, and arena follow the `exact_images_sizes` contract.
#[cfg(all(exact_canvas_images, not(exact_core_no_std)))]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_image_sizes(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    if n == 0 {
        return true;
    }
    if records.is_null() || (arena.is_null() && len != 0) {
        return s.record(Err(
            "image size records and source arena must be present; report the shown source".into(),
        ));
    }
    let recs = slice::from_raw_parts(records, n);
    let bytes = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(arena, len)
    };
    let verdict = match s.engine() {
        Ok(loaded) => {
            let mut decoded = Vec::with_capacity(n);
            for r in recs {
                let Some(source) = bytes
                    .get(r.source_offset as usize..)
                    .and_then(|b| b.get(..r.source_count as usize))
                    .and_then(|b| core::str::from_utf8(b).ok())
                else {
                    return s.record(Err(
                        "image size source is outside its UTF-8 arena; report the shown source"
                            .into(),
                    ));
                };
                decoded.push(exact_image_api::ImageSize {
                    session: r.session,
                    revision: r.revision,
                    node: r.node,
                    generation: r.generation,
                    source: source.into(),
                    width: r.width,
                    height: r.height,
                });
            }
            let v = CoreEngine::image_sizes(&mut loaded.engine, &decoded);
            if v == Verdict::Accepted {
                let _ = loaded.engine.run();
            }
            v
        }
        Err(_) => Verdict::Ended,
    };
    s.record(match verdict {
        Verdict::Accepted | Verdict::Idle | Verdict::Dropped => Ok(()),
        v => Err(format!(
            "image size {v:?}; report positive finite dimensions for the shown source, or zero for a cleared one"
        )),
    })
}

#[cfg(not(exact_core_no_std))]
pub use exact_core_engine::{Lifecycle, LifecyclePublisher, DEFAULT_VIEWPORT};
#[cfg(exact_host_appkit)]
pub use exact_core_plan::ListPlacement;
#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub mod captured_session;

/// Flat C-ABI projection of one `Table::Reorder` row and its mounted row layout (`LLP 1215.004`).
/// Shared across `exact-apple-session` and `exact-apple-images` (`P11`) so the gesture bridge
/// never casts an opaque snapshot pointer across crate boundaries.
#[cfg(any(exact_native, feature = "gestures"))]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExactReorderRow {
    pub node: u32,
    pub role: u32,
    pub parent_list: u32,
    pub row_node: u32,
    pub flags: u32,
    pub index: u32,
    pub id_len: u32,
    pub row_y: f32,
    pub row_height: f32,
}

/// Callback receiving each `Table::Reorder` row visited from a held snapshot.
#[cfg(any(exact_native, feature = "gestures"))]
pub type ExactReorderRowEmit = unsafe extern "C" fn(
    ctx: *mut c_void,
    row: *const ExactReorderRow,
    text: *const u8,
    text_len: usize,
);

/// Snapshot visitor callback (`exact_snapshot_visit_reorders` or
/// `exact_images_snapshot_visit_reorders`) passed into `exact_gesture_reorder_sync_snapshot`.
#[cfg(any(exact_native, feature = "gestures"))]
pub type ExactReorderVisit = unsafe extern "C" fn(
    snapshot_raw: *const c_void,
    ctx: *mut c_void,
    emit: Option<ExactReorderRowEmit>,
);

#[cfg(feature = "gestures")]
pub mod gestures;
#[cfg(feature = "ibex-carrier")]
pub mod ibex_carrier;
#[cfg(all(
    not(exact_apple_canvas),
    any(
        exact_mac_store,
        all(
            any(target_os = "macos", feature = "app-modules"),
            feature = "ibex-carrier"
        )
    )
))]
pub mod mac_calls;
#[cfg(all(feature = "tier2-text", exact_core_product, exact_tier2_text))]
pub mod tier2_text;

#[cfg(not(exact_core_no_std))]
impl SessionState<CoreEngine> {
    /// The selected field adapter asks without running another turn.
    #[inline]
    #[doc(hidden)]
    pub fn field_edit_queued(&self, target: Target) -> bool {
        self.engine
            .as_ref()
            .is_some_and(|loaded| loaded.engine.field_edit_queued(target))
    }
}

#[cfg(exact_apple_canvas)]
impl SessionState<canvas::Interim> {
    /// The selected field adapter asks without running another turn.
    #[inline]
    #[doc(hidden)]
    pub fn field_edit_queued(&self, target: Target) -> bool {
        self.engine
            .as_ref()
            .is_some_and(|loaded| loaded.engine.field_edit_queued(target))
    }
}
