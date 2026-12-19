use super::*;
use exact_scene::Target;

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_PlacementNative_scale(
    _: JNIEnv,
    _: JClass,
    handle: JLong,
    density: JFloat,
) {
    if let Some(session) = (handle as *mut Session).as_mut() {
        let pixel = 1. / f64::from(density);
        session.engine.set_list_placement(true, pixel);
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_PlacementNative_answer(
    _: JNIEnv,
    _: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    sequence: JInt,
    epoch: JInt,
    run: JInt,
    applied: JFloat,
    offset: JFloat,
    cancelled: JBoolean,
) {
    if let Some(session) = (handle as *mut Session).as_mut() {
        session.placement_answer(
            Target::new(revision as u64, node as u32, generation as u32),
            exact_core_plan::PlacementAck {
                sequence: sequence as u32,
                epoch: epoch as u32,
                run: run as u32,
                applied: f64::from(applied),
                offset: f64::from(offset),
                cancelled: cancelled != 0,
            },
        );
    }
}

#[no_mangle]
pub unsafe extern "C" fn Java_exact_android_PlacementNative_scroll(
    _: JNIEnv,
    _: JClass,
    handle: JLong,
    revision: JLong,
    node: JInt,
    generation: JInt,
    offset: JFloat,
    maximum: JFloat,
    live: JBoolean,
    completed: JBoolean,
    now_ms: JLong,
) {
    if let Some(session) = (handle as *mut Session).as_mut() {
        session.list_scroll(
            Target::new(revision as u64, node as u32, generation as u32),
            f64::from(offset),
            f64::from(maximum),
            live != 0,
            completed != 0,
            now_ms.max(0) as u64,
        );
    }
}
