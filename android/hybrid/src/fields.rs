//! Self-framing `FieldHints` wire packing, captured-shown field submit/text helpers,
//! and lossless UTF-16 JNI decoding (`LLP 1246.000`).

#[cfg(exact_native)]
use crate::delta::rgba_to_argb;
use exact_scene::Snapshot;

/// Bit shift / mask layout for the packed `FieldHints` trait word emitted inside
/// `MASK_META_STR` (`scene/tables/scene.json`, `LLP 1246.000` D2, `LLP 1245.001` D3).
///
/// - bits `0..=2`  (3 bits): `capitalization` (`0..=3`)
/// - bits `3..=5`  (3 bits): `keyboard` (`0..=7`)
/// - bits `6..=8`  (3 bits): `returnkey` (`0..=5`)
/// - bits `9..=14` (6 bits): `content` (`0..=38`)
/// - bit  `15`     (1 bit):  `correction_off` (`0..=1`)
/// - bit  `16`     (1 bit):  `spelling_off` (`0..=1`)
/// - bit  `17`     (1 bit):  `secure` (`0..=1`)
/// - bit  `18`     (1 bit):  `placeholder_coloured` (`0..=1`)
/// - bit  `19`     (1 bit):  `content_sizing` (`0..=1`)
pub const CAP_MASK: u32 = 0x7;
pub const KEYBOARD_SHIFT: u32 = 3;
pub const KEYBOARD_MASK: u32 = 0x7;
pub const RETURNKEY_SHIFT: u32 = 6;
pub const RETURNKEY_MASK: u32 = 0x7;
pub const CONTENT_SHIFT: u32 = 9;
pub const CONTENT_MASK: u32 = 0x3F;
pub const CORRECTION_OFF_BIT: u32 = 1 << 15;
pub const SPELLING_OFF_BIT: u32 = 1 << 16;
pub const SECURE_BIT: u32 = 1 << 17;
pub const PLACEHOLDER_COLOURED_BIT: u32 = 1 << 18;
pub const CONTENT_SIZING_BIT: u32 = 1 << 19;

/// Unpacked editor traits carried over `delta_buf` (`MASK_META_STR`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodedFieldHints {
    pub capitalization: u32,
    pub keyboard: u32,
    pub returnkey: u32,
    pub content: u32,
    pub correction_off: bool,
    pub spelling_off: bool,
    pub secure: bool,
    pub placeholder_coloured: bool,
    pub content_sizing: bool,
    pub placeholder_color: u32,
}

/// Pack editor traits into a single little-endian `u32` matching `ExactFieldHost.kt`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub const fn pack_traits(
    capitalization: u32,
    keyboard: u32,
    returnkey: u32,
    content: u32,
    correction_off: bool,
    spelling_off: bool,
    secure: bool,
    placeholder_coloured: bool,
    content_sizing: bool,
) -> u32 {
    (capitalization & CAP_MASK)
        | ((keyboard & KEYBOARD_MASK) << KEYBOARD_SHIFT)
        | ((returnkey & RETURNKEY_MASK) << RETURNKEY_SHIFT)
        | ((content & CONTENT_MASK) << CONTENT_SHIFT)
        | if correction_off {
            CORRECTION_OFF_BIT
        } else {
            0
        }
        | if spelling_off { SPELLING_OFF_BIT } else { 0 }
        | if secure { SECURE_BIT } else { 0 }
        | if placeholder_coloured {
            PLACEHOLDER_COLOURED_BIT
        } else {
            0
        }
        | if content_sizing {
            CONTENT_SIZING_BIT
        } else {
            0
        }
}

/// Unpack a `packed_traits` word and resolved ARGB placeholder colour.
#[inline]
pub const fn unpack_traits(packed: u32, placeholder_color: u32) -> DecodedFieldHints {
    DecodedFieldHints {
        capitalization: packed & CAP_MASK,
        keyboard: (packed >> KEYBOARD_SHIFT) & KEYBOARD_MASK,
        returnkey: (packed >> RETURNKEY_SHIFT) & RETURNKEY_MASK,
        content: (packed >> CONTENT_SHIFT) & CONTENT_MASK,
        correction_off: packed & CORRECTION_OFF_BIT != 0,
        spelling_off: packed & SPELLING_OFF_BIT != 0,
        secure: packed & SECURE_BIT != 0,
        placeholder_coloured: packed & PLACEHOLDER_COLOURED_BIT != 0,
        content_sizing: packed & CONTENT_SIZING_BIT != 0,
        placeholder_color,
    }
}

pub(crate) fn field_surface(kind: u32) -> bool {
    kind == exact_scene::Kind::Field as u32
        || cfg!(all(exact_native, exact_date_input)) && kind == exact_scene::Kind::Date as u32
}

#[cfg(all(exact_native, exact_date_input))]
pub(crate) fn is_date(snapshot: &Snapshot, id: u32) -> bool {
    snapshot.item(id).map(|i| i.node.kind) == Some(exact_scene::Kind::Date as u32)
}

#[cfg(exact_native)]
pub(crate) fn is_textarea(snapshot: &Snapshot, id: u32) -> bool {
    snapshot
        .item(id)
        .is_some_and(|item| item.node.flags & exact_scene::flag::FIELDMULTILINE != 0)
}

/// Encode the optional self-framing `FieldHints` tail inside `MASK_META_STR`:
/// - tag 2 carries the minimum and maximum in epoch days. An absent bound uses i32::MIN.
/// - `0u8` when no `FieldHints` row exists (or under `not(exact_native)` / seeded drop).
/// - `1u8` + `packed_traits: u32` + `placeholder_color_argb: u32` when present.
/// - Tag 3 adds the textarea's nonzero `FieldInsets` row after the two words.
/// When `h.coloured == 0`, `placeholder_color_argb` carries `dynamic_placeholder_argb` (when
/// provided) or the node's effective-scheme fallback hint colour so `ExactFieldHost` honours
/// local `color-scheme` scopes even when the host OS theme differs.
pub fn encode_field_hints(
    buf: &mut Vec<u8>,
    snapshot: &Snapshot,
    node: u32,
    dark: bool,
    seed_drop: bool,
    dynamic_placeholder_argb: Option<u32>,
) {
    #[cfg(exact_native)]
    {
        #[cfg(exact_date_input)]
        if is_date(snapshot, node) {
            buf.push(2);
            let (flags, min, max) = snapshot
                .row::<exact_scene::FormControl>(node)
                .map_or((0, 0., 0.), |(row, _)| (row.flags, row.min, row.max));
            for (bit, bound) in [(8, min), (16, max)] {
                let day = match flags & bit {
                    0 => i32::MIN,
                    _ => bound as i32,
                };
                buf.extend_from_slice(&day.to_le_bytes());
            }
            return;
        }
        if !seed_drop {
            if let Some((h, _)) = snapshot.row::<exact_scene::FieldHints>(node) {
                let coloured = h.coloured != 0;
                let packed = pack_traits(
                    h.capitalization,
                    h.keyboard,
                    h.returnkey,
                    h.content,
                    h.correction_off != 0,
                    h.spelling_off != 0,
                    h.secure != 0,
                    coloured,
                    cfg!(exact_field_sizing) && h.content_sizing != 0,
                );
                let argb = if coloured {
                    rgba_to_argb(if dark { h.dark } else { h.light })
                } else {
                    dynamic_placeholder_argb.unwrap_or(if dark { 0xFF94_A3B8 } else { 0xFF64_748B })
                };
                let edges = snapshot
                    .row::<exact_scene::FieldInsets>(node)
                    .filter(|_| is_textarea(snapshot, node));
                buf.push(if edges.is_some() { 3 } else { 1 });
                buf.extend_from_slice(&packed.to_le_bytes());
                buf.extend_from_slice(&argb.to_le_bytes());
                if let Some((r, _)) = edges {
                    for edge in [r.top, r.right, r.bottom, r.left] {
                        buf.extend_from_slice(&edge.to_le_bytes());
                    }
                }
                return;
            }
        }
    }
    #[cfg(not(exact_native))]
    let _ = (snapshot, node, dark, seed_drop, dynamic_placeholder_argb);
    buf.push(0);
}

/// A UTF-8 byte count bounds the UTF-16 unit count, including surrogate pairs.
#[cfg(any(test, target_os = "android", exact_android_open_url))]
pub(crate) fn java_units<'a>(s: &str, buf: &'a mut [u16]) -> std::borrow::Cow<'a, [u16]> {
    if s.len() > buf.len() {
        return s.encode_utf16().collect::<Vec<_>>().into();
    }
    let mut n = 0;
    for unit in s.encode_utf16() {
        buf[n] = unit;
        n += 1;
    }
    (&buf[..n]).into()
}

/// Lossless UTF-16 slice decoder used by the JNI bridge (`GetStringLength`/`GetStringRegion`)
/// and hostless tests. Preserves embedded `U+0000` and astral emoji surrogate pairs; refuses
/// unpaired surrogates fail-closed (`None`).
pub fn decode_utf16_strict(units: &[u16]) -> Option<String> {
    String::from_utf16(units).ok()
}

/// Reference E9 focused-field reconciliation state machine mirrored verbatim in `ExactFieldHost.kt`.
/// Kept in Rust so hostless gate tests verify delayed-echo, held-text superseding, and
/// composition-end transitions directly (`LLP 1246.000` D4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldReconcileState {
    pub live_text: String,
    pub last_dispatched_text: String,
    pub last_applied_engine_text: String,
    pub pending_engine_text: Option<String>,
    pub pending_text_posts: usize,
    pub composing: bool,
    pub engine_edit_queued: bool,
}

impl FieldReconcileState {
    pub fn on_user_type(&mut self, text: &str) -> bool {
        self.live_text = text.to_owned();
        if self.live_text == self.last_dispatched_text {
            return false;
        }
        self.last_dispatched_text = self.live_text.clone();
        self.pending_text_posts += 1;
        true
    }

    /// Receive an authoritative engine text revision (`node.text`).
    /// Always cancels/supersedes any older held value (`LLP 1246.000` D4).
    pub fn on_engine_text(&mut self, engine_text: &str) -> bool {
        if engine_text == self.last_applied_engine_text {
            self.pending_engine_text = None;
            return false;
        }
        if self.pending_text_posts == 0 && !self.composing && !self.engine_edit_queued {
            self.apply_engine(engine_text);
            return true;
        }
        self.pending_engine_text = Some(engine_text.to_owned());
        false
    }

    pub fn on_post_complete(&mut self, engine_edit_queued: bool) -> bool {
        self.pending_text_posts = self.pending_text_posts.saturating_sub(1);
        self.engine_edit_queued = engine_edit_queued;
        self.maybe_release_held()
    }

    pub fn on_composition_ended(&mut self) -> bool {
        self.composing = false;
        self.maybe_release_held()
    }

    fn maybe_release_held(&mut self) -> bool {
        if self.pending_text_posts > 0 || self.composing || self.engine_edit_queued {
            return false;
        }
        let Some(held) = self.pending_engine_text.take() else {
            return false;
        };
        if held == self.last_applied_engine_text {
            return false;
        }
        self.apply_engine(&held);
        true
    }

    fn apply_engine(&mut self, value: &str) {
        self.live_text = value.to_owned();
        self.last_dispatched_text = value.to_owned();
        self.last_applied_engine_text = value.to_owned();
        self.pending_engine_text = None;
    }
}

#[cfg(test)]
mod field_unit_tests {
    use super::*;

    #[test]
    fn packed_traits_round_trip_and_preserve_transparent_colour() {
        let packed = pack_traits(3, 7, 5, 38, true, true, true, true, true);
        let decoded = unpack_traits(packed, 0x0000_0000);
        assert_eq!(
            decoded,
            DecodedFieldHints {
                capitalization: 3,
                keyboard: 7,
                returnkey: 5,
                content: 38,
                correction_off: true,
                spelling_off: true,
                secure: true,
                placeholder_coloured: true,
                content_sizing: true,
                placeholder_color: 0,
            }
        );
        let fixed = pack_traits(0, 0, 0, 0, false, false, false, false, false);
        let growing = pack_traits(0, 0, 0, 0, false, false, false, false, true);
        assert_eq!((fixed, growing), (0, 1 << 19));
        assert!(!unpack_traits(fixed, 0).content_sizing);
    }

    #[test]
    fn utf16_decoder_preserves_nul_and_astral_emoji_and_rejects_lone_surrogates() {
        let original = "hi\0🚀end";
        let units: Vec<u16> = original.encode_utf16().collect();
        assert_eq!(decode_utf16_strict(&units).as_deref(), Some(original));
        assert_eq!(decode_utf16_strict(&[0xD800]), None);
        assert_eq!(decode_utf16_strict(&[0xDC00]), None);
    }

    #[test]
    fn e9_reconcile_blocks_delayed_echo_supersedes_held_and_releases_on_composition_end() {
        // (a) Delayed echo of "a" while user already typed "ab" must NOT revert live text.
        let mut s = FieldReconcileState::default();
        assert!(s.on_user_type("a"));
        assert!(s.on_user_type("ab"));
        assert!(!s.on_engine_text("a"));
        assert_eq!(s.live_text, "ab");
        assert!(!s.on_post_complete(true));
        assert_eq!(s.live_text, "ab");
        assert!(!s.on_engine_text("ab"));
        // Final post completes with engine now caught up at "ab".
        assert!(s.on_post_complete(false));
        assert_eq!(s.live_text, "ab");
        // Now an authoritative clear "" arrives while focused and idle -> applies immediately.
        assert!(s.on_engine_text(""));
        assert_eq!(s.live_text, "");

        // (b) Initial "" -> held "a" during composition -> authoritative "" cancels stale "a".
        let mut c = FieldReconcileState::default();
        c.composing = true;
        assert!(!c.on_engine_text("a"));
        assert_eq!(c.pending_engine_text.as_deref(), Some("a"));
        assert!(!c.on_engine_text(""));
        assert_eq!(c.pending_engine_text, None);
        assert!(!c.on_composition_ended());
        assert_eq!(c.live_text, "");

        // (c) Span-only finishComposingText() releases a held authoritative clear "".
        let mut d = FieldReconcileState {
            live_text: "hello".into(),
            last_dispatched_text: "hello".into(),
            last_applied_engine_text: "hello".into(),
            composing: true,
            ..Default::default()
        };
        assert!(!d.on_engine_text(""));
        assert_eq!(d.live_text, "hello");
        assert!(d.on_composition_ended());
        assert_eq!(d.live_text, "");
    }

    #[cfg(exact_native)]
    #[test]
    fn scene_json_field_trait_discriminants_match_android_mapping() {
        assert_eq!(exact_scene::field_capitalization("none").unwrap(), 0);
        assert_eq!(exact_scene::field_capitalization("sentences").unwrap(), 1);
        assert_eq!(exact_scene::field_capitalization("words").unwrap(), 2);
        assert_eq!(exact_scene::field_capitalization("characters").unwrap(), 3);

        assert_eq!(exact_scene::field_keyboard("text").unwrap(), 0);
        assert_eq!(exact_scene::field_keyboard("none").unwrap(), 1);
        assert_eq!(exact_scene::field_keyboard("numeric").unwrap(), 2);
        assert_eq!(exact_scene::field_keyboard("decimal").unwrap(), 3);
        assert_eq!(exact_scene::field_keyboard("tel").unwrap(), 4);
        assert_eq!(exact_scene::field_keyboard("email").unwrap(), 5);
        assert_eq!(exact_scene::field_keyboard("url").unwrap(), 6);
        assert_eq!(exact_scene::field_keyboard("search").unwrap(), 7);

        assert_eq!(exact_scene::field_returnkey("enter").unwrap(), 0);
        assert_eq!(exact_scene::field_returnkey("done").unwrap(), 1);
        assert_eq!(exact_scene::field_returnkey("go").unwrap(), 2);
        assert_eq!(exact_scene::field_returnkey("next").unwrap(), 3);
        assert_eq!(exact_scene::field_returnkey("search").unwrap(), 4);
        assert_eq!(exact_scene::field_returnkey("send").unwrap(), 5);

        assert_eq!(exact_scene::field_content("name").unwrap(), 1);
        assert_eq!(exact_scene::field_content("username").unwrap(), 10);
        assert_eq!(exact_scene::field_content("current-password").unwrap(), 11);
        assert_eq!(exact_scene::field_content("new-password").unwrap(), 12);
        assert_eq!(exact_scene::field_content("one-time-code").unwrap(), 13);
        assert_eq!(exact_scene::field_content("street-address").unwrap(), 14);
        assert_eq!(exact_scene::field_content("postal-code").unwrap(), 21);
        assert_eq!(exact_scene::field_content("tel").unwrap(), 36);
        assert_eq!(exact_scene::field_content("email").unwrap(), 37);
        assert_eq!(exact_scene::field_content("url").unwrap(), 38);
        assert_eq!(exact_scene::flag::FIELDSUBMIT, 1 << 16);
        assert_eq!(exact_scene::flag::FIELDPOLICY, 1 << 5);
        assert_eq!(exact_scene::flag::FIELDREADONLY, 1 << 9);
        assert_eq!(exact_scene::flag::FIELDINPUT, 1 << 10);
        assert_eq!(exact_scene::flag::FIELDCHANGE, 1 << 11);
    }
}
