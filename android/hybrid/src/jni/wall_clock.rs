//! The selected clock bridge supplies the sample in the call that opens this window.
use super::{
    read_jstring, JBoolean, JByteArray, JClass, JDouble, JFloat, JLong, JNIEnv, JObject, JString,
};
use crate::{Session, WallClockSample};

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_WallClockNative_create(
    env: JNIEnv,
    _class: JClass,
    plan: JByteArray,
    app: JLong,
    sid: JLong,
    primary: JBoolean,
    rooted: JBoolean,
    url: JString,
    nav: JByteArray,
    kept: JByteArray,
    ibc: JByteArray,
    width: JFloat,
    height: JFloat,
    font: JFloat,
    top: JFloat,
    right: JFloat,
    bottom: JFloat,
    left: JFloat,
    measurer: JObject,
    waker: JObject,
    epoch_ms: JDouble,
    utc_offset_minutes: JDouble,
    time_zone: JString,
    locale: JString,
    format_locale: JString,
) -> JLong {
    let clock = Some(WallClockSample {
        epoch_ms,
        utc_offset_minutes,
        time_zone: read_jstring(env, time_zone),
        locale: read_jstring(env, locale),
        format_locale: read_jstring(env, format_locale),
    });
    if app != 0 {
        return super::window::create_in_app_with_kept_and_ibc_inner(
            env,
            app,
            sid,
            primary,
            rooted,
            url,
            nav,
            kept,
            (!ibc.is_null()).then_some(ibc),
            clock,
            width,
            height,
            font,
            top,
            right,
            bottom,
            left,
            measurer,
            waker,
        );
    }
    super::create_with_kept_and_ibc_inner(
        env,
        plan,
        kept,
        (!ibc.is_null()).then_some(ibc),
        clock,
        width,
        height,
        font,
        top,
        right,
        bottom,
        left,
        measurer,
    )
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn Java_exact_android_WallClockNative_refresh(
    env: JNIEnv,
    _class: JClass,
    handle: JLong,
    now_ms: JLong,
    epoch_ms: JDouble,
    utc_offset_minutes: JDouble,
    time_zone: JString,
    locale: JString,
    format_locale: JString,
) -> JBoolean {
    if handle == 0 {
        return 0;
    }
    let session = &mut *(handle as *mut Session);
    let sample = WallClockSample {
        epoch_ms,
        utc_offset_minutes,
        time_zone: read_jstring(env, time_zone),
        locale: read_jstring(env, locale),
        format_locale: read_jstring(env, format_locale),
    };
    u8::from(session.refresh_wall_clock(sample, now_ms.max(0) as u64))
}
