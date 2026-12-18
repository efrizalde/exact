use super::*;

/// C-ABI mirror of settled outlet-local split column geometry (`LLP 1212.003` D1, `LLP 1245.000` S1).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColumnRectC {
    pub column: u32,
    pub x_px: u32,
    pub width_px: u32,
    pub visible: bool,
}

#[doc(hidden)]
pub fn host_viewport(width: f32, height: f32, font: f32) -> Viewport {
    Viewport {
        width,
        height,
        font,
    }
}

impl<E: Engine> SessionState<E> {
    #[doc(hidden)]
    pub fn record_resize_with_insets(&mut self, result: Result<Verdict, String>) -> i32 {
        match result.and_then(|verdict| match verdict {
            Verdict::Accepted => Ok(1),
            Verdict::Idle => Ok(0),
            verdict => Err(format!(
                "viewport update {verdict:?}; supply finite dimensions and insets and check viewport resources"
            )),
        }) {
            Ok(0) => 0,
            Ok(status) => {
                self.record(Ok(()));
                status
            }
            Err(error) => {
                self.record(Err(error));
                -1
            }
        }
    }
}

/// # Safety
/// The session is live and exclusive.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_resize_with_insets(
    raw: *mut c_void,
    width: f32,
    height: f32,
    font: f32,
    insets: SafeAreaInsets,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    let viewport = host_viewport(width, height, font);
    let result = s
        .engine()
        .map(|e| e.engine.resize_with_insets(viewport, insets));
    s.record_resize_with_insets(result)
}

/// # Safety
/// The session is live and exclusive; `sample` is non-null and readable.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_resize_with_sample(
    raw: *mut c_void,
    sample: *const ViewportSample,
) -> i32 {
    exact_session_resize_placed(raw, sample, 0.)
}

/// # Safety
/// The session is live and exclusive. The sample is readable for this call.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_resize_placed(
    raw: *mut c_void,
    sample: *const ViewportSample,
    gap: f32,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    let result = if sample.is_null() {
        Err("viewport sample pointer must be non-null; pass a valid ExactViewportSample".into())
    } else {
        s.engine().map(|e| e.engine.resize_placed(*sample, gap))
    };
    s.record_resize_with_insets(result)
}

/// # Safety
/// The session is live and exclusive.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_keyboard_settled(raw: *mut c_void, height: f32) -> i32 {
    let s = &mut *raw.cast::<Session>();
    let result = s.engine().map(|e| e.engine.keyboard_settled(height));
    s.record_resize_with_insets(result)
}

/// The scroll queries borrow the same current publication. Leave the caller's
/// output untouched when the node or the revision has expired.
#[macro_export]
#[doc(hidden)]
macro_rules! apple_scroll_query {
    ($attr:meta, $name:ident, $session:ty, $query:ident, $output:ty) => {
        /// # Safety
        /// The session is live and exclusive. A non-null output is writable.
        #[$attr]
        pub unsafe extern "C" fn $name(
            raw: *mut c_void,
            revision: u64,
            node: u32,
            out: *mut $output,
        ) -> bool {
            if raw.is_null() || out.is_null() {
                return false;
            }
            #[cfg(not(exact_apple_canvas))]
            {
                let session = &mut *raw.cast::<$session>();
                let Ok(loaded) = session.engine() else {
                    return false;
                };
                let Some(value) = loaded.engine.$query(revision, node) else {
                    return false;
                };
                out.write(value);
                true
            }
            #[cfg(exact_apple_canvas)]
            {
                let _ = (revision, node);
                false
            }
        }
    };
}

apple_scroll_query!(
    cfg_attr(
        any(not(feature = "captured-archive"), exact_apple_canvas),
        no_mangle
    ),
    exact_session_scroll_terms,
    Session,
    scroll_terms,
    ScrollTerms
);
apple_scroll_query!(
    cfg_attr(
        any(not(feature = "captured-archive"), exact_apple_canvas),
        no_mangle
    ),
    exact_session_scroll_padding,
    Session,
    scroll_padding,
    SafeAreaInsets
);
apple_scroll_query!(
    cfg_attr(
        any(not(feature = "captured-archive"), exact_apple_canvas),
        no_mangle
    ),
    exact_session_navigation_clearance,
    Session,
    navigation_clearance,
    NavigationClearance
);
apple_scroll_query!(
    cfg_attr(
        any(not(feature = "captured-archive"), exact_apple_canvas),
        no_mangle
    ),
    exact_session_scroll_clearance,
    Session,
    scroll_clearance,
    ScrollClearance
);

/// Copy up to `cap` settled split column rectangles into `out` and return the number written
/// (`LLP 1245.000` S1). Returns `0` when `raw` is null, `out` is null, or `cap == 0`.
///
/// # Safety
/// `raw` is a live exclusive `Session` pointer; `out` is writable for `cap` elements when non-null.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_column_rects(
    raw: *mut c_void,
    out: *mut ColumnRectC,
    cap: usize,
) -> usize {
    if raw.is_null() || out.is_null() || cap == 0 {
        return 0;
    }
    let s = &mut *raw.cast::<Session>();
    #[cfg(not(exact_core_no_std))]
    {
        let Ok(loaded) = s.engine() else {
            return 0;
        };
        let rects = loaded.engine.column_rects();
        let n = rects.len().min(cap);
        for (i, rect) in rects.into_iter().take(n).enumerate() {
            *out.add(i) = ColumnRectC {
                column: u32::from(rect.column),
                x_px: rect.x_px,
                width_px: rect.width_px,
                visible: rect.visible,
            };
        }
        n
    }
    #[cfg(exact_core_no_std)]
    {
        let _ = s;
        0
    }
}

/// # Safety
/// The session is live and exclusive.
#[cfg(exact_native)]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_viewport_cover(raw: *mut c_void) -> bool {
    (*raw.cast::<Session>())
        .engine
        .as_ref()
        .is_some_and(|e| e.engine.viewport_cover())
}

/// # Safety
/// The session is live and exclusive.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_viewport_layout_pass(raw: *mut c_void) -> u64 {
    (*raw.cast::<Session>())
        .engine()
        .map_or(0, |e| e.engine.viewport_layout_pass())
}

#[doc(hidden)]
#[macro_export]
macro_rules! appkit_inset_entry {
    ($prefix:literal, $session:ty) => {
        /// # Safety
        /// The caller owns the live session.
        #[cfg(not(exact_apple_canvas))]
        #[export_name = concat!($prefix, "inspector_column")]
        pub unsafe extern "C" fn exact_session_inspector_column(
            raw: *mut c_void,
        ) -> $crate::ColumnRectC {
            let s = &mut *raw.cast::<$session>();
            let Some(r) = s.engine().ok().and_then(|e| e.engine.inspector_column()) else {
                return Default::default();
            };
            $crate::ColumnRectC {
                column: u32::from(r.column),
                x_px: r.x_px,
                width_px: r.width_px,
                visible: r.visible,
            }
        }

        /// # Safety
        /// The session is live and exclusive.
        /// Both reports are readable for this call.
        #[cfg(not(exact_apple_canvas))]
        #[export_name = concat!($prefix, "update_sheet")]
        pub unsafe extern "C" fn exact_session_update_sheet(
            raw: *mut c_void,
            owner: $crate::ContentOwnerId,
            report: *const $crate::OwnerSample,
            geometry: *const exact_engine_api::SheetGeometry,
        ) -> i32 {
            let (Some(&report), Some(&geometry)) = (report.as_ref(), geometry.as_ref()) else {
                return -1;
            };
            let s = &mut *raw.cast::<$session>();
            let result = s
                .engine()
                .map(|e| e.engine.update_sheet(owner, report, geometry));
            s.record_resize_with_insets(result)
        }

        /// # Safety
        /// The session is live and exclusive.
        /// All reports are readable for this call.
        #[cfg(not(exact_apple_canvas))]
        #[export_name = concat!($prefix, "update_column")]
        pub unsafe extern "C" fn exact_session_update_column(
            raw: *mut c_void,
            owner: $crate::ContentOwnerId,
            report: *const $crate::OwnerSample,
            geometry: *const exact_engine_api::SheetGeometry,
            frames: *const exact_engine_api::WindowFrames,
        ) -> i32 {
            let (Some(&report), Some(&geometry), Some(&frames)) =
                (report.as_ref(), geometry.as_ref(), frames.as_ref())
            else {
                return -1;
            };
            let s = &mut *raw.cast::<$session>();
            let result = s
                .engine()
                .map(|e| e.engine.update_column(owner, report, geometry, frames));
            s.record_resize_with_insets(result)
        }

        $crate::appkit_window_entries!(
            $prefix,
            exact_session_resize_with_window_insets,
            exact_session_resize_with_window_insets_and_scheme,
            resize_appkit_window
        );

        unsafe fn resize_appkit_window(
            raw: *mut c_void,
            viewport: Viewport,
            insets: SafeAreaInsets,
            window: exact_engine_api::WindowInsets,
        ) -> i32 {
            let s = &mut *raw.cast::<$session>();
            let result = s
                .engine()
                .map(|e| e.engine.resize_with_window_insets(viewport, insets, window));
            s.record_resize_with_insets(result)
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! appkit_window_entries {
    ($prefix:literal, $insets:ident, $sample:ident, $submit:ident) => {
        $crate::appkit_window_entries!(
            $prefix, "resize_with_window_insets", $insets, $submit,
            () => None
        );
        $crate::appkit_window_entries!(
            $prefix, "resize_with_window_insets_and_scheme", $sample, $submit,
            (has_scheme, dark) => has_scheme.then_some(dark)
        );
    };
    ($prefix:literal, $suffix:literal, $entry:ident, $submit:ident,
        ($($flag:ident),*) => $scheme:expr) => {
        /// # Safety
        /// The session is live and exclusive. Non-null frames are readable.
        #[export_name = concat!($prefix, $suffix)]
        pub unsafe extern "C" fn $entry(
            raw: *mut c_void,
            width: f32,
            height: f32,
            font: f32,
            insets: SafeAreaInsets,
            has_content: bool,
            content: SafeAreaInsets,
            has_screen: bool,
            screen: SafeAreaInsets,
            frames: *const exact_engine_api::WindowFrames,
            $($flag: bool,)*
        ) -> i32 {
            let window = exact_engine_api::WindowInsets {
                content: has_content.then_some(content),
                screen: has_screen.then_some(screen),
                frames: frames.as_ref().copied(),
                system_dark: $scheme,
            };
            let viewport = $crate::host_viewport(width, height, font);
            $submit(raw, viewport, insets, window)
        }
    };
}

#[cfg(all(exact_host_appkit, not(feature = "captured-archive")))]
appkit_inset_entry!("exact_session_", Session);

#[doc(hidden)]
#[macro_export]
macro_rules! view_geometry_entries {
    ($session:ty, $next:meta, $update:meta) => {
        /// # Safety
        /// The session is exclusive, the cursor initialized and both outputs writable.
        #[$next]
        pub unsafe extern "C" fn exact_session_next_view_geometry(
            raw: *mut c_void,
            cursor: *mut usize,
            out: *mut $crate::ContentOwnerId,
        ) -> u8 {
            let s = &mut *raw.cast::<$session>();
            let Ok(loaded) = s.engine() else {
                return 0;
            };
            let Some((id, fields)) = loaded.engine.next_view_geometry(&mut *cursor) else {
                return 0;
            };
            out.write(id);
            fields
        }

        /// # Safety
        /// The session is exclusive and each non-null observation is readable.
        #[$update]
        pub unsafe extern "C" fn exact_session_update_view_geometry(
            raw: *mut c_void,
            revision: u64,
            id: $crate::ContentOwnerId,
            regions: *const $crate::LayoutRegions,
            guide: *const SafeAreaInsets,
        ) -> i32 {
            let s = &mut *raw.cast::<$session>();
            let result = s.engine().map(|e| {
                e.engine.update_view_geometry(
                    revision,
                    id,
                    regions.as_ref().copied().unwrap_or_default(),
                    guide.as_ref().copied(),
                )
            });
            s.record_resize_with_insets(result)
        }
    };
}

#[cfg(not(exact_apple_canvas))]
view_geometry_entries!(
    Session,
    cfg_attr(not(feature = "captured-archive"), no_mangle),
    cfg_attr(not(feature = "captured-archive"), no_mangle)
);

#[doc(hidden)]
#[macro_export]
macro_rules! scroll_geometry_entries {
    ($session:ty, $next:meta, $update:meta) => {
        /// # Safety
        /// The session is exclusive, cursor is initialized and both outputs are writable.
        #[$next]
        pub unsafe extern "C" fn exact_session_next_scroll_geometry(
            raw: *mut c_void,
            cursor: *mut usize,
            out: *mut $crate::ContentOwnerId,
        ) -> bool {
            let s = &mut *raw.cast::<$session>();
            let Ok(loaded) = s.engine() else {
                return false;
            };
            let Some(id) = loaded.engine.next_scroll_geometry(&mut *cursor) else {
                return false;
            };
            out.write(id);
            true
        }

        /// # Safety
        /// The session is exclusive and a non-null sample is readable.
        #[$update]
        pub unsafe extern "C" fn exact_session_update_scroll_geometry(
            raw: *mut c_void,
            revision: u64,
            id: $crate::ContentOwnerId,
            adjusted: *const SafeAreaInsets,
        ) -> i32 {
            let s = &mut *raw.cast::<$session>();
            let result = s.engine().map(|e| {
                e.engine
                    .update_scroll_geometry(revision, id, adjusted.as_ref().copied())
            });
            s.record_resize_with_insets(result)
        }
    };
}

#[cfg(not(exact_apple_canvas))]
scroll_geometry_entries!(
    Session,
    cfg_attr(not(feature = "captured-archive"), no_mangle),
    cfg_attr(not(feature = "captured-archive"), no_mangle)
);

#[doc(hidden)]
#[macro_export]
macro_rules! document_chain_entry {
    ($session:ty, $export:meta) => {
        /// # Safety
        /// The session is exclusive. The sample and all count entries are readable during the call.
        #[$export]
        pub unsafe extern "C" fn exact_session_resize_placed_chain(
            raw: *mut c_void,
            sample: *const $crate::ViewportSample,
            gap: f32,
            chain: *const $crate::NativeBand,
            count: usize,
        ) -> i32 {
            let s = &mut *raw.cast::<$session>();
            let result = if sample.is_null()
                || (count != 0 && chain.is_null())
                || count > isize::MAX as usize / ::core::mem::size_of::<$crate::NativeBand>()
            {
                Err("supply a viewport sample and its document hierarchy".into())
            } else {
                let bands = if count == 0 {
                    &[][..]
                } else {
                    ::core::slice::from_raw_parts(chain, count)
                };
                s.engine()
                    .map(|e| e.engine.resize_placed_chain(*sample, gap, bands))
            };
            s.record_resize_with_insets(result)
        }
    };
}

document_chain_entry!(
    Session,
    cfg_attr(
        any(not(feature = "captured-archive"), exact_apple_canvas),
        no_mangle
    )
);

#[doc(hidden)]
#[macro_export]
macro_rules! viewport_entries {
    ($prefix:literal, $engine:ty) => {
        $crate::view_geometry_entries!(
            $crate::captured_session::Session<$engine>,
            export_name = concat!($prefix, "next_view_geometry"),
            export_name = concat!($prefix, "update_view_geometry")
        );
        $crate::scroll_geometry_entries!(
            $crate::captured_session::Session<$engine>,
            export_name = concat!($prefix, "next_scroll_geometry"),
            export_name = concat!($prefix, "update_scroll_geometry")
        );
        $crate::document_chain_entry!(
            $crate::captured_session::Session<$engine>,
            export_name = concat!($prefix, "resize_placed_chain")
        );
        #[cfg(exact_host_appkit)]
        $crate::appkit_inset_entry!($prefix, $crate::captured_session::Session<$engine>);

        /// # Safety
        /// The session is live and exclusive.
        #[export_name = concat!($prefix, "resize_with_insets")]
        pub unsafe extern "C" fn exact_session_resize_with_insets(
            raw: *mut c_void,
            width: f32,
            height: f32,
            font: f32,
            insets: SafeAreaInsets,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let viewport = $crate::host_viewport(width, height, font);
            let result = s
                .engine()
                .map(|e| e.engine.resize_with_insets(viewport, insets));
            s.record_resize_with_insets(result)
        }

        /// # Safety
        /// The session is live and exclusive; `sample` is non-null and readable.
        #[export_name = concat!($prefix, "resize_with_sample")]
        pub unsafe extern "C" fn exact_session_resize_with_sample(
            raw: *mut c_void,
            sample: *const $crate::ViewportSample,
        ) -> i32 {
            exact_session_resize_placed(raw, sample, 0.)
        }

        /// # Safety
        /// The session is live and exclusive. The sample is readable for this call.
        #[export_name = concat!($prefix, "resize_placed")]
        pub unsafe extern "C" fn exact_session_resize_placed(
            raw: *mut c_void,
            sample: *const $crate::ViewportSample,
            gap: f32,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let result = if sample.is_null() {
                Err(
                    "viewport sample pointer must be non-null; pass a valid ExactViewportSample"
                        .into(),
                )
            } else {
                s.engine().map(|e| e.engine.resize_placed(*sample, gap))
            };
            s.record_resize_with_insets(result)
        }

        /// # Safety
        /// The session is live and exclusive.
        #[export_name = concat!($prefix, "keyboard_settled")]
        pub unsafe extern "C" fn exact_session_keyboard_settled(
            raw: *mut c_void,
            height: f32,
        ) -> i32 {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let result = s.engine().map(|e| e.engine.keyboard_settled(height));
            s.record_resize_with_insets(result)
        }

        $crate::apple_scroll_query!(
            export_name = concat!($prefix, "scroll_terms"),
            exact_session_scroll_terms,
            $crate::captured_session::Session<$engine>,
            scroll_terms,
            $crate::ScrollTerms
        );
        $crate::apple_scroll_query!(
            export_name = concat!($prefix, "scroll_padding"),
            exact_session_scroll_padding,
            $crate::captured_session::Session<$engine>,
            scroll_padding,
            SafeAreaInsets
        );
        $crate::apple_scroll_query!(
            export_name = concat!($prefix, "scroll_clearance"),
            exact_session_scroll_clearance,
            $crate::captured_session::Session<$engine>,
            scroll_clearance,
            $crate::ScrollClearance
        );
        $crate::apple_scroll_query!(
            export_name = concat!($prefix, "navigation_clearance"),
            exact_session_navigation_clearance,
            $crate::captured_session::Session<$engine>,
            navigation_clearance,
            $crate::NavigationClearance
        );

        /// # Safety
        /// `raw` is a live exclusive session pointer; `out` is writable for `cap` elements.
        #[export_name = concat!($prefix, "column_rects")]
        pub unsafe extern "C" fn exact_session_column_rects(
            raw: *mut c_void,
            out: *mut $crate::ColumnRectC,
            cap: usize,
        ) -> usize {
            if raw.is_null() || out.is_null() || cap == 0 {
                return 0;
            }
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let Ok(loaded) = s.engine() else {
                return 0;
            };
            let rects = loaded.engine.column_rects();
            let n = rects.len().min(cap);
            for (i, rect) in rects.into_iter().take(n).enumerate() {
                *out.add(i) = $crate::ColumnRectC {
                    column: u32::from(rect.column),
                    x_px: rect.x_px,
                    width_px: rect.width_px,
                    visible: rect.visible,
                };
            }
            n
        }

        /// # Safety
        /// The session is live and exclusive.
        #[export_name = concat!($prefix, "viewport_cover")]
        pub unsafe extern "C" fn exact_session_viewport_cover(raw: *mut c_void) -> bool {
            (*raw.cast::<$crate::captured_session::Session<$engine>>())
                .engine()
                .is_ok_and(|e| e.engine.viewport_cover())
        }

        /// # Safety
        /// The session is live and exclusive.
        #[export_name = concat!($prefix, "viewport_layout_pass")]
        pub unsafe extern "C" fn exact_session_viewport_layout_pass(raw: *mut c_void) -> u64 {
            (*raw.cast::<$crate::captured_session::Session<$engine>>())
                .engine()
                .map_or(0, |e| e.engine.viewport_layout_pass())
        }
    };
}
