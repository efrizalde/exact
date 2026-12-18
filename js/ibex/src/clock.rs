//! Ibex's clock callback returns an integer and cannot throw. Refuse at the
//! callable entries before touching it, including during template capture.
use ibex_value::Value;
use ibex_vm::builtins::BuiltinId;
use ibex_vm::cap_table::CapCallback;
use ibex_vm::host::HostClock;
use ibex_vm::subsystems::DateHooks;
use ibex_vm::subsystems_init::DATE_HOOKS;
use ibex_vm::Vm;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

fn denied(vm: &mut Vm) -> Value {
    vm.make_type_error("Reading time requires the clock grant")
}

static NO_CLOCK: DateHooks = DateHooks {
    call_builtin: |vm, id, this, args| {
        if id == BuiltinId::DateCtor {
            return Err(denied(vm));
        }
        (DATE_HOOKS.call_builtin)(vm, id, this, args)
    },
    construct: |vm, args| {
        if args.is_empty() {
            return Err(denied(vm));
        }
        (DATE_HOOKS.construct)(vm, args)
    },
    ..DATE_HOOKS
};

/// The VM helper reports elapsed milliseconds on a system clock and epoch
/// milliseconds on a fixed clock. Preserve that distinction under a marked clock.
pub(crate) fn now(allowed: bool, fixed: Option<i64>, reads: Arc<AtomicU64>) -> CapCallback {
    if !allowed {
        return Box::new(|vm, _, _| Err(denied(vm)));
    }
    Box::new(move |vm, _, _| {
        reads.fetch_add(1, Ordering::Relaxed);
        let ms = fixed.map_or_else(
            || vm.start_instant.elapsed().as_secs_f64() * 1000.0,
            |ms| ms as f64,
        );
        Ok(Value::from_f64(ms))
    })
}

pub(crate) fn bind(vm: &mut Vm, allowed: bool, fixed: Option<i64>, reads: Arc<AtomicU64>) {
    // A reset restores the template's functions but keeps the shell's subsystem hooks.
    vm.subsystems.date = Some(if allowed { &DATE_HOOKS } else { &NO_CLOCK });
    #[cfg(any(target_vendor = "apple", target_os = "android", target_os = "linux"))]
    {
        vm.host_env_mut().time_zone = (allowed && fixed.is_none())
            .then(|| ibex_vm::host::HostTimeZone::new(Arc::new(device::Zone(reads.clone()))));
    }
    vm.host_env_mut().clock = if allowed {
        let source = fixed.map_or(HostClock::System, HostClock::Fixed);
        HostClock::Callback(Arc::new(move || {
            reads.fetch_add(1, Ordering::Relaxed);
            source.now_ms()
        }))
    } else {
        HostClock::Fixed(0)
    };
}

#[cfg(any(target_vendor = "apple", target_os = "android", target_os = "linux"))]
mod device {
    use super::*;
    use ibex_vm::host::TimeZone;

    /// A local field of an explicit date can depend on device settings even when
    /// the module never calls Date.now(). Mark that read before template capture.
    #[derive(Debug)]
    pub(super) struct Zone(pub Arc<AtomicU64>);

    fn offset(utc_ms: i64) -> i32 {
        let seconds = match libc::time_t::try_from(utc_ms.div_euclid(1000)) {
            Ok(seconds) => seconds,
            Err(_) => return 0,
        };
        let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: localtime_r initializes the record on success. Only copy the
        // numeric offset, since a zone change can invalidate the name pointer.
        unsafe {
            if libc::localtime_r(&seconds, local.as_mut_ptr()).is_null() {
                return 0;
            }
            local.assume_init().tm_gmtoff as i32
        }
    }

    impl TimeZone for Zone {
        fn offset_seconds(&self, utc_ms: i64) -> i32 {
            self.0.fetch_add(1, Ordering::Relaxed);
            offset(utc_ms)
        }

        fn local_offset_seconds(&self, wall_ms: i64) -> i32 {
            self.0.fetch_add(1, Ordering::Relaxed);
            // ECMA-262 UTC(t) uses the earlier offset in a repeated or skipped
            // hour. Start before the transition and check which instants map back.
            let before = offset(wall_ms.saturating_sub(86_400_000));
            let at = |seconds: i32| offset(wall_ms.saturating_sub(i64::from(seconds) * 1000));
            let after = at(before);
            if after != before && at(after) == after {
                after
            } else {
                before
            }
        }

        fn display_name(&self, utc_ms: i64) -> String {
            let minutes = offset(utc_ms) / 60;
            let sign = if minutes < 0 { '-' } else { '+' };
            let abs = minutes.abs();
            format!("GMT{sign}{:02}:{:02}", abs / 60, abs % 60)
        }

        // Named zones belong to the separately linked Intl catalogue.
        fn name(&self) -> &str {
            "local"
        }

        fn lookup(&self, _: &str) -> Option<Arc<dyn TimeZone>> {
            None
        }
    }
}
