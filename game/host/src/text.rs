//! Zero-dependency OS text shaping and glyph rasterization bridge trait.
//!
//! Hosts that provide OS-native text shaping and glyph rasterization over an
//! FFI/JNI boundary (for example Android `TextRunShaper` + `Canvas.drawGlyphs`
//! owned by `ExactWorldSurface`) implement [`OsTextBridge`] on a session-scoped
//! handle (P12: no process-wide mutable state) and install it via
//! `HostedWorld::set_os_text_bridge`.
#![forbid(unsafe_code)]

/// Optional host-provided OS text shaping & glyph rasterization bridge
/// (session-owned, e.g., Android `TextRunShaper` + `Canvas.drawGlyphs` over JNI).
pub trait OsTextBridge: Send + Sync {
    /// The name shown in the world's text diagnostics.
    fn backend_name(&self) -> &'static str {
        "Host"
    }

    /// Shapes one UTF-8 line at `size_px` (`bold`) into a packed little-endian `"EXSL"` buffer.
    fn shape_line(&self, text: &str, size_px: f32, bold: bool) -> Option<Vec<u8>>;
    /// Rasterizes one `(face_index, gid, size_px)` glyph into a packed little-endian `"EXOG"` buffer.
    fn rasterize_glyph(&self, face_index: u32, gid: u16, size_px: f32) -> Option<Vec<u8>>;
}
