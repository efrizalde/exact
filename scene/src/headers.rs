macro_rules! scene_headers {
    ($c:ident, $swift:ident, $suffix:literal) => {
        pub const $c: &str = scene_header_pair!($suffix).0;
        pub const $swift: &str = scene_header_pair!($suffix).1;
    };
}
macro_rules! scene_header_pair {
    ($suffix:expr) => {
        (
            include_str!(concat!(env!("OUT_DIR"), "/Scene", $suffix, ".h")),
            include_str!(concat!(env!("OUT_DIR"), "/Scene", $suffix, ".swift")),
        )
    };
}

#[cfg(feature = "native_headers")]
macro_rules! scene_catalogues {
    ($prefix:literal) => {
        pub const VECTORS_HEADERS: [(&str, &str); 4] = scene_variants!($prefix, "-vectors", "");
        pub const TIER2_VECTORS_HEADERS: [(&str, &str); 4] =
            scene_variants!($prefix, "-vectors", "-tier2");
        pub const TIER2_HEADERS: [(&str, &str); 4] = scene_variants!($prefix, "", "-tier2");
        const BASE_HEADERS: [(&str, &str); 4] = scene_variants!($prefix, "", "");
    };
}

#[cfg(feature = "native_headers")]
macro_rules! scene_variants {
    ($prefix:literal, $vectors:literal, $tier2:literal) => {
        [
            scene_header_pair!(concat!($prefix, $vectors, $tier2)),
            scene_header_pair!(concat!($prefix, $vectors, "-typography", $tier2)),
            scene_header_pair!(concat!($prefix, $vectors, "-native", $tier2)),
            scene_header_pair!(concat!($prefix, $vectors, "-admission", $tier2)),
        ]
    };
}

#[cfg(feature = "native_headers")]
/// Admission includes native hints, which in turn include typography.
pub fn scene_headers(
    admission: bool,
    vectors: bool,
    native: bool,
    typography: bool,
    tier2: bool,
) -> (&'static str, &'static str) {
    let variants = match (vectors, tier2) {
        (true, true) => TIER2_VECTORS_HEADERS,
        (true, false) => VECTORS_HEADERS,
        (false, true) => TIER2_HEADERS,
        (false, false) => BASE_HEADERS,
    };
    match (admission, native, typography) {
        (true, _, _) => variants[3],
        (_, true, _) => variants[2],
        (_, _, true) => variants[1],
        _ => variants[0],
    }
}
