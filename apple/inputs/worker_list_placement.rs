//! The AppKit worker reads and answers list placement requests (LLP 1172.002.001).
use super::*;

/// # Safety
/// Supply the live worker session for the presenting window and a null
/// or writable end tolerance.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_list_rows(
    raw: *mut c_void,
    node: u32,
    end_slack: *mut f64,
) -> usize {
    let s = &*raw.cast::<WorkerSession>();
    let rows = s.frame_value(|frame| frame.list_rows.get(&node).copied().unwrap_or_default());
    if !end_slack.is_null() {
        *end_slack = rows.end_slack;
    }
    rows.count
}

/// # Safety
/// The main thread owns the live session. Pass points per display pixel or zero if unknown.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_place_lists(raw: *mut c_void, pixel: f64) -> bool {
    let session = &mut *raw.cast::<WorkerSession>();
    session.post_required("list placement", |worker| worker.place_lists(pixel))
}

/// # Safety
/// The main thread owns the live session and supplies a readable target.
/// Sequence zero reports a gesture epoch (LLP 1172.002.001 D2, D3).
/// On a full queue the worker wakes the host to retry, even after a quiet turn.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_placed(
    raw: *mut c_void,
    session: u64,
    publication_generation: u32,
    target: *const Target,
    sequence: u32,
    epoch: u32,
    run: u32,
    applied: f64,
    offset: f64,
    cancelled: bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    let (record, value) = exact_engine_api::placement_observation(
        session,
        publication_generation,
        *target,
        [sequence, epoch, run],
        applied,
        offset,
        cancelled,
    );
    s.post_window("placement answer", (0, 0), |worker| {
        worker.post_scroll_or_wake(Event::Observed { record, value })
    }) == 1
}
