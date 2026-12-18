//! An inspector reads the displayed frame and reports attachment in input order.
use super::*;
use exact_apple_session::ColumnRectC;

pub(super) fn project(engine: &CoreEngine) -> ColumnRectC {
    engine
        .inspector_column()
        .map(|r| ColumnRectC {
            column: u32::from(r.column),
            x_px: r.x_px,
            width_px: r.width_px,
            visible: r.visible,
        })
        .unwrap_or_default()
}

/// # Safety
/// The main thread owns the live session.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_inspector_column(raw: *mut c_void) -> ColumnRectC {
    let session = &*raw.cast::<WorkerSession>();
    session.frame_value(|frame| frame.column)
}

/// # Safety
/// The caller owns the live AppKit worker session.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_attach_inspector(
    raw: *mut c_void,
    visit: u64,
    owner: ContentOwnerId,
    attached: bool,
) -> i32 {
    let session = &mut *raw.cast::<WorkerSession>();
    session.post_window("inspector", (-1, -2), |worker| {
        worker.attach_inspector(visit, owner, attached)
    })
}

/// # Safety
/// The session is exclusive. All three measurements are readable for this call.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_update_column(
    raw: *mut c_void,
    owner: ContentOwnerId,
    report: *const OwnerSample,
    geometry: *const SheetGeometry,
    frames: *const WindowFrames,
) -> i32 {
    let (Some(&report), Some(&geometry), Some(&frames)) =
        (report.as_ref(), geometry.as_ref(), frames.as_ref())
    else {
        return -1;
    };
    let session = &mut *raw.cast::<WorkerSession>();
    session.post_window("column update", (-1, -2), |worker| {
        worker.update_column(owner, report, geometry, frames)
    })
}

// A clear with unchanged layout has no frame. Complete it against the
// displayed frame only when no earlier projection awaits acknowledgement.
pub(super) fn finish_clears(core: &WorkerCore) {
    let clears = core.requests.clears;
    if clears == 0 {
        return;
    }
    let wake = {
        let mut meta = core.meta.0.lock().unwrap();
        let Some(frame) = meta.appkit.visible.as_mut() else {
            return;
        };
        if frame.clears == clears {
            return;
        }
        Arc::make_mut(frame).clears = clears;
        meta.wake.clone()
    };
    if let Some(wake) = wake {
        wake.call();
    }
}

/// # Safety
/// The main thread owns the live session.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_owners_released(raw: *mut c_void) -> bool {
    let session = &*raw.cast::<WorkerSession>();
    let meta = session.meta.0.lock().unwrap();
    let app = &meta.appkit;
    app.clears_sent == app.visible.as_ref().map_or(0, |f| f.clears)
}
