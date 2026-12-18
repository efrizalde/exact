//! Multi-window `ExactApp`, `NavSnapshot`, `WindowIntent`, auth-fence, and foldable
//! hinge JNI exports (`LLP 1212.003` D3).

use super::raw::{exception_pending, new_byte_array, read_byte_array, throw_refusal};
use super::{
    call_void_method_a, clear_exception, delete_global_ref, delete_local_ref, env_fn,
    get_method_id, get_object_class, new_global_ref, new_string_array, read_jstring,
    try_read_jstring, JBoolean, JByteArray, JClass, JFloat, JInt, JLong, JMethodId, JNIEnv,
    JObject, JObjectArray, JString, JavaVM, JniMeasure, ScopedEnv, FN_GET_JAVA_VM, JNI_OK,
};
use crate::Session;
use exact_engine_api::{SafeAreaInsets, Viewport};
use std::ptr;

struct JniCallback {
    vm: JavaVM,
    global_ref: JObject,
    method: JMethodId,
}

// A global reference keeps its class and method alive. Each call attaches its own thread.
unsafe impl Send for JniCallback {}
unsafe impl Sync for JniCallback {}

impl JniCallback {
    unsafe fn new(env: JNIEnv, obj: JObject, name: &[u8], signature: &[u8]) -> Option<Self> {
        let mut vm: JavaVM = ptr::null();
        let get_vm: extern "C" fn(JNIEnv, *mut JavaVM) -> JInt =
            std::mem::transmute(env_fn(env, FN_GET_JAVA_VM));
        if obj.is_null() || get_vm(env, &mut vm) != JNI_OK || vm.is_null() {
            return None;
        }
        let checked = |handle: JObject| {
            if exception_pending(env) {
                clear_exception(env);
                return None;
            }
            (!handle.is_null()).then_some(handle)
        };
        let cls = checked(get_object_class(env, obj))?;
        let method = get_method_id(env, cls, name, signature);
        delete_local_ref(env, cls);
        Some(Self {
            vm,
            method: checked(method)?,
            global_ref: checked(new_global_ref(env, obj))?,
        })
    }

    /// The callback must be onAuthFenceWake()V.
    unsafe fn wake(&self) {
        struct LiveWakeOps<'a> {
            env: JNIEnv,
            owner: &'a JniCallback,
        }
        impl crate::jni_measure::WakeOps for LiveWakeOps<'_> {
            fn invoke_wake(&mut self) {
                unsafe {
                    call_void_method_a(
                        self.env,
                        self.owner.global_ref,
                        self.owner.method,
                        ptr::null(),
                    );
                }
            }
            fn exception_pending(&mut self) -> bool {
                unsafe { exception_pending(self.env) }
            }
            fn clear_exception(&mut self) {
                unsafe { clear_exception(self.env) };
            }
        }
        unsafe {
            if let Some(guard) = ScopedEnv::attach(self.vm) {
                let mut ops = LiveWakeOps {
                    env: guard.raw(),
                    owner: self,
                };
                crate::jni_measure::guarded_wake(&mut ops);
            }
        }
    }
}

impl Drop for JniCallback {
    fn drop(&mut self) {
        unsafe {
            if let Some(guard) = ScopedEnv::attach(self.vm) {
                delete_global_ref(guard.raw(), self.global_ref);
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_appCreate(
    env: JNIEnv,
    _class: JClass,
    plan_bytes: JByteArray,
) -> JLong {
    create_app(env, plan_bytes, |_| {})
}

unsafe fn create_app(
    env: JNIEnv,
    plan_bytes: JByteArray,
    configure: impl FnOnce(&mut crate::window::AndroidApp),
) -> JLong {
    let Some(bytes) = read_byte_array(env, plan_bytes) else {
        return 0;
    };
    match crate::window::AndroidApp::from_bytes(&bytes) {
        Ok(mut app) => {
            configure(&mut app);
            Box::into_raw(Box::new(app)) as JLong
        }
        Err(refusal) => {
            throw_refusal(env, &format!("the app refused the plan: {refusal}"));
            0
        }
    }
}

#[cfg(exact_root_settings)]
#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_SettingsNative_createApp(
    env: JNIEnv,
    preferences: JObject,
    plan: JByteArray,
) -> JLong {
    use crate::window::settings::Preferences;
    let Some(callback) = JniCallback::new(
        env,
        preferences,
        b"setting\0",
        b"(Ljava/lang/String;Ljava/lang/String;I)Ljava/lang/String;\0",
    ) else {
        throw_refusal(env, "cannot attach the Android preferences store");
        return 0;
    };
    create_app(env, plan, |app| {
        let store = Preferences(move |key: &str, value: Option<&str>| callback.setting(key, value));
        app.settings = Some(std::sync::Arc::new(store));
    })
}

#[cfg(exact_root_settings)]
impl JniCallback {
    /// The callback must be SettingsNative.setting(String, String?, Int).
    unsafe fn setting(&self, key: &str, value: Option<&str>) -> Option<String> {
        use super::{new_jstring, try_read_jstring_utf16, JValue};
        const FN_CALL_OBJECT_METHOD_A: usize = 36;
        let guard = ScopedEnv::attach(self.vm)?;
        let env = guard.raw();
        let call: extern "C" fn(JNIEnv, JObject, JMethodId, *const JValue) -> JString =
            std::mem::transmute(env_fn(env, FN_CALL_OBJECT_METHOD_A));
        let name = new_jstring(env, key);
        let mut text = ptr::null_mut();
        let mut result = ptr::null_mut();
        let read = (|| {
            if name.is_null() || exception_pending(env) {
                return None;
            }
            if let Some(value) = value {
                text = new_jstring(env, value);
                if text.is_null() || exception_pending(env) {
                    return None;
                }
            }
            let args = [
                JValue { l: name },
                JValue { l: text },
                JValue {
                    i: exact_plan_observe::PERSIST_LIMIT as JInt,
                },
            ];
            result = call(env, self.global_ref, self.method, args.as_ptr());
            if exception_pending(env) {
                result = ptr::null_mut();
                return None;
            }
            try_read_jstring_utf16(env, result)
        })();
        if exception_pending(env) {
            clear_exception(env);
            eprintln!("Android preferences call failed. Check app storage.");
        }
        for reference in [result, text, name] {
            delete_local_ref(env, reference);
        }
        read
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_appDestroy(
    _env: JNIEnv,
    _class: JClass,
    app_handle: JLong,
) {
    if app_handle != 0 {
        drop(Box::from_raw(app_handle as *mut crate::window::AndroidApp));
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_appFindWindowByTarget(
    env: JNIEnv,
    _class: JClass,
    app_handle: JLong,
    target: JString,
) -> JLong {
    if app_handle == 0 || target.is_null() {
        return 0;
    }
    let app = &*(app_handle as *const crate::window::AndroidApp);
    let key = read_jstring(env, target);
    app.find_window_by_target(&key).unwrap_or(0) as JLong
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_appAuthEpoch(
    _env: JNIEnv,
    _class: JClass,
    app_handle: JLong,
) -> JLong {
    if app_handle == 0 {
        return 0;
    }
    let app = &*(app_handle as *const crate::window::AndroidApp);
    app.auth_epoch() as JLong
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_Native_createInApp(
    env: JNIEnv,
    _class: JClass,
    app_handle: JLong,
    session_id: JLong,
    is_primary: JBoolean,
    rooted: JBoolean,
    initial_url: JString,
    saved_nav: JByteArray,
    kept_bytes: JByteArray,
    width: JFloat,
    height: JFloat,
    font: JFloat,
    inset_top: JFloat,
    inset_right: JFloat,
    inset_bottom: JFloat,
    inset_left: JFloat,
    measurer: JObject,
    wake_obj: JObject,
) -> JLong {
    create_in_app_with_kept_and_ibc_inner(
        env,
        app_handle,
        session_id,
        is_primary,
        rooted,
        initial_url,
        saved_nav,
        kept_bytes,
        None,
        #[cfg(exact_wall_clock)]
        None,
        width,
        height,
        font,
        inset_top,
        inset_right,
        inset_bottom,
        inset_left,
        measurer,
        wake_obj,
    )
}

#[cfg(feature = "ibex-carrier")]
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_IbexNative_createInAppWithIbc(
    env: JNIEnv,
    _class: JClass,
    app_handle: JLong,
    session_id: JLong,
    is_primary: JBoolean,
    rooted: JBoolean,
    initial_url: JString,
    saved_nav: JByteArray,
    kept_bytes: JByteArray,
    ibc_bytes: JByteArray,
    width: JFloat,
    height: JFloat,
    font: JFloat,
    inset_top: JFloat,
    inset_right: JFloat,
    inset_bottom: JFloat,
    inset_left: JFloat,
    measurer: JObject,
    wake_obj: JObject,
) -> JLong {
    create_in_app_with_kept_and_ibc_inner(
        env,
        app_handle,
        session_id,
        is_primary,
        rooted,
        initial_url,
        saved_nav,
        kept_bytes,
        Some(ibc_bytes),
        #[cfg(exact_wall_clock)]
        None,
        width,
        height,
        font,
        inset_top,
        inset_right,
        inset_bottom,
        inset_left,
        measurer,
        wake_obj,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn create_in_app_with_kept_and_ibc_inner(
    env: JNIEnv,
    app_handle: JLong,
    session_id: JLong,
    is_primary: JBoolean,
    rooted: JBoolean,
    initial_url: JString,
    saved_nav: JByteArray,
    kept_bytes: JByteArray,
    ibc_bytes: Option<JByteArray>,
    #[cfg(exact_wall_clock)] wall_clock: Option<crate::WallClockSample>,
    width: JFloat,
    height: JFloat,
    font: JFloat,
    inset_top: JFloat,
    inset_right: JFloat,
    inset_bottom: JFloat,
    inset_left: JFloat,
    measurer: JObject,
    wake_obj: JObject,
) -> JLong {
    if app_handle == 0 {
        return 0;
    }
    let app = &*(app_handle as *const crate::window::AndroidApp);
    #[cfg(exact_root_settings)]
    if app.settings.is_none() {
        throw_refusal(
            env,
            "persisted state requires the Android preferences store",
        );
        return 0;
    }
    let Some(url) = try_read_jstring(env, initial_url) else {
        return 0;
    };
    let Some(nav) = read_byte_array(env, saved_nav) else {
        return 0;
    };
    let Some(kept) = read_byte_array(env, kept_bytes) else {
        return 0;
    };
    let Some(ibc) = read_byte_array(env, ibc_bytes.unwrap_or(ptr::null_mut())) else {
        return 0;
    };
    if ibc_bytes.is_some() && ibc.is_empty() {
        throw_refusal(env, "empty app.ibc bytecode");
        return 0;
    }
    let inputs = crate::BootInputs {
        kept: (!kept.is_empty()).then_some(kept.as_slice()),
        ibc: ibc_bytes.map(|_| ibc),
        #[cfg(exact_wall_clock)]
        wall_clock,
        ..Default::default()
    };
    let Some(measure) = JniMeasure::new(env, measurer) else {
        return 0;
    };
    let wake_box = JniCallback::new(env, wake_obj, b"onAuthFenceWake\0", b"()V\0");
    let viewport = Viewport {
        width,
        height,
        font,
    };
    let insets = SafeAreaInsets {
        top: inset_top,
        right: inset_right,
        bottom: inset_bottom,
        left: inset_left,
    };
    let wake_fn = move || {
        if let Some(ref w) = wake_box {
            w.wake();
        }
    };
    #[cfg(all(feature = "tier2-text", exact_tier2_text))]
    let vm = measure.vm;
    let booted = Session::new_in_app_with_hook(
        app,
        session_id as u64,
        is_primary != 0,
        rooted != 0,
        &url,
        (!nav.is_empty()).then_some(nav.as_slice()),
        inputs,
        viewport,
        insets,
        measure,
        wake_fn,
        |_engine| {
            #[cfg(all(feature = "tier2-text", exact_tier2_text))]
            if !crate::tier2_text::install_jni(_engine, Some(app.app.plan()), vm, env, measurer) {
                return Err("failed to initialize Android Tier-2 JNI shaper bridge".into());
            }
            Ok(())
        },
    );
    match booted {
        Ok(session) => Box::into_raw(Box::new(session)) as JLong,
        Err(refusal) => {
            throw_refusal(env, &refusal.to_string());
            0
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_open(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    url: JString,
    now_ms: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let u = read_jstring(env, url);
    u8::from(session.open_url_at(&u, now_ms.max(0) as u64))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_exportNav(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JByteArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &*(handle as *const Session);
    let Some(bytes) = session.export_nav_snapshot() else {
        return ptr::null_mut();
    };
    new_byte_array(env, &bytes)
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_restoreNav(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    bytes: JByteArray,
) -> JBoolean {
    if handle == 0 || bytes.is_null() {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let Some(raw) = read_byte_array(env, bytes) else {
        return 0;
    };
    u8::from(session.restore_nav_snapshot(&raw))
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_syncAuthFence(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    u8::from(session.sync_auth_fence())
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_Native_takeWindowIntents(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
) -> JObjectArray {
    if handle == 0 {
        return ptr::null_mut();
    }
    let session = &mut *(handle as *mut Session);
    let intents = session.take_window_intents();
    if intents.is_empty() {
        return ptr::null_mut();
    }
    let mut flat = Vec::with_capacity(intents.len() * 4);
    for intent in intents {
        match intent {
            exact_engine_api::WindowIntent::Open {
                url,
                target_id,
                reuse,
                ..
            } => {
                flat.push("open".into());
                flat.push(url);
                flat.push(target_id.unwrap_or_default());
                flat.push(if reuse { "1" } else { "0" }.into());
            }
            exact_engine_api::WindowIntent::Close { force, .. } => {
                flat.push("close".into());
                flat.push(String::new());
                flat.push(String::new());
                flat.push(if force { "1" } else { "0" }.into());
            }
        }
    }
    new_string_array(env, &flat)
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_Native_setFoldGeometry(
    _env: JNIEnv,
    _class: JClass,
    handle: JLong,
    dual_screen: JBoolean,
    horizontal: JBoolean,
    hinge_x_dp: JInt,
    hinge_w_dp: JInt,
    hinge_y_dp: JInt,
    hinge_h_dp: JInt,
) {
    if handle == 0 {
        return;
    }
    let session = &mut *(handle as *mut Session);
    session.set_viewport_fold(
        dual_screen != 0,
        horizontal != 0,
        hinge_x_dp.max(0) as u32,
        hinge_w_dp.max(0) as u32,
        hinge_y_dp.max(0) as u32,
        hinge_h_dp.max(0) as u32,
    );
}
