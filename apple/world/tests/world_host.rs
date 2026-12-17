use exact_apple_world::ffi::{
    exact_world_close, exact_world_ended, exact_world_frame_count, exact_world_pointer,
    exact_world_post_message, exact_world_resize, exact_world_set_suspended,
    exact_world_set_visible, exact_world_take_anchors, exact_world_take_haptics,
    exact_world_take_record, exact_world_take_refusal, mount_in, ExactWorldHandle,
};
use exact_apple_world::{
    AppleClocks, AppleDeviceEvent, AppleWindow, HostedWorld, Sides, WorldAnchor, WorldHaptic,
    WorldRow, WorldSession, WorldSurface, HAPTIC_IMPACT_HEAVY, HAPTIC_IMPACT_LIGHT,
    HAPTIC_IMPACT_MEDIUM, MAX_PENDING_HAPTICS, MAX_RECORD_BYTES,
};
use exact_game_core::{
    components, data, Data, Game, Identity, Input, Player, PointerPhase, Registration, Sim, World,
};
use exact_game_host::{Level, Made, Refusal, WallTime};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn fixture(
    args: &str,
    kept: Option<&[u8]>,
    at: WallTime,
    sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    (exact_apple_world::hosted::FIXTURE.make)(args, kept, at, sides)
}

// The app's world table as the Apple build writes it, which defines this test
// binary's `exact_world_mount`: the counter fixture as `world`.
exact_apple_world::world_table! {
    "world" => fixture,
}

const TEST_IDENTITY: Identity = Identity {
    logic: 1,
    content: 1,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Counter {
    value: u32,
    taps: u32,
}

components! {
    saved: [Counter],
}

struct CounterWorld;

impl Game for CounterWorld {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(world: &mut World, _: &()) {
        world.spawn(Counter::default());
    }

    fn tick(world: &mut World, input: &Input, _: &()) {
        let mut inc = 0u32;
        for ev in input.messages() {
            if ev.topic == "world.cmd" {
                if let Ok(text) = data::decode::<String>(&ev.payload) {
                    if text == "inc" {
                        inc += 1;
                    } else if text == "add10" {
                        inc += 10;
                    }
                }
            }
        }
        let player = input.player(Player(0));
        let taps = player
            .pointers()
            .chain(player.contacts().map(|(_, p)| p))
            .filter(|p| p.phase == PointerPhase::Down)
            .count() as u32;
        world.query::<&mut Counter>().for_each(|mut c| {
            c.value += inc;
            c.taps += taps;
        });
    }
}

struct CounterSurface {
    last: Option<(u32, u32)>,
    oversized: bool,
}

impl WorldSurface for CounterSurface {
    fn command_topic(&self) -> &str {
        "world.cmd"
    }

    fn record(&mut self, sim: &Sim) -> Option<String> {
        if self.oversized {
            return Some(format!("{{\"pad\":\"{}\"}}", "x".repeat(MAX_RECORD_BYTES)));
        }
        let read = sim.world();
        let mut cur = (0u32, 0u32);
        read.query::<&Counter>().for_each(|c| {
            cur = (c.value, c.taps);
        });
        if self.last == Some(cur) {
            return None;
        }
        self.last = Some(cur);
        Some(format!("{{\"value\":{},\"taps\":{}}}", cur.0, cur.1))
    }
}

/// Polls `f` every 5 ms for at most three seconds.
fn until<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(value) = f() {
            return Some(value);
        }
        if Instant::now() > end {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Takes records until one equals `want`, and returns the last one taken.
fn record_reaching(session: &WorldSession, want: &str) -> Option<String> {
    let mut last = None;
    until(|| {
        if let Some(record) = session.take_record() {
            last = Some(record);
        }
        (last.as_deref() == Some(want)).then_some(())
    });
    last
}

fn counter(oversized: bool) -> CounterSurface {
    CounterSurface {
        last: None,
        oversized,
    }
}

fn counting(wakes: &Arc<AtomicU32>) -> Arc<dyn Fn() + Send + Sync> {
    let wakes = wakes.clone();
    Arc::new(move || {
        wakes.fetch_add(1, Ordering::SeqCst);
    })
}

fn headless(kept: Option<Vec<u8>>, wake: Arc<dyn Fn() + Send + Sync>) -> WorldSession {
    WorldSession::start::<CounterWorld, _>(
        "world",
        (),
        1,
        TEST_IDENTITY,
        counter(false),
        wake,
        kept,
    )
    .expect("world session starts")
}

#[cfg(exact_game_two_contacts)]
#[test]
fn both_contacts_can_begin_again_when_the_world_returns_to_its_window() {
    use exact_game_core::ContactSlot::{First, Second};
    let session = headless(None, Arc::new(|| {}));
    record_reaching(&session, r#"{"value":0,"taps":0}"#).expect("ready");
    let down = |slot| session.contact(slot, PointerPhase::Down, [8., 8.], 0.);
    assert!(down(First) && down(Second));
    record_reaching(&session, r#"{"value":0,"taps":2}"#).expect("both original touches");

    assert!(session.set_visible(false));
    assert!(session.set_visible(true));
    assert!(down(First) && down(Second));
    record_reaching(&session, r#"{"value":0,"taps":4}"#).expect("both slots reopen after hiding");

    assert!(session.set_visible(false));
    assert!(session.set_suspended(true));
    assert!(session.set_visible(true));
    assert!(!down(First), "the world is still suspended");
    assert!(session.set_visible(false));
    assert!(session.set_suspended(false));
    assert!(!down(Second), "the view is still out of the window");
    assert!(session.set_visible(true));
    assert!(down(First) && down(Second));
    record_reaching(&session, r#"{"value":0,"taps":6}"#).expect("two new touches after resuming");
    session.close();
}

#[test]
fn world_session_delivers_surface_records_pointers_and_fifo_posts() {
    let wakes = Arc::new(AtomicU32::new(0));
    let session = headless(None, counting(&wakes));
    assert_eq!(session.surface_name(), "world");
    assert_eq!(
        record_reaching(&session, r#"{"value":0,"taps":0}"#).as_deref(),
        Some(r#"{"value":0,"taps":0}"#),
        "the first record arrives after the mount returned"
    );
    assert!(session.ready());
    assert!(wakes.load(Ordering::SeqCst) >= 1);

    assert!(session.pointer(PointerPhase::Down, [120.0, 240.0], 10.5));
    assert!(session.pointer(PointerPhase::Up, [120.0, 240.0], 10.6));
    session.post_message("inc").unwrap();
    session.post_message("add10").unwrap();
    assert!(session.step(1));
    assert_eq!(
        record_reaching(&session, r#"{"value":11,"taps":1}"#).as_deref(),
        Some(r#"{"value":11,"taps":1}"#)
    );

    let too_big = "a".repeat(MAX_RECORD_BYTES + 1);
    assert!(session.post_message(too_big).is_err());
    session.close();
}

#[test]
fn oversized_surface_records_are_never_published() {
    let wakes = Arc::new(AtomicU32::new(0));
    let session = WorldSession::start::<CounterWorld, _>(
        "world",
        (),
        1,
        TEST_IDENTITY,
        counter(true),
        counting(&wakes),
        None,
    )
    .expect("world session starts");
    assert!(until(|| (session.frame_count() >= 1).then_some(())).is_some());
    thread::sleep(Duration::from_millis(20));
    assert_eq!(session.take_record(), None);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    session.close();
}

struct AnchorAndHapticSurface {
    last_taps: u32,
    record_emitted: bool,
    emit_burst: bool,
}

impl WorldSurface for AnchorAndHapticSurface {
    fn command_topic(&self) -> &str {
        "world.cmd"
    }

    fn record(&mut self, _sim: &Sim) -> Option<String> {
        if self.record_emitted {
            return None;
        }
        self.record_emitted = true;
        Some(r#"{"ready":true}"#.into())
    }

    fn anchors(&mut self, sim: &Sim, view_points: [f64; 2]) -> Vec<WorldAnchor> {
        vec![WorldAnchor {
            id: 7,
            screen_x: (view_points[0] as f32) * 0.5 + (sim.tick().0 as f32),
            screen_y: (view_points[1] as f32) * 0.5,
            depth: 3.5,
            visible: true,
        }]
    }

    fn take_haptics(&mut self, sim: &Sim) -> Vec<WorldHaptic> {
        let mut taps = 0u32;
        sim.world().query::<&Counter>().for_each(|c| taps = c.taps);
        if self.emit_burst {
            self.emit_burst = false;
            return (0..(MAX_PENDING_HAPTICS + 10))
                .map(|_| WorldHaptic {
                    kind: HAPTIC_IMPACT_HEAVY,
                    intensity: 1.5,
                    sharpness: -0.2,
                })
                .collect();
        }
        if taps > self.last_taps {
            let delta = taps - self.last_taps;
            self.last_taps = taps;
            return (0..delta)
                .map(|_| WorldHaptic {
                    kind: HAPTIC_IMPACT_MEDIUM,
                    intensity: 0.75,
                    sharpness: 0.6,
                })
                .collect();
        }
        Vec::new()
    }
}

#[test]
fn anchors_update_with_zero_record_commits_and_hidden_view_rests() {
    let wakes = Arc::new(AtomicU32::new(0));
    let session = WorldSession::start::<CounterWorld, _>(
        "world",
        (),
        1,
        TEST_IDENTITY,
        AnchorAndHapticSurface {
            last_taps: 0,
            record_emitted: false,
            emit_burst: true,
        },
        counting(&wakes),
        None,
    )
    .expect("world session starts");

    assert_eq!(
        record_reaching(&session, r#"{"ready":true}"#).as_deref(),
        Some(r#"{"ready":true}"#)
    );
    thread::sleep(Duration::from_millis(20));
    assert_eq!(session.frame_count(), 1, "a world with nothing to do rests");

    let burst = session.take_haptics();
    assert_eq!(burst.len(), MAX_PENDING_HAPTICS);
    assert_eq!(burst[0].intensity, 1.0);
    assert_eq!(burst[0].sharpness, 0.0);

    let initial_anchors = session.take_anchors().expect("initial anchors published");
    assert_eq!(initial_anchors.len(), 1);
    let x0 = initial_anchors[0].screen_x;

    assert!(session.resize([800, 1600], 2.0));
    assert!(session.step(1));
    let next_anchors = until(|| session.take_anchors().filter(|a| a[0].screen_x != x0))
        .expect("anchors updated after resize/step");
    assert_ne!(next_anchors[0].screen_x, x0);
    assert_eq!(
        session.take_record(),
        None,
        "anchor motion must produce zero exactSurface JSON commits"
    );
    assert!(session.frame_count() >= 2);

    // Hide stops stepping and presentation (LLP 1187.000 A2/M3).
    assert!(session.set_visible(false));
    thread::sleep(Duration::from_millis(15));
    let before_hidden = session.frame_count();
    assert!(session.step(1));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(
        session.frame_count(),
        before_hidden,
        "hidden view must not present frames"
    );

    // Resuming visibility restores presentation and delivers live tap haptics.
    assert!(session.set_visible(true));
    assert!(session.pointer(PointerPhase::Down, [40.0, 50.0], 20.0));
    let tap_haptics =
        until(|| Some(session.take_haptics()).filter(|h| !h.is_empty())).expect("a tap's haptic");
    assert_eq!(tap_haptics.len(), 1);
    assert_eq!(tap_haptics[0].kind, HAPTIC_IMPACT_MEDIUM);
    assert!(session.frame_count() > before_hidden);

    assert!(session.set_pressure(Level::Nominal, Level::Serious));
    session.close();
}

#[test]
fn dual_clocks_are_monotonic_and_positive() {
    let clocks = AppleClocks::new();
    let m0 = clocks.monotonic();
    let w0 = clocks.wall();
    thread::sleep(Duration::from_millis(2));
    let m1 = clocks.monotonic();
    let w1 = clocks.wall();
    assert!(m1 >= m0, "monotonic clock went backward");
    assert!(w1.0 >= w0.0, "wall clock went backward");
    assert!(w0.0 > 0, "wall clock must be Unix epoch ns");
    assert_eq!(clocks.event_time(1.5).0, 1_500_000_000);
    assert!(clocks.event_time(-1.0).0 >= m1.0);
}

#[test]
fn a_suspension_save_restores_progress_in_the_next_mount() {
    let session = headless(None, Arc::new(|| {}));
    record_reaching(&session, r#"{"value":0,"taps":0}"#).expect("ready");
    for _ in 0..3 {
        session.post_message("inc").unwrap();
    }
    assert_eq!(
        record_reaching(&session, r#"{"value":3,"taps":0}"#).as_deref(),
        Some(r#"{"value":3,"taps":0}"#)
    );
    assert!(session.set_suspended(true));
    let saved = until(|| session.saved()).expect("the suspension saved");
    let last = session.close().expect("the final save");
    assert!(is_envelope(&saved) && is_envelope(&last));

    let relaunched = headless(Some(saved), Arc::new(|| {}));
    assert_eq!(
        record_reaching(&relaunched, r#"{"value":3,"taps":0}"#).as_deref(),
        Some(r#"{"value":3,"taps":0}"#),
        "the relaunched world continues from the save"
    );
    assert_eq!(relaunched.aside(), None);
    relaunched.post_message("inc").unwrap();
    assert_eq!(
        record_reaching(&relaunched, r#"{"value":4,"taps":0}"#).as_deref(),
        Some(r#"{"value":4,"taps":0}"#)
    );
    relaunched.close();
}

/// A save is the envelope's bytes alone: it starts with the envelope's mark.
fn is_envelope(save: &[u8]) -> bool {
    save.starts_with(b"EXAW")
}

#[test]
fn a_refused_save_is_kept_aside_and_a_fresh_world_mounts() {
    let session = headless(Some(b"junk".to_vec()), Arc::new(|| {}));
    assert_eq!(
        record_reaching(&session, r#"{"value":0,"taps":0}"#).as_deref(),
        Some(r#"{"value":0,"taps":0}"#)
    );
    assert_eq!(session.aside().as_deref(), Some(&b"junk"[..]));
    let why = session.refusal().expect("the refusal is reported");
    assert!(why.0.contains("set aside"), "{}", why.0);
    session.close();
}

#[test]
fn tool_and_app_commands_with_one_body_keep_their_origins() {
    let app = headless(None, Arc::new(|| {}));
    let tool = headless(None, Arc::new(|| {}));
    for session in [&app, &tool] {
        record_reaching(session, r#"{"value":0,"taps":0}"#).expect("ready");
    }
    app.post_message("inc").unwrap();
    tool.post_message("\u{1}origin:tool\u{1}inc").unwrap();
    assert_eq!(
        record_reaching(&app, r#"{"value":1,"taps":0}"#).as_deref(),
        Some(r#"{"value":1,"taps":0}"#)
    );
    let tool_record = r#"{"_origin":"tool","value":1,"taps":0}"#;
    assert_eq!(
        record_reaching(&tool, tool_record).as_deref(),
        Some(tool_record)
    );
    // The least privileged origin is kept after a later app command.
    tool.post_message("inc").unwrap();
    let kept = r#"{"_origin":"tool","value":2,"taps":0}"#;
    assert_eq!(record_reaching(&tool, kept).as_deref(), Some(kept));
    let saved = tool.close().expect("a final save");
    let restored = headless(Some(saved), Arc::new(|| {}));
    assert_eq!(record_reaching(&restored, kept).as_deref(), Some(kept));
    restored.close();
    app.close();
}

struct Counters {
    signals: AtomicUsize,
    releases: AtomicUsize,
}

impl Counters {
    fn new() -> Box<Self> {
        Box::new(Self {
            signals: AtomicUsize::new(0),
            releases: AtomicUsize::new(0),
        })
    }
    fn context(&self) -> usize {
        self as *const Counters as usize
    }
    fn released(&self) -> bool {
        until(|| (self.releases.load(Ordering::SeqCst) == 1).then_some(())).is_some()
    }
}

extern "C" fn on_signal(ctx: usize) {
    let c = unsafe { &*(ctx as *const Counters) };
    c.signals.fetch_add(1, Ordering::SeqCst);
}

extern "C" fn on_release(ctx: usize) {
    let c = unsafe { &*(ctx as *const Counters) };
    c.releases.fetch_add(1, Ordering::SeqCst);
}

fn mount(name: &[u8], pixels: [u32; 2], scale: f32, counters: &Counters) -> *mut ExactWorldHandle {
    mount_kept(name, None, pixels, scale, counters)
}

fn mount_kept(
    name: &[u8],
    save_dir: Option<&Path>,
    pixels: [u32; 2],
    scale: f32,
    counters: &Counters,
) -> *mut ExactWorldHandle {
    let dir = save_dir.map(|dir| dir.to_str().unwrap().as_bytes());
    unsafe {
        exact_world_mount(
            name.as_ptr(),
            name.len(),
            dir.map_or(std::ptr::null(), <[u8]>::as_ptr),
            dir.map_or(0, <[u8]>::len),
            std::ptr::null_mut(),
            pixels[0],
            pixels[1],
            scale,
            counters.context(),
            Some(on_signal),
            Some(on_release),
        )
    }
}

fn take_record(handle: *mut ExactWorldHandle) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let n = unsafe { exact_world_take_record(handle, buf.as_mut_ptr(), buf.len()) };
    (n > 0).then(|| String::from_utf8(buf[..n].to_vec()).unwrap())
}

fn take_anchors(handle: *mut ExactWorldHandle) -> Vec<WorldAnchor> {
    let mut anchors = [WorldAnchor {
        id: 0,
        screen_x: 0.0,
        screen_y: 0.0,
        depth: 0.0,
        visible: false,
    }; 8];
    let n = unsafe { exact_world_take_anchors(handle, anchors.as_mut_ptr(), anchors.len()) };
    anchors[..n].to_vec()
}

#[test]
fn c_abi_mount_pointer_post_take_anchors_haptics_and_close_lifecycle() {
    let counters = Counters::new();
    let handle = mount(b"world", [1170, 2532], 3.0, &counters);
    assert!(!handle.is_null(), "the world table names the fixture world");

    let initial = until(|| take_record(handle)).expect("the first record");
    assert!(initial.contains(r#""presented":true"#), "{initial}");
    let anchors = take_anchors(handle);
    assert_eq!(anchors.len(), 1);
    assert_eq!((anchors[0].screen_x, anchors[0].screen_y), (195.0, 422.0));
    assert!(counters.signals.load(Ordering::SeqCst) >= 1);

    let cmd = b"buy 0";
    unsafe {
        exact_world_pointer(handle, 0, 100.0, 200.0, 12.25);
        exact_world_pointer(handle, 2, 100.0, 200.0, 12.30);
        assert!(exact_world_post_message(handle, cmd.as_ptr(), cmd.len()));
        exact_world_resize(handle, 1290, 2796, 3.0);
        exact_world_set_visible(handle, true);
        exact_world_set_suspended(handle, false);
    }
    let want = r#"{"presented":true,"taps":1,"messages":1}"#;
    let updated = until(|| take_record(handle).filter(|r| r == want));
    assert_eq!(updated.as_deref(), Some(want));

    let anchors = take_anchors(handle);
    assert_eq!(anchors.len(), 1);
    assert_eq!(anchors[0].id, 1);
    assert!(anchors[0].visible);

    let mut haptics = [WorldHaptic {
        kind: 0,
        intensity: 0.0,
        sharpness: 0.0,
    }; 8];
    let haptic_count =
        unsafe { exact_world_take_haptics(handle, haptics.as_mut_ptr(), haptics.len()) };
    assert_eq!(haptic_count, 1);
    assert_eq!(haptics[0].kind, HAPTIC_IMPACT_LIGHT);
    assert!(unsafe { exact_world_frame_count(handle) } >= 2);

    let started = Instant::now();
    unsafe { exact_world_close(handle) };
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "close waits for nothing"
    );
    assert!(counters.released(), "the wake context is released once");
}

fn take_refusal_str(handle: *mut ExactWorldHandle) -> Option<String> {
    let mut buf = vec![0u8; 1024];
    let n = unsafe { exact_world_take_refusal(handle, buf.as_mut_ptr(), buf.len()) };
    (n > 0).then(|| String::from_utf8(buf[..n].to_vec()).unwrap())
}

#[test]
fn c_abi_refuses_a_surface_the_world_table_does_not_name() {
    let counters = Counters::new();
    let unknown = mount(b"garden", [100, 100], 1.0, &counters);
    assert!(
        !unknown.is_null(),
        "unknown surface returns ended diagnostic handle"
    );
    assert!(unsafe { exact_world_ended(unknown) });
    let msg = take_refusal_str(unknown).expect("exact surface refusal message");
    assert!(msg.contains("garden"), "unexpected refusal: {msg}");
    unsafe { exact_world_close(unknown) };

    let bad_utf8 = mount(&[0xff, 0xfe], [100, 100], 1.0, &counters);
    assert!(
        !bad_utf8.is_null(),
        "non-UTF-8 surface returns ended diagnostic handle"
    );
    assert!(unsafe { exact_world_ended(bad_utf8) });
    let msg2 = take_refusal_str(bad_utf8).expect("UTF-8 refusal message");
    assert!(msg2.contains("UTF-8"), "unexpected refusal: {msg2}");
    unsafe { exact_world_close(bad_utf8) };

    // Non-UTF-8 save_dir also returns an ended handle with diagnostic refusal.
    let bad_dir: &[u8] = &[0xff, 0xfe];
    let good_name = b"world";
    let bad_dir_h = unsafe {
        exact_world_mount(
            good_name.as_ptr(),
            good_name.len(),
            bad_dir.as_ptr(),
            bad_dir.len(),
            std::ptr::null_mut(),
            100,
            100,
            1.0,
            counters.context(),
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!bad_dir_h.is_null());
    assert!(unsafe { exact_world_ended(bad_dir_h) });
    let msg3 = take_refusal_str(bad_dir_h).expect("save_dir UTF-8 refusal message");
    assert!(
        msg3.contains("save directory"),
        "unexpected refusal: {msg3}"
    );
    unsafe { exact_world_close(bad_dir_h) };

    assert_eq!(counters.releases.load(Ordering::SeqCst), 3);
    assert_eq!(counters.signals.load(Ordering::SeqCst), 0);
}

#[test]
fn c_abi_gives_the_world_clamped_pixels() {
    let counters = Counters::new();
    let handle = mount(b"world", [20_000, 20_000], 2.0, &counters);
    assert!(!handle.is_null());
    let first = until(|| Some(take_anchors(handle)).filter(|a| !a.is_empty())).unwrap();
    // 8,192 pixels at scale 2 are 4,096 points; the anchor is at the centre.
    assert_eq!((first[0].screen_x, first[0].screen_y), (2048.0, 2048.0));
    unsafe { exact_world_resize(handle, 30_000, 10, 1.0) };
    let resized = until(|| Some(take_anchors(handle)).filter(|a| !a.is_empty())).unwrap();
    assert_eq!((resized[0].screen_x, resized[0].screen_y), (4096.0, 5.0));
    unsafe { exact_world_close(handle) };
    assert!(counters.released());
}

fn make_first(
    _args: &str,
    kept: Option<&[u8]>,
    at: WallTime,
    sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    HostedWorld::make::<CounterWorld>((), 1, TEST_IDENTITY, counter(false), sides, kept, at)
}

struct Named;

impl WorldSurface for Named {
    fn command_topic(&self) -> &str {
        "world.cmd"
    }
    fn record(&mut self, _sim: &Sim) -> Option<String> {
        Some(r#"{"second":true}"#.into())
    }
}

fn make_second(
    args: &str,
    kept: Option<&[u8]>,
    at: WallTime,
    sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    if args != "{}" {
        return Err(Refusal(format!(
            "expected an empty argument object, got {args:?}"
        )));
    }
    HostedWorld::make::<CounterWorld>((), 1, TEST_IDENTITY, Named, sides, kept, at)
}

#[test]
fn a_world_table_mounts_the_named_row_with_an_empty_argument_object() {
    let table = [
        WorldRow {
            surface: "first",
            make: make_first,
        },
        WorldRow {
            surface: "second",
            make: make_second,
        },
    ];
    let counters = Counters::new();
    let handle = unsafe {
        mount_in(
            &table,
            Some("second"),
            None,
            std::ptr::null_mut(),
            [64, 64],
            1.0,
            counters.context(),
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!handle.is_null());
    let result = until(|| {
        take_record(handle)
            .map(Ok)
            .or_else(|| take_refusal_str(handle).map(Err))
    });
    unsafe { exact_world_close(handle) };
    assert_eq!(result, Some(Ok(r#"{"second":true}"#.into())));
    assert!(counters.released());
}

#[cfg(target_vendor = "apple")]
#[test]
fn metal_mount_presents_real_frames_resizes_rests_when_hidden_and_detaches_cleanly() {
    let session = WorldSession::start_metal::<CounterWorld, _>(
        "metal-world",
        (),
        1,
        TEST_IDENTITY,
        counter(false),
        AppleWindow::Standalone,
        [64, 64],
        2.0,
        Arc::new(|| {}),
        None,
    )
    .expect("AppleMetalHost starts on the exact-game-mount frame thread");
    assert_eq!(
        record_reaching(&session, r#"{"value":0,"taps":0}"#).as_deref(),
        Some(r#"{"value":0,"taps":0}"#)
    );
    // A layer on no display has each picture withheld (zero presented time),
    // so the executor's answers are counted, not shown pictures.
    assert!(
        until(|| (session.pictures() >= 1).then_some(())).is_some(),
        "the first picture is answered: {:?}",
        session.refusal()
    );
    let before_resize = session.pictures();
    assert!(session.resize([128, 96], 2.0));
    assert!(session.pointer(PointerPhase::Down, [32.0, 32.0], 0.0));
    session.post_message("inc").expect("post message");
    assert_eq!(
        record_reaching(&session, r#"{"value":1,"taps":1}"#).as_deref(),
        Some(r#"{"value":1,"taps":1}"#),
        "the Metal mount runs the pointer and the post after the resize"
    );
    assert!(
        until(|| (session.pictures() > before_resize).then_some(())).is_some(),
        "a picture is presented at the new size"
    );

    assert!(session.set_visible(false));
    thread::sleep(Duration::from_millis(60));
    let hidden = (session.pictures(), session.frame_count());
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        (session.pictures(), session.frame_count()),
        hidden,
        "hidden Metal mount must not present additional frames"
    );
    assert!(session.refusal().is_none(), "{:?}", session.refusal());
    session.close();
}

#[cfg(target_vendor = "apple")]
#[test]
fn a_host_layer_mount_shows_pictures_and_suppresses_hidden_input() {
    let layer = objc2_quartz_core::CAMetalLayer::new();
    // SAFETY: the layer is standalone, in no view tree, and only this test
    // touches it, so its main-thread properties have no other reader or writer.
    let main = unsafe { objc2::MainThreadMarker::new_unchecked() };
    let host = exact_gpu_metal::HostLayer::new(&layer, main).expect("host layer");
    host.set_pixel_size([64, 64], main).expect("drawable size");
    let session = WorldSession::start_metal::<CounterWorld, _>(
        "host-world",
        (),
        1,
        TEST_IDENTITY,
        counter(false),
        AppleWindow::Host(host.clone()),
        [64, 64],
        1.0,
        Arc::new(|| {}),
        None,
    )
    .expect("a host layer mount starts");
    record_reaching(&session, r#"{"value":0,"taps":0}"#).expect("ready");
    assert!(
        until(|| (session.pictures() >= 1).then_some(())).is_some(),
        "the host layer presents a picture: {:?}",
        session.refusal()
    );

    assert!(session.set_visible(false));
    thread::sleep(Duration::from_millis(60));
    assert!(session.pointer(PointerPhase::Down, [8.0, 8.0], 0.0));
    let hidden = (session.pictures(), session.frame_count());
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        (session.pictures(), session.frame_count()),
        hidden,
        "a hidden world rests"
    );

    assert!(session.set_visible(true));
    session.post_message("inc").expect("post after show");
    assert_eq!(
        record_reaching(&session, r#"{"value":1,"taps":0}"#).as_deref(),
        Some(r#"{"value":1,"taps":0}"#),
        "a press made while hidden arrives released and is no tap"
    );
    assert!(session.refusal().is_none(), "{:?}", session.refusal());
    session.close();
    drop(host);
}

#[test]
fn registered_world_supports_suspend_and_resume() {
    fn make_counter(
        _args: &str,
        kept: Option<&[u8]>,
        at: WallTime,
    ) -> Result<Made<AppleDeviceEvent>, Refusal> {
        HostedWorld::make::<CounterWorld>(
            (),
            1,
            TEST_IDENTITY,
            counter(false),
            Sides::new(Arc::new(|| {})),
            kept,
            at,
        )
    }

    let reg = exact_game_host::Registered {
        surface: "registered-world",
        make: make_counter,
    };
    let session = WorldSession::start_registered(
        &reg,
        AppleWindow::Headless,
        [320, 240],
        2.0,
        Arc::new(|| {}),
        None,
    )
    .expect("start_registered starts");

    assert_eq!(session.surface_name(), "registered-world");
    assert_eq!(
        record_reaching(&session, r#"{"value":0,"taps":0}"#).as_deref(),
        Some(r#"{"value":0,"taps":0}"#)
    );
    assert!(session.set_suspended(true));
    thread::sleep(Duration::from_millis(15));
    let suspended_frames = session.frame_count();
    assert!(session.step(2));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(
        session.frame_count(),
        suspended_frames,
        "suspended world must not present frames"
    );
    assert!(session.set_suspended(false));
    session.post_message("inc").expect("post after resume");
    assert_eq!(
        record_reaching(&session, r#"{"value":1,"taps":0}"#).as_deref(),
        Some(r#"{"value":1,"taps":0}"#)
    );
    session.close();
}

fn make_slow(
    args: &str,
    kept: Option<&[u8]>,
    at: WallTime,
    sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    thread::sleep(Duration::from_millis(300));
    make_first(args, kept, at, sides)
}

#[test]
fn mount_and_close_return_while_the_world_is_still_being_made() {
    let table = [WorldRow {
        surface: "slow",
        make: make_slow,
    }];
    let counters = Counters::new();
    let started = Instant::now();
    let handle = unsafe {
        mount_in(
            &table,
            Some("slow"),
            None,
            std::ptr::null_mut(),
            [64, 64],
            1.0,
            counters.context(),
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(!handle.is_null());
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "mount waits for no frame"
    );
    // The frame thread is now inside the 300 ms constructor.
    thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    unsafe { exact_world_close(handle) };
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "close waits for no teardown"
    );
    assert_eq!(counters.releases.load(Ordering::SeqCst), 0);
    assert!(counters.released(), "the teardown finishes on its own");

    let session = WorldSession::start_row(
        &table[0],
        AppleWindow::Headless,
        exact_game_host::ViewFacts {
            points: [64.0, 64.0],
            scale: 1.0,
            safe: [0.0; 4],
        },
        Arc::new(|| {}),
        None,
    )
    .unwrap();
    assert!(!session.ready());
    assert!(session.post_message("inc").is_err(), "no post before ready");
    assert!(until(|| session.ready().then_some(())).is_some());
    session.close();
}

#[cfg(target_vendor = "apple")]
#[test]
fn c_abi_refuses_a_layer_it_cannot_configure() {
    let layer = objc2_quartz_core::CAMetalLayer::new();
    let counters = Counters::new();
    // Off the main thread a layer cannot be configured: the mount refuses
    // rather than mount a world with no layer.
    let handle = unsafe {
        mount_in(
            &[exact_apple_world::hosted::FIXTURE],
            Some("world"),
            None,
            objc2::rc::Retained::as_ptr(&layer) as *mut std::ffi::c_void,
            [64, 64],
            1.0,
            counters.context(),
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(
        !handle.is_null(),
        "off-main layer returns ended diagnostic handle"
    );
    assert!(unsafe { exact_world_ended(handle) });
    let why = take_refusal_str(handle).expect("off-main refusal");
    assert!(why.contains("main thread"), "unexpected refusal: {why}");
    unsafe { exact_world_close(handle) };
    assert_eq!(counters.releases.load(Ordering::SeqCst), 1);
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("exact-world-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn post(handle: *mut ExactWorldHandle, text: &str) {
    assert!(unsafe { exact_world_post_message(handle, text.as_ptr(), text.len()) });
}

/// Takes records until one equals `want`, and returns the last one taken.
fn record_reaching_c(handle: *mut ExactWorldHandle, want: &str) -> Option<String> {
    let mut last = None;
    until(|| {
        if let Some(record) = take_record(handle) {
            last = Some(record);
        }
        (last.as_deref() == Some(want)).then_some(())
    });
    last
}

/// A world suspended with a post waiting for a tick is closed and its handle
/// gone, its thread ended; a fresh mount on the same directory continues from
/// the save on disk: the count, the kept origin, and the waiting post, which
/// runs on its first tick.
#[test]
fn c_abi_a_relaunch_continues_from_the_save_kept_on_disk() {
    let dir = scratch("relaunch");
    let counters = Counters::new();
    let first = mount_kept(b"world", Some(&dir), [64, 64], 1.0, &counters);
    assert!(!first.is_null());
    until(|| take_record(first)).expect("the first record: the world is ready");
    post(first, "\u{1}origin:wake\u{1}hi");
    let woke = r#"{"_origin":"wake","presented":true,"taps":0,"messages":1}"#;
    assert_eq!(record_reaching_c(first, woke).as_deref(), Some(woke));
    unsafe { exact_world_set_suspended(first, true) };
    let on_suspend = until(|| {
        std::fs::read(dir.join("world.save"))
            .ok()
            .filter(|bytes| is_envelope(bytes))
    })
    .expect("suspending writes the save to disk while the first handle is still alive");
    assert!(is_envelope(&on_suspend));
    post(first, "\u{1}origin:tool\u{1}later");
    unsafe { exact_world_close(first) };
    assert!(counters.released(), "the first world's thread ended");
    let on_disk = std::fs::read(dir.join("world.save")).expect("the save is on disk");
    assert!(is_envelope(&on_disk));

    let again = Counters::new();
    let second = mount_kept(b"world", Some(&dir), [64, 64], 1.0, &again);
    assert!(!second.is_null());
    let restored = r#"{"_origin":"wake","presented":true,"taps":0,"messages":2}"#;
    assert_eq!(
        record_reaching_c(second, restored).as_deref(),
        Some(restored)
    );
    unsafe { exact_world_close(second) };
    assert!(again.released());
    assert!(!dir.join("world.aside").exists(), "nothing was set aside");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Two distinct refused saves on disk are both preserved in separate set-aside
/// files, and a fresh world replaces `world.save` only after preserving them.
#[test]
fn c_abi_two_distinct_refused_saves_are_both_preserved_aside() {
    let dir = scratch("aside");
    std::fs::create_dir_all(&dir).unwrap();
    for (round, payload) in [(0, b"junk-a".as_slice()), (1, b"junk-b".as_slice())] {
        std::fs::write(dir.join("world.save"), payload).unwrap();
        let counters = Counters::new();
        let handle = mount_kept(b"world", Some(&dir), [64, 64], 1.0, &counters);
        assert!(until(|| take_record(handle)).is_some(), "round {round}");
        unsafe { exact_world_close(handle) };
        assert!(counters.released());
        assert!(is_envelope(&std::fs::read(dir.join("world.save")).unwrap()));
    }
    assert_eq!(std::fs::read(dir.join("world.aside")).unwrap(), b"junk-a");
    assert_eq!(std::fs::read(dir.join("world.aside.2")).unwrap(), b"junk-b");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// If setting a refused save aside fails, the host inhibits replacing
/// `world.save` so the refused bytes remain intact on disk.
#[test]
fn c_abi_failed_set_aside_does_not_overwrite_world_save() {
    let dir = scratch("aside-fail");
    std::fs::create_dir_all(dir.join("world.aside")).unwrap();
    std::fs::write(dir.join("world.save"), b"keep-me").unwrap();
    let counters = Counters::new();
    let handle = mount_kept(b"world", Some(&dir), [64, 64], 1.0, &counters);
    assert!(until(|| take_record(handle)).is_some());
    unsafe { exact_world_close(handle) };
    assert!(counters.released());
    assert_eq!(std::fs::read(dir.join("world.save")).unwrap(), b"keep-me");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Mounting a second handle on a save directory already held by a live handle
/// refuses without blocking and releases its context cleanly when closed while
/// the first handle stays open.
#[test]
fn c_abi_second_mount_on_locked_directory_refuses_and_releases_cleanly() {
    let dir = scratch("locked");
    let first_counters = Counters::new();
    let first = mount_kept(b"world", Some(&dir), [64, 64], 1.0, &first_counters);
    assert!(!first.is_null());
    assert!(until(|| take_record(first)).is_some());

    let second_counters = Counters::new();
    let second = mount_kept(b"world", Some(&dir), [64, 64], 1.0, &second_counters);
    assert!(!second.is_null());
    assert!(until(|| unsafe { exact_world_ended(second) }.then_some(())).is_some());
    let reason = take_refusal(second, 512).expect("busy refusal reported");
    assert!(
        reason.contains("already locked") && reason.contains("fix:"),
        "{reason}"
    );
    unsafe { exact_world_close(second) };
    assert!(
        second_counters.released(),
        "second handle released its context while first stayed open"
    );

    post(first, "still-alive");
    assert!(record_reaching_c(first, r#"{"presented":true,"taps":0,"messages":1}"#,).is_some());
    unsafe { exact_world_close(first) };
    assert!(first_counters.released());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn refuses(
    _args: &str,
    _kept: Option<&[u8]>,
    _at: WallTime,
    _sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    thread::sleep(Duration::from_millis(50));
    Err(Refusal("no garden to grow; fix: plant one".into()))
}

fn take_refusal(handle: *mut ExactWorldHandle, cap: usize) -> Option<String> {
    let mut buf = vec![0u8; cap];
    let n = unsafe { exact_world_take_refusal(handle, buf.as_mut_ptr(), buf.len()) };
    (n > 0).then(|| String::from_utf8(buf[..n].to_vec()).unwrap())
}

/// A constructor that refuses after the mount returned ends the world: the
/// view is woken, reads that it ended and why, and closes the handle.
#[test]
fn c_abi_a_refusal_after_the_mount_returned_ends_the_world_with_its_reason() {
    let table = [WorldRow {
        surface: "refused",
        make: refuses,
    }];
    let counters = Counters::new();
    let handle = unsafe {
        mount_in(
            &table,
            Some("refused"),
            None,
            std::ptr::null_mut(),
            [64, 64],
            1.0,
            counters.context(),
            Some(on_signal),
            Some(on_release),
        )
    };
    assert!(
        !handle.is_null(),
        "the mount returns before the constructor runs"
    );
    assert!(!unsafe { exact_world_ended(handle) });
    assert!(until(|| unsafe { exact_world_ended(handle) }.then_some(())).is_some());
    assert!(
        counters.signals.load(Ordering::SeqCst) >= 1,
        "the view was woken"
    );
    assert_eq!(take_refusal(handle, 9).as_deref(), Some("no garden"));
    assert_eq!(
        take_refusal(handle, 256),
        None,
        "each refusal is taken once"
    );
    unsafe { exact_world_close(handle) };
    assert!(counters.released());
}

/// A game whose tick intentionally overflows under `overflow-checks = true` / panics,
/// exercising frame-thread panic containment and optional per-session fault-sink
/// forwarding (LLP 1221.000 D3.3, LLP 1209.004 D1).
struct PanickingTickGame;

impl exact_game_core::Game for PanickingTickGame {
    type Args = u32;
    fn registration() -> exact_game_core::Registration {
        exact_game_core::Registration::new()
    }
    fn setup(_: &mut exact_game_core::World, _: &u32) {}
    fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &u32) {
        panic!("seeded tick overflow panic");
    }
}

struct EmptySurface;
impl WorldSurface for EmptySurface {
    fn command_topic(&self) -> &str {
        "cmd"
    }
    fn record(&mut self, _: &exact_game_core::Sim) -> Option<String> {
        None
    }
}

struct PanickingFrameWorld;
impl exact_game_host::World<AppleDeviceEvent> for PanickingFrameWorld {
    fn shaders(
        &mut self,
        _: exact_game_host::Format,
        _: u32,
        _: &mut exact_game_host::RegisterBundle<'_>,
    ) -> Result<(), Refusal> {
        Ok(())
    }
    fn view(&mut self, facts: exact_game_host::ViewFacts) -> Result<[u32; 2], Refusal> {
        facts.pixels()
    }
    fn admit(&mut self, _: exact_game_host::Input<'_, AppleDeviceEvent>) -> Result<(), Refusal> {
        Ok(())
    }
    fn frame(
        &mut self,
        _: exact_game_host::FrameClock,
        _: &mut exact_game_host::Frame,
    ) -> Result<exact_game_host::FrameAnswer, exact_game_host::Failed> {
        panic!("seeded mid-frame host panic");
    }
    fn record(&mut self, _: &mut String) -> Result<exact_game_host::RecordAnswer, Refusal> {
        Ok(exact_game_host::RecordAnswer::default())
    }
    fn replies(&mut self, _: &[exact_game_host::Reply]) {}
    fn state(&mut self, _: exact_game_host::Event, _: WallTime) -> Result<(), Refusal> {
        Ok(())
    }
    fn pressure(&mut self, _: exact_game_host::Level, _: exact_game_host::Level) {}
    fn save(&mut self, _: WallTime) -> Result<Vec<u8>, Refusal> {
        Ok(vec![])
    }
}

fn panicking_frame_make(
    _: &str,
    _: Option<&[u8]>,
    _: WallTime,
    _: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    Ok(Made::Ready {
        world: Box::new(PanickingFrameWorld),
        occupancy: exact_game_host::Occupancy::default(),
    })
}

fn panicking_tick_make(
    _: &str,
    kept: Option<&[u8]>,
    at: WallTime,
    sides: Sides,
) -> Result<Made<AppleDeviceEvent>, Refusal> {
    exact_apple_world::HostedWorld::make::<PanickingTickGame>(
        0u32,
        1,
        exact_game_core::Identity {
            logic: 0xdead_0001,
            content: 0,
        },
        EmptySurface,
        sides,
        kept,
        at,
    )
}

#[test]
fn panicking_tick_ends_world_reports_refusal_and_notifies_fault_sink() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wake_count);
    let faults = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let f = Arc::clone(&faults);
    let sides = Sides::new(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }))
    .with_fault_sink(Arc::new(move |why| {
        f.lock().unwrap().push(why.to_string());
    }));
    let row = WorldRow {
        surface: "panic-tick",
        make: panicking_tick_make,
    };
    let session = WorldSession::start_row_with(
        &row,
        AppleWindow::Headless,
        exact_game_host::ViewFacts {
            points: [64.0, 64.0],
            scale: 1.0,
            safe: [0.0; 4],
        },
        sides,
        None,
    )
    .unwrap();
    assert!(
        until(|| session.ended().then_some(())).is_some(),
        "frame thread must end cleanly after tick panic"
    );
    let refusal = session.take_refusal().expect("panic refusal must surface");
    assert!(
        refusal.0.contains("seeded tick overflow panic"),
        "unexpected refusal: {}",
        refusal.0
    );
    assert!(wake_count.load(Ordering::SeqCst) >= 1);
    let recorded = faults.lock().unwrap();
    assert_eq!(
        recorded.len(),
        1,
        "terminal fault sink must fire exactly once: {recorded:?}"
    );
    assert!(
        recorded[0].contains("seeded tick overflow panic"),
        "fault sink must receive terminal panic refusal: {recorded:?}"
    );
    session.close();
}

#[test]
fn panicking_frame_retires_mount_and_keeps_host_alive() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wake_count);
    let row = WorldRow {
        surface: "panic-frame",
        make: panicking_frame_make,
    };
    let session = WorldSession::start_row_with(
        &row,
        AppleWindow::Headless,
        exact_game_host::ViewFacts {
            points: [64.0, 64.0],
            scale: 1.0,
            safe: [0.0; 4],
        },
        Sides::new(Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        })),
        None,
    )
    .unwrap();
    assert!(
        until(|| session.ended().then_some(())).is_some(),
        "frame thread must mark ended after mid-frame panic"
    );
    let refusal = session.take_refusal().expect("mid-frame panic refusal");
    assert!(
        refusal.0.contains("seeded mid-frame host panic"),
        "unexpected refusal: {}",
        refusal.0
    );
    assert!(wake_count.load(Ordering::SeqCst) >= 1);
    session.close();
}
