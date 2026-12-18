//! Worker transport and clock C FFI entries (`LLP 1250.001`).
use super::*;

pub(super) fn parse_fixture_rows(text: &str) -> Result<Vec<exact_loader::faults::Row>, String> {
    use exact_loader::faults::{Action, Row};
    let rows: Vec<serde_json::Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let field = |v: &serde_json::Value, key: &str| {
        v[key]
            .as_str()
            .map(String::from)
            .ok_or_else(|| format!("fixture needs {key}"))
    };
    rows.iter()
        .map(|v| {
            Ok(Row {
                prefix: field(v, "prefix")?,
                method: Some(field(v, "method")?),
                action: Action::Answer(Reply::Response {
                    status: 200,
                    headers: vec![],
                    body: field(v, "body")?.into_bytes(),
                }),
                after: 0,
                park: false,
                times: None,
            })
        })
        .collect()
}

impl WorkerSession {
    pub(super) fn receive_requests(
        &mut self,
        work: Vec<Work<WorkerCapability>>,
        cancelled: Vec<Ticket>,
    ) {
        self.work_queue.extend(work);
        if !cancelled.is_empty() {
            // A request and its cancellation can arrive between carrier polls.
            // Only abort requests the host has actually started.
            let mut retired: std::collections::BTreeSet<_> = cancelled.iter().copied().collect();
            self.work_queue
                .retain(|request| !retired.remove(&request.capability.ticket));
            self.pending_replies.retain(|(capability, _)| {
                #[cfg(exact_mac_modules)]
                if capability.module.is_some() {
                    return true;
                }
                #[cfg(exact_mac_calls)]
                if capability.app_call.is_some() {
                    return true;
                }
                !retired.remove(&capability.ticket)
            });
            self.cancelled_queue.extend(
                cancelled
                    .into_iter()
                    .filter(|ticket| retired.remove(ticket)),
            );
        }
    }

    pub(super) fn retry_replies(&mut self) {
        if self.pending_replies.is_empty() {
            return;
        }
        if let Some(worker) = &self.worker {
            if let Err(error) = worker.deliver_pending(&mut self.pending_replies) {
                self.error = format!("response delivery refused: {error:?}");
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_poll(
    raw: *mut c_void,
    context: *mut c_void,
    start: extern "C" fn(*mut c_void, *mut c_void),
    abort: extern "C" fn(*mut c_void, u64),
) {
    let s = &mut *raw.cast::<WorkerSession>();
    if let Some(ref worker) = s.worker {
        let (work, cancelled) = worker.take_requests();
        s.receive_requests(work, cancelled);
    }
    while let Some(ticket) = s.cancelled_queue.pop_front() {
        abort(context, ticket);
    }
    while let Some(request) = s.work_queue.pop_front() {
        start(context, Box::into_raw(Box::new(request)).cast());
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_release(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<Work<WorkerCapability>>()));
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_ticket(raw: *const c_void) -> u64 {
    (*raw.cast::<Work<WorkerCapability>>()).capability.ticket
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_url(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let v = &(*raw.cast::<Work<WorkerCapability>>()).url;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_method(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let v = &(*raw.cast::<Work<WorkerCapability>>()).method;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_request_body(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let v = &(*raw.cast::<Work<WorkerCapability>>()).body;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_count(raw: *const c_void) -> usize {
    (*raw.cast::<Work<WorkerCapability>>()).headers.len()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_name(
    raw: *const c_void,
    index: usize,
    len: *mut usize,
) -> *const u8 {
    let v = &(&(*raw.cast::<Work<WorkerCapability>>()).headers)[index].0;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_header_value(
    raw: *const c_void,
    index: usize,
    len: *mut usize,
) -> *const u8 {
    let v = &(&(*raw.cast::<Work<WorkerCapability>>()).headers)[index].1;
    *len = v.len();
    v.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_request_debug(
    raw: *const c_void,
    len: *mut usize,
) -> *const u8 {
    let w = &*raw.cast::<Work<WorkerCapability>>();
    let value = serde_json::json!({
        "capability": w.capability.info,
        "target": w.target,
        "method": w.method,
        "url": w.url,
        "headers": w.headers,
        "body": w.body,
        "forced": w.forced
    })
    .to_string();
    let bytes = value.into_bytes().into_boxed_slice();
    *len = bytes.len();
    Box::into_raw(bytes).cast()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_deliver(
    raw: *mut c_void,
    request: *const c_void,
    reply: *mut c_void,
    len: *mut usize,
) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    let reply = *Box::from_raw(reply.cast::<Reply>());
    let req = &*request.cast::<Work<WorkerCapability>>();
    let value = match &s.worker {
        Some(w) => {
            s.pending_replies.push_back((req.capability.clone(), reply));
            match w.deliver_pending(&mut s.pending_replies) {
                Ok(()) => "Accepted".into(),
                Err(v) => {
                    s.pending_replies.pop_back();
                    format!("{v:?}")
                }
            }
        }
        None => "Ended".into(),
    };
    s.output = value;
    *len = s.output.len();
    s.output.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_open_kept(
    raw: *mut c_void,
    url: *const u8,
    url_len: usize,
    kept: *const u8,
    kept_len: usize,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if !kept.is_null() && kept_len > 0 {
        let bytes = slice::from_raw_parts(kept, kept_len).to_vec();
        *s.pending_kept_seed.lock().unwrap() = Some(bytes);
    }
    exact_worker_open(raw, url, url_len)
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_carrier_take_kept(
    raw: *mut c_void,
    len: *mut usize,
) -> *const u8 {
    let s = &mut *raw.cast::<WorkerSession>();
    let Some(bytes) = s.meta.0.lock().unwrap().kept_bytes.take() else {
        *len = 0;
        return ptr::null();
    };
    let mut boxed = bytes.into_boxed_slice();
    *len = boxed.len();
    let out = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    out
}

#[cfg(not(any(exact_host_appkit, test)))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_identifiers(
    _raw: *mut c_void,
    _cursor: *mut c_void,
    _ctx: *mut c_void,
    _receive: extern "C" fn(*mut c_void, u32, u32, *const u8, usize),
) -> *mut c_void {
    ptr::null_mut()
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_live_clock(
    raw: *mut c_void,
    now: unsafe extern "C" fn() -> f64,
) -> bool {
    if raw.is_null() {
        return false;
    }
    let s = &mut *raw.cast::<WorkerSession>();
    let result = s.clock.lock().unwrap().set_host(now);
    match result {
        Ok(()) => true,
        Err(message) => {
            s.error = message.into();
            false
        }
    }
}

/// # Safety
/// The caller exclusively owns this worker handle during the post.
#[cfg(exact_wall_clock)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_refresh_wall_clock(raw: *mut c_void) -> bool {
    let session = &mut *raw.cast::<WorkerSession>();
    match session.queue_signal(WorkerSignal::WallClock) {
        Ok(_) => true,
        Err(error) => {
            session.error = format!("wall clock refresh refused ({error:?})");
            false
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_deadline(
    raw: *mut c_void,
    now: f64,
    when: *mut f64,
    leeway: *mut f64,
    out_arm: *mut *mut ArmedDeadline,
) -> bool {
    let s = &*raw.cast::<WorkerSession>();
    let m = s.meta.0.lock().unwrap();
    let Some(arm) = m.armed_deadline else {
        return false;
    };
    let (host_at, tol) = s.clock.lock().unwrap().project_deadline(arm.time, now);
    if !when.is_null() {
        *when = host_at;
    }
    if !leeway.is_null() {
        *leeway = tol;
    }
    if !out_arm.is_null() {
        *out_arm = Box::into_raw(Box::new(arm));
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn exact_worker_wake(
    raw: *mut c_void,
    arm: *const ArmedDeadline,
    now: f64,
    ran: *mut bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    if !ran.is_null() {
        *ran = false;
    }
    if arm.is_null() {
        return true;
    }
    let engine_now = s.clock.lock().unwrap().to_engine_ms(now);
    let mut m = s.meta.0.lock().unwrap();
    let queued = s
        .queue_signal(WorkerSignal::Deadline(*arm, engine_now))
        .is_ok();
    if queued {
        m.armed_deadline
            .take_if(|a| a.construction == (*arm).construction && a.owner == (*arm).owner);
    }
    if !ran.is_null() {
        *ran = queued;
    }
    queued
}

#[cfg(exact_canvas_images)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_image_sizes(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> bool {
    exact_worker_image_sizes_try(raw, records, n, arena, len) == 1
}

/// # Safety
/// The session, records and source arena must be live for this call.
/// Returns one on admission, minus one on backpressure and zero on refusal.
#[cfg(exact_canvas_images)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_image_sizes_try(
    raw: *mut c_void,
    records: *const exact_scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> i32 {
    if n == 0 {
        return 1;
    }
    if raw.is_null() {
        return 0;
    }
    let s = &mut *raw.cast::<WorkerSession>();
    if records.is_null() || (arena.is_null() && len != 0) {
        s.error =
            "image size records and source arena must be present; report the shown source".into();
        return 0;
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
            .and_then(|b| core::str::from_utf8(b).ok())
        else {
            s.error =
                "image size source is outside its UTF-8 arena; report the shown source".into();
            return 0;
        };
        decoded.push(exact_apple_session::ImageSize {
            session: r.session,
            revision: r.revision,
            node: r.node,
            generation: r.generation,
            width: r.width,
            height: r.height,
            source: source.into(),
        });
    }
    match s.queue_signal(WorkerSignal::ImageSizes(decoded)) {
        Ok(_) => 1,
        Err(Verdict::QueueFull) => -1,
        Err(error) => {
            s.error = format!("image sizes refused ({error:?})");
            0
        }
    }
}
