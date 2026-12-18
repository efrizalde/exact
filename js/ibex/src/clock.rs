//! Ibex's clock callback returns an integer and cannot throw. Refuse at the
//! callable entries before touching it, including during template capture.
use ibex_value::Value;
use ibex_vm::builtins::BuiltinId;
use ibex_vm::cap_table::CapCallback;
use ibex_vm::host::HostClock;
use ibex_vm::subsystems::DateHooks;
use ibex_vm::subsystems_init::DATE_HOOKS;
use ibex_vm::Vm;
use std::cell::Cell;
use std::rc::Rc;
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
pub(crate) fn now(allowed: bool, fixed: Option<i64>, reads: Rc<Cell<u64>>) -> CapCallback {
    if !allowed {
        return Box::new(|vm, _, _| Err(denied(vm)));
    }
    Box::new(move |vm, _, _| {
        reads.set(reads.get() + 1);
        let ms = fixed.map_or_else(
            || vm.start_instant.elapsed().as_secs_f64() * 1000.0,
            |ms| ms as f64,
        );
        Ok(Value::from_f64(ms))
    })
}

pub(crate) fn bind(vm: &mut Vm, allowed: bool, fixed: Option<i64>, reads: Rc<Cell<u64>>) {
    // A reset restores the template's functions but keeps the shell's subsystem hooks.
    vm.subsystems.date = Some(if allowed { &DATE_HOOKS } else { &NO_CLOCK });
    vm.host_env_mut().clock = if allowed {
        let source = fixed.map_or(HostClock::System, HostClock::Fixed);
        HostClock::Callback(Arc::new(move || {
            reads.set(reads.get() + 1);
            source.now_ms()
        }))
    } else {
        HostClock::Fixed(0)
    };
}
