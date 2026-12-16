//! Opt-in runtime-only `ibex3` app carrier for Apple sessions (`LLP 1208` S1, P9, P12).
//!
//! Links zero compiler / Oxc crates and holds all VM state strictly inside the session-owned
//! handle returned by [`exact_ibex_carrier_create`].

use exact_engine_api::Reply;
use exact_js_api::EngineConfig;
pub use exact_js_ibex::IbexAppCarrier;
use std::ffi::c_void;
use std::slice;

/// Drain pending app-source calls from `session`, execute each through `carrier`, and deliver its
/// reply back into `session`. Returns `true` if at least one call reply was delivered.
pub fn pump_session_calls<E: exact_engine_api::Engine + exact_engine_api::Calls>(
    session: &mut crate::SessionState<E>,
    carrier: &mut AppleIbexCarrier,
) -> bool {
    let mut delivered = false;
    for _ in 0..64 {
        let Ok(calls) = session.ordinary_calls() else {
            break;
        };
        if calls.is_empty() {
            break;
        }
        let Ok(loaded) = session.engine() else {
            break;
        };
        for call in calls {
            let reply = carrier.call(&call.source, &call.args);
            let _ = loaded.engine.deliver(&call.capability, reply);
            delivered = true;
        }
    }
    delivered
}

/// Session-owned Apple carrier wrapping [`IbexAppCarrier`] with borrowed FFI reply buffers.
pub struct AppleIbexCarrier {
    carrier: Option<IbexAppCarrier>,
    reply: Vec<u8>,
    error: String,
}

impl AppleIbexCarrier {
    /// Open a precompiled `.ibc` carrier for `plan_bytes` and `ibc_bytes`.
    pub fn open(
        plan_bytes: &[u8],
        ibc_bytes: Vec<u8>,
        config: EngineConfig,
    ) -> Result<Self, String> {
        let carrier = IbexAppCarrier::from_bytes(plan_bytes, ibc_bytes, config)?;
        Ok(Self {
            carrier: Some(carrier),
            reply: Vec::new(),
            error: String::new(),
        })
    }

    /// Execute one app call and return its [`Reply`].
    pub fn call(&mut self, source: &str, args_bytes: &[u8]) -> Reply {
        match self.carrier.as_mut() {
            Some(carrier) => carrier.call_reply(source, args_bytes),
            None => Reply::Called(Err(exact_engine_api::CallFailure::new(
                exact_engine_api::CallFailureKind::Unavailable,
                self.error.clone(),
            ))),
        }
    }

    pub fn carrier(&self) -> Option<&IbexAppCarrier> {
        self.carrier.as_ref()
    }
}

/// # Safety
/// `plan` is readable for `plan_len` and `ibc` is readable for `ibc_len`. Release once via
/// [`exact_ibex_carrier_free`].
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_create(
    plan: *const u8,
    plan_len: usize,
    ibc: *const u8,
    ibc_len: usize,
) -> *mut c_void {
    let result = if plan.is_null() || plan_len == 0 || ibc.is_null() || ibc_len == 0 {
        Err("plan and .ibc bytecode must be non-empty".into())
    } else {
        let plan_bytes = slice::from_raw_parts(plan, plan_len);
        let ibc_bytes = slice::from_raw_parts(ibc, ibc_len).to_vec();
        AppleIbexCarrier::open(plan_bytes, ibc_bytes, EngineConfig::default())
    };
    Box::into_raw(Box::new(result.unwrap_or_else(|error| AppleIbexCarrier {
        carrier: None,
        reply: Vec::new(),
        error,
    })))
    .cast()
}

/// # Safety
/// `raw` is live and exclusive; `source`, `args`, `out_ptr`, and `out_len` are valid for the call.
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_call(
    raw: *mut c_void,
    source: *const u8,
    source_len: usize,
    args: *const u8,
    args_len: usize,
    out_ptr: *mut *const u8,
    out_len: *mut usize,
) -> bool {
    let holder = &mut *raw.cast::<AppleIbexCarrier>();
    holder.reply.clear();
    let Ok(name) = std::str::from_utf8(slice::from_raw_parts(source, source_len)) else {
        holder.error = "source name must be valid UTF-8".into();
        return false;
    };
    let arg_bytes = if args.is_null() {
        &[]
    } else {
        slice::from_raw_parts(args, args_len)
    };
    match holder.call(name, arg_bytes) {
        Reply::Called(Ok(bytes)) => {
            holder.reply = bytes;
            holder.error.clear();
            *out_ptr = holder.reply.as_ptr();
            *out_len = holder.reply.len();
            true
        }
        Reply::Called(Err(failure)) => {
            holder.error = failure.message;
            *out_ptr = std::ptr::null();
            *out_len = 0;
            false
        }
        _ => false,
    }
}

/// # Safety
/// `raw` is live and exclusive; `len` is writable.
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_error(raw: *mut c_void, len: *mut usize) -> *const u8 {
    let holder = &*raw.cast::<AppleIbexCarrier>();
    *len = holder.error.len();
    holder.error.as_ptr()
}

/// # Safety
/// `raw` is null or an unfreed handle returned by [`exact_ibex_carrier_create`].
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_free(raw: *mut c_void) {
    if !raw.is_null() {
        drop(Box::from_raw(raw.cast::<AppleIbexCarrier>()));
    }
}

/// # Safety
/// `session` is a live exclusive `Session` (or `#[repr(C)]` wrapper with `Session<CoreEngine>`
/// first) and `carrier` is a live exclusive handle returned by [`exact_ibex_carrier_create`].
#[no_mangle]
pub unsafe extern "C" fn exact_ibex_carrier_pump_session(
    session: *mut c_void,
    carrier: *mut c_void,
) -> bool {
    if session.is_null() || carrier.is_null() {
        return false;
    }
    pump_session_calls(
        &mut *session.cast::<crate::Session>(),
        &mut *carrier.cast::<AppleIbexCarrier>(),
    )
}
