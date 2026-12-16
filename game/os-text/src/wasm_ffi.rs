//! Raw zero-bindgen WebAssembly FFI bridge (`exact_os_text`) for browser Worker
//! `OffscreenCanvas` 2D text shaping & glyph rasterization (`"WebCanvas2D"`).
//!
//! Each bridge reuses its own packet buffer. Overlapping calls get separate buffers.
//! Host imports write packed little-endian `"EXSL"` / `"EXOG"` packets directly
//! into the caller-owned scratch slice so the host never calls back into WASM
//! allocation during shaping or rasterization.

#[cfg(target_arch = "wasm32")]
use exact_game_host::OsTextBridge;
use std::sync::Mutex;

/// Initial and maximum caller-owned FFI scratch buffer capacity (bytes).
/// Covers up to a full `254 × 254 × 4 + 20 = 258,084` byte RGBA8 emoji glyph packet.
const INITIAL_SCRATCH_CAP: usize = 16 * 1024;
const MAX_SCRATCH_CAP: usize = 262_144;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "exact_os_text")]
extern "C" {
    fn shape_line(
        ptr: *const u8,
        len: u32,
        size_px: f32,
        bold: u32,
        out_ptr: *mut u8,
        out_cap: u32,
    ) -> u32;

    fn rasterize_glyph(
        face_index: u32,
        gid: u16,
        size_px: f32,
        out_ptr: *mut u8,
        out_cap: u32,
    ) -> u32;
}

/// Session-owned `OsTextBridge` backed by browser Worker `OffscreenCanvas` 2D
/// (`exact_os_text::{shape_line, rasterize_glyph}`).
pub struct WebOsTextBridge {
    scratch: Mutex<Vec<u8>>,
}

impl Default for WebOsTextBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl WebOsTextBridge {
    /// Creates a new session-scoped Web `OffscreenCanvas` 2D OS text bridge.
    pub fn new() -> Self {
        Self {
            scratch: Mutex::new(vec![0u8; INITIAL_SCRATCH_CAP]),
        }
    }

    fn call_into_scratch(&self, call: impl FnMut(&mut [u8]) -> u32) -> Option<Vec<u8>> {
        match self.scratch.try_lock() {
            Ok(mut buf) => read_packet(&mut buf, call),
            Err(_) => read_packet(&mut vec![0; INITIAL_SCRATCH_CAP], call),
        }
    }
}

fn read_packet(buf: &mut Vec<u8>, mut call: impl FnMut(&mut [u8]) -> u32) -> Option<Vec<u8>> {
    let written = call(buf) as usize;
    if written == 0 {
        return None;
    }
    if written <= buf.len() {
        return Some(buf[..written].to_vec());
    }
    // A larger result gives the required packet length. Retry once within the limit.
    if written > MAX_SCRATCH_CAP {
        return None;
    }
    buf.resize(written, 0);
    let retry = call(buf) as usize;
    if retry == 0 || retry > buf.len() {
        return None;
    }
    Some(buf[..retry].to_vec())
}

#[cfg(target_arch = "wasm32")]
impl OsTextBridge for WebOsTextBridge {
    fn backend_name(&self) -> &'static str {
        "WebCanvas2D"
    }

    #[allow(unsafe_code)]
    fn shape_line(&self, text: &str, size_px: f32, bold: bool) -> Option<Vec<u8>> {
        let bytes = text.as_bytes();
        let len = u32::try_from(bytes.len()).ok()?;
        let bold_u32 = u32::from(bold);
        self.call_into_scratch(|out| {
            // SAFETY: both slices remain live for this synchronous import.
            unsafe {
                shape_line(
                    bytes.as_ptr(),
                    len,
                    size_px,
                    bold_u32,
                    out.as_mut_ptr(),
                    out.len() as u32,
                )
            }
        })
    }

    #[allow(unsafe_code)]
    fn rasterize_glyph(&self, face_index: u32, gid: u16, size_px: f32) -> Option<Vec<u8>> {
        self.call_into_scratch(|out| {
            // SAFETY: the import may write up to the length of this exclusive slice.
            unsafe { rasterize_glyph(face_index, gid, size_px, out.as_mut_ptr(), out.len() as u32) }
        })
    }
}

#[cfg(test)]
mod tests;
