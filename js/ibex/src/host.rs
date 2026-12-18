//! Session-owned host capabilities wired into each `ibex3` call realm via static
//! `RealmTemplate` prelude `CapSlot`s (console, crypto and clock, LLP 1208 D3).

use exact_data_crypto::{self as crypto, AgentStream, Sha};
use exact_js_api::StatelessGrants;
use ibex_heap::{ArrayBufferCell, CellHeader, CellKind, TypedArrayCell, FLAG_TA_AUTO_LEN};
use ibex_value::Value as JsValue;
use ibex_vm::cap_table::{CapCallback, CapSlot};
use ibex_vm::es2024_ops::prototype_of;
use ibex_vm::host::HostRng;
use ibex_vm::json_stringify::json_stringify;
use ibex_vm::object::{alloc_object_with_proto, get_prop_by_atom, put_own_prop_unchecked};
use ibex_vm::promise::{alloc_promise, settle_promise, PROMISE_FULFILLED};
use ibex_vm::string::heap_string_to_rust;
use ibex_vm::typed_array::{
    alloc_array_buffer_from_box, is_typed_array_detached, typed_array_effective_byte_len,
};
use ibex_vm::{Vm, VmError};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const CONSOLE_BYTES_PER_CALL: usize = 64 * 1024;
const CONSOLE_TRUNCATED: &str = "[console truncated]";

const ENTROPY_BUFFER_BYTES: usize = 4096;

/// Session-owned randomness stream (P12).
pub(crate) struct SessionCrypto {
    agent: Option<AgentStream>,
    os: Option<BufferedEntropy>,
}

impl SessionCrypto {
    pub(crate) fn new(agent_seed: Option<u64>) -> Self {
        Self {
            agent: agent_seed.map(|seed| AgentStream::new(seed, "typescript")),
            os: None,
        }
    }

    /// A call's own stream, `AgentStream::new(seed, "")` from its start (a turn host's call).
    pub(crate) fn call_stream(seed: u64) -> Self {
        Self {
            agent: Some(AgentStream::new(seed, "")),
            os: None,
        }
    }

    pub(crate) fn fill(&mut self, out: &mut [u8]) -> Result<(), String> {
        if out.len() > crypto::MAX_RANDOM_BYTES {
            return Err(format!(
                "getRandomValues exceeds {} bytes",
                crypto::MAX_RANDOM_BYTES
            ));
        }
        if let Some(stream) = self.agent.as_mut() {
            stream.fill(out);
            return Ok(());
        }
        if out.is_empty() {
            return Ok(());
        }
        if self.os.is_none() {
            self.os = Some(BufferedEntropy::open().map_err(|e| e.to_string())?);
        }
        self.os
            .as_mut()
            .unwrap()
            .fill(out)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn next_u64(&mut self) -> Result<u64, String> {
        let mut buf = [0u8; 8];
        self.fill(&mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }
}

struct BufferedEntropy {
    #[cfg(unix)]
    source: std::fs::File,
    bytes: Box<[u8; ENTROPY_BUFFER_BYTES]>,
    offset: usize,
    #[cfg(test)]
    refills: usize,
}

impl BufferedEntropy {
    fn open() -> std::io::Result<Self> {
        Ok(Self {
            #[cfg(unix)]
            source: std::fs::File::open("/dev/urandom")?,
            bytes: Box::new([0; ENTROPY_BUFFER_BYTES]),
            offset: ENTROPY_BUFFER_BYTES,
            #[cfg(test)]
            refills: 0,
        })
    }

    fn fill(&mut self, mut out: &mut [u8]) -> std::io::Result<()> {
        while !out.is_empty() {
            if self.offset == ENTROPY_BUFFER_BYTES {
                #[cfg(unix)]
                std::io::Read::read_exact(&mut self.source, self.bytes.as_mut_slice())?;
                #[cfg(not(unix))]
                getrandom::fill(self.bytes.as_mut_slice())
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
                self.offset = 0;
                #[cfg(test)]
                {
                    self.refills += 1;
                }
            }
            let count = out.len().min(ENTROPY_BUFFER_BYTES - self.offset);
            let (head, tail) = out.split_at_mut(count);
            head.copy_from_slice(&self.bytes[self.offset..self.offset + count]);
            self.offset += count;
            out = tail;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cost law: `count` eight-byte draws refill the 4 KiB buffer `ceil(count / 512)` times.
    fn assert_refill_law(count: usize) {
        let start = std::time::Instant::now();
        let mut rng = SessionCrypto::new(None);
        let mut buckets = [0; 8];
        for _ in 0..count {
            buckets[(rng.next_u64().unwrap() >> 61) as usize] += 1;
        }
        let refills = rng.os.unwrap().refills;
        assert_eq!(refills, (count * 8).div_ceil(ENTROPY_BUFFER_BYTES));
        assert!(buckets.iter().all(|&n| n > count / 16 && n < count / 4));
        eprintln!("{count} draws: {refills} refills in {:?}", start.elapsed());
    }

    #[test]
    fn platform_entropy_refills_once_per_block_and_distributes_draws() {
        for count in [1_024usize, 8_192] {
            assert_refill_law(count);
        }
    }

    #[test]
    fn console_formats_error_objects_with_name_and_message() {
        use exact_js_api::{CallSignature, EngineConfig, JsEngine};
        use exact_js_ibex_compile::compile_module;
        use exact_js_value::Shape;

        let module = compile_module(
            "console_err.ts",
            r#"
            export function run(): number {
                console.log(new Error("disk full"));
                console.error(new TypeError("bad arg"));
                console.warn(new Error());
                console.log({ ok: true });
                return 1;
            }
            "#,
        )
        .unwrap();
        let sig = CallSignature {
            args: vec![],
            result: Some(Shape::Number),
        };
        let mut engine = crate::IbexEngine::new(EngineConfig::default()).unwrap();
        let out = engine
            .call_stateless(&module, "run", &[], Some(&sig))
            .unwrap();
        assert_eq!(
            out.console_lines,
            vec![
                "[log] Error: disk full",
                "[error] TypeError: bad arg",
                "[warn] Error",
                r#"[log] {"ok":true}"#,
            ]
        );
    }
}

/// State shared by a turn's prelude, clock and entropy callbacks.
pub(crate) struct CallHostState {
    crypto: Arc<Mutex<SessionCrypto>>,
    entropy_draws: Arc<AtomicU64>,
    pub(crate) clock_reads: Rc<Cell<u64>>,
    pub(crate) console_lines: Vec<String>,
    console_left: Option<usize>,
}

impl CallHostState {
    pub(crate) fn new(crypto: Arc<Mutex<SessionCrypto>>) -> Self {
        Self {
            crypto,
            entropy_draws: Arc::new(AtomicU64::new(0)),
            clock_reads: Rc::default(),
            console_lines: Vec::new(),
            console_left: Some(CONSOLE_BYTES_PER_CALL - CONSOLE_TRUNCATED.len()),
        }
    }

    pub(crate) fn entropy_draws(&self) -> u64 {
        self.entropy_draws.load(Ordering::Relaxed)
    }

    /// Build a `HostRng` wired directly into this turn's `SessionCrypto` and `entropy_draws`
    /// counter so `Math.random()` draws from session entropy and records every draw.
    pub(crate) fn host_rng(&self, allowed: bool) -> HostRng {
        if !allowed {
            return denied_rng();
        }
        let crypto = self.crypto.clone();
        let draws = self.entropy_draws.clone();
        let crypto_bytes = self.crypto.clone();
        let draws_bytes = self.entropy_draws.clone();
        HostRng::from_callbacks(
            move || {
                let mut guard = crypto.lock().unwrap_or_else(|e| e.into_inner());
                let v = guard.next_u64();
                draws.fetch_add(1, Ordering::Relaxed);
                v
            },
            move |dest: &mut [u8]| {
                if dest.is_empty() {
                    return Ok(());
                }
                let mut guard = crypto_bytes.lock().unwrap_or_else(|e| e.into_inner());
                let result = guard.fill(dest);
                draws_bytes.fetch_add(1, Ordering::Relaxed);
                result
            },
        )
    }

    fn record_console(&mut self, level: &str, msg: &str) {
        let Some(left) = self.console_left else {
            return;
        };
        let line_bytes = level
            .len()
            .max(3)
            .saturating_add(msg.len())
            .saturating_add(3);
        self.console_left = left.checked_sub(line_bytes);
        if self.console_left.is_none() {
            self.console_lines.push(CONSOLE_TRUNCATED.into());
            return;
        }
        self.console_lines.push(format!("[{level}] {msg}"));
    }

    /// Record that a line passed what is left of the call's console bytes, as
    /// `record_console` does for a line too long to keep.
    fn console_overflow(&mut self) {
        if self.console_left.take().is_some() {
            self.console_lines.push(CONSOLE_TRUNCATED.into());
        }
    }
}

const RANDOM_DENIED: &str = "This call requires the crypto.random grant";

pub(crate) fn probe_rng(allowed: bool, probe_draws: Arc<AtomicU64>) -> HostRng {
    if !allowed {
        return denied_rng();
    }
    HostRng::from_next_u64(move || {
        let n = probe_draws.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        // Varying non-zero SplitMix output so `while (u === 0) u = Math.random()` finishes
        // immediately while flagging the module for fresh per-call evaluation.
        let z = n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        ((z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9)) | (1u64 << 61)
    })
}

fn denied_rng() -> HostRng {
    HostRng::from_callbacks(|| Err(RANDOM_DENIED.into()), |_| Err(RANDOM_DENIED.into()))
}

const PRELUDE_NAMES: [&str; 8] = [
    "log",
    "info",
    "warn",
    "error",
    "getRandomValues",
    "randomUUID",
    "digest",
    "now",
];
pub(crate) const PRELUDE_CAP_COUNT: usize = PRELUDE_NAMES.len();

fn is_error_object(vm: &Vm, val: JsValue) -> bool {
    let error_proto = vm.roots.intrinsics.error_proto;
    let mut proto = prototype_of(vm, val);
    let mut hops = 0;
    while !proto.is_null() && hops < 16 {
        if proto == error_proto {
            return true;
        }
        hops += 1;
        proto = prototype_of(vm, JsValue::from_object(proto));
    }
    false
}

fn format_console_arg(vm: &mut Vm, val: JsValue) -> String {
    if val.is_string() {
        if let Some(p) = val.as_ptr() {
            return unsafe { heap_string_to_rust(&vm.heap, p) };
        }
    }
    if val.is_null() {
        return "null".into();
    }
    if val.is_undefined() {
        return "undefined".into();
    }
    if val.is_object() {
        if is_error_object(vm, val) {
            return vm.format_value(val);
        }
        let saved = vm.push_root(val);
        let res = json_stringify(vm, val);
        let v_live = vm.root_at(saved);
        vm.pop_roots(saved);
        if let Ok(s) = res {
            if let Some(p) = s.as_ptr() {
                if s.is_string() {
                    return unsafe { heap_string_to_rust(&vm.heap, p) };
                }
            }
        }
        return vm.format_value(v_live);
    }
    vm.format_value(val)
}

fn make_console_cb(state: Rc<RefCell<CallHostState>>, level: &'static str) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        // A line longer than what is left of the call's console bytes is not kept, so
        // formatting stops at the argument that passes it, and a string with more UTF-16
        // units than bytes are left is not copied at all.
        let Some(left) = state.borrow().console_left else {
            return Ok(JsValue::UNDEFINED);
        };
        let saved = vm.roots.handles.len();
        for &a in args {
            vm.push_root(a);
        }
        let mut msg = String::new();
        let mut overflow = false;
        for i in 0..args.len() {
            if i > 0 {
                msg.push(' ');
            }
            let v = vm.root_at(saved + i);
            let units = v.as_ptr().filter(|_| v.is_string()).map_or(0, |p| unsafe {
                ibex_vm::string::string_parts(&vm.heap, p).2 as usize
            });
            overflow = msg.len().saturating_add(units) > left;
            if !overflow {
                msg.push_str(&format_console_arg(vm, v));
                overflow = msg.len() > left;
            }
            if overflow {
                break;
            }
        }
        vm.pop_roots(saved);
        if overflow {
            state.borrow_mut().console_overflow();
        } else {
            state.borrow_mut().record_console(level, &msg);
        }
        Ok(JsValue::UNDEFINED)
    })
}

fn make_get_random_values_cb(state: Rc<RefCell<CallHostState>>) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let target = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        let Some(ptr) = target.as_ptr() else {
            return Err(vm.make_type_error("crypto.getRandomValues requires a TypedArray"));
        };
        let raw = vm.heap.ptr_to_raw(ptr);
        let hdr = unsafe { *(raw as *const CellHeader) };
        if hdr.kind() != Some(CellKind::TypedArray) {
            return Err(vm.make_type_error("crypto.getRandomValues requires a TypedArray"));
        }
        // A length-tracking view spans its buffer's current length from its offset.
        let ta = unsafe { &*(raw as *const TypedArrayCell) };
        let auto_len = (ta.header.flags() & FLAG_TA_AUTO_LEN) != 0;
        let (byte_offset, byte_len, ab_ptr) = if auto_len {
            if is_typed_array_detached(vm, ta) {
                return Err(vm.make_type_error("crypto.getRandomValues buffer is detached"));
            }
            let len = typed_array_effective_byte_len(vm, ta);
            (ta.byte_offset as usize, len, ta.buffer)
        } else {
            (ta.byte_offset as usize, ta.byte_len as usize, ta.buffer)
        };
        if ab_ptr.is_null() {
            return Err(vm.make_type_error("crypto.getRandomValues buffer is detached"));
        }
        let (ept_handle, ab_len) = unsafe {
            let ab = &*(vm.heap.ptr_to_raw(ab_ptr) as *const ArrayBufferCell);
            (ab.ept_handle, ab.header.extra as usize)
        };
        let Some((data_ptr, ept_len)) = vm.heap.ept.resolve_buffer_rw(ept_handle) else {
            return Err(vm.make_type_error("crypto.getRandomValues buffer is detached"));
        };
        let avail = ab_len.min(ept_len);
        if data_ptr.is_null() || byte_offset.saturating_add(byte_len) > avail {
            return Err(vm.make_type_error("crypto.getRandomValues buffer is detached"));
        }
        let slice = if byte_len == 0 {
            &mut []
        } else {
            unsafe { std::slice::from_raw_parts_mut(data_ptr.add(byte_offset), byte_len) }
        };
        let st = state.borrow();
        if let Err(err) = st
            .crypto
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .fill(slice)
        {
            return Err(vm.make_range_error(&err));
        }
        if byte_len > 0 {
            st.entropy_draws.fetch_add(1, Ordering::Relaxed);
        }
        Ok(target)
    })
}

fn make_random_uuid_cb(state: Rc<RefCell<CallHostState>>) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, _args: &[JsValue]| {
        let mut bytes = [0u8; 16];
        {
            let st = state.borrow();
            if let Err(err) = st
                .crypto
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .fill(&mut bytes)
            {
                return Err(vm.make_range_error(&err));
            }
            st.entropy_draws.fetch_add(1, Ordering::Relaxed);
        }
        let uuid = crypto::format_uuid(bytes);
        ibex_seam::intern_host_string(vm, &uuid).map_err(|_| vm.make_range_error("out of memory"))
    })
}

fn make_subtle_digest_cb() -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let alg_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        let data_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let saved = vm.push_root(alg_val);
        vm.push_root(data_val);
        let alg_str = if alg_val.is_string() {
            unsafe { heap_string_to_rust(&vm.heap, alg_val.as_ptr().unwrap()) }
        } else if alg_val.is_object() {
            let name_atom = vm.roots.atoms.intern("name");
            let v = get_prop_by_atom(vm, vm.root_at(saved), name_atom);
            if v.is_string() {
                unsafe { heap_string_to_rust(&vm.heap, v.as_ptr().unwrap()) }
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        let sha = match alg_str.to_ascii_uppercase().as_str() {
            "SHA-256" => Sha::Sha256,
            "SHA-384" => Sha::Sha384,
            "SHA-512" => Sha::Sha512,
            other => {
                vm.pop_roots(saved);
                return Err(vm.make_type_error(&format!("unsupported digest algorithm: {other}")));
            }
        };
        let data_live = vm.root_at(saved + 1);
        let Some(input) = ibex_seam::views::as_bytes(vm, data_live) else {
            vm.pop_roots(saved);
            return Err(vm.make_type_error("crypto.subtle.digest requires an ArrayBuffer or view"));
        };
        let digest = crypto::digest(sha, input).into_boxed_slice();
        vm.pop_roots(saved);

        let mut scope = vm.root_scope();
        let ab_ptr = alloc_array_buffer_from_box(scope.vm(), digest)
            .map_err(|_| scope.vm().make_range_error("out of memory"))?;
        let h_ab = scope.root(JsValue::from_object(ab_ptr));
        let p_ptr =
            alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("out of memory"))?;
        let h_p = scope.root(JsValue::from_object(p_ptr));
        let p_live = scope.get_ptr(h_p);
        let ab_live = scope.get(h_ab);
        let _ = settle_promise(scope.vm(), p_live, PROMISE_FULFILLED, ab_live);
        Ok(scope.get(h_p))
    })
}

pub(crate) fn prelude_callbacks(
    state: Rc<RefCell<CallHostState>>,
    grants: StatelessGrants,
    fixed: Option<i64>,
) -> [CapCallback; PRELUDE_CAP_COUNT] {
    let deny = || -> CapCallback { Box::new(|vm, _, _| Err(vm.make_type_error(RANDOM_DENIED))) };
    let now = crate::clock::now(grants.clock, fixed, state.borrow().clock_reads.clone());
    let [values, uuid, digest] = if grants.crypto_random {
        [
            make_get_random_values_cb(state.clone()),
            make_random_uuid_cb(state.clone()),
            make_subtle_digest_cb(),
        ]
    } else {
        [deny(), deny(), deny()]
    };
    [
        make_console_cb(state.clone(), "log"),
        make_console_cb(state.clone(), "info"),
        make_console_cb(state.clone(), "warn"),
        make_console_cb(state, "error"),
        values,
        uuid,
        digest,
        now,
    ]
}

/// A placeholder capability for `RealmTemplate` init probing: each call counts and throws
/// `TypeError`, so the module falls back to fresh per-call evaluation even when guest code
/// catches the error.
pub(crate) fn probe_cap(calls: Arc<AtomicU64>) -> CapCallback {
    Box::new(move |vm, _slot, _args| {
        calls.fetch_add(1, Ordering::Relaxed);
        Err(vm.make_type_error("HostCap cannot be invoked during RealmTemplate initialization"))
    })
}

pub(crate) fn install_prelude_globals(
    vm: &mut Vm,
    callbacks: [CapCallback; PRELUDE_CAP_COUNT],
    grants: StatelessGrants,
) -> Result<Vec<CapSlot>, VmError> {
    let mut scope = vm.root_scope();
    let mut slots = Vec::with_capacity(PRELUDE_CAP_COUNT);
    let mut fn_handles = Vec::with_capacity(PRELUDE_CAP_COUNT);
    for (name, cb) in PRELUDE_NAMES.into_iter().zip(callbacks) {
        let (val, slot) = scope.vm().mint_host_cap(name, cb)?;
        fn_handles.push(scope.root(val));
        slots.push(slot);
    }

    let now = scope.get(fn_handles[7]);
    scope.vm().set_global("__ibex_now_ms", now)?;
    if !grants.clock {
        let atom = scope.vm().roots.atoms.intern("now");
        let date = scope.vm_ref().roots.intrinsics.date_obj;
        let now = scope.get(fn_handles[7]);
        put_own_prop_unchecked(scope.vm(), date, atom, now).map_err(|_| VmError::OutOfMemory)?;
    }

    let obj_proto = scope.vm_ref().roots.intrinsics.object_proto;
    let console_ptr =
        alloc_object_with_proto(scope.vm(), obj_proto, 4).map_err(|_| VmError::OutOfMemory)?;
    let h_console = scope.root(JsValue::from_object(console_ptr));
    for (idx, method) in ["log", "info", "warn", "error"].iter().enumerate() {
        let atom = scope.vm().roots.atoms.intern(method);
        let c_ptr = scope.get_ptr(h_console);
        let fn_val = scope.get(fn_handles[idx]);
        put_own_prop_unchecked(scope.vm(), c_ptr, atom, fn_val)
            .map_err(|_| VmError::OutOfMemory)?;
    }

    let obj_proto = scope.vm_ref().roots.intrinsics.object_proto;
    let subtle_ptr =
        alloc_object_with_proto(scope.vm(), obj_proto, 2).map_err(|_| VmError::OutOfMemory)?;
    let h_subtle = scope.root(JsValue::from_object(subtle_ptr));
    let digest_atom = scope.vm().roots.atoms.intern("digest");
    let s_ptr = scope.get_ptr(h_subtle);
    let digest_fn = scope.get(fn_handles[6]);
    put_own_prop_unchecked(scope.vm(), s_ptr, digest_atom, digest_fn)
        .map_err(|_| VmError::OutOfMemory)?;

    let obj_proto = scope.vm_ref().roots.intrinsics.object_proto;
    let crypto_ptr =
        alloc_object_with_proto(scope.vm(), obj_proto, 4).map_err(|_| VmError::OutOfMemory)?;
    let h_crypto = scope.root(JsValue::from_object(crypto_ptr));
    let grv_atom = scope.vm().roots.atoms.intern("getRandomValues");
    let cr_ptr = scope.get_ptr(h_crypto);
    let grv_fn = scope.get(fn_handles[4]);
    put_own_prop_unchecked(scope.vm(), cr_ptr, grv_atom, grv_fn)
        .map_err(|_| VmError::OutOfMemory)?;
    let uuid_atom = scope.vm().roots.atoms.intern("randomUUID");
    let cr_ptr = scope.get_ptr(h_crypto);
    let uuid_fn = scope.get(fn_handles[5]);
    put_own_prop_unchecked(scope.vm(), cr_ptr, uuid_atom, uuid_fn)
        .map_err(|_| VmError::OutOfMemory)?;
    let subtle_atom = scope.vm().roots.atoms.intern("subtle");
    let cr_ptr = scope.get_ptr(h_crypto);
    let subtle_val = scope.get(h_subtle);
    put_own_prop_unchecked(scope.vm(), cr_ptr, subtle_atom, subtle_val)
        .map_err(|_| VmError::OutOfMemory)?;

    let console_val = scope.get(h_console);
    scope.vm().set_global("console", console_val)?;
    let crypto_val = scope.get(h_crypto);
    scope.vm().set_global("crypto", crypto_val)?;
    // Remove ibex-vm's diagnostic `print` global and mute `print_sink` so guest JS
    // cannot bypass the 64 KiB capped `console` sink or write directly to host stdout.
    scope.vm().delete_global("print");
    scope.vm().print_sink = Some(Box::new(|_| {}));
    Ok(slots)
}
