use std::{collections::BTreeMap, ffi::c_void, ptr};

/// Literal names on fixed mounts keep both their slot and their host number.
/// A region can replace a named row even when its name is a literal.
pub fn fixed(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().all(|b| {
        b.kind != exact_plan::BindingKind::Prop
            || b.id != exact_schema::PropId::TestId as u16
            || (plan.regions.is_empty()
                && exact_core_plan::direct(plan.code(b.expr), exact_plan::Opcode::Str).is_some())
    })
}

#[derive(Default)]
pub struct Cursor {
    since: Option<(u64, u64)>,
    names: BTreeMap<u32, (u32, Box<str>, bool)>,
}

pub type Receive = extern "C" fn(*mut c_void, u32, u32, *const u8, usize);

/// # Safety
/// The cursor is null or belongs to this exclusive UIKit session turn.
#[inline]
pub unsafe fn read_test_identifiers(
    query: impl FnMut(Option<(u64, u64)>, &mut dyn FnMut(u32, u32, &str)) -> Option<(u64, u64)>,
    mut cursor: *mut Cursor,
    context: *mut c_void,
    receive: Receive,
) -> *mut Cursor {
    if cursor.is_null() {
        cursor = Box::into_raw(Box::default());
    }
    publish::<false>(&mut *cursor, query, |slot, id, value| {
        let (bytes, count) = value.map_or((ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        receive(context, slot, id, bytes, count);
    });
    cursor
}

fn publish<const EXCESS: bool>(
    state: &mut Cursor,
    mut query: impl FnMut(Option<(u64, u64)>, &mut dyn FnMut(u32, u32, &str)) -> Option<(u64, u64)>,
    mut emit: impl FnMut(u32, u32, Option<&str>),
) {
    if let Some((incarnation, epoch)) = query(state.since, &mut |slot, id, name| {
        if name.is_empty() {
            if state.names.remove(&slot).is_some() {
                emit(slot, id, None);
            }
            return;
        }
        if let Some((old, text, seen)) = state.names.get_mut(&slot) {
            if !EXCESS && *old == id && text.as_ref() == name {
                *seen = true;
                return;
            }
        }
        state.names.insert(slot, (id, name.into(), true));
        emit(slot, id, Some(name));
    }) {
        // A changed epoch enumerates every live identifier. Clear each mark for the next one.
        state.names.retain(|&slot, (_, _, seen)| {
            if !*seen {
                emit(slot, 0, None);
            }
            std::mem::take(seen)
        });
        state.since = (incarnation != 0).then_some((incarnation, epoch));
    }
}

/// # Safety
/// The cursor is null or belongs to this exclusive UIKit session turn.
pub unsafe fn read(
    engine: &crate::CoreEngine,
    cursor: *mut Cursor,
    context: *mut c_void,
    receive: Receive,
) -> *mut Cursor {
    read_test_identifiers(
        |since, f| engine.test_identifiers(since, |slot, id, name| f(slot, id, name)),
        cursor,
        context,
        receive,
    )
}

/// # Safety
/// The cursor is null or was returned by the identifier reader and has not been freed.
#[no_mangle]
pub unsafe extern "C" fn exact_identifier_cursor_free(cursor: *mut Cursor) {
    if !cursor.is_null() {
        drop(Box::from_raw(cursor));
    }
}

/// # Safety
/// All pointers belong to the current exclusive UIKit session turn.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_identifiers(
    raw: *mut c_void,
    cursor: *mut Cursor,
    context: *mut c_void,
    receive: Receive,
) -> *mut Cursor {
    let session = &mut *raw.cast::<super::Session>();
    if let Ok(loaded) = session.engine() {
        return read(&loaded.engine, cursor, context, receive);
    }
    cursor
}

#[cfg(all(test, not(any(exact_apple_canvas, exact_core_product))))]
mod tests {
    use super::*;

    #[test]
    fn publish_emits_only_changed_identifiers_unless_seeded() {
        let mut state = Cursor::default();
        let mut run = |id, name: Option<&str>, excess| {
            let mut updates = Vec::new();
            let query = |_, f: &mut dyn FnMut(u32, u32, &str)| {
                if let Some(name) = name {
                    f(2, id, name);
                }
                Some((1, 1))
            };
            let emit =
                |slot, id, value: Option<&str>| updates.push((slot, id, value.map(str::to_owned)));
            if excess {
                publish::<true>(&mut state, query, emit);
            } else {
                publish::<false>(&mut state, query, emit);
            }
            updates
        };
        let same = Some("same");
        let initial = [(2, 2, Some("same".into()))];
        assert_eq!(run(2, same, false), initial);
        assert!(run(2, same, false).is_empty());
        assert_eq!(run(2, same, true), initial);
        assert_eq!(run(2, Some(""), false), [(2, 2, None)]);
        assert_eq!(run(2, same, false), initial);
        assert!(run(2, same, false).is_empty());
        assert_eq!(run(2, None, false), [(2, 0, None)]);
        assert!(state.names.is_empty());
    }
}
