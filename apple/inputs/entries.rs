//! Scroll observations for the plain reference and timing for the native wake.
#[cfg(any(not(target_os = "ios"), exact_apple_canvas))]
use exact_apple_session::{exact_session_run, Session};
#[cfg(exact_apple_canvas)]
#[cfg(exact_canvas_seek)]
use exact_engine_api::ArmedDeadline;
use exact_engine_api::Deadline;
#[cfg(all(exact_apple_canvas, not(exact_canvas_seek)))]
use exact_engine_api::Deadlines;
#[cfg(any(not(target_os = "ios"), exact_apple_canvas))]
use {exact_engine_api::Event, exact_scene::Target, std::ffi::c_void};

/// # Safety
/// Session is live and exclusive; target is readable. Posts the offset a scroll view shows
/// along its main axis, aimed at the node as presented, and runs its turn. The caller
/// coalesces: one report a frame for each scroller, its newest offset.
/// Pass the publication generation captured with the target.
#[cfg(any(not(target_os = "ios"), exact_apple_canvas))]
#[cfg_attr(exact_apple_canvas, no_mangle)]
pub unsafe extern "C" fn exact_session_scrolled(
    raw: *mut c_void,
    session: u64,
    publication_generation: u32,
    target: *const Target,
    offset: f64,
    maximum: f64,
    completed: bool,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let (record, value) = exact_engine_api::scroll_observation(
        session,
        publication_generation,
        *target,
        offset,
        maximum,
        completed,
    );
    s.post(Event::Observed { record, value }) && exact_session_run(raw)
}

/// # Safety
/// Session is live and exclusive; `min` and `max` are writable.
#[cfg(any(not(target_os = "ios"), exact_apple_canvas))]
#[cfg_attr(exact_apple_canvas, no_mangle)]
pub unsafe extern "C" fn exact_session_scroll_quiet(
    raw: *mut c_void,
    node: u32,
    min: *mut f64,
    max: *mut f64,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let Some((lo, hi)) = s
        .engine()
        .ok()
        .and_then(|e| e.engine.scroll_quiet_interval(node))
    else {
        return false;
    };
    *min = lo;
    *max = hi;
    true
}

/// # Safety
/// Session is live and exclusive.
#[cfg(any(not(target_os = "ios"), exact_apple_canvas))]
#[cfg_attr(exact_apple_canvas, no_mangle)]
pub unsafe extern "C" fn exact_session_scroll_interactive(raw: *mut c_void, active: bool) {
    let s = &mut *raw.cast::<Session>();
    if let Ok(e) = s.engine() {
        e.engine.set_scroll_interactive(active);
    }
}

/// # Safety
/// Session is live and exclusive; `emit` may be called for each renewed node id.
#[cfg(any(not(target_os = "ios"), exact_apple_canvas))]
#[cfg_attr(exact_apple_canvas, no_mangle)]
pub unsafe extern "C" fn exact_session_take_renewed(
    raw: *mut c_void,
    context: *mut c_void,
    emit: extern "C" fn(*mut c_void, u32),
) {
    let s = &mut *raw.cast::<Session>();
    let Ok(e) = s.engine() else { return };
    for id in e.engine.take_renewed_views() {
        emit(context, id);
    }
}

/// The wake to arm for a deadline read at `now`: when, on the host's clock, and how late it
/// may come. The leeway is the timers' declared tolerance, or a tenth of the wait (the
/// platform's guidance for timer tolerance), whichever is larger.
pub fn arm(deadline: Option<Deadline>, now: f64) -> Option<(f64, f64)> {
    Some(project_deadline(deadline?, now, 0.0))
}

/// Convert an engine deadline to host uptime milliseconds without rounding below `at_ms`.
pub(crate) fn host_deadline_ms(at_ms: f64, base: f64) -> f64 {
    if base == 0. {
        return at_ms;
    }
    let mut host_when = at_ms + base;
    if !host_when.is_finite() {
        return host_when;
    }
    for _ in 0..8 {
        if host_when - base < at_ms {
            host_when = host_when.next_up();
            continue;
        }
        // Swift schedules DispatchTime via ceil(ms * 1e6) ns and reads Double(ns) / 1e6.
        let ns = (host_when * 1_000_000.).ceil();
        if ns.is_finite() && (ns / 1_000_000.) - base < at_ms {
            host_when = ((ns + 1.0) / 1_000_000.).max(host_when.next_up());
            continue;
        }
        break;
    }
    host_when
}

/// Project a concrete deadline onto the host clock with platform leeway.
pub(crate) fn project_deadline(d: Deadline, host_now: f64, base: f64) -> (f64, f64) {
    let wait = (d.at_ms - (host_now - base)).max(0.0);
    (
        host_deadline_ms(d.at_ms, base),
        d.tolerance_ms.max(wait / 10.0),
    )
}

/// # Safety
/// Session is live and exclusive; `now` stays callable until the session is freed. From here
/// every turn reads the host's clock (a release host's; the development host keeps a seek clock).
#[cfg(exact_apple_canvas)]
#[no_mangle]
pub unsafe extern "C" fn exact_session_live_clock(
    raw: *mut c_void,
    now: crate::captured::Now,
) -> bool {
    crate::captured::lend(&mut *raw.cast::<Session>(), now, |e| e.now_ms())
}

/// # Safety
/// Session is live and exclusive; `at` and `leeway` are writable. Reads the deadline after the
/// last turn: true with when to wake and its leeway, false when no wake may be armed.
#[cfg(exact_apple_canvas)]
#[cfg(not(exact_canvas_seek))]
#[no_mangle]
pub unsafe extern "C" fn exact_session_deadline(
    raw: *mut c_void,
    now: f64,
    at: *mut f64,
    leeway: *mut f64,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let Some(deadline) = s.engine().ok().and_then(|e| e.engine.deadline()) else {
        return false;
    };
    (*at, *leeway) = project_deadline(deadline, now, s.uptime_at_zero());
    true
}

/// # Safety
/// Session is live and exclusive. A wake: the clock's reading `now` enters through the
/// session's queue as a `Clock` interval from where the last turn left the session clock, and
/// runs as its own turn. A wake that comes early moves the clock and fires nothing.
#[cfg(exact_apple_canvas)]
#[cfg(not(exact_canvas_seek))]
#[no_mangle]
pub unsafe extern "C" fn exact_session_wake(raw: *mut c_void, now: f64) -> bool {
    let s = &mut *raw.cast::<Session>();
    let base = s.uptime_at_zero();
    let Some(from) = s
        .engine()
        .ok()
        .and_then(|e| e.engine.deadline())
        .map(|d| d.now_ms)
    else {
        // Nothing is due: the wake outlived its deadline, and nothing enters.
        return true;
    };
    s.post(Event::Clock {
        by_ms: Some((now - base - from).max(0.0)),
    }) && exact_session_run(raw)
}

/// # Safety
/// Session is live and exclusive. All outputs are writable. The caller releases a returned arm.
#[cfg(exact_apple_canvas)]
#[cfg(exact_canvas_seek)]
#[no_mangle]
pub unsafe extern "C" fn exact_canvas_deadline(
    raw: *mut c_void,
    now: f64,
    at: *mut f64,
    leeway: *mut f64,
    token: *mut *mut ArmedDeadline,
) -> bool {
    let arm = crate::captured::deadline(&mut *raw.cast::<Session>(), now, &mut *at, &mut *leeway);
    if arm.is_null() {
        return false;
    }
    *token = arm;
    true
}

/// # Safety
/// Session is live and exclusive, the token is owned by the caller, and ran is writable.
#[cfg(exact_apple_canvas)]
#[cfg(exact_canvas_seek)]
#[no_mangle]
pub unsafe extern "C" fn exact_canvas_wake(
    raw: *mut c_void,
    token: *const ArmedDeadline,
    now: f64,
    ran: *mut bool,
) -> bool {
    let session = &mut *raw.cast::<Session>();
    *ran = false;
    if let Err(error) = crate::captured::drain(session, &mut *ran) {
        return session.record(Err(error));
    }
    crate::captured::run_wake(session, *token, now, &mut *ran)
}
