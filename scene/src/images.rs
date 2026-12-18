//! Image-capable tables, selected only by image hosts; the algorithms are shared with core.
extern crate alloc;
mod symbol;
#[cfg(not(exact_typography))]
include!(concat!(env!("OUT_DIR"), "/scene-images.rs"));
#[cfg(exact_typography)]
include!(concat!(env!("OUT_DIR"), "/scene-images-typography.rs"));
include!("headers.rs");
pub const SYMBOL_INK_SWIFT: &str = include_str!(concat!(env!("OUT_DIR"), "/SymbolInk.swift"));
scene_headers!(TYPOGRAPHY_C_HEADER, TYPOGRAPHY_SWIFT, "-images-typography");
scene_headers!(C_HEADER, SWIFT, "-images");
pub const ACCESSIBILITY_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/SceneAccessibility-images.swift"));
#[cfg(any(exact_scene_admission, test))]
use std::collections::BTreeMap;
#[cfg(test)]
#[path = "apply_work_tests.rs"]
mod apply_work;
#[cfg(any(not(target_os = "ios"), exact_native))]
mod entry_index;
#[path = "producer.rs"]
mod producer;
#[path = "read.rs"]
mod read;
#[path = "row_pairs.rs"]
pub mod row_pairs;
#[cfg(test)]
#[path = "row_pairs_tests.rs"]
mod row_pairs_tests;
#[cfg(any(test, exact_chunked_rows))]
#[path = "rows.rs"]
mod rows;
#[path = "sides.rs"]
mod sides;
#[path = "snapshot.rs"]
mod snapshot;
pub use producer::Producer;
pub use snapshot::{pixel_grid::PixelGrid, Snapshot};
#[path = "walk_stub.rs"]
pub(crate) mod walk;
pub use walk::Facts;
include!(concat!(env!("OUT_DIR"), "/body-images.rs"));

scene_headers!(VECTORS_C_HEADER, VECTORS_SWIFT, "-images-vectors");

scene_headers!(VECTORS_TYPOGRAPHY_C_HEADER, VECTORS_TYPOGRAPHY_SWIFT, "-images-vectors-typography");
scene_headers!(VECTORS_NATIVE_C_HEADER, VECTORS_NATIVE_SWIFT, "-images-vectors-native");

pub const VECTORS_ADMISSION_HEADERS: (&str, &str) = scene_header_pair!("-images-vectors-admission");

#[cfg(feature = "native_headers")]
pub const TIER2_IMAGES_HEADERS: [(&str, &str); 4] = [
    scene_header_pair!("-images-tier2"),
    scene_header_pair!("-images-typography-tier2"),
    scene_header_pair!("-images-native-tier2"),
    scene_header_pair!("-images-admission-tier2"),
];

#[cfg(feature = "native_headers")]
pub const TIER2_VECTORS_HEADERS: [(&str, &str); 4] = [
    scene_header_pair!("-images-vectors-tier2"),
    scene_header_pair!("-images-vectors-typography-tier2"),
    scene_header_pair!("-images-vectors-native-tier2"),
    scene_header_pair!("-images-vectors-admission-tier2"),
];

#[cfg(exact_native)]
#[path = "presented_stack.rs"]
mod presented_stack;
#[cfg(exact_native)]
pub use presented_stack::PresentedStack;
#[cfg(exact_native)]
pub mod motion {
    include!(concat!(env!("OUT_DIR"), "/motion.rs"));
}

#[cfg(test)]
pub(crate) fn populate_images(sides: &mut Sides, node: u32) {
    let key = u64::from(node);
    sides.images.insert(
        key,
        (ImageSource { node, kind: 0, ..ImageSource::default() }, format!("img-{node}")),
    );
    sides.imagery.insert(key, (ImageStyle { node, fit: 1, ..Default::default() }, String::new()));
}

mod record_layout;
#[doc(hidden)]
pub use record_layout::{FieldLayout, RecordLayout};
