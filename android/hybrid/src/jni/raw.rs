//! Exceptions and byte arrays at the JNI boundary. A call that leaves a Java exception
//! pending ends the native method: nothing else reaches the VM until it returns.

#[cfg(any(exact_dynamic_colours, exact_material_type))]
use super::JIntArray;
use super::{delete_local_ref, env_fn, JBoolean, JByte, JByteArray, JClass, JInt, JNIEnv, JSize};
use std::ffi::{c_char, CString};
use std::{ptr, slice};

const FN_FIND_CLASS: usize = 6;
const FN_THROW_NEW: usize = 14;
const FN_GET_ARRAY_LENGTH: usize = 171;
const FN_NEW_BYTE_ARRAY: usize = 176;
const FN_GET_BYTE_ARRAY_ELEMENTS: usize = 184;
const FN_RELEASE_BYTE_ARRAY_ELEMENTS: usize = 192;
#[cfg(any(exact_dynamic_colours, exact_material_type))]
const FN_GET_INT_ARRAY_REGION: usize = 203;
const FN_SET_BYTE_ARRAY_REGION: usize = 208;
const FN_EXCEPTION_CHECK: usize = 228;
const JNI_ABORT: JInt = 2;

pub(super) unsafe fn find_class(env: JNIEnv, name: &[u8]) -> JClass {
    let f: extern "C" fn(JNIEnv, *const c_char) -> JClass =
        std::mem::transmute(env_fn(env, FN_FIND_CLASS));
    f(env, name.as_ptr().cast())
}

/// Whether a Java exception is pending in this thread.
pub(super) unsafe fn exception_pending(env: JNIEnv) -> bool {
    let f: extern "C" fn(JNIEnv) -> JBoolean = std::mem::transmute(env_fn(env, FN_EXCEPTION_CHECK));
    f(env) != 0
}

/// Raise `IllegalStateException(message)` in the caller, so a refused boot reaches the log
/// with the refusal and its fix rather than a silent zero handle (P13). An exception already
/// pending is the one the caller sees; no JNI call is made over it.
pub(super) unsafe fn throw_refusal(env: JNIEnv, message: &str) {
    if exception_pending(env) {
        return;
    }
    let cls = find_class(env, b"java/lang/IllegalStateException\0");
    if cls.is_null() {
        return;
    }
    let throw: extern "C" fn(JNIEnv, JClass, *const c_char) -> JInt =
        std::mem::transmute(env_fn(env, FN_THROW_NEW));
    // JNI ThrowNew expects Modified UTF-8; encode non-ASCII scalars safely so 4-byte UTF-8
    // never trips CheckJNI when reporting refusals.
    let safe: String = message
        .chars()
        .map(|c| {
            if c == '\0' {
                ' '
            } else if c.is_ascii() {
                c
            } else {
                '?'
            }
        })
        .collect();
    let text = CString::new(safe).unwrap_or_default();
    throw(env, cls, text.as_ptr());
    delete_local_ref(env, cls);
}

/// The bytes of `arr` (none for a null array), or `None` when the VM could not hand them
/// over and left an exception pending: the caller returns at once.
pub(super) unsafe fn read_byte_array(env: JNIEnv, arr: JByteArray) -> Option<Vec<u8>> {
    if arr.is_null() {
        return Some(Vec::new());
    }
    let len_fn: extern "C" fn(JNIEnv, JByteArray) -> JSize =
        std::mem::transmute(env_fn(env, FN_GET_ARRAY_LENGTH));
    let len = len_fn(env, arr);
    if len <= 0 {
        return Some(Vec::new());
    }
    let get: extern "C" fn(JNIEnv, JByteArray, *mut JBoolean) -> *mut JByte =
        std::mem::transmute(env_fn(env, FN_GET_BYTE_ARRAY_ELEMENTS));
    let rel: extern "C" fn(JNIEnv, JByteArray, *mut JByte, JInt) =
        std::mem::transmute(env_fn(env, FN_RELEASE_BYTE_ARRAY_ELEMENTS));
    let data = get(env, arr, ptr::null_mut());
    if data.is_null() {
        return None;
    }
    let bytes = slice::from_raw_parts(data.cast::<u8>(), len as usize).to_vec();
    rel(env, arr, data, JNI_ABORT);
    Some(bytes)
}

/// A new `byte[]` holding `data`, or null with an exception pending (a length past a Java
/// array's, or the VM out of memory).
pub(super) unsafe fn new_byte_array(env: JNIEnv, data: &[u8]) -> JByteArray {
    let Ok(len) = JSize::try_from(data.len()) else {
        throw_refusal(env, &format!("jni.array-overflow: {} bytes", data.len()));
        return ptr::null_mut();
    };
    let mk: extern "C" fn(JNIEnv, JSize) -> JByteArray =
        std::mem::transmute(env_fn(env, FN_NEW_BYTE_ARRAY));
    let set: extern "C" fn(JNIEnv, JByteArray, JSize, JSize, *const JByte) =
        std::mem::transmute(env_fn(env, FN_SET_BYTE_ARRAY_REGION));
    let arr = mk(env, len);
    if !arr.is_null() && len > 0 {
        set(env, arr, 0, len, data.as_ptr().cast());
    }
    arr
}

/// Read an exact-length `int[]` into a fixed stack array, failing closed with `IllegalStateException`
/// on null, wrong length, or pending VM exception (`P13`).
#[cfg(any(exact_dynamic_colours, exact_material_type))]
pub(super) unsafe fn read_int_array<const N: usize>(
    env: JNIEnv,
    arr: JIntArray,
    label: &str,
) -> Option<[JInt; N]> {
    if arr.is_null() {
        throw_refusal(env, &format!("{label}.null: expected {N} words"));
        return None;
    }
    let len_fn: extern "C" fn(JNIEnv, JIntArray) -> JSize =
        std::mem::transmute(env_fn(env, FN_GET_ARRAY_LENGTH));
    let len = len_fn(env, arr);
    if exception_pending(env) {
        return None;
    }
    if len as usize != N {
        throw_refusal(
            env,
            &format!("{label}.length: expected {N} words, got {len}"),
        );
        return None;
    }
    let mut words = [0 as JInt; N];
    let get_region: extern "C" fn(JNIEnv, JIntArray, JSize, JSize, *mut JInt) =
        std::mem::transmute(env_fn(env, FN_GET_INT_ARRAY_REGION));
    get_region(env, arr, 0, len, words.as_mut_ptr());
    if exception_pending(env) {
        return None;
    }
    Some(words)
}
