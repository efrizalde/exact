//! Session storage shared by the selected UIKit entries and image companion.
pub type Session<E> = crate::SessionState<E>;

#[cfg(exact_native)]
pub use crate::native::native_input;

#[doc(hidden)]
pub unsafe fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    super::read(bytes, len)
}

#[doc(hidden)]
#[macro_export]
macro_rules! core_entries {
    ($prefix:literal, $engine:ty) => {
        /// # Safety
        /// All pointers belong to the current exclusive UIKit session turn.
        #[export_name = concat!($prefix, "identifiers")]
        pub unsafe extern "C" fn exact_session_identifiers(
            raw: *mut c_void,
            cursor: *mut $crate::identifiers::Cursor,
            context: *mut c_void,
            receive: $crate::identifiers::Receive,
        ) -> *mut $crate::identifiers::Cursor {
            let session = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            if let Ok(loaded) = session.engine() {
                return $crate::identifiers::read(&loaded.engine, cursor, context, receive);
            }
            cursor
        }

        /// # Safety
        /// Session is live and exclusive; URL is readable for len.
        #[export_name = concat!($prefix, "open")]
        pub unsafe extern "C" fn exact_session_open(
            raw: *mut c_void,
            url: *const u8,
            len: usize,
        ) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>()).open_bytes(url, len)
        }
        /// # Safety
        /// Session is live and exclusive.
        #[export_name = concat!($prefix, "resize")]
        pub unsafe extern "C" fn exact_session_resize(
            raw: *mut c_void,
            width: f32,
            height: f32,
            font: f32,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let r = s.resize(width, height, font);
            s.record(r)
        }
        /// # Safety
        /// Session is live and exclusive. Called only after a completed platform pop.
        #[export_name = concat!($prefix, "back")]
        pub unsafe extern "C" fn exact_session_back(raw: *mut c_void) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>()).post(Event::Back)
        }
        /// # Safety
        /// Session is live and exclusive. Called after UIKit dismisses a modal controller stack.
        #[export_name = concat!($prefix, "dismiss_modal")]
        pub unsafe extern "C" fn exact_session_dismiss_modal(
            raw: *mut c_void,
            modal_root_visit: u64,
            count: u32,
        ) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>())
                .dismiss_modal(modal_root_visit, count)
        }
        /// # Safety
        /// Session is live and exclusive. The posted turn is separate from the control's action.
        #[export_name = concat!($prefix, "run")]
        pub unsafe extern "C" fn exact_session_run(raw: *mut c_void) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>()).run()
        }
        /// # Safety
        /// Session is live and exclusive. The receiver must not reenter it.
        #[cfg(feature = "clipboard-writer")]
        #[export_name = concat!($prefix, "take_clipboard")]
        pub unsafe extern "C" fn exact_session_take_clipboard(
            raw: *mut $crate::Session,
            context: *mut c_void,
            emit: $crate::ClipboardEmit,
        ) {
            $crate::exact_session_take_clipboard(raw, context, emit)
        }
        /// # Safety
        /// The session is live and `out` is writable.
        #[cfg(exact_wakelock)]
        #[export_name = concat!($prefix, "wakelock")]
        pub unsafe extern "C" fn exact_session_wakelock(
            raw: *const $crate::Session,
            out: *mut $crate::WakeRecord,
        ) -> bool {
            $crate::exact_session_wakelock(raw, out)
        }
        /// # Safety
        /// The session is live and exclusive and `out` is writable.
        #[cfg(exact_orientationlock)]
        #[export_name = concat!($prefix, "orientationlock")]
        pub unsafe extern "C" fn exact_session_orientationlock(
            raw: *mut $crate::Session,
            sample: $crate::OrientationSample,
            out: *mut $crate::OrientationRecord,
        ) -> bool {
            $crate::exact_session_orientationlock(raw, sample, out)
        }
        // Canvas drains haptics from its drawing session through the unprefixed entry.
        #[cfg(not(exact_apple_canvas))]
        #[export_name = concat!($prefix, "take_haptics")]
        pub unsafe extern "C" fn exact_session_take_haptics(
            raw: *mut $crate::captured_session::Session<$engine>,
            context: *mut c_void,
            emit: $crate::HapticEmit,
        ) {
            $crate::exact_session_take_haptics(raw, context, emit)
        }
        /// # Safety
        /// Session is live and exclusive. Call before the first development drive.
        #[export_name = concat!($prefix, "keep_turns")]
        pub unsafe extern "C" fn exact_session_keep_turns(raw: *mut c_void) {
            (*raw.cast::<$crate::captured_session::Session<$engine>>()).keep_turns();
        }
        /// # Safety
        /// Session and acknowledgement are live; session is exclusive.
        #[export_name = concat!($prefix, "acknowledge")]
        pub unsafe extern "C" fn exact_session_acknowledge(
            raw: *mut c_void,
            ack: *const Acknowledgement,
        ) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>()).acknowledge_revision(*ack)
        }
        /// # Safety
        /// Session is exclusive and len writable; drains the refusal, borrowed until the next output.
        #[export_name = concat!($prefix, "error")]
        pub unsafe extern "C" fn exact_session_error(
            raw: *mut c_void,
            len: *mut usize,
        ) -> *const u8 {
            let bytes = (*raw.cast::<$crate::captured_session::Session<$engine>>()).error_output();
            *len = bytes.len();
            bytes.as_ptr()
        }
        /// # Safety
        /// Session is live and exclusive. Release each nonnull revision once.
        #[export_name = concat!($prefix, "take")]
        pub unsafe extern "C" fn exact_session_take(raw: *mut c_void) -> *mut c_void {
            (*raw.cast::<$crate::captured_session::Session<$engine>>())
                .take()
                .map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
        }
        /// # Safety
        /// Session is null or an unfreed pointer from create.
        #[export_name = concat!($prefix, "free")]
        pub unsafe extern "C" fn exact_session_free(raw: *mut c_void) {
            if !raw.is_null() {
                drop(Box::from_raw(
                    raw.cast::<$crate::captured_session::Session<$engine>>(),
                ));
            }
        }
        /// # Safety
        /// Session and acknowledgement are live; session is exclusive.
        #[export_name = concat!($prefix, "refuse")]
        pub unsafe extern "C" fn exact_session_refuse(
            raw: *mut c_void,
            ack: *const Acknowledgement,
        ) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>()).refuse_revision(*ack)
        }
    };
}
