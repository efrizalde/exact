//! Idle reclamation for AppKit workers (LLP 1252 §8).
use super::{Arc, Condvar, Mutex, PublishedMeta};
use std::ffi::{c_char, c_void};
use std::sync::Weak;
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_secs(3);
const QOS_CLASS_UTILITY: isize = 0x11;
const RTLD_DEFAULT: *mut c_void = (-2isize) as *mut c_void;
type Session = (Mutex<PublishedMeta>, Condvar);

extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    static mach_task_self_: u32;
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    fn dispatch_time(when: u64, delta: i64) -> u64;
    fn dispatch_after_f(
        when: u64,
        queue: *mut c_void,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
}

fn release_malloc_pages() {
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        // Older systems have a different flush ABI. The accounting trap arrived
        // with the four-argument routine in mach/mach_vm.defs on macOS 26.
        let trap = c"mach_vm_reclaim_update_kernel_accounting_trap";
        if dlsym(RTLD_DEFAULT, trap.as_ptr()).is_null() {
            return;
        }
        let flush = dlsym(
            RTLD_DEFAULT,
            c"mach_vm_deferred_reclamation_buffer_flush".as_ptr(),
        );
        if !flush.is_null() {
            let flush: unsafe extern "C" fn(u32, u32, *mut u64, *mut u64) -> i32 =
                std::mem::transmute(flush);
            // Borrow the process's send right. Acquiring one per turn would leak it.
            let (mut reclaimed, mut next_deadline) = (0, 0);
            flush(
                mach_task_self_,
                u32::MAX,
                &mut reclaimed,
                &mut next_deadline,
            );
        }
    }
}

#[derive(Default)]
pub(super) struct IdleRelief {
    deadline: Option<Instant>,
    scrolling: usize,
}

impl IdleRelief {
    // A pending deadline owns exactly one callback. Input and receipts can
    // move it but only a burst or a scroll settlement starts a fresh one.
    pub(super) fn activity(&mut self, session: &Arc<Session>, burst: bool) {
        if self.scrolling != 0 || (!burst && self.deadline.is_none()) {
            return;
        }
        if self.deadline.replace(Instant::now() + QUIET).is_none() {
            schedule_after(session, QUIET);
        }
    }

    pub(super) fn scroll(&mut self, session: &Arc<Session>, active: bool) {
        if active {
            self.scrolling += 1;
        } else {
            self.scrolling = self.scrolling.saturating_sub(1);
            self.activity(session, true);
        }
    }

    fn remaining(&mut self, now: Instant) -> Option<Duration> {
        let due = self.deadline?;
        if now >= due || self.scrolling != 0 {
            self.deadline = None;
        }
        (self.scrolling == 0).then(|| due.saturating_duration_since(now))
    }
}

fn schedule_after(session: &Arc<Session>, delay: Duration) {
    let context = Weak::into_raw(Arc::downgrade(session)).cast_mut().cast();
    unsafe {
        let queue = dispatch_get_global_queue(QOS_CLASS_UTILITY, 0);
        let when = dispatch_time(0, delay.as_nanos() as i64);
        dispatch_after_f(when, queue, context, on_timer);
    }
}

unsafe extern "C" fn on_timer(context: *mut c_void) {
    // Dispatch consumes the weak reference once, even if the window has closed.
    let Some(session) = Weak::from_raw(context.cast::<Session>()).upgrade() else {
        return;
    };
    let Ok(mut meta) = session.0.lock() else {
        return;
    };
    if meta.closed {
        return;
    }
    let remaining = meta.idle_relief.remaining(Instant::now());
    drop(meta);
    match remaining {
        Some(Duration::ZERO) => release_malloc_pages(),
        Some(delay) => schedule_after(&session, delay),
        None => {}
    }
}

#[cfg(all(test, not(feature = "shown-archive"), not(exact_core_product)))]
#[path = "worker_boot_tests.rs"]
mod tests;
