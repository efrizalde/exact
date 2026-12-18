//! Regression tests for `WorkerSession` inputs, network transport, kept state, and timer wakes.
use super::*;
use exact_scene::{Acknowledgement, Metrics, Revision, Target};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

unsafe extern "C" fn measure_fixed(
    bytes: *const u8,
    len: usize,
    size: f32,
    _width: f32,
    out: *mut Metrics,
) {
    let text = if len == 0 {
        ""
    } else {
        std::str::from_utf8(slice::from_raw_parts(bytes, len)).unwrap_or("")
    };
    *out = Metrics {
        width: text.chars().count() as f32 * size * 0.5,
        height: size * 1.2,
        baseline: size * 0.8,
    };
}

unsafe fn grid_worker(plan: &[u8], id: u64, font: f32) -> *mut c_void {
    exact_worker_create_inputs(
        plan.as_ptr(),
        plan.len(),
        id,
        390.,
        700.,
        font,
        Some(measure_fixed),
        ptr::null_mut(),
    )
}

#[test]
fn quiet_key_completion_only_wakes_a_registered_waiter() {
    let mut keys = mac::KeyCompletion::default();
    assert!(!keys.finish(1));
    assert!(!keys.needs_wake(1));

    assert!(keys.needs_wake(2));
    assert!(keys.finish(2));
    // A third key cannot pass the pending AppKit callback.
    assert!(keys.needs_wake(2));

    // A canceled request may complete while a new window turn has a waiter.
    assert!(keys.needs_wake(3));
    assert!(!keys.finish(2));
    assert!(keys.finish(3));
    assert!(!keys.finish(4));
    assert!(!keys.needs_wake(4));
}

#[test]
fn only_the_matching_shown_frame_releases_its_reveal_once() {
    let mut view = mac::Projection::default();
    let a = Acknowledgement::new(4, 9, 1);
    let b = Acknowledgement::new(4, 10, 1);
    view.stage_reveals(a, vec![(48, 7), (16, 8)]);
    assert!(view.take_reveals(a).is_empty());
    view.take();
    // The worker can prepare a later frame before AppKit runs its commands.
    view.stage_reveals(b, vec![(16, 12)]);
    assert!(view.take_reveals(b).is_empty());
    assert!(view.take_reveals(Acknowledgement::new(4, 9, 2)).is_empty());
    assert_eq!(view.take_reveals(a), [(48, 7), (16, 8)]);
    assert!(view.take_reveals(a).is_empty());
    view.take();
    // Refusal skips the drain. A replacement frame discards those effects.
    view.take();
    assert!(view.take_reveals(b).is_empty());
}

struct WakeFlag {
    count: Mutex<usize>,
    cv: Condvar,
}

impl WakeFlag {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            count: Mutex::new(0),
            cv: Condvar::new(),
        })
    }

    fn wait_for_increment(&self, prev: usize, timeout: Duration) -> usize {
        let mut guard = self.count.lock().unwrap();
        let deadline = Instant::now() + timeout;
        while *guard == prev {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (g, res) = self.cv.wait_timeout(guard, deadline - now).unwrap();
            guard = g;
            if res.timed_out() {
                break;
            }
        }
        *guard
    }
}

unsafe extern "C" fn wake_cb(ctx: *mut c_void) {
    let flag = &*(ctx as *const WakeFlag);
    let mut c = flag.count.lock().unwrap();
    *c += 1;
    flag.cv.notify_all();
}

unsafe extern "C" fn drop_wake_cb(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const WakeFlag));
}

unsafe fn attach_wake(session: *mut c_void) -> Arc<WakeFlag> {
    let flag = WakeFlag::new();
    let ptr = Arc::into_raw(flag.clone()) as *mut c_void;
    exact_worker_set_wake(session, ptr, Some(wake_cb), Some(drop_wake_cb));
    flag
}

unsafe fn take_unsettled(session: *mut c_void, wake: &WakeFlag) -> Box<Revision> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let prev = *wake.count.lock().unwrap();
        let raw = exact_worker_take(session);
        if !raw.is_null() {
            return Box::from_raw(raw.cast::<Revision>());
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for worker revision"
        );
        wake.wait_for_increment(prev, Duration::from_millis(50));
    }
}

fn receipt(rev: &Revision) -> Acknowledgement {
    let h = &rev.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

unsafe fn wait_revision(session: *mut c_void, wake: &WakeFlag) -> Box<Revision> {
    let rev = take_unsettled(session, wake);
    assert!(exact_worker_acknowledge(session, &receipt(&rev)));
    rev
}

#[test]
fn refusing_a_whole_frame_waits_for_new_input_and_recovers() {
    let bytes = contract::compile("component App:\n  view:\n    text \"Hello\" width=\"100%\"\n")
        .unwrap()
        .encode();
    unsafe {
        let s = grid_worker(&bytes, 10, 16.);
        let wake = attach_wake(s);
        let rev = take_unsettled(s, &wake);
        assert_ne!(rev.header.whole, 0);
        assert!(exact_worker_refuse(s, &receipt(&rev)));
        // Wait for the refusal and its publication without relying on a timer.
        let barrier = || {
            (&*s.cast::<WorkerSession>())
                .worker
                .as_ref()
                .unwrap()
                .turns(0)
                .unwrap();
        };
        barrier();
        barrier();
        assert!(
            exact_worker_take(s).is_null(),
            "reissued a rejected whole frame"
        );
        let resize = |width| {
            (&*s.cast::<WorkerSession>())
                .worker
                .as_ref()
                .unwrap()
                .resize(Viewport {
                    width,
                    height: 700.,
                    font: 16.,
                })
                .unwrap();
        };
        resize(410.);
        let repaired = wait_revision(s, &wake);
        assert_ne!(repaired.header.whole, 0);
        resize(440.);
        let delta = take_unsettled(s, &wake);
        assert_eq!(delta.header.whole, 0);
        assert!(exact_worker_refuse(s, &receipt(&delta)));
        assert_ne!(wait_revision(s, &wake).header.whole, 0);
        exact_worker_free(s);
    }
}

fn revision_texts(rev: &Revision) -> Vec<String> {
    rev.texts
        .iter()
        .map(|t| {
            let start = t.text_offset as usize;
            let end = start + t.text_count as usize;
            std::str::from_utf8(&rev.utf8[start..end])
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn worker_wakes_for_committed_haptics_without_a_revision() {
    check_haptic_wake(false);
}

#[test]
fn worker_wakes_once_for_a_revision_with_haptics() {
    check_haptic_wake(true);
}

fn check_haptic_wake(redraw: bool) {
    extern "C" fn record(context: *mut c_void, code: u8) {
        unsafe { (*context.cast::<Vec<u8>>()).push(code) }
    }
    let change = if redraw { "    count = count + 1" } else { "" };
    let plan = contract::compile(&format!(
        r#"component App:
  state count = 0
  action confirm:
    haptic("selection")
    haptic("success")
{change}
  view:
    column:
      button "Tap" press=confirm
      text count
"#
    ))
    .unwrap()
    .encode();
    unsafe {
        let session = grid_worker(&plan, 104, 17.0);
        let wake = attach_wake(session);
        let first = wait_revision(session, &wake);
        let button = first
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .unwrap();
        let target = Target::new(first.header.revision, button.node, button.generation);
        // Fence the initial acknowledgement and each press before counting callbacks.
        let fence = || {
            let session = &*session.cast::<WorkerSession>();
            session.worker.as_ref().unwrap().turns(0).unwrap();
        };
        fence();
        let seen = *wake.count.lock().unwrap();
        let mut cues = Vec::<u8>::new();
        let context = ptr::from_mut(&mut cues).cast();
        let mut queued = false;
        assert!(exact_worker_press(
            session,
            &target,
            ptr::null(),
            &mut queued
        ));
        assert!(queued);
        assert!(wake.wait_for_increment(seen, Duration::from_secs(5)) > seen);
        fence();
        assert_eq!(*wake.count.lock().unwrap(), seen + 1);
        let revision = exact_worker_take(session);
        assert_eq!(!revision.is_null(), redraw);
        if redraw {
            drop(Box::from_raw(revision.cast::<Revision>()));
        }
        exact_worker_take_haptics(session, context, Some(record));
        exact_worker_take_haptics(session, context, Some(record));
        let kinds: Vec<_> = cues
            .into_iter()
            .map(|i| exact_plan::HAPTIC_KINDS[i as usize])
            .collect();
        assert_eq!(kinds, ["selection", "success"]);
        exact_worker_free(session);
    }
}

#[test]
fn worker_delivers_press_and_text_inputs_with_shown_identity() {
    let plan = contract::compile(
        r#"component App:
  state count = 0
  state query = "hi"
  action inc:
    count = count + 1
  action edit(v: string):
    query = v
  view:
    column:
      button press=inc:
        text "Tap"
      text `count:${count}`
      input value=query input=edit aria-label="Query"
      text `q:${query}`
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let session = grid_worker(&plan, 101, 17.0);
        let wake = attach_wake(session);
        let rev1 = wait_revision(session, &wake);
        let id_ptr = exact_worker_shown_identity(session);
        assert!(!id_ptr.is_null());

        let btn = rev1
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .expect("button node");
        let btn_target = Target {
            revision: rev1.header.revision,
            node: btn.node,
            generation: btn.generation,
        };
        let mut queued = false;
        assert!(exact_worker_press(
            session,
            &btn_target,
            id_ptr,
            &mut queued
        ));
        assert!(queued);
        let rev2 = wait_revision(session, &wake);
        assert!(
            revision_texts(&rev2).iter().any(|t| t == "count:1"),
            "press must increment count, got {:?}",
            revision_texts(&rev2)
        );

        let field = rev1
            .nodes
            .iter()
            .find(|n| n.kind == exact_scene::Kind::Field as u32)
            .expect("input node");
        let field_target = Target {
            revision: rev2.header.revision,
            node: field.node,
            generation: field.generation,
        };
        let mut text_queued = false;
        let payload = b"hello";
        assert!(exact_worker_text(
            session,
            &field_target,
            id_ptr,
            payload.as_ptr(),
            payload.len(),
            &mut text_queued,
        ));
        assert!(text_queued);
        assert!(!exact_worker_settled(session, true));
        assert!(!exact_worker_settled(session, false));
        assert!(!exact_worker_field_settled(
            session,
            field.node,
            field.generation
        ));
        assert!(exact_worker_field_settled(
            session,
            field.node,
            field.generation + 1
        ));
        let rev3 = wait_revision(session, &wake);
        assert!(exact_worker_field_settled(
            session,
            field.node,
            field.generation
        ));
        assert!(
            revision_texts(&rev3).iter().any(|t| t == "q:hello"),
            "text edit must update state, got {:?}",
            revision_texts(&rev3)
        );

        // Clearing the field with (null, 0) must also succeed.
        let field_target_clear = Target {
            revision: rev3.header.revision,
            node: field.node,
            generation: field.generation,
        };
        assert!(exact_worker_text(
            session,
            &field_target_clear,
            id_ptr,
            ptr::null(),
            0,
            &mut text_queued,
        ));
        assert!(text_queued);
        let rev4 = wait_revision(session, &wake);
        assert!(
            revision_texts(&rev4).iter().any(|t| t == "q:"),
            "clearing text must update state, got {:?}",
            revision_texts(&rev4)
        );

        crate::captured::exact_shown_identity_release(id_ptr);
        exact_worker_free(session);
    }
}

#[test]
fn worker_carrier_polls_delivers_and_persists_kept_answers() {
    let plan = contract::compile(
        r#"type Item = {
  title: string,
}

source fetchItem() -> Item:
  url "https://api.example/items"

component App:
  resource item = fetchItem() as shape Item else empty() keep
  view:
    column:
      text (item.title == "" ? "loading" : item.title)
"#,
    )
    .unwrap()
    .encode();

    struct PollState {
        started: Vec<*mut c_void>,
        aborted: Vec<u64>,
    }
    extern "C" fn on_start(ctx: *mut c_void, req: *mut c_void) {
        let state = unsafe { &mut *(ctx as *mut PollState) };
        state.started.push(req);
    }
    extern "C" fn on_abort(ctx: *mut c_void, ticket: u64) {
        let state = unsafe { &mut *(ctx as *mut PollState) };
        state.aborted.push(ticket);
    }

    unsafe {
        let session = grid_worker(&plan, 102, 17.0);
        let wake = attach_wake(session);
        let _rev1 = wait_revision(session, &wake);

        let mut poll = PollState {
            started: Vec::new(),
            aborted: Vec::new(),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while poll.started.is_empty() && Instant::now() < deadline {
            exact_worker_carrier_poll(
                session,
                (&mut poll as *mut PollState).cast(),
                on_start,
                on_abort,
            );
            if poll.started.is_empty() {
                std::thread::yield_now();
            }
        }
        assert_eq!(poll.started.len(), 1, "worker must emit HTTP fetch work");
        let req = poll.started.pop().unwrap();
        // Both publications can reach the main loop before it polls the carrier.
        let mut cancelled = (&*req.cast::<Work<WorkerCapability>>()).clone();
        cancelled.capability.ticket += 1;
        let ticket = cancelled.capability.ticket;
        let state = &mut *session.cast::<WorkerSession>();
        let mut answered = cancelled.capability.clone();
        answered.ticket = ticket + 2;
        state.pending_replies.push_back((
            answered,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: vec![],
            },
        ));
        state.work_queue.push_back(cancelled);
        state.receive_requests(vec![], vec![ticket, ticket + 1, ticket + 2]);
        assert!(state.pending_replies.is_empty());
        exact_worker_carrier_poll(
            session,
            (&mut poll as *mut PollState).cast(),
            on_start,
            on_abort,
        );
        assert!(
            poll.started.is_empty(),
            "cancelled work must never reach the wire"
        );
        assert_eq!(poll.aborted, [ticket + 1]);
        let mut url_len = 0;
        let url_ptr = exact_worker_carrier_url(req, &mut url_len);
        let url = std::str::from_utf8(slice::from_raw_parts(url_ptr, url_len)).unwrap();
        assert_eq!(url, "https://api.example/items");

        let reply = crate::transport::exact_carrier_response(200);
        let body = br#"{"title":"from-network"}"#;
        crate::transport::exact_carrier_body(reply, body.as_ptr(), body.len());
        let mut v_len = 0;
        let v_ptr = exact_worker_carrier_deliver(session, req, reply, &mut v_len);
        let verdict = std::str::from_utf8(slice::from_raw_parts(v_ptr, v_len)).unwrap();
        assert_eq!(verdict, "Accepted");
        exact_worker_carrier_release(req);

        let rev2 = wait_revision(session, &wake);
        assert!(
            revision_texts(&rev2).iter().any(|t| t == "from-network"),
            "delivered reply must render, got {:?}",
            revision_texts(&rev2)
        );

        let mut kept_len = 0;
        let kept_ptr = exact_worker_carrier_take_kept(session, &mut kept_len);
        assert!(
            !kept_ptr.is_null() && kept_len > 0,
            "keep resource must yield kept bytes"
        );
        let kept_copy = slice::from_raw_parts(kept_ptr, kept_len).to_vec();
        crate::transport::exact_carrier_free_bytes(kept_ptr.cast_mut(), kept_len);
        exact_worker_free(session);

        // Reopen a fresh worker seeded with the persisted kept bytes.
        let non_null_deferred = std::ptr::dangling_mut::<c_void>();
        let session2 = exact_worker_create_inputs(
            plan.as_ptr(),
            plan.len(),
            103,
            390.0,
            700.0,
            17.0,
            Some(measure_fixed),
            non_null_deferred,
        );
        let wake2 = attach_wake(session2);
        let root = b"/";
        assert!(exact_worker_carrier_open_kept(
            session2,
            root.as_ptr(),
            root.len(),
            kept_copy.as_ptr(),
            kept_copy.len(),
        ));
        let rev_seeded = wait_revision(session2, &wake2);
        assert!(
            revision_texts(&rev_seeded)
                .iter()
                .any(|t| t == "from-network"),
            "seeded kept bytes must render immediately on reopen, got {:?}",
            revision_texts(&rev_seeded)
        );
        exact_worker_free(session2);
    }
}

#[test]
fn refused_worker_signal_leaves_no_payload_for_the_next_turn() {
    let mut pending = VecDeque::from([1]);
    assert_eq!(
        admit_signal(&mut pending, 2, || Err(Verdict::QueueFull)),
        Err(Verdict::QueueFull)
    );
    assert!(admit_signal(&mut pending, 3, || Ok(7)).is_ok());
    assert_eq!(pending, [1, 3]);
}

#[test]
fn worker_timer_wake_survives_epoch_alignment_and_concurrent_events() {
    let plan = contract::compile(
        r#"component App:
  state ticks = 0
  state taps = 0
  state armed = false
  action arm:
    armed = true
  action tap:
    taps = taps + 1
  action tick:
    ticks = ticks + 1
  task poll when armed:
    every(100, tick)
  view:
    column:
      button press=arm:
        text "Arm"
      button press=tap:
        text "Tap"
      text `ticks:${ticks} taps:${taps}`
"#,
    )
    .unwrap()
    .encode();

    static HOST_MS: AtomicUsize = AtomicUsize::new(50_000);
    unsafe extern "C" fn host_clock_ms() -> f64 {
        HOST_MS.load(Ordering::Relaxed) as f64
    }

    unsafe {
        let session = grid_worker(&plan, 104, 17.0);
        let wake = attach_wake(session);
        let rev1 = wait_revision(session, &wake);
        assert!(exact_worker_live_clock(session, host_clock_ms));
        let id_ptr = exact_worker_shown_identity(session);
        assert!(!id_ptr.is_null());

        let buttons: Vec<_> = rev1
            .nodes
            .iter()
            .filter(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .collect();
        assert_eq!(buttons.len(), 2);
        let arm_btn = buttons[0];
        let tap_btn = buttons[1];

        let mut queued = false;
        let arm_target = Target {
            revision: rev1.header.revision,
            node: arm_btn.node,
            generation: arm_btn.generation,
        };
        // Hold the worker inside the no-scene wake so the tap and timer
        // remain queued while main asks what to schedule next.
        let meta = (*session.cast::<WorkerSession>()).meta.clone();
        let hold = wake.count.lock().unwrap();
        let before = *hold;
        assert!(exact_worker_press(
            session,
            &arm_target,
            id_ptr,
            &mut queued
        ));
        let (guard, _) = meta
            .1
            .wait_timeout_while(meta.0.lock().unwrap(), Duration::from_secs(5), |m| {
                m.armed_deadline.is_none()
            })
            .unwrap();
        drop(guard);
        let (mut when, mut leeway) = (0.0, 0.0);
        let mut arm_ptr: *mut ArmedDeadline = ptr::null_mut();
        assert!(exact_worker_deadline(
            session,
            host_clock_ms(),
            &mut when,
            &mut leeway,
            &mut arm_ptr,
        ));
        assert!(
            !arm_ptr.is_null(),
            "no-revision arm turn must publish armed_deadline"
        );
        assert!(
            when >= 50_050.0 && when <= 50_200.0,
            "deadline must align with host clock epoch (~50_100 ms), got {when}"
        );

        // Queue a tap BEFORE firing the wake so an unrelated event runs ahead of the wake;
        // pending_signals must not be stolen by the tap event.
        let tap_target = Target {
            revision: rev1.header.revision,
            node: tap_btn.node,
            generation: tap_btn.generation,
        };
        assert!(exact_worker_press(
            session,
            &tap_target,
            id_ptr,
            &mut queued
        ));

        let wake_at = (when + 20.0).ceil();
        HOST_MS.store(wake_at as usize, Ordering::Relaxed);
        let fire = |arm| {
            let mut queued = false;
            assert!(exact_worker_wake(session, arm, wake_at, &mut queued));
            assert!(queued);
        };
        fire(arm_ptr);
        let duplicate = exact_worker_deadline(
            session,
            wake_at,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        drop(hold);
        assert!(
            !duplicate,
            "an admitted timer must not be armed again behind the tap"
        );
        assert!(wake.wait_for_increment(before, Duration::from_secs(5)) > before);

        let rev = wait_revision(session, &wake);
        let texts = revision_texts(&rev);
        if texts.iter().any(|text| text == "ticks:0 taps:1") {
            // A tap committed before the clock advanced retires the old arm even
            // when the deadline stays put. Rearm on that revision as the host does.
            let mut next = ptr::null_mut();
            let mut at = 0.0;
            assert!(exact_worker_deadline(
                session,
                wake_at,
                &mut at,
                &mut leeway,
                &mut next,
            ));
            assert_eq!(at, when);
            assert!(!crate::captured::exact_armed_deadline_same(arm_ptr, next));
            fire(next);
            crate::captured::exact_armed_deadline_release(next);
        }
        crate::captured::exact_armed_deadline_release(arm_ptr);
        if !texts.iter().any(|text| text == "ticks:1 taps:1") {
            let next = wait_revision(session, &wake);
            assert!(revision_texts(&next)
                .iter()
                .any(|text| text == "ticks:1 taps:1"));
        }
        let mut err_len = 0;
        let err_ptr = exact_worker_error(session, &mut err_len);
        let err = std::str::from_utf8(slice::from_raw_parts(err_ptr, err_len)).unwrap();
        assert!(err.is_empty(), "expected no worker error, got: {err}");

        crate::captured::exact_shown_identity_release(id_ptr);
        exact_worker_free(session);
    }
}

#[test]
fn mac_fonts_release_on_rejection_and_after_worker_measurement() {
    use std::sync::mpsc::{channel, Sender};
    use std::thread::{current, ThreadId};

    type Events = Sender<(&'static str, ThreadId)>;
    unsafe extern "C" fn release(ctx: *mut c_void) {
        let sender = Box::from_raw(ctx.cast::<Events>());
        let _ = sender.send(("drop", current().id()));
    }
    unsafe extern "C" fn measure(
        ctx: *mut c_void,
        _: *const exact_scene::MeasureRun,
        _: usize,
        _: *const exact_scene::MeasureParagraph,
        _: *const u8,
        _: usize,
        _: f32,
        out: *mut Metrics,
    ) {
        let _ = (*ctx.cast::<Events>()).send(("measure", current().id()));
        *out = Metrics {
            width: 80.,
            height: 20.,
            baseline: 16.,
        };
    }
    let bytes = contract::compile("component App:\n  view:\n    text \"Hello\"\n")
        .unwrap()
        .encode();
    for plan in [&[][..], &bytes[..]] {
        let (tx, rx) = channel::<(&'static str, ThreadId)>();
        let session = unsafe {
            exact_worker_create_mac_fonts(
                plan.as_ptr(),
                plan.len(),
                1,
                320.,
                480.,
                13.,
                Box::into_raw(Box::new(tx)).cast(),
                release,
                measure,
                ptr::null_mut(),
            )
        };
        let (first, owner) = rx.recv_timeout(Duration::from_secs(4)).unwrap();
        unsafe { exact_worker_free(session) };
        if plan.is_empty() {
            assert_eq!((first, owner), ("drop", current().id()));
        } else {
            assert_eq!(first, "measure");
            assert_ne!(owner, current().id());
            loop {
                let (event, thread) = rx.recv_timeout(Duration::from_secs(4)).unwrap();
                assert_eq!(thread, owner);
                if event == "drop" {
                    break;
                }
            }
        }
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }
}

#[test]
fn worker_session_drop_joins_thread_synchronizes_wake_and_avoids_busy_spin() {
    use std::sync::atomic::AtomicBool;

    let plan = contract::compile(
        r#"component App:
  state count = 0
  action inc:
    count = count + 1
  view:
    box:
      button press=inc:
        text "Go"
      text `${count}`
"#,
    )
    .unwrap();
    let bytes = plan.encode();

    struct DropTrack {
        wakes: AtomicUsize,
        dropped: AtomicBool,
        uaf_detected: AtomicBool,
    }
    unsafe extern "C" fn track_wake(ctx: *mut c_void) {
        let t = &*(ctx as *const DropTrack);
        if t.dropped.load(Ordering::SeqCst) {
            t.uaf_detected.store(true, Ordering::SeqCst);
        }
        t.wakes.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn track_drop(ctx: *mut c_void) {
        let arc = Arc::from_raw(ctx as *const DropTrack);
        arc.dropped.store(true, Ordering::SeqCst);
    }

    let tracker = Arc::new(DropTrack {
        wakes: AtomicUsize::new(0),
        dropped: AtomicBool::new(false),
        uaf_detected: AtomicBool::new(false),
    });

    unsafe {
        let session = exact_worker_create_inputs(
            bytes.as_ptr(),
            bytes.len(),
            77,
            390.0,
            844.0,
            16.0,
            Some(measure_fixed),
            ptr::null_mut(),
        );
        assert!(!session.is_null());
        exact_worker_set_wake(
            session,
            Arc::into_raw(tracker.clone()) as *mut c_void,
            Some(track_wake),
            Some(track_drop),
        );

        // Wait for initial revision, then acknowledge so publish_seq advances with no revision.
        let ws = &mut *session.cast::<WorkerSession>();
        let rev = ws
            .take_waiting_ms(2_000)
            .expect("initial revision published");
        let ack = Acknowledgement {
            session: rev.header.session,
            revision: rev.header.revision,
            generation: rev.header.generation,
        };
        assert!(exact_worker_acknowledge(session, &ack));

        // Bump publish_seq while no revision is queued: `take_waiting_ms` must block on the
        // condvar rather than busy-spinning on `publish_seq != start_seq`.
        {
            let mut m = ws.meta.0.lock().unwrap();
            m.publish_seq = m.publish_seq.wrapping_add(1);
        }
        let start = Instant::now();
        let none = ws.take_waiting_ms(15);
        assert!(none.is_none());
        assert!(start.elapsed() >= Duration::from_millis(10));

        // Dropping the session joins the worker thread before releasing the wake context, so
        // no wake callback can execute after `track_drop`.
        exact_worker_free(session);
    }
    assert!(
        tracker.dropped.load(Ordering::SeqCst),
        "drop_fn must run when WorkerSession is freed"
    );
    assert!(
        !tracker.uaf_detected.load(Ordering::SeqCst),
        "wake callback must never observe a dropped context"
    );
}

#[test]
fn carrier_open_kept_strips_per_app_url_scheme() {
    let plan = contract::compile(
        r#"routes nav:
  home "/" Home
  search "/search" Search

component App:
  view:
    box:
      outlet nav

component Home:
  view:
    text "Home"

component Search:
  view:
    text "Search"
"#,
    )
    .unwrap();
    let bytes = plan.encode();
    let kept: &[u8] = &[];
    extern "C" {
        fn exact_clock_shown_create(
            bytes: *const u8,
            len: usize,
            id: u64,
            w: f32,
            h: f32,
            font: f32,
            measure: Option<Measure>,
            links: *mut c_void,
        ) -> *mut c_void;
        fn exact_clock_shown_carrier_open_kept(
            raw: *mut c_void,
            url: *const u8,
            url_len: usize,
            kept: *const u8,
            kept_len: usize,
        ) -> bool;
        fn exact_clock_shown_url(raw: *mut c_void, len: *mut usize) -> *const u8;
        fn exact_clock_shown_free(raw: *mut c_void);
    }
    unsafe {
        let links = crate::captured::exact_links_create_deferred();
        let session = exact_clock_shown_create(
            bytes.as_ptr(),
            bytes.len(),
            88,
            390.0,
            844.0,
            16.0,
            Some(measure_fixed),
            links,
        );
        assert!(!session.is_null());
        let url = b"exact3-shop:///search";
        let opened = exact_clock_shown_carrier_open_kept(
            session,
            url.as_ptr(),
            url.len(),
            kept.as_ptr(),
            kept.len(),
        );
        assert!(
            opened,
            "carrier_open_kept must strip exact3-<slug>:// scheme"
        );
        let mut len = 0usize;
        let ptr = exact_clock_shown_url(session, &mut len);
        let resolved = std::str::from_utf8(slice::from_raw_parts(ptr, len)).unwrap();
        assert_eq!(resolved, "/search");
        exact_clock_shown_free(session);
    }
}

#[test]
fn published_identifiers_come_from_the_taken_worker_revision() {
    extern "C" fn receive(ctx: *mut c_void, _slot: u32, id: u32, bytes: *const u8, len: usize) {
        if !bytes.is_null() {
            let output = unsafe { &mut *ctx.cast::<Vec<(u32, String)>>() };
            let text = unsafe { slice::from_raw_parts(bytes, len) };
            output.push((id, String::from_utf8_lossy(text).into_owned()));
        }
    }
    let bytes = contract::compile("component App:\n  view:\n    text \"Hello\" testId=\"ready\"\n")
        .unwrap()
        .encode();
    unsafe {
        let s = grid_worker(&bytes, 10, 16.);
        let wake = attach_wake(s);
        let rev = wait_revision(s, &wake);
        {
            let session = &*s.cast::<WorkerSession>();
            let mut meta = session.meta.0.lock().unwrap();
            let frame = meta.appkit.visible.as_ref().unwrap();
            assert!(frame.shown.is_some());
            assert!(frame.quiet.is_empty(), "static text has no scroll interval");
            // A newer, empty frame must not leak into the current projection.
            meta.appkit.pending = Some(Arc::new(mac::Frame::default()));
        }
        let mut names = Vec::<(u32, String)>::new();
        let ctx = ptr::from_mut(&mut names).cast();
        let cursor = exact_worker_identifiers(s, ptr::null_mut(), ctx, receive);
        let initial = std::mem::take(&mut names);
        let cursor = exact_worker_identifiers(s, cursor, ctx, receive);
        exact_apple_session::identifiers::exact_identifier_cursor_free(cursor.cast());
        exact_worker_free(s);
        assert!(initial
            .iter()
            .any(|(id, name)| name == "ready" && rev.nodes.iter().any(|n| n.node == *id)));
        assert!(names.is_empty(), "repeated an unchanged projection");
    }
}

#[test]
fn published_identifiers_follow_names_across_display_updates() {
    extern "C" fn receive(ctx: *mut c_void, _: u32, _: u32, bytes: *const u8, len: usize) {
        let output = unsafe { &mut *ctx.cast::<Vec<String>>() };
        output.push(if bytes.is_null() {
            String::new()
        } else {
            String::from_utf8_lossy(unsafe { slice::from_raw_parts(bytes, len) }).into_owned()
        });
    }
    let plan = contract::compile(
        r#"component App:
  state count = 0
  action inc:
    count = count + 1
  view:
    column:
      button "Next" press=inc testId=(count == 4 ? "" : "next")
      text(count, testId=(count < 2 ? "café" : count == 2 ? "茶" : ""))
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let s = grid_worker(&plan, 10, 16.);
        let wake = attach_wake(s);
        let session = &*s.cast::<WorkerSession>();
        let mut revision = wait_revision(s, &wake);
        let button = revision
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::PRESSABLE != 0)
            .unwrap();
        let (id, generation) = (button.node, button.generation);
        let visible = || {
            let meta = session.meta.0.lock().unwrap();
            meta.appkit.visible.clone().unwrap()
        };
        let first = visible();
        let mut cursor = ptr::null_mut();
        for (i, expected) in [
            vec!["next", "café"],
            vec![],
            vec!["茶"],
            vec![""],
            vec![""],
            vec!["next"],
        ]
        .iter()
        .enumerate()
        {
            if i != 0 {
                session.worker.as_ref().unwrap().turns(0).unwrap();
                let target = Target::new(revision.header.revision, id, generation);
                let mut queued = false;
                assert!(exact_worker_press(s, &target, ptr::null(), &mut queued));
                revision = wait_revision(s, &wake);
            }
            let mut names = Vec::<String>::new();
            let ctx = ptr::from_mut(&mut names).cast();
            cursor = exact_worker_identifiers(s, cursor, ctx, receive);
            assert_eq!(&names, expected);
            if i == 1 {
                let fresh = exact_worker_identifiers(
                    s,
                    ptr::null_mut(),
                    ptr::from_mut(&mut names).cast(),
                    receive,
                );
                exact_apple_session::identifiers::exact_identifier_cursor_free(fresh.cast());
                assert_eq!(names, ["next", "café"]);
                assert!(visible().shares_identifiers(&first));
            }
        }
        exact_apple_session::identifiers::exact_identifier_cursor_free(cursor.cast());
        exact_worker_free(s);
    }
}

#[test]
fn worker_scroll_nodes_follow_replacements_and_flag_changes() {
    use exact_scene::{flag::SCROLLS, Item, Kind, Node, Producer, Tables};

    let mut producer = Producer::new(1, 1).unwrap();
    let mut live = Default::default();
    let mut publish = |items: &[(u32, u32, u32)], whole: bool, expected: &[u32]| {
        if whole {
            producer.refused();
        }
        let tables = Tables {
            roots: items.iter().map(|row| row.0).collect(),
            items: items
                .iter()
                .map(|&(id, generation, flags)| Item {
                    node: Node::new(id, generation, Kind::Box as u32, flags, 0., 0., 100., 100.),
                    children: Vec::new(),
                })
                .collect(),
            ..Tables::default()
        };
        let rev = producer.walked(tables).unwrap().unwrap();
        assert_eq!(rev.header.whole != 0, whole);
        WorkerCore::record_scroll_nodes_from(&mut live, &rev);
        producer.acknowledge(&receipt(&rev)).unwrap();
        assert_eq!(live.iter().copied().collect::<Vec<_>>(), expected);
    };

    let other = (2, 1, SCROLLS);
    publish(&[(1, 1, SCROLLS), other], true, &[1, 2]);
    publish(&[(1, 2, SCROLLS), other], false, &[1, 2]);
    publish(&[(1, 2, 0), other], false, &[2]);
    publish(&[(1, 2, SCROLLS), other], false, &[1, 2]);
    publish(&[other], false, &[2]);
    publish(&[(3, 1, SCROLLS)], true, &[3]);
}

#[test]
fn malformed_range_cannot_replace_pending_worker_scroll() {
    held_scroll(false);
}

#[test]
fn a_full_scroll_queue_is_not_a_session_error() {
    held_scroll(true);
}

fn held_scroll(fill_queue: bool) {
    let bytes = contract::compile(
        r#"component App
  state reading = ""
  action moved(x: number, y: number, e: ScrollEvent)
    reading = `${y}/${e.scrollHeight - e.clientHeight}`
  view
    column width="100%"
      scroll width="100%" height=100 scroll=moved
        column height=180 flex-shrink=0
      text reading
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let raw = grid_worker(&bytes, 7, 16.);
        let wake = attach_wake(raw);
        let first = wait_revision(raw, &wake);
        let node = first
            .nodes
            .iter()
            .find(|n| n.flags & exact_scene::flag::SCROLLS != 0)
            .unwrap();
        let session = &mut *raw.cast::<WorkerSession>();
        session.worker.as_ref().unwrap().turns(0).unwrap();

        // Hold the worker inside the resize wake, after it published the revision.
        // The next two reports must still be adjacent in its queue.
        let hold = wake.count.lock().unwrap();
        session
            .worker
            .as_ref()
            .unwrap()
            .resize(Viewport {
                width: 410.,
                height: 700.,
                font: 16.,
            })
            .unwrap();
        let resized = session.take_waiting_ms(5000).expect("resize");
        let h = resized.header;
        let target = Target::new(h.revision, node.node, node.generation);
        assert!(exact_worker_acknowledge(raw, &receipt(&resized)));
        let report = |offset, maximum| {
            exact_worker_scrolled(
                raw,
                h.session,
                h.generation,
                &target,
                offset,
                maximum,
                false,
            )
        };
        if fill_queue {
            let w = (*raw.cast::<WorkerSession>()).worker.as_ref().unwrap();
            // The acknowledgement occupies one slot, and settlement needs another.
            for _ in 2..WORKER_QUEUE_CAPACITY {
                w.resize(Viewport {
                    width: 410.,
                    height: 700.,
                    font: 16.,
                })
                .unwrap();
            }
            let before = *hold;
            let admitted = report(45., 90.);
            let error = (*raw.cast::<WorkerSession>()).error.clone();
            drop(hold);
            let s = &mut *raw.cast::<WorkerSession>();
            s.worker.as_ref().unwrap().turns(0).unwrap();
            let wakes = *wake.count.lock().unwrap() - before;
            s.drain_mailbox();
            assert_eq!(admitted, !cfg!(exact_host_appkit));
            assert!(
                error.is_empty(),
                "transient pressure refused the window: {error}"
            );
            if cfg!(exact_host_appkit) {
                assert!(wakes >= 2, "missing wake after the held resize");
                assert!(report(60., 90.));
                let seen = wait_revision(raw, &wake);
                assert!(revision_texts(&seen).iter().any(|t| t == "60/90"));
            }
            exact_worker_free(raw);
            return;
        }
        let accepted = report(60., 90.);
        let invalid = [
            report(70., -1.),
            report(f64::NAN, 90.),
            report(70., f64::INFINITY),
        ];
        drop(hold);
        let session = &mut *raw.cast::<WorkerSession>();
        session.worker.as_ref().unwrap().turns(0).unwrap();
        let shown = session.drain_mailbox().map(|r| revision_texts(&r));
        let last = session.last_scroll_offset.get(&node.node).copied();
        exact_worker_free(raw);
        assert!(accepted);
        assert_eq!(invalid, [false; 3]);
        assert_eq!(last, (!cfg!(exact_host_appkit)).then_some(60.));
        assert!(shown.unwrap().iter().any(|s| s == "60/90"));
    }
}

#[cfg(all(exact_button_metrics, exact_native, not(exact_host_appkit)))]
#[test]
fn button_metrics_reach_the_worker_before_its_first_open() {
    use std::thread::{self, ThreadId};
    struct Probe {
        ui: ThreadId,
        calls: AtomicUsize,
        ui_calls: AtomicUsize,
        released: AtomicUsize,
    }
    unsafe extern "C" fn measure(
        ctx: *mut c_void,
        style: u32,
        size: u32,
        _: *const u8,
        _: usize,
        _: i32,
        _: i32,
        _: i32,
        out: *mut Metrics,
    ) {
        let probe = &*ctx.cast::<Probe>();
        if thread::current().id() == probe.ui {
            probe.ui_calls.fetch_add(1, Ordering::SeqCst);
        }
        probe.calls.fetch_add(1, Ordering::SeqCst);
        if (style, size) == (6, 1) {
            *out = Metrics {
                width: 13.,
                height: 11.,
                baseline: 8.,
            };
        }
    }
    unsafe extern "C" fn release(ctx: *mut c_void) {
        Arc::from_raw(ctx.cast::<Probe>())
            .released
            .fetch_add(1, Ordering::SeqCst);
    }
    let probe = Arc::new(Probe {
        ui: thread::current().id(),
        calls: 0.into(),
        ui_calls: 0.into(),
        released: 0.into(),
    });
    let bytes = contract::compile(
        r#"component App:
  view:
    column align-items="flex-start":
      button "Go" buttonStyle="bordered" -exact-control-size="small"
"#,
    )
    .unwrap()
    .encode();
    unsafe {
        let s = exact_worker_create_inputs(
            bytes.as_ptr(),
            bytes.len(),
            10,
            390.,
            700.,
            16.,
            Some(measure_fixed),
            ptr::dangling_mut(),
        );
        let wake = attach_wake(s);
        assert!(exact_worker_button_metrics(
            s,
            1,
            Arc::into_raw(probe.clone()) as *mut c_void,
            measure,
            None,
            release
        ));
        assert!(exact_worker_open(s, b"/".as_ptr(), 1));
        let first = wait_revision(s, &wake);
        let mut scene = exact_scene::Snapshot::default();
        scene.apply(&first).unwrap();
        let button = scene.item(scene.tables().roots[0]).unwrap().children[0];
        let frame = &scene.item(button).unwrap().node;
        assert_eq!((frame.width, frame.height), (13., 11.));
        assert!(probe.calls.load(Ordering::SeqCst) > 0);
        assert_eq!(probe.ui_calls.load(Ordering::SeqCst), 0);
        assert!(exact_worker_take(s).is_null());
        exact_worker_free(s);
    }
    assert_eq!(probe.released.load(Ordering::SeqCst), 1);
}

static WORKER_CLOCK_BITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
unsafe extern "C" fn test_worker_uptime() -> f64 {
    f64::from_bits(WORKER_CLOCK_BITS.load(Ordering::SeqCst))
}
unsafe extern "C" fn test_fixed_uptime() -> f64 {
    250_000_000.0
}
unsafe extern "C" fn test_nan_uptime() -> f64 {
    f64::NAN
}
unsafe extern "C" fn test_inf_uptime() -> f64 {
    f64::INFINITY
}

struct WorkerGuard(*mut c_void);
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        unsafe { exact_worker_free(self.0) };
    }
}

unsafe fn take_worker_error(session: *mut c_void) -> String {
    let mut len = 0usize;
    let ptr = exact_worker_error(session, &mut len);
    if len == 0 {
        return String::new();
    }
    std::str::from_utf8(slice::from_raw_parts(ptr, len))
        .unwrap()
        .to_owned()
}

#[test]
fn shared_clock_anchors_unsampled_and_sampled_states_and_refuses_non_finite() {
    let uptime = 250_000_000.0_f64;
    let mut unsampled = SharedClock::new();
    assert_eq!(unsampled.last_ms, 0.0);
    assert!(unsampled.set_host(test_nan_uptime).is_err());
    assert!(unsampled.host_origin.is_none() && unsampled.now_fn.is_none());
    assert!(unsampled.set_host(test_fixed_uptime).is_ok());
    assert!(unsampled.host_origin.is_some());
    let engine_ms = unsampled.to_engine_ms(uptime);
    let upper = unsampled.boot.elapsed().as_secs_f64() * 1000.0 + 5.0;
    assert!(engine_ms >= 0.0 && engine_ms <= upper);
    let saved_origin = unsampled.host_origin;
    assert!(unsampled.set_host(test_inf_uptime).is_err());
    assert_eq!(unsampled.host_origin, saved_origin);
    assert!(unsampled.now_fn.is_some());

    let mut sampled = SharedClock::new();
    sampled.last_ms = 5_000.0;
    assert!(sampled.set_host(test_fixed_uptime).is_ok());
    assert!(sampled.to_engine_ms(uptime) >= 5_000.0);
}

#[test]
fn worker_deferred_open_reports_clock_refusals_and_anchors_frame_wakes() {
    let source = concat!(
        "type Time = { epochAtZero: number, utcOffset: number }\n",
        "component App\n",
        "  state ticks = 0\n",
        "  state wall = 0\n",
        "  resource time = exactTime() as shape Time\n",
        "  action onTick\n",
        "    ticks = ticks + 1\n",
        "    wall = time.epochAtZero + performanceNow()\n",
        "  task tick mount\n",
        "    every(frame, onTick)\n",
        "  view\n",
        "    text `${ticks}:${floor(wall)}`\n",
    );
    let plan = contract::compile(source).unwrap().encode();
    let uptime = 250_000_000.0_f64;
    WORKER_CLOCK_BITS.store(uptime.to_bits(), Ordering::SeqCst);
    unsafe {
        let raw = exact_worker_create_inputs(
            plan.as_ptr(),
            plan.len(),
            1,
            390.0,
            700.0,
            17.0,
            Some(measure_fixed),
            ptr::dangling_mut(),
        );
        assert!(!raw.is_null());
        let session = WorkerGuard(raw);
        let wake = attach_wake(session.0);

        assert!(!exact_worker_live_clock(session.0, test_nan_uptime));
        let err = take_worker_error(session.0);
        assert!(err.contains("non-finite") && err.contains("finite monotonic milliseconds"));
        assert!(take_worker_error(session.0).is_empty());
        assert!(exact_worker_live_clock(session.0, test_worker_uptime));
        assert!(!exact_worker_live_clock(session.0, test_inf_uptime));
        assert!(take_worker_error(session.0).contains("non-finite"));

        assert!(exact_worker_open(session.0, b"/".as_ptr(), 1));
        let rev1 = wait_revision(session.0, &wake);
        let mut snap = exact_scene::Snapshot::default();
        snap.apply(&rev1).unwrap();
        let (mut when, mut leeway, mut arm_ptr) = (0.0_f64, 0.0_f64, ptr::null_mut());
        assert!(exact_worker_deadline(
            session.0,
            uptime,
            &mut when,
            &mut leeway,
            &mut arm_ptr
        ));
        assert!(!arm_ptr.is_null());
        let arm = Box::from_raw(arm_ptr);
        assert!(
            arm.time.at_ms < 5_000.0,
            "engine deadline included uptime: {}",
            arm.time.at_ms
        );
        assert!(when >= uptime && when < uptime + 5_000.0);

        WORKER_CLOCK_BITS.store(when.to_bits(), Ordering::SeqCst);
        let mut ran = false;
        assert!(exact_worker_wake(session.0, &*arm, when, &mut ran));
        let rev2 = wait_revision(session.0, &wake);
        snap.apply(&rev2).unwrap();
        let text = snap
            .all_reading_order()
            .into_iter()
            .filter_map(|id| snap.row::<exact_scene::Text>(id).map(|(_, s)| s.clone()))
            .next()
            .expect("worker text after wake");
        assert_eq!(text.split_once(':').unwrap().0, "1");
    }
}
