//! Multi-window `ExactApp` lifecycle, `WindowIntent` drain, auth-fence synchronization,
//! and fenced `NavSnapshot` export/restore C ABI for Apple hosts (`LLP 1212.000` D1, D3, D4).
//!
//! Zero process-wide mutable state (`P12`): every `ExactApp` handle is heap-allocated
//! and owned by the host app instance; every `Session` owns its own reply/output buffers.

use crate::{read, Measure, PlatformMeasure, Session, SessionState, StyledMeasure};
use core::{ffi::c_void, ptr, slice};
use exact_engine_api::{Engine, Viewport, WindowIntent};

/// `Send + Sync` RAII guard wrapping a host C wake callback (`wake_ctx`, `wake_fn`, `wake_drop`)
/// stored inside `Arc<WindowWaker>` so `wake_drop` runs *exactly once* when the last clone
/// (including any in-flight `broadcast_fence` wake) drops (`LLP 1212.003` D1).
pub(crate) struct WakeBox {
    ctx: usize,
    #[cfg_attr(not(exact_core_product), allow(dead_code))]
    wake: Option<unsafe extern "C" fn(*mut c_void)>,
    drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
}

impl WakeBox {
    fn new(
        ctx: *mut c_void,
        wake: Option<unsafe extern "C" fn(*mut c_void)>,
        drop_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> Self {
        Self {
            ctx: ctx as usize,
            wake,
            drop_fn,
        }
    }

    #[cfg(exact_core_product)]
    fn call(&self) {
        if let Some(f) = self.wake {
            unsafe { f(self.ctx as *mut c_void) };
        }
    }
}

impl Drop for WakeBox {
    fn drop(&mut self) {
        if let Some(d) = self.drop_fn {
            unsafe { d(self.ctx as *mut c_void) };
        }
    }
}

#[derive(Default)]
#[cfg_attr(not(exact_core_product), allow(dead_code))]
pub struct WindowIo {
    pub intent_url: String,
    pub intent_target: String,
    pub nav_bytes: Vec<u8>,
    #[cfg(not(exact_core_product))]
    pub(crate) wake_guard: Option<WakeBox>,
}

#[doc(hidden)]
pub unsafe fn read_optional_utf8(bytes: *const u8, len: usize) -> Option<String> {
    if bytes.is_null() || len == 0 {
        None
    } else {
        read(bytes, len).ok().map(str::to_owned)
    }
}

#[doc(hidden)]
pub unsafe fn read_utf8_slice<'a>(bytes: *const u8, len: usize) -> Option<&'a str> {
    if bytes.is_null() && len > 0 {
        return None;
    }
    let slice = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(bytes, len)
    };
    core::str::from_utf8(slice).ok()
}

#[doc(hidden)]
pub unsafe fn write_target_id_out<E: Engine>(
    s: &mut SessionState<E>,
    target: Option<String>,
    len: *mut usize,
) -> *const u8 {
    match target {
        Some(value) if !value.is_empty() => {
            let bytes = s.output(value);
            *len = bytes.len();
            bytes.as_ptr()
        }
        _ => {
            *len = 0;
            ptr::null()
        }
    }
}

#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn write_window_intent_out(
    io: &mut WindowIo,
    intent: Option<WindowIntent>,
    url_out: *mut *const u8,
    url_len_out: *mut usize,
    target_out: *mut *const u8,
    target_len_out: *mut usize,
    flag_out: *mut bool,
    epoch_out: *mut u64,
) -> u32 {
    if !url_out.is_null() {
        *url_out = ptr::null();
    }
    if !url_len_out.is_null() {
        *url_len_out = 0;
    }
    if !target_out.is_null() {
        *target_out = ptr::null();
    }
    if !target_len_out.is_null() {
        *target_len_out = 0;
    }
    if !flag_out.is_null() {
        *flag_out = false;
    }
    if !epoch_out.is_null() {
        *epoch_out = 0;
    }
    let Some(intent) = intent else {
        return 0;
    };
    match intent {
        WindowIntent::Open {
            url,
            target_id,
            reuse,
            issued_epoch,
        } => {
            io.intent_url = url;
            io.intent_target = target_id.unwrap_or_default();
            if !url_out.is_null() {
                *url_out = io.intent_url.as_ptr();
            }
            if !url_len_out.is_null() {
                *url_len_out = io.intent_url.len();
            }
            if !io.intent_target.is_empty() {
                if !target_out.is_null() {
                    *target_out = io.intent_target.as_ptr();
                }
                if !target_len_out.is_null() {
                    *target_len_out = io.intent_target.len();
                }
            }
            if !flag_out.is_null() {
                *flag_out = reuse;
            }
            if !epoch_out.is_null() {
                *epoch_out = issued_epoch;
            }
            1
        }
        WindowIntent::Close {
            force,
            issued_epoch,
        } => {
            if !flag_out.is_null() {
                *flag_out = force;
            }
            if !epoch_out.is_null() {
                *epoch_out = issued_epoch;
            }
            2
        }
    }
}

#[doc(hidden)]
pub unsafe fn write_export_nav_out<E: Engine>(
    s: &mut SessionState<E>,
    exported: Option<Vec<u8>>,
    len: *mut usize,
) -> *const u8 {
    match exported {
        Some(bytes) if !bytes.is_empty() => {
            let io = s.window_io();
            io.nav_bytes = bytes;
            *len = io.nav_bytes.len();
            io.nav_bytes.as_ptr()
        }
        _ => {
            *len = 0;
            ptr::null()
        }
    }
}

#[cfg(exact_apple_world)]
#[doc(hidden)]
pub unsafe fn write_surface_message_out<E: Engine>(
    s: &mut SessionState<E>,
    message: Option<(String, String)>,
    target_out: *mut *const u8,
    target_len_out: *mut usize,
    text_out: *mut *const u8,
    text_len_out: *mut usize,
) -> bool {
    if !target_out.is_null() {
        *target_out = ptr::null();
    }
    if !target_len_out.is_null() {
        *target_len_out = 0;
    }
    if !text_out.is_null() {
        *text_out = ptr::null();
    }
    if !text_len_out.is_null() {
        *text_len_out = 0;
    }
    let Some((target, text)) = message else {
        return false;
    };
    let io = s.window_io();
    io.intent_target = target;
    io.intent_url = text;
    if !target_out.is_null() {
        *target_out = io.intent_target.as_ptr();
    }
    if !target_len_out.is_null() {
        *target_len_out = io.intent_target.len();
    }
    if !text_out.is_null() {
        *text_out = io.intent_url.as_ptr();
    }
    if !text_len_out.is_null() {
        *text_len_out = io.intent_url.len();
    }
    true
}

/// Shared CoreEngine-in-ExactApp builder used by both `apple::Session` and
/// `captured_session::Session<CoreEngine>` (`LLP 1212.003` D1/D2).
#[cfg(exact_core_product)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn build_core_in_app(
    app_raw: *mut c_void,
    id: u64,
    primary: bool,
    rooted: bool,
    viewport: Viewport,
    measure: Option<Measure>,
    initial_url: *const u8,
    initial_url_len: usize,
    wake_ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
) -> Result<(crate::CoreEngine, Option<String>), String> {
    let wake_box = WakeBox::new(wake_ctx, wake_fn, wake_drop);
    let initial = if initial_url.is_null() || initial_url_len == 0 {
        None
    } else {
        Some(read(initial_url, initial_url_len)?.to_owned())
    };
    if app_raw.is_null() {
        return Err("missing ExactApp handle".into());
    }
    let Some(m) = measure else {
        return Err("missing text measurer; supply the platform callback".into());
    };
    let handle = &*app_raw.cast::<AppHandle>();
    let mut engine = crate::exact_engine_selected::engine_in_app(
        handle.app.clone(),
        id,
        Box::new(PlatformMeasure(m)),
        viewport,
        crate::exact_engine_selected::COLUMN,
    )?;
    engine.set_rooted(rooted);
    engine.attach_app(handle.app.clone(), primary, move || wake_box.call());
    Ok((engine, initial))
}

/// Shared styled CoreEngine-in-ExactApp builder used by both `apple::Session` and
/// `captured_session::Session<CoreEngine>` (`LLP 1212.003` D1/D2).
#[cfg(exact_core_product)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn build_core_styled_in_app(
    app_raw: *mut c_void,
    id: u64,
    primary: bool,
    rooted: bool,
    viewport: Viewport,
    measure: StyledMeasure,
    initial_url: *const u8,
    initial_url_len: usize,
    wake_ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
) -> Result<(crate::CoreEngine, Option<String>), String> {
    let wake_box = WakeBox::new(wake_ctx, wake_fn, wake_drop);
    let initial = if initial_url.is_null() || initial_url_len == 0 {
        None
    } else {
        Some(read(initial_url, initial_url_len)?.to_owned())
    };
    let app = retain_app(app_raw).ok_or("missing ExactApp handle")?;
    let engine = styled_window(
        app,
        id,
        primary,
        rooted,
        viewport,
        Box::new(crate::PlatformStyledMeasure(measure)),
        move || wake_box.call(),
    )?;
    Ok((engine, initial))
}

#[cfg(exact_core_product)]
mod launch;
#[cfg(exact_core_product)]
pub use launch::*;

/// # Safety
/// `raw` is a live exclusive `Session` pointer; `bytes` is readable for `len`.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_set_webpage_origin(
    raw: *mut c_void,
    bytes: *const u8,
    len: usize,
) {
    let s = &mut *raw.cast::<Session>();
    let origin = read_optional_utf8(bytes, len);
    #[cfg(exact_core_product)]
    if let Ok(loaded) = s.engine() {
        loaded.engine.set_webpage_origin(origin);
    }
    #[cfg(not(exact_core_product))]
    let _ = (s, origin);
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer.
/// Delegates to `exact_session_set_fold_geometry(raw, dual_screen, 0, 0)` (normalizing to `hinge: None`).
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_set_dual_screen(raw: *mut c_void, dual_screen: bool) {
    exact_session_set_fold_geometry(raw, dual_screen, 0, 0);
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer.
/// Configures dual-screen foldable posture and optional vertical hinge bounds (`LLP 1212.003` D1).
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_set_fold_geometry(
    raw: *mut c_void,
    dual_screen: bool,
    hinge_x: u32,
    hinge_w: u32,
) {
    let s = &mut *raw.cast::<Session>();
    #[cfg(exact_core_product)]
    if let Ok(loaded) = s.engine() {
        loaded
            .engine
            .set_fold_geometry(dual_screen, hinge_x, hinge_w);
    }
    #[cfg(not(exact_core_product))]
    let _ = (s, dual_screen, hinge_x, hinge_w);
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer.
/// Sets or clears host-reported container bounds (in points) for a presented modal group.
/// Returns `1` when layout changed (caller should `take()`), `0` when idle, or `-1` on error.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_set_modal_bounds(
    raw: *mut c_void,
    modal_group: u32,
    width: f32,
    height: f32,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(not(exact_apple_canvas))]
    {
        let result = s.engine().map(|loaded| {
            loaded
                .engine
                .set_modal_container_bounds(modal_group, width, height)
        });
        s.record_resize_with_insets(result)
    }
    #[cfg(exact_apple_canvas)]
    {
        let _ = (s, modal_group, width, height);
        0
    }
}

/// # Safety
/// The session is live and exclusive. The owner identifies a mounted visit.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_attach_inspector(
    raw: *mut c_void,
    visit: u64,
    owner: exact_engine_api::ContentOwnerId,
    attached: bool,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(not(exact_apple_canvas))]
    {
        let result = s
            .engine()
            .map(|loaded| loaded.engine.attach_inspector(visit, owner, attached));
        s.record_resize_with_insets(result)
    }
    #[cfg(exact_apple_canvas)]
    {
        let _ = (s, visit, owner, attached);
        -1
    }
}

/// # Safety
/// The session is live and exclusive. A non-null sample is readable for this call.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_update_owner(
    raw: *mut c_void,
    owner: exact_engine_api::ContentOwnerId,
    sample: *const exact_engine_api::OwnerSample,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(not(exact_apple_canvas))]
    {
        let result = s
            .engine()
            .map(|loaded| loaded.engine.update_owner(owner, sample.as_ref().copied()));
        s.record_resize_with_insets(result)
    }
    #[cfg(exact_apple_canvas)]
    {
        let _ = (s, owner, sample);
        -1
    }
}

/// # Safety
/// The session is live and exclusive. A non-null sample is readable for this call.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_update_owner_with_keyboard(
    raw: *mut c_void,
    owner: exact_engine_api::ContentOwnerId,
    sample: *const exact_engine_api::OwnerSample,
    keyboard: f32,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(not(exact_apple_canvas))]
    {
        let result = s.engine().map(|loaded| {
            loaded
                .engine
                .update_owner_with_keyboard(owner, sample.as_ref().copied(), keyboard)
        });
        s.record_resize_with_insets(result)
    }
    #[cfg(exact_apple_canvas)]
    {
        let _ = (s, owner, sample, keyboard);
        -1
    }
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer; `len` is writable.
/// Returns the canonical `targetContentIdentifier` borrowed until the next session output,
/// or null with `*len = 0` when the active route has no entity key.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_target_id(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(exact_core_product)]
    let target = s
        .engine()
        .ok()
        .and_then(|loaded| loaded.engine.target_content_identifier());
    #[cfg(not(exact_core_product))]
    let target = None;
    write_target_id_out(s, target, len)
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer.
/// Returns `true` if a cross-window auth-fence reset was applied to this session.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_sync_auth_fence(raw: *mut c_void) -> bool {
    let s = &mut *raw.cast::<Session>();
    #[cfg(exact_core_product)]
    if let Ok(loaded) = s.engine() {
        return loaded.engine.sync_auth_fence();
    }
    #[cfg(not(exact_core_product))]
    let _ = s;
    false
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer; out pointers are writable when non-null.
/// Drains one pending `WindowIntent`: returns `0` if empty, `1` for `Open`, `2` for `Close`.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_take_window_intent(
    raw: *mut c_void,
    url_out: *mut *const u8,
    url_len_out: *mut usize,
    target_out: *mut *const u8,
    target_len_out: *mut usize,
    flag_out: *mut bool,
    epoch_out: *mut u64,
) -> u32 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(exact_core_product)]
    let intent = s
        .engine()
        .ok()
        .and_then(|loaded| loaded.engine.pop_window_intent());
    #[cfg(not(exact_core_product))]
    let intent = None;
    write_window_intent_out(
        s.window_io(),
        intent,
        url_out,
        url_len_out,
        target_out,
        target_len_out,
        flag_out,
        epoch_out,
    )
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer; `len` is writable.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_export_nav(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let s = &mut *raw.cast::<Session>();
    #[cfg(exact_core_product)]
    let exported = s
        .engine()
        .ok()
        .and_then(|loaded| loaded.engine.export_nav_snapshot());
    #[cfg(not(exact_core_product))]
    let exported = None;
    write_export_nav_out(s, exported, len)
}

/// # Safety
/// `raw` is a live exclusive `Session` pointer; `bytes` is readable for `len`.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_restore_nav(
    raw: *mut c_void,
    bytes: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    if bytes.is_null() || len == 0 {
        return false;
    }
    let raw_bytes = slice::from_raw_parts(bytes, len);
    #[cfg(exact_core_product)]
    {
        let r = s
            .engine()
            .and_then(|loaded| loaded.engine.restore_nav_snapshot(raw_bytes));
        return s.record(r);
    }
    #[cfg(not(exact_core_product))]
    {
        let _ = (s, raw_bytes);
        false
    }
}

#[cfg(not(exact_core_product))]
struct AppHandle {
    plan_bytes: Vec<u8>,
}

/// # Safety
/// `bytes` is readable for `len`. Release with `exact_app_destroy`.
#[no_mangle]
pub unsafe extern "C" fn exact_app_create(bytes: *const u8, len: usize) -> *mut c_void {
    if bytes.is_null() || len == 0 {
        return ptr::null_mut();
    }
    let slice = slice::from_raw_parts(bytes, len);
    #[cfg(exact_core_product)]
    {
        let Ok(plan) = exact_plan::Plan::decode(slice) else {
            return ptr::null_mut();
        };
        let app = exact_core_engine::ExactApp::new(plan);
        Box::into_raw(Box::new(AppHandle {
            app,
            #[cfg(exact_host_appkit)]
            window_name: None,
        }))
        .cast()
    }
    #[cfg(not(exact_core_product))]
    {
        Box::into_raw(Box::new(AppHandle {
            plan_bytes: slice.to_vec(),
        }))
        .cast()
    }
}

/// # Safety
/// `raw` is an owned app handle and is destroyed at most once.
#[no_mangle]
pub unsafe extern "C" fn exact_app_destroy(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<AppHandle>()));
    }
}

/// # Safety
/// `raw` was returned by `exact_app_create`; `target_ptr` is readable for `target_len`.
/// Returns the matching live session ID, or `0` when no live window matches `target`.
#[no_mangle]
pub unsafe extern "C" fn exact_app_find_window_by_target(
    raw: *mut c_void,
    target_ptr: *const u8,
    target_len: usize,
) -> u64 {
    if raw.is_null() || target_ptr.is_null() || target_len == 0 {
        return 0;
    }
    let Ok(target) = read(target_ptr, target_len) else {
        return 0;
    };
    let handle = &*raw.cast::<AppHandle>();
    #[cfg(exact_core_product)]
    {
        handle.app.find_window_by_target(target).unwrap_or(0)
    }
    #[cfg(not(exact_core_product))]
    {
        let _ = (handle, target);
        0
    }
}

/// # Safety
/// `raw` was returned by `exact_app_create`. Returns the monotonic auth-fence epoch, or `0` if null.
#[no_mangle]
pub unsafe extern "C" fn exact_app_auth_epoch(raw: *mut c_void) -> u64 {
    if raw.is_null() {
        return 0;
    }
    let handle = &*raw.cast::<AppHandle>();
    #[cfg(exact_core_product)]
    {
        handle.app.auth_epoch()
    }
    #[cfg(not(exact_core_product))]
    {
        let _ = handle;
        0
    }
}

/// # Safety
/// `raw` was returned by `exact_app_create`. Returns the shared app-level scheme preference
/// (`0 = system`, `1 = light`, `2 = dark`).
#[no_mangle]
pub unsafe extern "C" fn exact_app_scheme(raw: *mut c_void) -> u8 {
    if raw.is_null() {
        return 0;
    }
    let handle = &*raw.cast::<AppHandle>();
    #[cfg(exact_core_product)]
    {
        handle.app.app_scheme()
    }
    #[cfg(not(exact_core_product))]
    {
        let _ = handle;
        0
    }
}

/// Both catalogue sessions and plan-specific products resolve commands in Core.
/// The engine selects the command set and holds scene-bound work until presentation.
///
/// # Safety
/// The receiver must accept the context for this call without reentering the session.
#[doc(hidden)]
pub unsafe fn deliver_host_commands(
    engine: &mut crate::CoreEngine,
    shown: Option<exact_scene::Acknowledgement>,
    context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
) -> u32 {
    let commands = match shown {
        Some(ack) => engine.take_acknowledged_host_commands(ack),
        None => engine.take_host_commands(),
    };
    let count = commands.len() as u32;
    if let Some(cb) = receive {
        for (kind, arg) in commands.into_iter().flat_map(host_command_wire) {
            cb(context, kind, arg);
        }
    }
    count
}

/// # Safety
/// `raw` was returned by `exact_session_create*`. Drains resolved ordered host commands
/// through host_command_wire on command-only turns (`LLP 1258.001` D3).
#[no_mangle]
pub unsafe extern "C" fn exact_session_take_host_commands(
    raw: *mut c_void,
    context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
) -> u32 {
    if raw.is_null() {
        return 0;
    }
    let s = &mut *raw.cast::<Session>();
    let Ok(loaded) = s.engine() else {
        return 0;
    };
    deliver_host_commands(&mut loaded.engine, None, context, receive)
}

/// # Safety
/// `raw` was returned by `exact_session_create*`; `shown` points to a valid `Acknowledgement`.
#[no_mangle]
pub unsafe extern "C" fn exact_session_acknowledge_host_commands(
    raw: *mut c_void,
    shown: *const exact_scene::Acknowledgement,
    context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
) -> u32 {
    if raw.is_null() || shown.is_null() {
        return 0;
    }
    let s = &mut *raw.cast::<Session>();
    let Ok(loaded) = s.engine() else {
        return 0;
    };
    deliver_host_commands(&mut loaded.engine, Some(*shown), context, receive)
}

/// # Safety
/// `raw` was returned by `exact_session_create*`.
#[no_mangle]
pub unsafe extern "C" fn exact_session_app_scheme(raw: *mut c_void) -> u8 {
    if raw.is_null() {
        return 0;
    }
    let s = &mut *raw.cast::<Session>();
    #[cfg(all(exact_core_product, not(exact_core_no_std)))]
    {
        s.engine()
            .ok()
            .map_or(0, |loaded| loaded.engine.app_scheme())
    }
    #[cfg(not(all(exact_core_product, not(exact_core_no_std))))]
    {
        let _ = s;
        0
    }
}

#[cfg(not(exact_core_product))]
unsafe fn create_non_core_in_app(
    app_raw: *mut c_void,
    links: *mut c_void,
    initial_url: *const u8,
    initial_url_len: usize,
    wake_ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
    boot: impl FnOnce(&[u8], crate::links::Registry) -> Result<Session, String>,
) -> *mut c_void {
    let wake_box = WakeBox::new(wake_ctx, wake_fn, wake_drop);
    let mut links = if links.is_null() {
        crate::links::Registry::core()
    } else {
        crate::links::Registry::take(links)
    };
    let url = if initial_url.is_null() || initial_url_len == 0 {
        Ok(None)
    } else {
        read(initial_url, initial_url_len).map(Some)
    };
    let result: Result<Session, String> = (|| {
        let initial = url?;
        if app_raw.is_null() {
            return Err("missing ExactApp handle".into());
        }
        let handle = &*app_raw.cast::<AppHandle>();
        if initial.is_some() {
            links.open_at_creation = false;
        }
        let mut session = boot(&handle.plan_bytes, links)?;
        session.window_io.wake_guard = Some(wake_box);
        if let Some(u) = initial {
            session.engine()?.open(u).map_err(|e| format!("{e:?}"))?;
        }
        Ok(session)
    })();
    Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
}

/// # Safety
/// `app_raw` was returned by `exact_app_create`; `links` is transferred once (matching
/// `exact_session_create`); `initial_url` (when non-null) is readable for `initial_url_len`;
/// `wake_drop(wake_ctx)` is invoked exactly once when the last `Arc<WindowWaker>` drops.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn exact_session_create_in_app(
    app_raw: *mut c_void,
    id: u64,
    primary: bool,
    rooted: bool,
    width: f32,
    height: f32,
    font: f32,
    measure: Option<Measure>,
    links: *mut c_void,
    initial_url: *const u8,
    initial_url_len: usize,
    wake_ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
) -> *mut c_void {
    let viewport = Viewport {
        width,
        height,
        font,
    };
    #[cfg(exact_core_product)]
    {
        let _ = links;
        let result = build_core_in_app(
            app_raw,
            id,
            primary,
            rooted,
            viewport,
            measure,
            initial_url,
            initial_url_len,
            wake_ctx,
            wake_fn,
            wake_drop,
        )
        .and_then(|(engine, initial)| Session::prepare_with_url(engine, initial.as_deref()));
        Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
    }
    #[cfg(not(exact_core_product))]
    {
        let _ = (primary, rooted);
        create_non_core_in_app(
            app_raw,
            links,
            initial_url,
            initial_url_len,
            wake_ctx,
            wake_fn,
            wake_drop,
            |plan_bytes, links| {
                let Some(m) = measure else {
                    return Err("missing text measurer; supply the platform callback".into());
                };
                Session::boot_selected::<true>(
                    plan_bytes,
                    id,
                    viewport,
                    Box::new(PlatformMeasure(m)),
                    links,
                )
            },
        )
    }
}

/// # Safety
/// `app_raw` was returned by `exact_app_create`; `links` is transferred once (matching
/// `exact_session_create_styled`); `initial_url` (when non-null) is readable for `initial_url_len`;
/// `wake_drop(wake_ctx)` is invoked exactly once when the last `Arc<WindowWaker>` drops.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn exact_session_create_styled_in_app(
    app_raw: *mut c_void,
    id: u64,
    primary: bool,
    rooted: bool,
    width: f32,
    height: f32,
    font: f32,
    measure: StyledMeasure,
    links: *mut c_void,
    initial_url: *const u8,
    initial_url_len: usize,
    wake_ctx: *mut c_void,
    wake_fn: Option<unsafe extern "C" fn(*mut c_void)>,
    wake_drop: Option<unsafe extern "C" fn(*mut c_void)>,
) -> *mut c_void {
    let viewport = Viewport {
        width,
        height,
        font,
    };
    #[cfg(exact_core_product)]
    {
        let _ = links;
        let result = build_core_styled_in_app(
            app_raw,
            id,
            primary,
            rooted,
            viewport,
            measure,
            initial_url,
            initial_url_len,
            wake_ctx,
            wake_fn,
            wake_drop,
        )
        .and_then(|(engine, initial)| Session::prepare_with_url(engine, initial.as_deref()));
        Box::into_raw(Box::new(result.unwrap_or_else(Session::failed))).cast()
    }
    #[cfg(not(exact_core_product))]
    {
        let _ = (primary, rooted);
        create_non_core_in_app(
            app_raw,
            links,
            initial_url,
            initial_url_len,
            wake_ctx,
            wake_fn,
            wake_drop,
            |plan_bytes, links| {
                Session::boot_styled_selected::<true>(
                    plan_bytes,
                    id,
                    viewport,
                    Box::new(crate::PlatformStyledMeasure(measure)),
                    links,
                )
            },
        )
    }
}

#[cfg(exact_apple_world)]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_set_surface_record(
    raw: *mut c_void,
    name: *const u8,
    name_len: usize,
    json: *const u8,
    json_len: usize,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let Some(name) = read_utf8_slice(name, name_len) else {
        return false;
    };
    let json = if json.is_null() {
        None
    } else {
        let Some(text) = read_utf8_slice(json, json_len) else {
            return false;
        };
        Some(text)
    };
    #[cfg(exact_core_product)]
    if let Ok(loaded) = s.engine() {
        return loaded.engine.set_surface_record(name, json) == exact_engine_api::Verdict::Accepted;
    }
    #[cfg(not(exact_core_product))]
    let _ = (s, name, json);
    false
}

#[cfg(exact_apple_world)]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_take_surface_message(
    raw: *mut c_void,
    target_out: *mut *const u8,
    target_len_out: *mut usize,
    text_out: *mut *const u8,
    text_len_out: *mut usize,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    #[cfg(exact_core_product)]
    let message = s
        .engine()
        .ok()
        .and_then(|loaded| loaded.engine.pop_surface_message())
        .map(|msg| (msg.target, msg.text));
    #[cfg(not(exact_core_product))]
    let message = None;
    write_surface_message_out(
        s,
        message,
        target_out,
        target_len_out,
        text_out,
        text_len_out,
    )
}

#[doc(hidden)]
pub use exact_core_engine::HostCommand;

/// Shared by the direct, captured and worker presenters (LLP 1258.001 D3).
#[doc(hidden)]
pub fn host_command_wire(command: HostCommand) -> impl Iterator<Item = (u32, u32)> {
    let mut rest = [0; 4];
    let mut len = 0;
    let mut parts = Vec::new();
    let first = match command {
        HostCommand::Share(None) => (15, 0),
        HostCommand::Share(Some(request)) => share::encode(*request, &mut parts),
        HostCommand::RevealInsets(node, values) => {
            rest = values.map(|v| v as u32);
            len = 4;
            (48, node)
        }
        HostCommand::ScrollBy(node, [x, y]) => {
            rest[..2].copy_from_slice(&[x, y]);
            len = 2;
            (54, node)
        }
        // Start, one word per scalar, then the word that opens it.
        HostCommand::OpenUrl(url) => {
            parts.extend(url.chars().map(|c| (58, u32::from(c))));
            parts.push((59, 0));
            (57, 0)
        }
        HostCommand::SetScheme(v) => (1, u32::from(v)),
        HostCommand::Focus(node) => (2, node),
        HostCommand::SelectText(node) => (60, node),
        HostCommand::Blur => (3, 0),
        // Kind 4 releases a context menu request on the worker.
        HostCommand::FocusWindow => (5, 0),
        HostCommand::HideWindow => (6, 0),
        HostCommand::SetWindowOpacity(bits) => (7, bits),
        HostCommand::ExitFullscreen => (8, 0),
        // Kind 9 releases a worker shortcut. Keep the full node id in the second word.
        HostCommand::Reveal(node, position) => {
            let kind = match position {
                exact_core_engine::RevealPosition::Align {
                    block,
                    inline,
                    smooth,
                } => 16 + u32::from(block) + 4 * u32::from(inline) + 16 * u32::from(smooth),
                // Invert the exponent so every finite signed offset clears the small tags.
                exact_core_engine::RevealPosition::Offset(bits) => bits ^ f32::INFINITY.to_bits(),
            };
            (kind, node)
        }
    };
    core::iter::once(first)
        .chain(
            rest.into_iter()
                .take(len)
                .enumerate()
                .map(move |(i, value)| (first.0 + 1 + i as u32, value)),
        )
        .chain(parts)
}

#[test]
fn relative_scroll_wire_keeps_the_node_and_both_fractional_deltas_together() {
    let [x, y] = [23.5, -0.25].map(f32::to_bits);
    let commands = [
        HostCommand::Focus(9),
        HostCommand::Share(Some(Box::new(exact_core_engine::ShareRequest {
            origin: None,
            title: String::new(),
            text: "X".into(),
            url: None,
            pictures: Vec::new(),
        }))),
        HostCommand::ScrollBy(u32::MAX, [x, y]),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (2, 9),
        (53, 0),
        (12, b'X' as u32),
        (15, 1),
        (54, u32::MAX),
        (55, x),
        (56, y),
        (3, 0),
    ]));
}

#[test]
fn an_opened_url_keeps_each_scalar_between_its_start_and_open_words() {
    let commands = [
        HostCommand::OpenUrl("a:é".into()),
        HostCommand::OpenUrl(String::new()),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (57, 0),
        (58, u32::from('a')),
        (58, u32::from(':')),
        (58, u32::from('é')),
        (59, 0),
        (57, 0),
        (59, 0),
        (3, 0),
    ]));
}

mod controller;
mod share;
pub use controller::{
    exact_session_update_controller, exact_session_update_controller_chain,
    exact_session_update_controller_regions,
};
pub use exact_core_plan::NativeBand;

/// Multi-window, split/fold geometry, auth-fence, and NavSnapshot C ABI exports for
/// captured-input Apple sessions (`LLP 1212.003` D1/D2).
#[macro_export]
macro_rules! window_entries {
    ($prefix:literal, $engine:ty) => {
        #[export_name = concat!($prefix, "set_webpage_origin")]
        pub unsafe extern "C" fn exact_session_set_webpage_origin(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let origin = $crate::window::read_optional_utf8(bytes, len);
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                loaded.engine.set_webpage_origin(origin);
            }
            #[cfg(not(exact_core_product))]
            let _ = (s, origin);
        }

        #[export_name = concat!($prefix, "set_dual_screen")]
        pub unsafe extern "C" fn exact_session_set_dual_screen(
            raw: *mut c_void,
            dual_screen: bool,
        ) {
            exact_session_set_fold_geometry(raw, dual_screen, 0, 0);
        }

        #[export_name = concat!($prefix, "set_fold_geometry")]
        pub unsafe extern "C" fn exact_session_set_fold_geometry(
            raw: *mut c_void,
            dual_screen: bool,
            hinge_x: u32,
            hinge_w: u32,
        ) {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                loaded
                    .engine
                    .set_fold_geometry(dual_screen, hinge_x, hinge_w);
            }
            #[cfg(not(exact_core_product))]
            let _ = (s, dual_screen, hinge_x, hinge_w);
        }

        #[export_name = concat!($prefix, "set_modal_bounds")]
        pub unsafe extern "C" fn exact_session_set_modal_bounds(
            raw: *mut c_void,
            modal_group: u32,
            width: f32,
            height: f32,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(not(exact_apple_canvas))]
            {
                let result = s.engine().map(|loaded| {
                    loaded
                        .engine
                        .set_modal_container_bounds(modal_group, width, height)
                });
                s.record_resize_with_insets(result)
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (s, modal_group, width, height);
                0
            }
        }

        /// # Safety
        /// The session is live and exclusive. The owner identifies a mounted visit.
        #[export_name = concat!($prefix, "attach_inspector")]
        pub unsafe extern "C" fn exact_session_attach_inspector(
            raw: *mut c_void,
            visit: u64,
            owner: $crate::ContentOwnerId,
            attached: bool,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(not(exact_apple_canvas))]
            {
                let result = s
                    .engine()
                    .map(|loaded| loaded.engine.attach_inspector(visit, owner, attached));
                s.record_resize_with_insets(result)
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (s, visit, owner, attached);
                -1
            }
        }

        /// # Safety
        /// The session is live and exclusive. A non-null sample is readable for this call.
        #[export_name = concat!($prefix, "update_owner")]
        pub unsafe extern "C" fn exact_session_update_owner(
            raw: *mut c_void,
            owner: $crate::ContentOwnerId,
            sample: *const $crate::OwnerSample,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(not(exact_apple_canvas))]
            {
                let result = s
                    .engine()
                    .map(|loaded| loaded.engine.update_owner(owner, sample.as_ref().copied()));
                s.record_resize_with_insets(result)
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (s, owner, sample);
                -1
            }
        }

        /// # Safety
        /// The session is live and exclusive. A non-null sample is readable for this call.
        #[export_name = concat!($prefix, "update_owner_with_keyboard")]
        pub unsafe extern "C" fn exact_session_update_owner_with_keyboard(
            raw: *mut c_void,
            owner: $crate::ContentOwnerId,
            sample: *const $crate::OwnerSample,
            keyboard: f32,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(not(exact_apple_canvas))]
            {
                let result = s.engine().map(|loaded| {
                    loaded.engine.update_owner_with_keyboard(
                        owner,
                        sample.as_ref().copied(),
                        keyboard,
                    )
                });
                s.record_resize_with_insets(result)
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (s, owner, sample, keyboard);
                -1
            }
        }

        $crate::controller_entry!(
            $crate::captured_session::Session<$engine>,
            export_name = concat!($prefix, "update_controller"),
            export_name = concat!($prefix, "update_controller_regions"),
            export_name = concat!($prefix, "update_controller_chain")
        );

        #[export_name = concat!($prefix, "target_id")]
        pub unsafe extern "C" fn exact_session_target_id(
            raw: *mut c_void,
            len: *mut usize,
        ) -> *const u8 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(exact_core_product)]
            let target = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.target_content_identifier());
            #[cfg(not(exact_core_product))]
            let target = None;
            $crate::window::write_target_id_out(s, target, len)
        }

        #[export_name = concat!($prefix, "sync_auth_fence")]
        pub unsafe extern "C" fn exact_session_sync_auth_fence(raw: *mut c_void) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                return loaded.engine.sync_auth_fence();
            }
            #[cfg(not(exact_core_product))]
            let _ = s;
            false
        }

        #[cfg(exact_apple_world)]
        #[export_name = concat!($prefix, "set_surface_record")]
        pub unsafe extern "C" fn exact_session_set_surface_record(
            raw: *mut c_void,
            name: *const u8,
            name_len: usize,
            json: *const u8,
            json_len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let Some(name) = $crate::window::read_utf8_slice(name, name_len) else {
                return false;
            };
            let json = if json.is_null() {
                None
            } else {
                let Some(text) = $crate::window::read_utf8_slice(json, json_len) else {
                    return false;
                };
                Some(text)
            };
            #[cfg(exact_core_product)]
            if let Ok(loaded) = s.engine() {
                return loaded.engine.set_surface_record(name, json)
                    == exact_engine_api::Verdict::Accepted;
            }
            #[cfg(not(exact_core_product))]
            let _ = (s, name, json);
            false
        }

        #[cfg(exact_apple_world)]
        #[export_name = concat!($prefix, "take_surface_message")]
        pub unsafe extern "C" fn exact_session_take_surface_message(
            raw: *mut c_void,
            target_out: *mut *const u8,
            target_len_out: *mut usize,
            text_out: *mut *const u8,
            text_len_out: *mut usize,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(exact_core_product)]
            let message = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.pop_surface_message())
                .map(|msg| (msg.target, msg.text));
            #[cfg(not(exact_core_product))]
            let message = None;
            $crate::window::write_surface_message_out(
                s,
                message,
                target_out,
                target_len_out,
                text_out,
                text_len_out,
            )
        }

        #[export_name = concat!($prefix, "take_host_commands")]
        pub unsafe extern "C" fn exact_session_take_host_commands(
            raw: *mut c_void,
            context: *mut c_void,
            receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
        ) -> u32 {
            if raw.is_null() {
                return 0;
            }
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let Ok(loaded) = s.engine() else {
                return 0;
            };
            $crate::window::deliver_host_commands(&mut loaded.engine, None, context, receive)
        }

        #[export_name = concat!($prefix, "acknowledge_host_commands")]
        pub unsafe extern "C" fn exact_session_acknowledge_host_commands(
            raw: *mut c_void,
            shown: *const exact_scene::Acknowledgement,
            context: *mut c_void,
            receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
        ) -> u32 {
            if raw.is_null() || shown.is_null() {
                return 0;
            }
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let Ok(loaded) = s.engine() else {
                return 0;
            };
            $crate::window::deliver_host_commands(
                &mut loaded.engine,
                Some(*shown),
                context,
                receive,
            )
        }

        #[export_name = concat!($prefix, "app_scheme")]
        pub unsafe extern "C" fn exact_session_app_scheme(raw: *mut c_void) -> u8 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(all(exact_core_product, not(exact_core_no_std)))]
            {
                s.engine()
                    .ok()
                    .map_or(0, |loaded| loaded.engine.app_scheme())
            }
            #[cfg(not(all(exact_core_product, not(exact_core_no_std))))]
            {
                let _ = s;
                0
            }
        }

        #[export_name = concat!($prefix, "take_window_intent")]
        pub unsafe extern "C" fn exact_session_take_window_intent(
            raw: *mut c_void,
            url_out: *mut *const u8,
            url_len_out: *mut usize,
            target_out: *mut *const u8,
            target_len_out: *mut usize,
            flag_out: *mut bool,
            epoch_out: *mut u64,
        ) -> u32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(exact_core_product)]
            let intent = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.pop_window_intent());
            #[cfg(not(exact_core_product))]
            let intent = None;
            $crate::window::write_window_intent_out(
                s.window_io(),
                intent,
                url_out,
                url_len_out,
                target_out,
                target_len_out,
                flag_out,
                epoch_out,
            )
        }

        #[export_name = concat!($prefix, "export_nav")]
        pub unsafe extern "C" fn exact_session_export_nav(
            raw: *mut c_void,
            len: *mut usize,
        ) -> *const u8 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            #[cfg(exact_core_product)]
            let exported = s
                .engine()
                .ok()
                .and_then(|loaded| loaded.engine.export_nav_snapshot());
            #[cfg(not(exact_core_product))]
            let exported = None;
            $crate::window::write_export_nav_out(s, exported, len)
        }

        #[export_name = concat!($prefix, "restore_nav")]
        pub unsafe extern "C" fn exact_session_restore_nav(
            raw: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            if bytes.is_null() || len == 0 {
                return false;
            }
            let raw_bytes = slice::from_raw_parts(bytes, len);
            #[cfg(exact_core_product)]
            {
                let result = s
                    .engine()
                    .and_then(|loaded| loaded.engine.restore_nav_snapshot(raw_bytes));
                return s.record(result);
            }
            #[cfg(not(exact_core_product))]
            {
                let _ = (s, raw_bytes);
                false
            }
        }
    };
}
