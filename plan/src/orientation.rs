//! Screen orientation lock vocabulary (LLP 1172.008.001 D3).
/// Every word the `orientationlock` attribute takes.
pub const WORDS: [&str; 10] = [
    "portrait",
    "landscape",
    "portrait-primary",
    "portrait-secondary",
    "landscape-primary",
    "landscape-secondary",
    "natural",
    "any",
    "current",
    "none",
];
/// The four orientations as bits, in `OrientationType` order.
pub const ORIENTATIONS: [&str; 4] = [
    "portrait-primary",
    "portrait-secondary",
    "landscape-primary",
    "landscape-secondary",
];
/// All four orientations (`any`).
pub const ALL: u8 = 0b1111;
/// The orientation bitmask a word names; `None` for `natural`, `current`, `none`, or unknown.
pub fn types(word: &str) -> Option<u8> {
    Some(match word {
        "portrait" => 0b0011,
        "landscape" => 0b1100,
        "any" => ALL,
        _ => 1 << ORIENTATIONS.iter().position(|o| *o == word)?,
    })
}
