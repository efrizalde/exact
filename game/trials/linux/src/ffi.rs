//! The caller owns the session and uses it serially on its creating thread.
use super::Canvas;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn attempt<T>(run: impl FnOnce() -> Result<T, String>) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(value)) => Some(value),
        Ok(Err(why)) => {
            eprintln!("World unavailable: {why}");
            None
        }
        Err(_) => None,
    }
}

/// # Safety
/// The bundle must be readable for this call. Destroy the returned session once.
#[cfg(not(feature = "plant"))]
#[cfg_attr(feature = "swarm", export_name = "exact_linux_vector_swarm_v1")]
#[cfg_attr(not(feature = "swarm"), export_name = "exact_linux_chronobounce_v1")]
pub unsafe extern "C" fn open(bundle: *const u8, len: usize) -> *mut Canvas {
    attempt(|| {
        let pin = option_env!("EXACT_LINUX_SHA").ok_or("build with the shader bundle digest")?;
        // SAFETY: The caller owns the immutable bundle through construction.
        let bytes = unsafe { std::slice::from_raw_parts(bundle, len) };
        Canvas::open(bytes, pin).map(|canvas| Box::into_raw(Box::new(canvas)))
    })
    .unwrap_or_default()
}

/// # Safety
/// Both slices are readable during this call. Destroy the new session once.
#[cfg(feature = "plant")]
#[no_mangle]
pub unsafe extern "C" fn exact_linux_plant_life_v1(
    shaders: *const u8,
    shader_len: usize,
    art: *const u8,
    art_len: usize,
) -> *mut Canvas {
    attempt(|| {
        let pin = option_env!("EXACT_LINUX_SHA").ok_or("build with the shader bundle digest")?;
        // SAFETY: The host owns the immutable bundles until construction returns.
        let (shaders, art) = unsafe {
            (
                std::slice::from_raw_parts(shaders, shader_len),
                std::slice::from_raw_parts(art, art_len),
            )
        };
        let mut canvas = Canvas::garden(shaders, pin, art)?;
        canvas.sound = canvas.world.audio_output().map(super::sound::controller);
        Ok(Box::into_raw(Box::new(canvas)))
    })
    .unwrap_or_default()
}

/// # Safety
/// Use a live, exclusively held session and readable UTF-8 input.
/// After any failed operation the caller may only destroy the session.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_post_v1(
    canvas: *mut Canvas,
    at: u64,
    ptr: *const u8,
    len: usize,
) -> bool {
    attempt(|| {
        // SAFETY: The session and input remain live for this synchronous call.
        let (canvas, bytes) = unsafe { (&mut *canvas, std::slice::from_raw_parts(ptr, len)) };
        canvas.post(at, std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
    })
    .is_some()
}

/// # Safety
/// The session is exclusive. The UTF-8 key name lives through this call.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_key_v1(
    canvas: *mut Canvas,
    at: u64,
    ptr: *const u8,
    len: usize,
    down: bool,
) -> bool {
    attempt(|| {
        // SAFETY: The caller retains the session and the key until return.
        let (canvas, bytes) = unsafe { (&mut *canvas, std::slice::from_raw_parts(ptr, len)) };
        canvas.key(
            at,
            std::str::from_utf8(bytes).map_err(|e| e.to_string())?,
            down,
        )
    })
    .is_some()
}

/// # Safety
/// Use a live, exclusively held session. The event codes in order from one
/// are down, move, up, cancel, blur, focus, hide and show.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_event_v1(
    canvas: *mut Canvas,
    at: u64,
    code: u8,
    x: f64,
    y: f64,
) -> bool {
    // SAFETY: The session is live and exclusive through this synchronous call.
    attempt(|| unsafe { (&mut *canvas).event(at, code, [x, y]) }).is_some()
}

/// Drain a whole frame's cues. The desktop service plays one short tap.
///
/// # Safety
/// The session is live and exclusive, with no outstanding frame views.
#[cfg(feature = "plant")]
#[no_mangle]
pub unsafe extern "C" fn exact_linux_tap_v1(canvas: *mut Canvas) -> bool {
    // SAFETY: The worker has already copied the previous frame.
    attempt(|| Ok(unsafe { !(&mut *canvas).world.take_haptics().is_empty() })).unwrap_or(false)
}

/// # Safety
/// The caller owns the session and supplies writable output slots. Returned RGBA8
/// and UTF-8 views expire at the next call on this session.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_frame_v1(
    canvas: *mut Canvas,
    w: u32,
    h: u32,
    at: u64,
    period: u64,
    rgba: *mut *const u8,
    json: *mut *const u8,
    len: *mut usize,
) -> bool {
    attempt(|| {
        // SAFETY: Only the owning thread calls the session.
        let canvas = unsafe { &mut *canvas };
        canvas.draw([w, h], at, period)?;
        // SAFETY: All three slots are valid and independent. draw checked w*h*4.
        unsafe {
            *rgba = canvas.rgba.as_ptr();
            *json = canvas.record.as_ptr();
            *len = canvas.record.len();
        }
        Ok(())
    })
    .is_some()
}

/// Restore before the first frame. Return 0 for ready, 1 to offer to
/// archive damaged bytes, 2 for an unavailable slot, or 3 for an intact
/// save that this version cannot load.
///
/// # Safety
/// Use an exclusive fresh session and a readable host-provided path.
/// On rejection only archive and close may follow.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_keep_v1(
    canvas: *mut Canvas,
    path: *const u8,
    len: usize,
) -> u8 {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path};
    attempt(|| {
        // SAFETY: Both borrows end before the caller regains control.
        let (canvas, path) = unsafe { (&mut *canvas, std::slice::from_raw_parts(path, len)) };
        canvas
            .attach_slot(Path::new(OsStr::from_bytes(path)))
            .map(|state| state as u8)
    })
    .unwrap_or(2)
}

/// Commit or retry (0), discard a failed capture (1) or archive (2).
///
/// # Safety
/// Use the exclusively owned session between frames. Resolve a failed
/// write before admitting further input.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_save_v1(canvas: *mut Canvas, op: u8) -> bool {
    // SAFETY: No other call uses this session during the write.
    attempt(|| unsafe { &mut *canvas }.persist(op)).is_some()
}

/// # Safety
/// Consume a live session exactly once, with no outstanding image views.
#[no_mangle]
pub unsafe extern "C" fn exact_linux_close_v1(canvas: *mut Canvas) {
    attempt(|| {
        // SAFETY: The handle originated in Box::into_raw above and is now retired.
        let mut canvas = unsafe { Box::from_raw(canvas) };
        if canvas.size != [0, 0] {
            canvas.state(exact_game_host::Event::Detach)?;
        }
        Ok(())
    });
}
