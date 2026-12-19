//! Minimal zero-dependency JNI boundary for the Android hybrid host.
//!
//! All session state lives inside the `Session` pointed to by the `jlong` handle (P12).

use crate::{AndroidMeasure, Session};
use exact_engine_api::{Metrics, SafeAreaInsets, Viewport};
use exact_scene::text::ResolvedStyle;
use std::ffi::{c_char, c_void};
use std::ptr;

#[cfg(all(target_os = "android", feature = "clipboard-writer"))]
mod clipboard;
#[cfg(exact_dynamic_colours)]
mod dynamic_colours;
mod gestures;
#[cfg(exact_layout_motion)]
mod layout;
#[cfg(all(exact_native, exact_android_placement))]
mod placement;
mod raw;
#[cfg(test)]
mod strings_tests;
#[cfg(exact_wakelock)]
mod wake;
#[cfg(exact_wall_clock)]
mod wall_clock;
use raw::{find_class, new_byte_array, read_byte_array, throw_refusal};
#[cfg(all(feature = "tier2-text", exact_tier2_text))]
pub(crate) mod tier2;
mod window;

type JBoolean = u8;
type JByte = i8;
type JInt = i32;
type JLong = i64;
type JFloat = f32;
#[cfg(not(exact_material_type))]
type JWindowFont = JFloat;
#[cfg(exact_material_type)]
type JWindowFont = JIntArray;
type JDouble = f64;
type JSize = i32;
type JObject = *mut c_void;
type JClass = JObject;
type JString = JObject;
type JArray = JObject;
type JByteArray = JArray;
type JIntArray = JArray;
type JLongArray = JArray;
type JFloatArray = JArray;
type JDoubleArray = JArray;
type JObjectArray = JArray;
type JMethodId = *mut c_void;

const JNI_OK: JInt = 0;
const JNI_VERSION_1_6: JInt = 0x0001_0006;

#[repr(C)]
union JValue {
    z: JBoolean,
    i: JInt,
    f: JFloat,
    l: JObject,
}

type JNIEnv = *const *const *const c_void;
type JavaVM = *const *const *const c_void;

// Standard JNI function table indices from Android NDK jni.h.
const FN_EXCEPTION_CLEAR: usize = 17;
const FN_NEW_GLOBAL_REF: usize = 21;
const FN_DELETE_GLOBAL_REF: usize = 22;
const FN_DELETE_LOCAL_REF: usize = 23;
const FN_GET_OBJECT_CLASS: usize = 31;
const FN_GET_METHOD_ID: usize = 33;
const FN_CALL_VOID_METHOD_A: usize = 63;
const FN_NEW_STRING: usize = 163;
const FN_GET_STRING_LENGTH: usize = 164;
const FN_GET_ARRAY_LENGTH: usize = 171;
const FN_NEW_OBJECT_ARRAY: usize = 172;
const FN_SET_OBJECT_ARRAY_ELEMENT: usize = 174;
const FN_NEW_INT_ARRAY: usize = 179;
const FN_NEW_FLOAT_ARRAY: usize = 181;
const FN_NEW_DOUBLE_ARRAY: usize = 182;
const FN_GET_LONG_ARRAY_REGION: usize = 204;
const FN_GET_FLOAT_ARRAY_REGION: usize = 205;
const FN_SET_INT_ARRAY_REGION: usize = 211;
const FN_SET_LONG_ARRAY_REGION: usize = 212;
const FN_SET_FLOAT_ARRAY_REGION: usize = 213;
const FN_SET_DOUBLE_ARRAY_REGION: usize = 214;
const FN_GET_JAVA_VM: usize = 219;
const FN_GET_STRING_REGION: usize = 220;

// JNIInvokeInterface function table indices.
const VM_ATTACH_CURRENT_THREAD: usize = 4;
const VM_DETACH_CURRENT_THREAD: usize = 5;
const VM_GET_ENV: usize = 6;

#[inline]
unsafe fn env_fn(env: JNIEnv, index: usize) -> *const c_void {
    *(*env).add(index)
}

#[inline]
unsafe fn vm_fn(vm: JavaVM, index: usize) -> *const c_void {
    *(*vm).add(index)
}

unsafe fn clear_exception(env: JNIEnv) {
    let f: extern "C" fn(JNIEnv) = std::mem::transmute(env_fn(env, FN_EXCEPTION_CLEAR));
    f(env);
}

unsafe fn new_global_ref(env: JNIEnv, obj: JObject) -> JObject {
    let f: extern "C" fn(JNIEnv, JObject) -> JObject =
        std::mem::transmute(env_fn(env, FN_NEW_GLOBAL_REF));
    f(env, obj)
}

unsafe fn delete_global_ref(env: JNIEnv, obj: JObject) {
    let f: extern "C" fn(JNIEnv, JObject) = std::mem::transmute(env_fn(env, FN_DELETE_GLOBAL_REF));
    f(env, obj);
}

pub(super) unsafe fn delete_local_ref(env: JNIEnv, obj: JObject) {
    if !obj.is_null() {
        let f: extern "C" fn(JNIEnv, JObject) =
            std::mem::transmute(env_fn(env, FN_DELETE_LOCAL_REF));
        f(env, obj);
    }
}

unsafe fn get_object_class(env: JNIEnv, obj: JObject) -> JClass {
    let f: extern "C" fn(JNIEnv, JObject) -> JClass =
        std::mem::transmute(env_fn(env, FN_GET_OBJECT_CLASS));
    f(env, obj)
}

unsafe fn get_method_id(env: JNIEnv, cls: JClass, name: &[u8], sig: &[u8]) -> JMethodId {
    let f: extern "C" fn(JNIEnv, JClass, *const c_char, *const c_char) -> JMethodId =
        std::mem::transmute(env_fn(env, FN_GET_METHOD_ID));
    f(env, cls, name.as_ptr().cast(), sig.as_ptr().cast())
}

unsafe fn call_void_method_a(env: JNIEnv, obj: JObject, mid: JMethodId, args: *const JValue) {
    let f: extern "C" fn(JNIEnv, JObject, JMethodId, *const JValue) =
        std::mem::transmute(env_fn(env, FN_CALL_VOID_METHOD_A));
    f(env, obj, mid, args);
}

/// Create a Java `String` via UTF-16 JNI `NewString` so 4-byte UTF-8 supplementary code points
/// (emoji, SMP scripts) and embedded NULs never trip ART's Modified-UTF-8 `NewStringUTF` check.
unsafe fn new_jstring(env: JNIEnv, s: &str) -> JString {
    let mut buf = [0; 64];
    let units = crate::fields::java_units(s, &mut buf);
    let count = units.len();
    let Ok(len) = JSize::try_from(count) else {
        throw_refusal(env, &format!("jni.string-overflow: {count} utf16 units"));
        return ptr::null_mut();
    };
    let f: extern "C" fn(JNIEnv, *const u16, JSize) -> JString =
        std::mem::transmute(env_fn(env, FN_NEW_STRING));
    let data = units.as_ptr();
    f(env, if len == 0 { ptr::null() } else { data }, len)
}

unsafe fn try_read_jstring(env: JNIEnv, s: JString) -> Option<String> {
    if s.is_null() {
        return Some(String::new());
    }
    try_read_jstring_utf16(env, s)
}

unsafe fn try_read_jstring_utf16(env: JNIEnv, s: JString) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let len_fn: extern "C" fn(JNIEnv, JString) -> JSize =
        std::mem::transmute(env_fn(env, FN_GET_STRING_LENGTH));
    let len = len_fn(env, s);
    if len < 0 || raw::exception_pending(env) {
        return None;
    }
    if len == 0 {
        return Some(String::new());
    }
    let mut units = vec![0u16; len as usize];
    let region_fn: extern "C" fn(JNIEnv, JString, JSize, JSize, *mut u16) =
        std::mem::transmute(env_fn(env, FN_GET_STRING_REGION));
    region_fn(env, s, 0, len, units.as_mut_ptr());
    if raw::exception_pending(env) {
        return None;
    }
    crate::fields::decode_utf16_strict(&units)
}

unsafe fn read_jstring(env: JNIEnv, s: JString) -> String {
    try_read_jstring(env, s).unwrap_or_default()
}

unsafe fn new_string_array(env: JNIEnv, items: &[String]) -> JObjectArray {
    let Ok(count) = JSize::try_from(items.len()) else {
        throw_refusal(env, &format!("jni.array-overflow: {} items", items.len()));
        return ptr::null_mut();
    };
    let cls = find_class(env, b"java/lang/String\0");
    if cls.is_null() {
        return ptr::null_mut();
    }
    let mk: extern "C" fn(JNIEnv, JSize, JClass, JObject) -> JObjectArray =
        std::mem::transmute(env_fn(env, FN_NEW_OBJECT_ARRAY));
    let set: extern "C" fn(JNIEnv, JObjectArray, JSize, JObject) =
        std::mem::transmute(env_fn(env, FN_SET_OBJECT_ARRAY_ELEMENT));
    let arr = mk(env, count, cls, ptr::null_mut());
    delete_local_ref(env, cls);
    if arr.is_null() {
        return ptr::null_mut();
    }
    for (idx, s) in items.iter().enumerate() {
        let js = new_jstring(env, s);
        if js.is_null() || raw::exception_pending(env) {
            delete_local_ref(env, js);
            delete_local_ref(env, arr);
            return ptr::null_mut();
        }
        set(env, arr, idx as JSize, js);
        delete_local_ref(env, js);
        if raw::exception_pending(env) {
            delete_local_ref(env, arr);
            return ptr::null_mut();
        }
    }
    arr
}

/// Scoped JNI attachment guard: attaches the current thread transiently when it is not
/// already attached to `vm`, and detaches it on drop so Rust worker threads never leak
/// JVM thread attachments.
pub(super) struct ScopedEnv {
    vm: JavaVM,
    env: JNIEnv,
    attached_by_guard: bool,
}

impl ScopedEnv {
    pub(super) unsafe fn attach(vm: JavaVM) -> Option<Self> {
        if vm.is_null() {
            return None;
        }
        let mut env: *mut c_void = ptr::null_mut();
        let get: extern "C" fn(JavaVM, *mut *mut c_void, JInt) -> JInt =
            std::mem::transmute(vm_fn(vm, VM_GET_ENV));
        if get(vm, &mut env, JNI_VERSION_1_6) == JNI_OK && !env.is_null() {
            return Some(Self {
                vm,
                env: env.cast(),
                attached_by_guard: false,
            });
        }
        let attach: extern "C" fn(JavaVM, *mut *mut c_void, *mut c_void) -> JInt =
            std::mem::transmute(vm_fn(vm, VM_ATTACH_CURRENT_THREAD));
        if attach(vm, &mut env, ptr::null_mut()) == JNI_OK && !env.is_null() {
            return Some(Self {
                vm,
                env: env.cast(),
                attached_by_guard: true,
            });
        }
        None
    }

    #[inline]
    pub(super) fn raw(&self) -> JNIEnv {
        self.env
    }
}

impl Drop for ScopedEnv {
    fn drop(&mut self) {
        if self.attached_by_guard {
            unsafe {
                let detach: extern "C" fn(JavaVM) -> JInt =
                    std::mem::transmute(vm_fn(self.vm, VM_DETACH_CURRENT_THREAD));
                let _ = detach(self.vm);
            }
        }
    }
}

struct JniMeasure {
    vm: JavaVM,
    measurer: JObject,
    method: JMethodId,
    out_arr: JFloatArray,
}

impl JniMeasure {
    /// Hold the measurer and a reused result array as global references.
    unsafe fn new(env: JNIEnv, measurer: JObject) -> Option<Self> {
        let mut vm: JavaVM = ptr::null();
        let get_vm: extern "C" fn(JNIEnv, *mut JavaVM) -> JInt =
            std::mem::transmute(env_fn(env, FN_GET_JAVA_VM));
        if get_vm(env, &mut vm) != JNI_OK || vm.is_null() || measurer.is_null() {
            return None;
        }
        let cls = get_object_class(env, measurer);
        let method = if cfg!(feature = "inline-text") {
            get_method_id(
                env,
                cls,
                b"measureRuns\0",
                b"(Ljava/lang/String;FIIZFZFI[F[B)V\0",
            )
        } else {
            get_method_id(env, cls, b"measure\0", b"(Ljava/lang/String;FIIZFZFI[F)V\0")
        };
        delete_local_ref(env, cls);
        if method.is_null() {
            return None;
        }
        let mk_float: extern "C" fn(JNIEnv, JSize) -> JFloatArray =
            std::mem::transmute(env_fn(env, FN_NEW_FLOAT_ARRAY));
        let local_arr = mk_float(env, 3);
        if local_arr.is_null() {
            return None;
        }
        let global_measurer = new_global_ref(env, measurer);
        let global_arr = new_global_ref(env, local_arr);
        delete_local_ref(env, local_arr);
        Some(Self {
            vm,
            measurer: global_measurer,
            method,
            out_arr: global_arr,
        })
    }
}

impl AndroidMeasure for JniMeasure {
    fn measure(
        &self,
        text: &str,
        font_size: f32,
        font_weight: u16,
        line_height: f32,
        tabular_nums: bool,
        max_width: f32,
    ) -> Metrics {
        self.measure_lines(
            text,
            ResolvedStyle {
                font_size,
                font_weight,
                line_height: Some(line_height),
                font_variant_numeric: u8::from(tabular_nums),
                ..ResolvedStyle::initial()
            },
            &[],
            max_width,
            0,
        )
    }

    fn measure_lines(
        &self,
        text: &str,
        style: ResolvedStyle,
        runs: &[u8],
        max_width: f32,
        max_lines: u32,
    ) -> Metrics {
        struct LiveJniMeasureOps<'a> {
            env: JNIEnv,
            owner: &'a JniMeasure,
            #[cfg(feature = "inline-text")]
            runs: JByteArray,
        }
        impl crate::jni_measure::MeasureOps for LiveJniMeasureOps<'_> {
            type JString = JString;
            fn new_string(&mut self, text: &str) -> Option<JString> {
                let s = unsafe { new_jstring(self.env, text) };
                (!s.is_null()).then_some(s)
            }
            fn invoke_measure(
                &mut self,
                jtext: &JString,
                style: ResolvedStyle,
                max_width: f32,
                max_lines: u32,
            ) {
                let args = [
                    JValue { l: *jtext },
                    JValue { f: style.font_size },
                    JValue {
                        i: i32::from(style.font_weight),
                    },
                    JValue {
                        i: i32::from(style.font_family),
                    },
                    JValue {
                        z: u8::from(style.font_style as u8 != 0),
                    },
                    JValue {
                        f: style.line_height.unwrap_or(0.0),
                    },
                    JValue {
                        z: u8::from(style.font_variant_numeric & 1 != 0),
                    },
                    JValue { f: max_width },
                    JValue {
                        i: max_lines as i32,
                    },
                    JValue {
                        l: self.owner.out_arr,
                    },
                    #[cfg(feature = "inline-text")]
                    JValue { l: self.runs },
                ];
                unsafe {
                    call_void_method_a(
                        self.env,
                        self.owner.measurer,
                        self.owner.method,
                        args.as_ptr(),
                    );
                }
            }
            fn delete_local_ref(&mut self, jtext: JString) {
                unsafe { delete_local_ref(self.env, jtext) };
            }
            fn exception_pending(&mut self) -> bool {
                unsafe { raw::exception_pending(self.env) }
            }
            fn clear_exception(&mut self) {
                unsafe { clear_exception(self.env) };
            }
            fn read_out_array(&mut self, out: &mut [f32; 3]) {
                unsafe {
                    let read: extern "C" fn(JNIEnv, JFloatArray, JSize, JSize, *mut JFloat) =
                        std::mem::transmute(env_fn(self.env, FN_GET_FLOAT_ARRAY_REGION));
                    read(self.env, self.owner.out_arr, 0, 3, out.as_mut_ptr());
                }
            }
        }
        unsafe {
            let Some(guard) = ScopedEnv::attach(self.vm) else {
                return crate::jni_measure::fallback_metrics(style.font_size);
            };
            let env = guard.raw();
            let runs = if !cfg!(feature = "inline-text") || runs.is_empty() {
                ptr::null_mut()
            } else {
                let array = new_byte_array(env, runs);
                if raw::exception_pending(env) {
                    clear_exception(env);
                    delete_local_ref(env, array);
                    return crate::jni_measure::fallback_metrics(style.font_size);
                }
                array
            };
            let mut ops = LiveJniMeasureOps {
                env,
                owner: self,
                #[cfg(feature = "inline-text")]
                runs,
            };
            let metrics =
                crate::jni_measure::guarded_measure(&mut ops, text, style, max_width, max_lines);
            delete_local_ref(env, runs);
            metrics
        }
    }
}

impl Drop for JniMeasure {
    fn drop(&mut self) {
        unsafe {
            if let Some(guard) = ScopedEnv::attach(self.vm) {
                delete_global_ref(guard.raw(), self.measurer);
                delete_global_ref(guard.raw(), self.out_arr);
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_launchUrls(
    env: JNIEnv,
    _class: JClass,
    plan_bytes: JByteArray,
    url: JString,
) -> JObjectArray {
    let Some(bytes) = read_byte_array(env, plan_bytes) else {
        return ptr::null_mut();
    };
    let url = read_jstring(env, url);
    let urls = crate::launch_urls(&bytes, &url);
    new_string_array(env, &urls)
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_launchRequests(
    env: JNIEnv,
    _class: JClass,
    plan_bytes: JByteArray,
    url: JString,
) -> JByteArray {
    let Some(bytes) = read_byte_array(env, plan_bytes) else {
        return ptr::null_mut();
    };
    let url = read_jstring(env, url);
    let reqs = crate::launch_requests(&bytes, &url);
    if reqs.is_empty() {
        return ptr::null_mut();
    }
    match crate::encode_http_requests(&reqs) {
        Ok(frame) => new_byte_array(env, &frame),
        Err(refusal) => {
            throw_refusal(env, &refusal);
            ptr::null_mut()
        }
    }
}

#[cfg(exact_material_type)]
unsafe fn window_font(env: JNIEnv, words: JWindowFont) -> Option<exact_core::style_ir::BodyFont> {
    let bits = raw::read_int_array(env, words, "material-sp")?;
    let font =
        exact_core::style_ir::BodyFont::material(bits.map(|word| f32::from_bits(word as u32)));
    if font.is_none() {
        throw_refusal(env, "supply positive Material sizes in ascending order");
    }
    font
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_takeKept(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    match session.take_kept() {
        Some(bytes) => new_byte_array(env, &bytes),
        None => ptr::null_mut(),
    }
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_Native_createWithKept(
    env: JNIEnv,
    _class: JClass,
    plan_bytes: JByteArray,
    kept_bytes: JByteArray,
    width: JFloat,
    height: JFloat,
    font: JWindowFont,
    inset_top: JFloat,
    inset_right: JFloat,
    inset_bottom: JFloat,
    inset_left: JFloat,
    measurer: JObject,
) -> JLong {
    create_with_kept_and_ibc_inner(
        env,
        plan_bytes,
        kept_bytes,
        None,
        #[cfg(exact_wall_clock)]
        None,
        width,
        height,
        font,
        safe_area(inset_top, inset_right, inset_bottom, inset_left),
        measurer,
    )
}

#[cfg(feature = "ibex-carrier")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_IbexNative_createWithKeptAndIbc(
    env: JNIEnv,
    _class: JClass,
    plan_bytes: JByteArray,
    kept_bytes: JByteArray,
    ibc_bytes: JByteArray,
    width: JFloat,
    height: JFloat,
    font: JWindowFont,
    inset_top: JFloat,
    inset_right: JFloat,
    inset_bottom: JFloat,
    inset_left: JFloat,
    measurer: JObject,
) -> JLong {
    create_with_kept_and_ibc_inner(
        env,
        plan_bytes,
        kept_bytes,
        Some(ibc_bytes),
        #[cfg(exact_wall_clock)]
        None,
        width,
        height,
        font,
        safe_area(inset_top, inset_right, inset_bottom, inset_left),
        measurer,
    )
}

fn safe_area(top: f32, right: f32, bottom: f32, left: f32) -> SafeAreaInsets {
    SafeAreaInsets {
        top,
        right,
        bottom,
        left,
    }
}

unsafe fn boot_inputs(
    env: JNIEnv,
    kept: &[u8],
    ibc: Option<JByteArray>,
    font: JWindowFont,
    measurer: JObject,
) -> Option<(crate::BootInputs<'_>, JFloat, JniMeasure)> {
    let code = read_byte_array(env, ibc.unwrap_or(ptr::null_mut()))?;
    if ibc.is_some() && code.is_empty() {
        throw_refusal(env, "empty app.ibc bytecode");
        return None;
    }
    #[cfg(exact_material_type)]
    let material = window_font(env, font)?;
    #[cfg(exact_material_type)]
    let font = material.points();
    let inputs = crate::BootInputs {
        kept: (!kept.is_empty()).then_some(kept),
        ibc: ibc.map(|_| code),
        #[cfg(exact_material_type)]
        material: Some(material),
        ..Default::default()
    };
    Some((inputs, font, JniMeasure::new(env, measurer)?))
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_with_kept_and_ibc_inner(
    env: JNIEnv,
    plan_bytes: JByteArray,
    kept_bytes: JByteArray,
    ibc_bytes: Option<JByteArray>,
    #[cfg(exact_wall_clock)] wall_clock: Option<crate::WallClockSample>,
    width: JFloat,
    height: JFloat,
    font: JWindowFont,
    insets: SafeAreaInsets,
    measurer: JObject,
) -> JLong {
    let Some(plan) = read_byte_array(env, plan_bytes) else {
        return 0;
    };
    let Some(kept) = read_byte_array(env, kept_bytes) else {
        return 0;
    };
    let Some((inputs, font, measure)) = boot_inputs(env, &kept, ibc_bytes, font, measurer) else {
        return 0;
    };
    #[cfg(exact_wall_clock)]
    let inputs = crate::BootInputs {
        wall_clock,
        ..inputs
    };
    let viewport = Viewport {
        width,
        height,
        font,
    };
    #[cfg(all(feature = "tier2-text", exact_tier2_text))]
    let booted = {
        let vm = measure.vm;
        let platform = Box::new(crate::CachedMeasure::new(measure));
        crate::core_engine::boot_with_plan(&plan, 1, platform, viewport).and_then(
            |(mut engine, decoded)| {
                if !crate::tier2_text::install_jni(&mut engine, Some(&decoded), vm, env, measurer) {
                    return Err("failed to initialize Android Tier-2 JNI shaper bridge".into());
                }
                Session::finish_boot(engine, viewport, insets, inputs)
            },
        )
    };
    #[cfg(not(all(feature = "tier2-text", exact_tier2_text)))]
    let booted = Session::boot_with_inputs(&plan, 1, viewport, insets, measure, inputs);
    match booted {
        Ok(session) => Box::into_raw(Box::new(session)) as JLong,
        Err(refusal) => {
            throw_refusal(env, &format!("the session refused the plan: {refusal}"));
            0
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_viewportCover(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JBoolean {
    if handle == 0 {
        return 1;
    }
    let session = &*(handle as *const Session);
    u8::from(session.viewport_cover())
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_takeDelta(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    match session.take_delta() {
        Some(bytes) => new_byte_array(env, bytes),
        None => ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_inFlightSeq(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JLong {
    if handle == 0 {
        return 0;
    }
    let session = &*(handle as *const Session);
    session.in_flight_seq() as JLong
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_hasPendingRevision(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &*(handle as *const Session);
    u8::from(session.has_pending_revision())
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_acknowledgeDelta(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    flight_seq: JLong,
    revision: JLong,
    generation: JInt,
) -> JBoolean {
    if handle == 0 || flight_seq <= 0 || revision < 0 || generation < 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.acknowledge_delta(flight_seq as u64, revision as u64, generation as u32))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_refuseDelta(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    flight_seq: JLong,
    revision: JLong,
    generation: JInt,
) -> JBoolean {
    if handle == 0 || flight_seq <= 0 || revision < 0 || generation < 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.refuse_delta(flight_seq as u64, revision as u64, generation as u32))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_takeHttpRequests(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    let reqs = session.take_http_requests();
    if reqs.is_empty() {
        return ptr::null_mut();
    }
    match crate::encode_http_requests(&reqs) {
        Ok(frame) => new_byte_array(env, &frame),
        Err(refusal) => {
            throw_refusal(env, &refusal);
            ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_takeAbortedHttp(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    let aborted = session.take_aborted_http();
    if aborted.is_empty() {
        return ptr::null_mut();
    }
    let mut frame = Vec::with_capacity(4 + aborted.len() * 8);
    frame.extend_from_slice(&(aborted.len() as u32).to_le_bytes());
    for id in aborted {
        frame.extend_from_slice(&id.to_le_bytes());
    }
    new_byte_array(env, &frame)
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_completeHttp(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    id: JLong,
    status: JInt,
    headers_frame: JByteArray,
    body: JByteArray,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let Some(bytes) = read_byte_array(env, body) else {
        return 0;
    };
    let headers = match read_byte_array(env, headers_frame) {
        Some(hbytes) => match crate::decode_http_headers(&hbytes) {
            Ok(h) => h,
            Err(refusal) => {
                throw_refusal(env, &refusal);
                return 0;
            }
        },
        None => Vec::new(),
    };
    u8::from(session.complete_http(
        id as u64,
        status as u16,
        headers,
        bytes,
        now_ms.max(0) as u64,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_failHttp(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    id: JLong,
    kind: JInt,
    message: JString,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let msg = if message.is_null() {
        "network error".to_owned()
    } else {
        read_jstring(env, message)
    };
    u8::from(session.fail_http_with(
        id as u64,
        crate::failure_kind_from_wire(kind.max(0) as u32),
        msg,
        now_ms.max(0) as u64,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_press(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.press(
        revision as u64,
        node as u32,
        generation as u32,
        now_ms.max(0) as u64,
    ))
}

#[cfg(all(exact_native, exact_hrefs))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_HrefNative_pressOrExternalHref(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    now_ms: JLong,
) -> JString {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    match session.press_or_external_href(
        revision as u64,
        node as u32,
        generation as u32,
        now_ms.max(0) as u64,
    ) {
        Some(url) => new_jstring(env, &url),
        None => ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_text(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    value: JString,
    secure: JBoolean,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let Some(text) = try_read_jstring_utf16(env, value) else {
        return 0;
    };
    u8::from(session.text_with_capture(
        revision as u64,
        node as u32,
        generation as u32,
        text,
        secure != 0,
        now_ms.max(0) as u64,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_submit(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.submit(
        revision as u64,
        node as u32,
        generation as u32,
        now_ms.max(0) as u64,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_fieldEditQueued(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &*(handle as *const Session);
    u8::from(session.field_edit_queued(revision as u64, node as u32, generation as u32))
}

#[cfg(all(exact_native, exact_native_views))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_NativeMeasurement_report(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    width: JFloat,
    height: JFloat,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let target = exact_scene::Target::new(revision as u64, node as u32, generation as u32);
    u8::from(
        session.engine.set_native_intrinsic(target, (width, height))
            == exact_engine_api::Verdict::Accepted,
    )
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_nativeEvent(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    wire_kind: JInt,
    value: JString,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 || wire_kind < 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let Some(payload) = try_read_jstring_utf16(env, value) else {
        return 0;
    };
    u8::from(session.native_event(
        revision as u64,
        node as u32,
        generation as u32,
        wire_kind as u32,
        payload,
        now_ms.max(0) as u64,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_scroll(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    node: JInt,
    offset: JFloat,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.scroll(node as u32, f64::from(offset), now_ms.max(0) as u64))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_quietInterval(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    node: JInt,
    out_arr: JFloatArray,
) -> JBoolean {
    if handle == 0 || out_arr.is_null() {
        return 0;
    }
    let session = &*(handle as *const Session);
    let Some((lo, hi)) = session.quiet_interval(node as u32) else {
        return 0;
    };
    let pair = [lo, hi];
    let set: extern "C" fn(JNIEnv, JFloatArray, JSize, JSize, *const JFloat) =
        std::mem::transmute(env_fn(env, FN_SET_FLOAT_ARRAY_REGION));
    set(env, out_arr, 0, 2, pair.as_ptr());
    1
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_back(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    now_ms: JLong,
    expected_visit: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let now = now_ms.max(0) as u64;
    // Valid visit IDs start at 0 (`0 .. 2^53 - 1`); negative values denote unqualified direct Back.
    // Both `back` and `back_if_visit` enforce `no_open_dialogs()` so Activity Back never pops
    // underlying routes while a native dialog is open or opening.
    let ok = if expected_visit < 0 {
        session.back(now)
    } else {
        session.back_if_visit(expected_visit as u64, now)
    };
    u8::from(ok)
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_resizeWindow(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    width: JFloat,
    height: JFloat,
    font: JWindowFont,
    inset_top: JFloat,
    inset_right: JFloat,
    inset_bottom: JFloat,
    inset_left: JFloat,
    keyboard: JFloat,
    now_ms: JLong,
) -> JFloat {
    if handle == 0 {
        return f32::NAN;
    }
    let session = &mut *(handle as *mut Session);
    #[cfg(exact_material_type)]
    let font = {
        let Some(body) = window_font(_env, font) else {
            return f32::NAN;
        };
        session.engine_mut().stage_window_font(Some(body));
        body.points()
    };
    let safe = !session.viewport_cover();
    let bottom = session.resize_window(
        Viewport {
            width,
            height,
            font,
        },
        safe_area(inset_top, inset_right, inset_bottom, inset_left),
        keyboard,
        safe,
        now_ms.max(0) as u64,
    );
    // A rejected window can return before the engine consumes the sample.
    #[cfg(exact_material_type)]
    session.engine_mut().stage_window_font(None);
    bottom.unwrap_or(f32::NAN)
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_setDark(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    dark: JBoolean,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.set_dark(dark != 0))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_lastError(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JString {
    if handle == 0 {
        return new_jstring(env, "");
    }
    let session = &*(handle as *const Session);
    new_jstring(env, session.last_error())
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_setSurfaceRecord(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    name: JString,
    json: JString,
) -> JBoolean {
    if handle == 0 || name.is_null() || json.is_null() {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let target = read_jstring(env, name);
    let payload = read_jstring(env, json);
    u8::from(session.set_surface_record(&target, &payload))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_takeSurfaceMessage(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JObjectArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    let Some((target, text)) = session.take_surface_message() else {
        return ptr::null_mut();
    };
    new_string_array(env, &[target, text])
}

#[cfg(any(not(exact_core_product), exact_clock))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_nextDeadline(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    out_arr: JDoubleArray,
) -> JLong {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    if !out_arr.is_null() {
        let len_fn: extern "C" fn(JNIEnv, JArray) -> JSize =
            std::mem::transmute(env_fn(env, FN_GET_ARRAY_LENGTH));
        if len_fn(env, out_arr) < 2 {
            return 0;
        }
    }
    session.install_live_clock();
    let Some(scheduled) = session.next_deadline() else {
        return 0;
    };
    if !out_arr.is_null() {
        let pair = [scheduled.delay_ms, scheduled.at_ms];
        let set: extern "C" fn(JNIEnv, JDoubleArray, JSize, JSize, *const JDouble) =
            std::mem::transmute(env_fn(env, FN_SET_DOUBLE_ARRAY_REGION));
        set(env, out_arr, 0, 2, pair.as_ptr());
    }
    scheduled.token as JLong
}

#[cfg(any(not(exact_core_product), exact_clock))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_wakeDeadline(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    token: JLong,
    loader_now_ms: JLong,
) -> JInt {
    if handle == 0 || token == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    match session.wake_deadline(token as u64, loader_now_ms.max(0) as u64) {
        crate::WakeOutcome::Ignored => 0,
        crate::WakeOutcome::Ran => 1,
        crate::WakeOutcome::Refused => 2,
    }
}

#[cfg(any(not(exact_core_product), exact_clock))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_setClockPaused(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    paused: JBoolean,
) {
    if handle == 0 {
        return;
    }
    let session = &mut *(handle as *mut Session);
    session.set_clock_paused(paused != 0);
}

#[cfg(all(exact_native, exact_dialogs))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_DialogNative_activateDialogAction(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    revision: JLong,
    action_node: JInt,
    generation: JInt,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.activate_dialog_action(
        revision as u64,
        action_node as u32,
        generation as u32,
        now_ms.max(0) as u64,
    ))
}

#[cfg(all(exact_native, exact_dialogs))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_DialogNative_dismissDialog(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    dialog_node: JInt,
    generation: JInt,
    light_dismiss: JBoolean,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.dismiss_dialog(
        dialog_node as u32,
        generation as u32,
        light_dismiss != 0,
        now_ms.max(0) as u64,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_destroy(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
) {
    if handle != 0 {
        drop(Box::from_raw(handle as *mut Session));
    }
}

#[cfg(exact_local_calls)]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_LocalCalls_take(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let bytes = (&mut *(handle as *mut Session)).take_local_calls();
    if bytes.is_empty() {
        ptr::null_mut()
    } else {
        new_byte_array(env, &bytes)
    }
}

#[cfg(exact_local_calls)]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_LocalCalls_complete(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    id: JLong,
    reply: JByteArray,
    now: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let bytes = read_byte_array(env, reply).filter(|b| !b.is_empty());
    (&mut *(handle as *mut Session)).complete_local_call(id as u64, bytes, now as u64) as JBoolean
}

#[cfg(all(exact_local_calls, feature = "app-modules"))]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_LocalCalls_sample(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    ticket: JLong,
    sequence: JLong,
    bytes: JByteArray,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let Some(bytes) = read_byte_array(env, bytes) else {
        return 0;
    };
    (&mut *(handle as *mut Session)).publish_local_sample(ticket as u64, sequence as u64, &bytes)
        as JBoolean
}

#[cfg(exact_android_open_url)]
#[no_mangle]
pub unsafe extern "system" fn Java_exact_android_OpenUrlNative_take(
    env: JNIEnv,
    _: JClass,
    handle: JLong,
    epoch: JLong,
) -> JObjectArray {
    let Some(session) = (handle as *mut Session).as_mut() else {
        return ptr::null_mut();
    };
    let (issued, urls) = &mut session.open_urls;
    let mut result = ptr::null_mut();
    if *issued == epoch as u64 && !urls.is_empty() {
        result = new_string_array(env, urls);
    }
    urls.clear();
    result
}
