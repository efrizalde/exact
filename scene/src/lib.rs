//! The scene: one retained description of what is shown, published as typed revisions
//! (LLP 1172.023.000). The table owns the records and their readers.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_canvas_images)]
mod symbol;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
#[cfg(any(exact_scene_admission, test))]
use alloc::collections::BTreeMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;

#[cfg(all(not(exact_typography), not(exact_canvas_images)))]
include!(concat!(env!("OUT_DIR"), "/scene.rs"));
#[cfg(all(exact_typography, not(exact_canvas_images)))]
include!(concat!(env!("OUT_DIR"), "/scene-typography.rs"));
include!("headers.rs");
scene_headers!(TYPOGRAPHY_C_HEADER, TYPOGRAPHY_SWIFT, "-typography");
scene_headers!(C_HEADER, SWIFT, "");
/// The UIKit presentation of the accessibility roles and states, compiled into an app that
/// uses one.
pub const ACCESSIBILITY_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/SceneAccessibility.swift"));
pub mod exgl {
    include!(concat!(env!("OUT_DIR"), "/exgl.rs"));
}

#[cfg(any(exact_native, feature = "native_headers", test))]
pub mod shadow {
    include!(concat!(env!("OUT_DIR"), "/shadow.rs"));
}

#[cfg(any(not(exact_core_no_std), exact_native, feature = "native_headers", test))]
pub mod motion {
    include!(concat!(env!("OUT_DIR"), "/motion.rs"));
}

#[cfg(feature = "native_headers")]
pub const EXGL_SWIFT: &str = include_str!(concat!(env!("OUT_DIR"), "/ExglWire.swift"));

#[cfg(feature = "native_headers")]
pub const SHADOW_SWIFT: &str = include_str!(concat!(env!("OUT_DIR"), "/ShadowWire.swift"));

#[cfg(feature = "native_headers")]
pub const MOTION_SWIFT: &str = include_str!(concat!(env!("OUT_DIR"), "/MotionWire.swift"));

#[cfg(not(exact_core_no_std))]
pub const EXGL_KOTLIN: &str = include_str!(concat!(env!("OUT_DIR"), "/ExglWire.kt"));

#[cfg(not(exact_core_no_std))]
pub const SHADOW_KOTLIN: &str = include_str!(concat!(env!("OUT_DIR"), "/ShadowWire.kt"));

#[cfg(test)]
#[path = "apply_work_tests.rs"]
mod apply_work;
#[cfg(all(not(exact_core_no_std), any(not(target_os = "ios"), exact_native)))]
mod entry_index;
mod producer;
mod read;
pub mod reorder_payload;
#[cfg(any(test, exact_chunked_rows))]
mod rows;
pub use reorder_payload::{
    parse_reorder_drop_payload, ReorderDropPayload, REORDER_DROP_MAX_PAYLOAD_BYTES,
};
pub mod row_pairs;
#[cfg(test)]
#[path = "row_pairs_tests.rs"]
mod row_pairs_tests;
mod sides;
mod snapshot;
pub mod text;
pub use exact_schema::DialogAction;
pub use producer::Producer;
pub use snapshot::{pixel_grid::PixelGrid, Snapshot};

#[path = "walk_stub.rs"]
pub(crate) mod walk;
pub use walk::Facts;

include!("revision.rs");

#[cfg(test)]
mod tests;

#[cfg(all(test, exact_canvas_images))]
pub(crate) fn populate_images(sides: &mut Sides, node: u32) {
    let key = u64::from(node);
    sides.images.insert(
        key,
        (ImageSource { node, kind: 0, ..ImageSource::default() }, format!("img-{node}")),
    );
    sides.imagery.insert(key, (ImageStyle { node, fit: 1, ..Default::default() }, String::new()));
}

#[cfg(all(test, not(exact_canvas_images)))]
pub(crate) fn populate_images(_sides: &mut Sides, _node: u32) {}

#[cfg(any(exact_native, feature = "native_headers"))]
scene_headers!(NATIVE_C_HEADER, NATIVE_SWIFT, "-native");
#[cfg(any(exact_native, feature = "native_headers"))]
scene_headers!(NATIVE_IMAGES_C_HEADER, NATIVE_IMAGES_SWIFT, "-images-native");

#[cfg(feature = "native_headers")]
pub const ADMISSION_HEADERS: [(&str, &str); 2] =
    [scene_header_pair!("-admission"), scene_header_pair!("-images-admission")];

#[cfg(feature = "native_headers")]
pub const VECTORS_HEADERS: [(&str, &str); 4] = [
    scene_header_pair!("-vectors"),
    scene_header_pair!("-vectors-typography"),
    scene_header_pair!("-vectors-native"),
    scene_header_pair!("-vectors-admission"),
];

#[cfg(feature = "native_headers")]
pub const TIER2_VECTORS_HEADERS: [(&str, &str); 4] = [
    scene_header_pair!("-vectors-tier2"),
    scene_header_pair!("-vectors-typography-tier2"),
    scene_header_pair!("-vectors-native-tier2"),
    scene_header_pair!("-vectors-admission-tier2"),
];

#[cfg(feature = "native_headers")]
pub const TIER2_HEADERS: [(&str, &str); 4] = [
    scene_header_pair!("-tier2"),
    scene_header_pair!("-typography-tier2"),
    scene_header_pair!("-native-tier2"),
    scene_header_pair!("-admission-tier2"),
];

#[cfg(exact_native)]
mod presented_stack;
#[cfg(exact_native)]
pub use presented_stack::PresentedStack;

#[cfg(all(exact_canvas_images, not(exact_typography)))]
compile_error!("exact_canvas_images requires exact_typography");
#[cfg(all(exact_canvas_images, exact_typography))]
include!(concat!(env!("OUT_DIR"), "/scene-images-typography.rs"));

mod record_layout;
#[doc(hidden)]
pub use record_layout::{FieldLayout, RecordLayout};

#[cfg(not(exact_core_no_std))]
#[doc(hidden)]
pub mod focus_record_layouts {
    include!(concat!(env!("OUT_DIR"), "/scene-focus-layouts.rs"));
}

#[cfg(target_os = "android")]
include!(concat!(env!("OUT_DIR"), "/scene-android.rs"));
