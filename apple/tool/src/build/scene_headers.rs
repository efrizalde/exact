//! Exhaustive selection of generated `Scene.h` / `Scene.swift` header pairs across
//! feature catalogues (`LLP 1236.000` D3).

impl super::core_product::Selected {
    pub(super) fn scene_headers(
        &self,
        admission: bool,
        vectors: bool,
        native: bool,
        typography: bool,
        images: bool,
    ) -> (&'static str, &'static str) {
        let tier2 = self.is_tier2();
        if self.audio {
            exact_scene::audio_headers((admission, vectors, images, tier2))
        } else {
            scene_headers(admission, vectors, native, typography, images, tier2)
        }
    }
}

/// Select the generated C and Swift scene header pair for the build's active catalogue.
pub fn scene_headers(
    admission: bool,
    vectors: bool,
    native: bool,
    typography: bool,
    images: bool,
    tier2: bool,
) -> (&'static str, &'static str) {
    let select = if images {
        exact_scene_images::scene_headers
    } else {
        exact_scene::scene_headers
    };
    select(admission, vectors, native, typography, tier2)
}

#[cfg(test)]
#[path = "scene_headers_tests.rs"]
mod tests;
