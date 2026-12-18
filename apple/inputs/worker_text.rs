use super::*;

/// Session-owned styled text measurement callback carrying an opaque context pointer
/// (allocated and freed strictly on the worker thread — zero global state, `P12`).
pub type WorkerStyledMeasure = unsafe extern "C" fn(
    *mut c_void,
    *const exact_scene::MeasureRun,
    usize,
    *const exact_scene::MeasureParagraph,
    *const u8,
    usize,
    f32,
    *mut Metrics,
);
pub type WorkerPlainMeasure =
    unsafe extern "C" fn(*mut c_void, *const u8, usize, f32, f32, *mut Metrics);
pub type WorkerCtxCreate = unsafe extern "C" fn() -> *mut c_void;
pub type WorkerCtxDrop = unsafe extern "C" fn(*mut c_void);

pub(super) struct ContextStyledMeasure {
    pub(super) ctx: *mut c_void,
    pub(super) measure: WorkerStyledMeasure,
    pub(super) drop_fn: WorkerCtxDrop,
}

impl Drop for ContextStyledMeasure {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            unsafe { (self.drop_fn)(self.ctx) };
            self.ctx = ptr::null_mut();
        }
    }
}

impl StyledPlatform for ContextStyledMeasure {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        self.request(r, false)
    }

    #[cfg(exact_native)]
    fn measure_single_line_field(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        self.request(r, true)
    }
}

impl ContextStyledMeasure {
    fn request(&self, r: &exact_scene::text::Measurement<'_>, single_line: bool) -> Metrics {
        let (runs, paragraph, arena, width) =
            exact_apple_session::styled_measurement(r, single_line);
        let mut result = Metrics {
            width: f32::NAN,
            height: f32::NAN,
            baseline: f32::NAN,
        };
        unsafe {
            (self.measure)(
                self.ctx,
                runs.as_ptr(),
                runs.len(),
                &paragraph,
                arena.as_ptr(),
                arena.len(),
                width,
                &mut result,
            )
        };
        result
    }
}
