//! Capability-free `btoa`, `DOMException`, `Event`, `EventTarget`, `AbortSignal`, and
//! `AbortController` built-ins installed once per `ibex3` realm (`LLP 1198`, `LLP 1208`).
//!
//! Each instance's state lives in a host record in `VmRoots::host_slots` (a GC-traced,
//! template-snapshotted VM-internal `WeakMap` never exposed to guest JS): its kind, a signal's
//! aborted flag and reason, a controller's signal, and the listener list. Guest code reads that
//! state only through prototype getters and methods, so own properties written on an instance
//! can neither forge nor block it. Every write to a guest-supplied object uses checked
//! ECMAScript `[[Set]]` (`put_prop_with_ic`) so frozen/immutable intrinsics and non-writable
//! targets throw `TypeError` untouched.

use ibex_heap::{ArrayCell, CellHeader, CellKind, ElementsKind, OutOfMemory, SmallValueArrayCell};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::coerce::to_string_val;
use ibex_vm::collections::{
    alloc_collection, map_get, map_set, symbol_to_prop_key, SYM_TO_STRING_TAG,
};
use ibex_vm::descriptor::alloc_accessor_pair;
use ibex_vm::object::put_own_prop_with_attrs;
use ibex_vm::object::{
    alloc_array, alloc_object_with_proto, array_get, array_len, array_push, array_set,
    array_set_length, get_prop_result, put_own_prop_unchecked, put_prop_with_ic,
};
use ibex_vm::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_ENUMERABLE};
use ibex_vm::string::value_to_bool;
use ibex_vm::{alloc_external_native_fn, register_external_native, Vm, VmError};

const OP_DOM_EXCEPTION_CTOR: u16 = 1;
const OP_EVENT_CTOR: u16 = 2;
const OP_EVENT_TARGET_CTOR: u16 = 3;
const OP_EVENT_TARGET_ADD: u16 = 4;
const OP_EVENT_TARGET_REMOVE: u16 = 5;
const OP_EVENT_TARGET_DISPATCH: u16 = 6;
const OP_ABORT_SIGNAL_CTOR: u16 = 7;
const OP_ABORT_SIGNAL_THROW_IF: u16 = 8;
const OP_ABORT_SIGNAL_ABORT_STATIC: u16 = 9;
const OP_ABORT_CONTROLLER_CTOR: u16 = 10;
const OP_ABORT_CONTROLLER_ABORT: u16 = 11;
const OP_ABORT_SIGNAL_GET_ABORTED: u16 = 12;
const OP_ABORT_SIGNAL_GET_REASON: u16 = 13;
const OP_ABORT_CONTROLLER_GET_SIGNAL: u16 = 14;
const OP_BTOA: u16 = 15;

/// A host record is `[kind, aborted, reason or signal, listener entries...]`.
const KIND_SLOT: usize = 0;
const ABORTED_SLOT: usize = 1;
const REASON_SLOT: usize = 2;
const SIGNAL_SLOT: usize = 2;
const FIRST_LISTENER: usize = 3;
const KIND_TARGET: i32 = 0;
const KIND_SIGNAL: i32 = 1;
const KIND_CONTROLLER: i32 = 2;

/// The prototypes `install_web_events` installed live in a record of kind `KIND_PROTOS` under
/// `Object.prototype` in `VmRoots::host_slots` (the VM's own web APIs key theirs by the global
/// object), so creating an event, an exception or a host object runs no guest getter on
/// `globalThis`. An instance's kind `k` has its prototype at `PROTO_KIND_BASE + k`.
const KIND_PROTOS: i32 = 3;
const PROTO_DOM_EXCEPTION: usize = 1;
const PROTO_EVENT: usize = 2;
const PROTO_KIND_BASE: usize = 3;

const LISTENER_TYPE: usize = 0;
const LISTENER_CALLBACK: usize = 1;
const LISTENER_ONCE: usize = 2;

fn is_callable(vm: &Vm, val: Value) -> bool {
    let Some(ptr) = val.as_ptr() else {
        return false;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    matches!(
        hdr.kind(),
        Some(CellKind::Closure | CellKind::NativeFn | CellKind::Proxy)
    )
}

fn is_array_ptr(vm: &Vm, ptr: HeapPtr32) -> bool {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    hdr.kind() == Some(CellKind::Array)
}

fn stored_array_len(vm: &Vm, arr_ptr: HeapPtr32) -> usize {
    let arr = unsafe { &*(vm.heap.ptr_to_raw(arr_ptr) as *const ArrayCell) };
    if arr.storage.is_null() {
        return 0;
    }
    let backing =
        unsafe { (*(vm.heap.ptr_to_raw(arr.storage) as *const SmallValueArrayCell)).len as usize };
    array_len(vm, arr_ptr).min(backing)
}

#[inline]
fn poll_deadline(vm: &mut Vm, step: usize) -> Result<(), Value> {
    if (step & 63) == 0 {
        vm.charge_runtime_fuel(64).map_err(|_| Value::UNDEFINED)?;
    }
    Ok(())
}

fn oom(vm: &mut Vm) -> Value {
    vm.make_range_error("Out of memory")
}

/// Whether the VM stopped for containment (fuel, deadline, or memory) rather than a guest
/// exception. Containment faults always propagate; a listener's own exception does not.
fn contained_fault(vm: &Vm) -> bool {
    vm.budget_exhausted() || vm.memory_exhausted()
}

/// Register the stateless web-events dispatcher on `vm` (idempotent; required on pooled
/// `RealmTemplate` shells as well as freshly initialized VMs).
pub(crate) fn register_dispatcher(vm: &mut Vm) -> u16 {
    register_external_native(vm, dispatch_web_event)
}

fn def_method(
    vm: &mut Vm,
    target: HeapPtr32,
    name: &str,
    mod_id: u16,
    op_id: u16,
) -> Result<(), OutOfMemory> {
    let mut scope = vm.root_scope();
    let h_target = scope.root(Value::from_object(target));
    let fn_ptr = alloc_external_native_fn(scope.vm(), name, mod_id, op_id)?;
    let h_fn = scope.root(Value::from_object(fn_ptr));
    let atom = scope.vm().roots.atoms.intern(name);
    let t_live = scope.get_ptr(h_target);
    let fn_live = scope.get(h_fn);
    put_own_prop_unchecked(scope.vm(), t_live, atom, fn_live)
}

fn install_class_with_proto(
    vm: &mut Vm,
    mod_id: u16,
    name: &str,
    parent_proto: HeapPtr32,
    ctor_op: u16,
    methods: &[(&str, u16)],
    getters: &[(&str, u16)],
    static_methods: &[(&str, u16)],
) -> Result<HeapPtr32, OutOfMemory> {
    let mut scope = vm.root_scope();
    let slots = methods.len() + getters.len() + 4;
    let proto = alloc_object_with_proto(scope.vm(), parent_proto, slots as u16)?;
    let h_proto = scope.root(Value::from_object(proto));

    for &(m_name, op_id) in methods {
        let p = scope.get_ptr(h_proto);
        def_method(scope.vm(), p, m_name, mod_id, op_id)?;
    }
    for &(g_name, op_id) in getters {
        let mut g_scope = scope.sub_scope();
        let getter =
            alloc_external_native_fn(g_scope.vm(), &format!("get {g_name}"), mod_id, op_id)?;
        let h_getter = g_scope.root(Value::from_object(getter));
        let getter_val = g_scope.get(h_getter);
        let pair = alloc_accessor_pair(g_scope.vm(), getter_val, Value::UNDEFINED)?;
        let h_pair = g_scope.root(pair);
        let atom = g_scope.vm().roots.atoms.intern(g_name);
        let p = g_scope.get_ptr(h_proto);
        let pair_live = g_scope.get(h_pair);
        let attrs = PROP_ACCESSOR | PROP_ENUMERABLE | PROP_CONFIGURABLE;
        put_own_prop_with_attrs(g_scope.vm(), p, atom, pair_live, attrs)?;
    }

    let tag_s = scope.vm().alloc_ascii(name.as_bytes())?;
    let h_tag = scope.root(Value::from_string(tag_s));
    let a_tag = scope
        .vm()
        .roots
        .atoms
        .intern(&symbol_to_prop_key(SYM_TO_STRING_TAG));
    let p = scope.get_ptr(h_proto);
    let tag_val = scope.get(h_tag);
    put_own_prop_unchecked(scope.vm(), p, a_tag, tag_val)?;

    let ctor = alloc_external_native_fn(scope.vm(), name, mod_id, ctor_op)?;
    let h_ctor = scope.root(Value::from_object(ctor));
    for &(s_name, op_id) in static_methods {
        let c = scope.get_ptr(h_ctor);
        def_method(scope.vm(), c, s_name, mod_id, op_id)?;
    }
    let a_proto = scope.vm_ref().wk.prototype;
    let a_ctor = scope.vm().roots.atoms.intern("constructor");
    let c_ptr = scope.get_ptr(h_ctor);
    let p_val = scope.get(h_proto);
    put_own_prop_unchecked(scope.vm(), c_ptr, a_proto, p_val)?;
    let p_ptr = scope.get_ptr(h_proto);
    let c_val = scope.get(h_ctor);
    put_own_prop_unchecked(scope.vm(), p_ptr, a_ctor, c_val)?;

    let a_name = scope.vm().roots.atoms.intern(name);
    let g = scope.vm_ref().roots.intrinsics.global_obj;
    let c_val = scope.get(h_ctor);
    put_own_prop_unchecked(scope.vm(), g, a_name, c_val)?;
    Ok(scope.get_ptr(h_proto))
}

/// Install `DOMException`, `Event`, `EventTarget`, `AbortSignal`, and `AbortController`
/// once on `vm`'s `globalThis`. Every step allocates, and a collection moves cells, so each
/// parent prototype is read from `vm.roots` or the record just before its class is installed.
pub(crate) fn install_web_events(vm: &mut Vm) -> Result<(), VmError> {
    let mod_id = register_dispatcher(vm);
    let global = vm.roots.intrinsics.global_obj;
    def_method(vm, global, "btoa", mod_id, OP_BTOA).map_err(|_| VmError::OutOfMemory)?;
    let mut scope = vm.root_scope();
    let protos =
        alloc_array(scope.vm(), 6, ElementsKind::PackedValues).map_err(|_| VmError::OutOfMemory)?;
    let h_protos = scope.root(Value::from_object(protos));
    let keep = |scope: &mut ibex_vm::root::RootScope<'_>, proto: Value| {
        let mut s = scope.sub_scope();
        let h_val = s.root(proto);
        let protos = s.get_ptr(h_protos);
        let val = s.get(h_val);
        array_push(s.vm(), protos, val)
            .map(drop)
            .map_err(|_| VmError::OutOfMemory)
    };
    keep(&mut scope, Value::from_i32(KIND_PROTOS))?;
    let err_proto = scope.vm_ref().roots.intrinsics.error_proto;
    let proto = install_class_with_proto(
        scope.vm(),
        mod_id,
        "DOMException",
        err_proto,
        OP_DOM_EXCEPTION_CTOR,
        &[],
        &[],
        &[],
    )
    .map_err(|_| VmError::OutOfMemory)?;
    keep(&mut scope, Value::from_object(proto))?;
    let obj_proto = scope.vm_ref().roots.intrinsics.object_proto;
    let proto = install_class_with_proto(
        scope.vm(),
        mod_id,
        "Event",
        obj_proto,
        OP_EVENT_CTOR,
        &[],
        &[],
        &[],
    )
    .map_err(|_| VmError::OutOfMemory)?;
    keep(&mut scope, Value::from_object(proto))?;
    let obj_proto = scope.vm_ref().roots.intrinsics.object_proto;
    let et_proto = install_class_with_proto(
        scope.vm(),
        mod_id,
        "EventTarget",
        obj_proto,
        OP_EVENT_TARGET_CTOR,
        &[
            ("addEventListener", OP_EVENT_TARGET_ADD),
            ("removeEventListener", OP_EVENT_TARGET_REMOVE),
            ("dispatchEvent", OP_EVENT_TARGET_DISPATCH),
        ],
        &[],
        &[],
    )
    .map_err(|_| VmError::OutOfMemory)?;
    keep(&mut scope, Value::from_object(et_proto))?;
    // `keep` may collect: the record holds the moved prototype.
    let protos = scope.get_ptr(h_protos);
    let et_proto = array_get(
        scope.vm_ref(),
        protos,
        PROTO_KIND_BASE + KIND_TARGET as usize,
    )
    .as_ptr()
    .unwrap();
    let proto = install_class_with_proto(
        scope.vm(),
        mod_id,
        "AbortSignal",
        et_proto,
        OP_ABORT_SIGNAL_CTOR,
        &[("throwIfAborted", OP_ABORT_SIGNAL_THROW_IF)],
        &[
            ("aborted", OP_ABORT_SIGNAL_GET_ABORTED),
            ("reason", OP_ABORT_SIGNAL_GET_REASON),
        ],
        &[("abort", OP_ABORT_SIGNAL_ABORT_STATIC)],
    )
    .map_err(|_| VmError::OutOfMemory)?;
    keep(&mut scope, Value::from_object(proto))?;
    let obj_proto = scope.vm_ref().roots.intrinsics.object_proto;
    let proto = install_class_with_proto(
        scope.vm(),
        mod_id,
        "AbortController",
        obj_proto,
        OP_ABORT_CONTROLLER_CTOR,
        &[("abort", OP_ABORT_CONTROLLER_ABORT)],
        &[("signal", OP_ABORT_CONTROLLER_GET_SIGNAL)],
        &[],
    )
    .map_err(|_| VmError::OutOfMemory)?;
    keep(&mut scope, Value::from_object(proto))?;
    let record = scope.get(h_protos);
    let key = Value::from_object(scope.vm_ref().roots.intrinsics.object_proto);
    set_host_slot(scope.vm(), key, record).map_err(|_| VmError::OutOfMemory)
}

/// Store `record` under `key` in `VmRoots::host_slots`, creating the map on first use.
fn set_host_slot(vm: &mut Vm, key: Value, record: Value) -> Result<(), OutOfMemory> {
    let r_key = vm.push_root(key);
    let r_record = vm.push_root(record);
    let result = (|| {
        if vm.roots.host_slots.is_null() {
            let wp = vm.roots.intrinsics.weakmap_proto;
            vm.roots.host_slots = alloc_collection(vm, CellKind::WeakMap, wp)?;
        }
        let wm = vm.roots.host_slots;
        let (key, record) = (vm.root_at(r_key), vm.root_at(r_record));
        map_set(vm, wm, key, record, true)
    })();
    vm.pop_roots(r_key);
    result
}

/// The prototype at `slot` of the record `install_web_events` stored.
fn installed_proto(vm: &mut Vm, slot: usize) -> Result<HeapPtr32, Value> {
    let key = Value::from_object(vm.roots.intrinsics.object_proto);
    let wm = vm.roots.host_slots;
    let record = (!wm.is_null())
        .then(|| map_get(vm, wm, key))
        .flatten()
        .and_then(|v| v.as_ptr().filter(|_| v.is_object()))
        .filter(|&p| is_array_ptr(vm, p))
        .filter(|&p| array_get(vm, p, KIND_SLOT).as_f64() == Some(f64::from(KIND_PROTOS)));
    let proto = record.map(|p| array_get(vm, p, slot));
    match proto.and_then(|v| v.as_ptr().filter(|_| v.is_object())) {
        Some(p) => Ok(p),
        None => Err(vm.make_type_error("web events are not installed")),
    }
}

fn new_dom_exception(vm: &mut Vm, msg: &str, name: &str) -> Result<Value, Value> {
    let proto = installed_proto(vm, PROTO_DOM_EXCEPTION)?;
    let obj = alloc_object_with_proto(vm, proto, 4).map_err(|_| oom(vm))?;
    let r_obj = vm.push_root(Value::from_object(obj));
    let msg_s = vm.alloc_str(msg).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let r_msg = vm.push_root(Value::from_string(msg_s));
    let name_s = vm.alloc_str(name).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let r_name = vm.push_root(Value::from_string(name_s));
    let a_msg = vm.roots.atoms.intern("message");
    let a_name = vm.roots.atoms.intern("name");
    let obj_p = vm.root_at(r_obj).as_ptr().unwrap();
    let msg_v = vm.root_at(r_msg);
    put_own_prop_unchecked(vm, obj_p, a_msg, msg_v).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let obj_p = vm.root_at(r_obj).as_ptr().unwrap();
    let name_v = vm.root_at(r_name);
    put_own_prop_unchecked(vm, obj_p, a_name, name_v).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let out = vm.root_at(r_obj);
    vm.pop_roots(r_obj);
    Ok(out)
}

fn new_event(vm: &mut Vm, ev_type: &str) -> Result<Value, Value> {
    let proto = installed_proto(vm, PROTO_EVENT)?;
    let obj = alloc_object_with_proto(vm, proto, 4).map_err(|_| oom(vm))?;
    let r_obj = vm.push_root(Value::from_object(obj));
    let ts = vm.alloc_str(ev_type).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let r_ts = vm.push_root(Value::from_string(ts));
    let a_type = vm.roots.atoms.intern("type");
    let a_target = vm.roots.atoms.intern("target");
    let obj_p = vm.root_at(r_obj).as_ptr().unwrap();
    let ts_v = vm.root_at(r_ts);
    put_own_prop_unchecked(vm, obj_p, a_type, ts_v).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let obj_p = vm.root_at(r_obj).as_ptr().unwrap();
    put_own_prop_unchecked(vm, obj_p, a_target, Value::NULL).map_err(|_| {
        vm.pop_roots(r_obj);
        oom(vm)
    })?;
    let out = vm.root_at(r_obj);
    vm.pop_roots(r_obj);
    Ok(out)
}

/// Register the host record of a freshly constructed `EventTarget`, `AbortSignal`, or
/// `AbortController` inside `vm.roots.host_slots`. `third` is a signal's reason or a
/// controller's signal.
fn init_host_record(
    vm: &mut Vm,
    r_obj: usize,
    kind: i32,
    aborted: bool,
    third: Value,
) -> Result<(), Value> {
    let base = vm.roots.handles.len();
    let r_third = vm.push_root(third);
    let result = (|| {
        let record =
            alloc_array(vm, FIRST_LISTENER, ElementsKind::PackedValues).map_err(|_| oom(vm))?;
        let r_record = vm.push_root(Value::from_object(record));
        for slot in [KIND_SLOT, ABORTED_SLOT, REASON_SLOT] {
            // Each field is read at its push: a push that allocates may move `third`.
            let field = match slot {
                KIND_SLOT => Value::from_i32(kind),
                ABORTED_SLOT => Value::from_bool(aborted),
                _ => vm.root_at(r_third),
            };
            let record = vm.root_at(r_record).as_ptr().unwrap();
            array_push(vm, record, field).map_err(|_| oom(vm))?;
        }
        let key = vm.root_at(r_obj);
        let val = vm.root_at(r_record);
        set_host_slot(vm, key, val).map_err(|_| oom(vm))
    })();
    vm.pop_roots(base);
    result
}

/// Look up the host record of the receiver at `r_this` when its kind is one of `kinds`.
/// Any other receiver (another kind, `Object.prototype`, a forged plain object, or a
/// primitive) throws `TypeError` without mutation.
fn host_record(vm: &mut Vm, r_this: usize, kinds: &[i32], what: &str) -> Result<HeapPtr32, Value> {
    let tv = vm.root_at(r_this);
    let wm = vm.roots.host_slots;
    let record = if tv.is_object() && !wm.is_null() {
        map_get(vm, wm, tv)
            .and_then(|v| v.as_ptr().filter(|_| v.is_object()))
            .filter(|&p| is_array_ptr(vm, p))
    } else {
        None
    };
    match record {
        Some(p)
            if array_get(vm, p, KIND_SLOT)
                .as_f64()
                .is_some_and(|k| kinds.iter().any(|&kind| f64::from(kind) == k)) =>
        {
            Ok(p)
        }
        _ => Err(vm.make_type_error(&format!("receiver is not an {what}"))),
    }
}

/// Listener storage of an `EventTarget` or `AbortSignal` receiver.
fn get_listeners(vm: &mut Vm, r_this: usize) -> Result<HeapPtr32, Value> {
    host_record(vm, r_this, &[KIND_TARGET, KIND_SIGNAL], "EventTarget")
}

fn signal_record(vm: &mut Vm, r_sig: usize) -> Result<HeapPtr32, Value> {
    host_record(vm, r_sig, &[KIND_SIGNAL], "AbortSignal")
}

fn new_host_object(vm: &mut Vm, kind: i32, aborted: bool, third: Value) -> Result<Value, Value> {
    let r_third = vm.push_root(third);
    let result = (|| {
        let proto = installed_proto(vm, PROTO_KIND_BASE + kind as usize)?;
        let obj = alloc_object_with_proto(vm, proto, 2).map_err(|_| oom(vm))?;
        let r_obj = vm.push_root(Value::from_object(obj));
        init_host_record(vm, r_obj, kind, aborted, vm.root_at(r_third))?;
        Ok(vm.root_at(r_obj))
    })();
    vm.pop_roots(r_third);
    result
}

fn new_abort_signal(vm: &mut Vm, aborted: bool, reason: Value) -> Result<Value, Value> {
    new_host_object(vm, KIND_SIGNAL, aborted, reason)
}

fn et_add(
    vm: &mut Vm,
    r_this: usize,
    r_a0: usize,
    r_a1: usize,
    r_a2: usize,
) -> Result<Value, Value> {
    poll_deadline(vm, 0)?;
    let _ = get_listeners(vm, r_this)?;
    let listener = vm.root_at(r_a1);
    if !is_callable(vm, listener) {
        return Ok(Value::UNDEFINED);
    }
    let ev_type = to_string_val(vm, vm.root_at(r_a0))?;
    let opts = vm.root_at(r_a2);
    let once = if opts.is_object() {
        let a_once = vm.roots.atoms.intern("once");
        let v = get_prop_result(vm, opts, a_once, None)?;
        unsafe { value_to_bool(vm.heap.cage_base(), v) }
    } else {
        false
    };
    let list = get_listeners(vm, r_this)?;
    if stored_array_len(vm, list) >= 1_000_000 {
        return Err(vm.make_range_error("EventTarget listener limit exceeded"));
    }
    if find_listener(vm, list, &ev_type, vm.root_at(r_a1))?.is_some() {
        return Ok(Value::UNDEFINED);
    }
    let base = vm.roots.handles.len();
    let result = (|| {
        let ty = vm.alloc_str(&ev_type).map_err(|_| oom(vm))?;
        let r_ty = vm.push_root(Value::from_string(ty));
        let entry = alloc_array(vm, 3, ElementsKind::PackedValues).map_err(|_| oom(vm))?;
        let r_entry = vm.push_root(Value::from_object(entry));
        for item in [vm.root_at(r_ty), vm.root_at(r_a1), Value::from_bool(once)] {
            let entry = vm.root_at(r_entry).as_ptr().unwrap();
            // Newly allocated storage has room for all three entries.
            array_push(vm, entry, item).map_err(|_| oom(vm))?;
        }
        let list = get_listeners(vm, r_this)?;
        array_push(vm, list, vm.root_at(r_entry)).map_err(|_| oom(vm))?;
        Ok(Value::UNDEFINED)
    })();
    vm.pop_roots(base);
    result
}

fn find_listener(
    vm: &mut Vm,
    list: HeapPtr32,
    ty: &str,
    callback: Value,
) -> Result<Option<usize>, Value> {
    for (step, index) in (FIRST_LISTENER..stored_array_len(vm, list)).enumerate() {
        poll_deadline(vm, step)?;
        let entry = array_get(vm, list, index).as_ptr().unwrap();
        if array_get(vm, entry, LISTENER_CALLBACK) == callback
            && listener_type_matches(vm, entry, ty)
        {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

fn listener_type_matches(vm: &Vm, entry: HeapPtr32, ty: &str) -> bool {
    let key = array_get(vm, entry, LISTENER_TYPE).as_ptr().unwrap();
    unsafe { ibex_vm::string::heap_string_to_rust(&vm.heap, key) == ty }
}

fn remove_listener(vm: &mut Vm, list: HeapPtr32, index: usize) -> Result<(), Value> {
    let len = stored_array_len(vm, list);
    // Charge the move before changing the registration or its position in the list.
    vm.charge_runtime_fuel((len - index) as u64)
        .map_err(|_| Value::UNDEFINED)?;
    let entry = array_get(vm, list, index).as_ptr().unwrap();
    array_set(vm, entry, LISTENER_CALLBACK, Value::UNDEFINED).map_err(|_| oom(vm))?;
    for i in index + 1..len {
        let next = array_get(vm, list, i);
        array_set(vm, list, i - 1, next).map_err(|_| oom(vm))?;
    }
    array_set_length(vm, list, (len - 1) as u32).map_err(|_| oom(vm))?;
    Ok(())
}

fn et_remove(vm: &mut Vm, r_this: usize, r_a0: usize, r_a1: usize) -> Result<Value, Value> {
    poll_deadline(vm, 0)?;
    let _ = get_listeners(vm, r_this)?;
    let ev_type = to_string_val(vm, vm.root_at(r_a0))?;
    let list = get_listeners(vm, r_this)?;
    if let Some(index) = find_listener(vm, list, &ev_type, vm.root_at(r_a1))? {
        remove_listener(vm, list, index)?;
    }
    Ok(Value::UNDEFINED)
}

fn et_dispatch(vm: &mut Vm, r_this: usize, r_ev: usize) -> Result<Value, Value> {
    poll_deadline(vm, 0)?;
    let _ = get_listeners(vm, r_this)?;
    let ev = vm.root_at(r_ev);
    if !ev.is_object() {
        return Err(vm.make_type_error("dispatchEvent requires an Event object"));
    }
    let a_target = vm.roots.atoms.intern("target");
    let a_type = vm.roots.atoms.intern("type");
    let ev_type_val = get_prop_result(vm, ev, a_type, None)?;
    let ev_type = to_string_val(vm, ev_type_val)?;
    let this_v = vm.root_at(r_this);
    // Checked [[Set]] refuses frozen, immutable, and non-writable targets.
    put_prop_with_ic(vm, vm.root_at(r_ev), a_target, this_v, None)?;
    let list = get_listeners(vm, r_this)?;
    let snap_base = vm.roots.handles.len();
    let result = (|| {
        for (step, index) in (FIRST_LISTENER..stored_array_len(vm, list)).enumerate() {
            poll_deadline(vm, step)?;
            let entry = array_get(vm, list, index);
            if listener_type_matches(vm, entry.as_ptr().unwrap(), &ev_type) {
                vm.push_root(entry);
            }
        }
        let snap_end = vm.roots.handles.len();
        for (step, root) in (snap_base..snap_end).enumerate() {
            poll_deadline(vm, step)?;
            let entry = vm.root_at(root).as_ptr().unwrap();
            let callback = array_get(vm, entry, LISTENER_CALLBACK);
            if callback.is_undefined() {
                continue;
            }
            // A re-registration creates a new entry and cannot revive the snapshot entry.
            let r_callback = vm.push_root(callback);
            if array_get(vm, entry, LISTENER_ONCE) == Value::TRUE {
                let list = get_listeners(vm, r_this)?;
                if let Some(index) = find_listener(vm, list, &ev_type, callback)? {
                    remove_listener(vm, list, index)?;
                }
            }
            let callee = vm.root_at(r_callback);
            let recv = vm.root_at(r_this);
            let event = vm.root_at(r_ev);
            // As in the DOM, a listener's exception neither reaches the dispatcher's caller
            // nor stops the remaining listeners. Fuel, deadline, and memory faults propagate.
            if let Err(exc) = vm.call_value(callee, recv, &[event]) {
                if contained_fault(vm) {
                    return Err(exc);
                }
            }
            vm.pop_roots(r_callback);
        }
        Ok(Value::TRUE)
    })();
    vm.pop_roots(snap_base);
    result
}

// The Web API treats each code unit as one byte, including values above ASCII.
fn btoa(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let Some(&arg) = args.first() else {
        return Err(vm.make_type_error("btoa requires a binary string"));
    };
    let text = to_string_val(vm, arg)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(text.len()).map_err(|_| oom(vm))?;
    for (i, ch) in text.chars().enumerate() {
        poll_deadline(vm, i)?;
        let Ok(byte) = u8::try_from(ch) else {
            return Err(new_dom_exception(
                vm,
                "Input contains a non-byte character",
                "InvalidCharacterError",
            )?);
        };
        bytes.push(byte);
    }
    let len = base64::encoded_len(bytes.len(), true).ok_or_else(|| oom(vm))?;
    let mut encoded = String::new();
    encoded.try_reserve_exact(len).map_err(|_| oom(vm))?;
    STANDARD.encode_string(bytes, &mut encoded);
    vm.alloc_str(&encoded)
        .map(Value::from_string)
        .map_err(|_| oom(vm))
}

fn dispatch_web_event(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
    op_id: u16,
) -> Result<Value, Value> {
    if op_id == OP_BTOA {
        return btoa(vm, args);
    }
    let r_this = vm.push_root(this_val);
    let r_a0 = vm.push_root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let r_a1 = vm.push_root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let r_a2 = vm.push_root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
    let res = dispatch_rooted(vm, op_id, r_this, r_a0, r_a1, r_a2);
    vm.pop_roots(r_this);
    res
}

fn dispatch_rooted(
    vm: &mut Vm,
    op_id: u16,
    r_this: usize,
    r_a0: usize,
    r_a1: usize,
    r_a2: usize,
) -> Result<Value, Value> {
    match op_id {
        OP_DOM_EXCEPTION_CTOR => {
            let a0 = vm.root_at(r_a0);
            let a1 = vm.root_at(r_a1);
            let msg = if a0.is_undefined() {
                String::new()
            } else {
                to_string_val(vm, a0)?
            };
            let name = if a1.is_undefined() {
                "Error".to_owned()
            } else {
                to_string_val(vm, a1)?
            };
            new_dom_exception(vm, &msg, &name)
        }
        OP_EVENT_CTOR => {
            let ev_type = to_string_val(vm, vm.root_at(r_a0))?;
            new_event(vm, &ev_type)
        }
        OP_EVENT_TARGET_CTOR => new_host_object(vm, KIND_TARGET, false, Value::UNDEFINED),
        OP_EVENT_TARGET_ADD => et_add(vm, r_this, r_a0, r_a1, r_a2),
        OP_EVENT_TARGET_REMOVE => et_remove(vm, r_this, r_a0, r_a1),
        OP_EVENT_TARGET_DISPATCH => et_dispatch(vm, r_this, r_a0),
        OP_ABORT_SIGNAL_CTOR => new_abort_signal(vm, false, Value::UNDEFINED),
        OP_ABORT_SIGNAL_THROW_IF => {
            let record = signal_record(vm, r_this)?;
            if array_get(vm, record, ABORTED_SLOT) == Value::TRUE {
                Err(array_get(vm, record, REASON_SLOT))
            } else {
                Ok(Value::UNDEFINED)
            }
        }
        OP_ABORT_SIGNAL_GET_ABORTED => {
            let record = signal_record(vm, r_this)?;
            Ok(Value::from_bool(
                array_get(vm, record, ABORTED_SLOT) == Value::TRUE,
            ))
        }
        OP_ABORT_SIGNAL_GET_REASON => {
            let record = signal_record(vm, r_this)?;
            Ok(array_get(vm, record, REASON_SLOT))
        }
        OP_ABORT_SIGNAL_ABORT_STATIC => {
            let a0 = vm.root_at(r_a0);
            let reason = if a0.is_undefined() {
                new_dom_exception(vm, "aborted", "AbortError")?
            } else {
                a0
            };
            new_abort_signal(vm, true, reason)
        }
        OP_ABORT_CONTROLLER_CTOR => {
            let signal = new_abort_signal(vm, false, Value::UNDEFINED)?;
            new_host_object(vm, KIND_CONTROLLER, false, signal)
        }
        OP_ABORT_CONTROLLER_GET_SIGNAL => {
            let record = host_record(vm, r_this, &[KIND_CONTROLLER], "AbortController")?;
            Ok(array_get(vm, record, SIGNAL_SLOT))
        }
        OP_ABORT_CONTROLLER_ABORT => {
            let record = host_record(vm, r_this, &[KIND_CONTROLLER], "AbortController")?;
            let r_sig = vm.push_root(array_get(vm, record, SIGNAL_SLOT));
            let result = abort_signal(vm, r_sig, r_a0);
            vm.pop_roots(r_sig);
            result
        }
        _ => Ok(Value::UNDEFINED),
    }
}

fn is_aborted(vm: &mut Vm, r_sig: usize) -> Result<bool, Value> {
    let record = signal_record(vm, r_sig)?;
    Ok(array_get(vm, record, ABORTED_SLOT) == Value::TRUE)
}

/// Abort the signal at `r_sig` with the reason at `r_arg` (an `AbortError` when undefined).
///
/// The reason and the aborted flag are committed together after every allocation, and only
/// the host record changes, so no guest property can block or forge the abort. An already
/// aborted signal, including one a nested abort committed while the reason was created,
/// is left as it is.
fn abort_signal(vm: &mut Vm, r_sig: usize, r_arg: usize) -> Result<Value, Value> {
    if is_aborted(vm, r_sig)? {
        return Ok(Value::UNDEFINED);
    }
    let base = vm.roots.handles.len();
    let result = (|| {
        let supplied = vm.root_at(r_arg);
        let reason = if supplied.is_undefined() {
            new_dom_exception(vm, "aborted", "AbortError")?
        } else {
            supplied
        };
        let r_reason = vm.push_root(reason);
        let event = new_event(vm, "abort")?;
        let r_event = vm.push_root(event);
        if is_aborted(vm, r_sig)? {
            return Ok(Value::UNDEFINED);
        }
        // The reason is written first: the flag write that follows stores a boolean in an
        // existing slot and cannot fail, so a refusal leaves the record unaborted.
        let record = signal_record(vm, r_sig)?;
        array_set(vm, record, REASON_SLOT, vm.root_at(r_reason)).map_err(|_| oom(vm))?;
        let record = signal_record(vm, r_sig)?;
        array_set(vm, record, ABORTED_SLOT, Value::TRUE).map_err(|_| oom(vm))?;
        et_dispatch(vm, r_sig, r_event).map(|_| Value::UNDEFINED)
    })();
    vm.pop_roots(base);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_snapshot_charges_fuel_before_invoking_callbacks() {
        for count in [8usize, 65] {
            let expected = 64 + count.div_ceil(64) as u64 * 64;
            let start = std::time::Instant::now();
            let mut vm = Vm::new(ibex_vm::VmConfig::default()).unwrap();
            install_web_events(&mut vm).unwrap();
            let source = format!(
                "const target = new EventTarget();\n\
                 for (let i = 0; i < {count}; i++) {{\n\
                     target.addEventListener('other', () => {{}});\n\
                 }}\n\
                 export {{ target }};"
            );
            let opts = ibex_compile::CompileOptions {
                return_module_namespace: true,
                ..Default::default()
            };
            let ibc = ibex_compile::compile_module_with_exports(&source, &opts).unwrap();
            let exports = vm.run_module(ibc).unwrap();
            let atom = vm.roots.atoms.intern("target");
            let target = get_prop_result(&mut vm, exports, atom, None).unwrap();
            let r_target = vm.push_root(target);
            let event = new_event(&mut vm, "tick").unwrap();
            let r_event = vm.push_root(event);
            let handles = vm.roots.handles.len();

            vm.set_fuel_budget(expected - 1);
            let exc = et_dispatch(&mut vm, r_target, r_event).unwrap_err();
            assert_eq!(vm.fuel_remaining(), 0);
            assert!(vm.budget_exhausted(), "the refusal records DISPATCH_BUDGET");
            assert_eq!(vm.roots.handles.len(), handles);
            let mut engine = crate::IbexEngine::new(exact_js_api::EngineConfig {
                runaway_timeout_ms: 0,
                ..Default::default()
            })
            .unwrap();
            let facts = crate::exc_facts(&mut vm, exc);
            assert_eq!(
                engine.classify_exc(facts),
                exact_js_api::RuntimeFault::TurnTimeout { timeout_ms: 0 }
            );

            vm.set_fuel_budget(expected + 1);
            let spent = vm.fuel_spent();
            assert_eq!(et_dispatch(&mut vm, r_target, r_event), Ok(Value::TRUE));
            assert_eq!(vm.fuel_spent() - spent, expected);
            eprintln!(
                "{count} registrations: {expected} dispatch fuel in {:?}",
                start.elapsed()
            );
        }
    }
}
