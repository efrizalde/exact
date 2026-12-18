#![allow(dead_code)]
//! Host-testable JNI exception-safe measurement guard (`LLP 1247.000` D4).
//!
//! Keeps the JNI pending-exception check testable on macOS/Linux hosts (without compiling the
//! full `#[cfg(target_os = "android")]` `jni` module) while sharing the exact invocation path
//! with `JniMeasure::measure`.

use exact_engine_api::Metrics;

/// Minimal operations required to invoke `TextMeasurer.measure(...)` safely across JNI.
pub(crate) trait MeasureOps {
    type JString;
    fn new_string(&mut self, text: &str) -> Option<Self::JString>;
    #[allow(clippy::too_many_arguments)]
    fn invoke_measure(
        &mut self,
        jtext: &Self::JString,
        font_size: f32,
        font_weight: u16,
        font_family: u16,
        italic: bool,
        line_height: f32,
        tabular_nums: bool,
        max_width: f32,
    );
    fn delete_local_ref(&mut self, jtext: Self::JString);
    fn exception_pending(&mut self) -> bool;
    fn clear_exception(&mut self);
    fn read_out_array(&mut self, out: &mut [f32; 3]);
}

#[inline]
pub(crate) fn fallback_metrics(font_size: f32) -> Metrics {
    Metrics {
        width: 0.0,
        height: font_size * 1.25,
        baseline: font_size,
    }
}

/// Invoke `TextMeasurer.measure` through `ops`, clearing any pending Java exception and
/// returning deterministic fallback metrics without calling `GetFloatArrayRegion` when an
/// exception is pending.
#[allow(clippy::too_many_arguments)]
pub(crate) fn guarded_measure<O: MeasureOps>(
    ops: &mut O,
    text: &str,
    font_size: f32,
    font_weight: u16,
    font_family: u16,
    italic: bool,
    line_height: f32,
    tabular_nums: bool,
    max_width: f32,
) -> Metrics {
    let Some(jtext) = ops.new_string(text) else {
        if ops.exception_pending() {
            ops.clear_exception();
        }
        return fallback_metrics(font_size);
    };
    if ops.exception_pending() {
        ops.clear_exception();
        ops.delete_local_ref(jtext);
        return fallback_metrics(font_size);
    }
    ops.invoke_measure(
        &jtext,
        font_size,
        font_weight,
        font_family,
        italic,
        line_height,
        tabular_nums,
        max_width,
    );
    if ops.exception_pending() {
        ops.clear_exception();
        ops.delete_local_ref(jtext);
        return fallback_metrics(font_size);
    }
    ops.delete_local_ref(jtext);
    let mut out = [0.0f32; 3];
    ops.read_out_array(&mut out);
    if ops.exception_pending() {
        ops.clear_exception();
        return fallback_metrics(font_size);
    }
    Metrics {
        width: out[0],
        height: out[1],
        baseline: out[2],
    }
}

/// Minimal operations required to invoke `AuthFenceWaker.onAuthFenceWake()` safely across JNI.
pub(crate) trait WakeOps {
    fn invoke_wake(&mut self);
    fn exception_pending(&mut self) -> bool;
    fn clear_exception(&mut self);
}

/// Invoke `onAuthFenceWake()` and clear any pending Java exception before returning to the
/// enclosing JNI call (`press`, `text`, `open`, etc.) so CheckJNI never aborts on subsequent
/// JNI calls in the same native frame.
pub(crate) fn guarded_wake<O: WakeOps>(ops: &mut O) -> bool {
    ops.invoke_wake();
    if ops.exception_pending() {
        ops.clear_exception();
        return false;
    }
    true
}

/// Host-testable model of scoped JNI thread attachment (`ScopedEnv::attach` / `Drop`).
pub(crate) trait VmAttachOps {
    type Env: Copy;
    fn get_env(&mut self) -> Option<Self::Env>;
    fn attach_current_thread(&mut self) -> Option<Self::Env>;
    fn detach_current_thread(&mut self);
}

/// Run `f` with a live JNI env, attaching transiently if the current thread was not already
/// attached and detaching before returning so Rust worker threads never leak attachments.
pub(crate) fn with_scoped_env<V: VmAttachOps, R>(
    vm: &mut V,
    f: impl FnOnce(&mut V, V::Env) -> R,
) -> Option<R> {
    let (env, attached) = match vm.get_env() {
        Some(env) => (env, false),
        None => (vm.attach_current_thread()?, true),
    };
    let out = f(vm, env);
    if attached {
        vm.detach_current_thread();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeOps {
        throw_on_new_string: bool,
        throw_on_invoke: bool,
        pending: bool,
        cleared: usize,
        deleted: usize,
        array_reads: usize,
        panic_on_array_read: bool,
        result: [f32; 3],
    }

    impl MeasureOps for FakeOps {
        type JString = u64;
        fn new_string(&mut self, _text: &str) -> Option<Self::JString> {
            if self.throw_on_new_string {
                self.pending = true;
                return None;
            }
            Some(42)
        }
        fn invoke_measure(
            &mut self,
            _jtext: &Self::JString,
            _font_size: f32,
            _font_weight: u16,
            _font_family: u16,
            _italic: bool,
            _line_height: f32,
            _tabular_nums: bool,
            _max_width: f32,
        ) {
            if self.throw_on_invoke {
                self.pending = true;
            }
        }
        fn delete_local_ref(&mut self, _jtext: Self::JString) {
            self.deleted += 1;
        }
        fn exception_pending(&mut self) -> bool {
            self.pending
        }
        fn clear_exception(&mut self) {
            self.cleared += 1;
            self.pending = false;
        }
        fn read_out_array(&mut self, out: &mut [f32; 3]) {
            assert!(
                !self.panic_on_array_read,
                "GetFloatArrayRegion must never be called while a JNI exception is pending"
            );
            self.array_reads += 1;
            *out = self.result;
        }
    }

    #[test]
    fn jni_measure_guard_clears_pending_exception_and_skips_array_read() {
        // 1. Java exception thrown inside `TextMeasurer.measure`: must clear exception,
        //    release local string ref, skip `GetFloatArrayRegion`, and return fallback metrics.
        let mut ops = FakeOps {
            throw_on_new_string: false,
            throw_on_invoke: true,
            pending: false,
            cleared: 0,
            deleted: 0,
            array_reads: 0,
            panic_on_array_read: true,
            result: [100.0, 20.0, 16.0],
        };
        let got = guarded_measure(&mut ops, "hello", 16.0, 400, 0, false, 0.0, false, 300.0);
        assert_eq!(got, fallback_metrics(16.0));
        assert_eq!(ops.cleared, 1);
        assert_eq!(ops.deleted, 1);
        assert_eq!(ops.array_reads, 0);
        assert!(!ops.pending);

        // 2. NewStringUTF OOM/null failure with pending exception clears cleanly.
        let mut oom_ops = FakeOps {
            throw_on_new_string: true,
            throw_on_invoke: false,
            pending: false,
            cleared: 0,
            deleted: 0,
            array_reads: 0,
            panic_on_array_read: true,
            result: [0.0; 3],
        };
        assert_eq!(
            guarded_measure(
                &mut oom_ops,
                "hello",
                12.0,
                400,
                0,
                false,
                0.0,
                false,
                300.0
            ),
            fallback_metrics(12.0)
        );
        assert_eq!(oom_ops.cleared, 1);
        assert_eq!(oom_ops.array_reads, 0);

        // 3. Normal non-throwing call reads the float array and returns measured metrics.
        let mut ok_ops = FakeOps {
            throw_on_new_string: false,
            throw_on_invoke: false,
            pending: false,
            cleared: 0,
            deleted: 0,
            array_reads: 0,
            panic_on_array_read: false,
            result: [88.5, 22.0, 17.5],
        };
        let measured =
            guarded_measure(&mut ok_ops, "hello", 16.0, 400, 0, false, 0.0, false, 300.0);
        assert_eq!(
            measured,
            Metrics {
                width: 88.5,
                height: 22.0,
                baseline: 17.5,
            }
        );
        assert_eq!(ok_ops.cleared, 0);
        assert_eq!(ok_ops.deleted, 1);
        assert_eq!(ok_ops.array_reads, 1);
    }

    #[test]
    fn jni_callback_clears_pending_exception_and_scoped_env_detaches_transient_threads() {
        // 1. Throwing onAuthFenceWake() must clear the pending JNI exception before returning.
        struct FakeWake {
            throws: bool,
            pending: bool,
            cleared: usize,
            invoked: usize,
        }
        impl WakeOps for FakeWake {
            fn invoke_wake(&mut self) {
                self.invoked += 1;
                if self.throws {
                    self.pending = true;
                }
            }
            fn exception_pending(&mut self) -> bool {
                self.pending
            }
            fn clear_exception(&mut self) {
                self.cleared += 1;
                self.pending = false;
            }
        }
        let mut throwing = FakeWake {
            throws: true,
            pending: false,
            cleared: 0,
            invoked: 0,
        };
        assert!(!guarded_wake(&mut throwing));
        assert_eq!(throwing.invoked, 1);
        assert_eq!(throwing.cleared, 1);
        assert!(!throwing.pending);

        let mut clean = FakeWake {
            throws: false,
            pending: false,
            cleared: 0,
            invoked: 0,
        };
        assert!(guarded_wake(&mut clean));
        assert_eq!(clean.invoked, 1);
        assert_eq!(clean.cleared, 0);
        assert!(!clean.pending);

        // 2. ScopedEnv attaches transiently on unattached threads and always detaches on drop,
        //    while leaving already-attached threads attached.
        struct FakeVm {
            already_attached: bool,
            attaches: usize,
            detaches: usize,
            active_attached: bool,
        }
        impl VmAttachOps for FakeVm {
            type Env = usize;
            fn get_env(&mut self) -> Option<Self::Env> {
                if self.already_attached {
                    Some(0x1000)
                } else {
                    None
                }
            }
            fn attach_current_thread(&mut self) -> Option<Self::Env> {
                self.attaches += 1;
                self.active_attached = true;
                Some(0x2000)
            }
            fn detach_current_thread(&mut self) {
                assert!(self.active_attached, "detach called without active attach");
                self.detaches += 1;
                self.active_attached = false;
            }
        }

        // Already-attached thread: no attach, no detach.
        let mut attached_vm = FakeVm {
            already_attached: true,
            attaches: 0,
            detaches: 0,
            active_attached: false,
        };
        let env_ptr = with_scoped_env(&mut attached_vm, |_, env| env).unwrap();
        assert_eq!(env_ptr, 0x1000);
        assert_eq!(attached_vm.attaches, 0);
        assert_eq!(attached_vm.detaches, 0);

        // Unattached Rust worker thread: attaches once, executes body, then detaches once.
        let mut worker_vm = FakeVm {
            already_attached: false,
            attaches: 0,
            detaches: 0,
            active_attached: false,
        };
        let mut saw_attached_inside = false;
        let worker_env = with_scoped_env(&mut worker_vm, |vm, env| {
            saw_attached_inside = vm.active_attached;
            env
        })
        .unwrap();
        assert_eq!(worker_env, 0x2000);
        assert!(saw_attached_inside);
        assert_eq!(worker_vm.attaches, 1);
        assert_eq!(worker_vm.detaches, 1);
        assert!(!worker_vm.active_attached);

        // 3. Source contracts: jni.rs uses ScopedEnv with VM_DETACH_CURRENT_THREAD (index 5)
        //    instead of leaking current_env, and jni/window.rs uses guarded_wake + ScopedEnv::attach
        //    in both wake() and Drop.
        let jni_src = include_str!("jni.rs");
        let win_src = include_str!("jni/window.rs");
        assert!(jni_src.contains("const VM_DETACH_CURRENT_THREAD: usize = 5;"));
        assert!(jni_src.contains("pub(super) struct ScopedEnv"));
        assert!(!jni_src.contains("unsafe fn current_env("));
        assert!(win_src.contains("guarded_wake(&mut ops)"));
        let drop_start = win_src
            .find("impl Drop for JniCallback")
            .expect("Drop impl");
        let drop_end = drop_start + win_src[drop_start..].find("#[no_mangle]").unwrap();
        let drop_body = &win_src[drop_start..drop_end];
        assert!(
            drop_body.contains("ScopedEnv::attach(self.vm)")
                && drop_body.contains("delete_global_ref(guard.raw(), self.global_ref)"),
            "JniCallback::drop must transiently attach via ScopedEnv to release global_ref: {drop_body}"
        );
    }
}
