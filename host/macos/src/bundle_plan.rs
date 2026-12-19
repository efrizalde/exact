//! macOS bundle storage and generated plan readers (LLP 1252 D1).
use sha2::{Digest, Sha256};

pub(crate) const READER: &str = include_str!("../swift/BundlePlan.swift");

/// Reusable hosts and hosts that can receive updates accept both formats.
pub(crate) fn reader(framed: bool) -> &'static str {
    if framed {
        return READER;
    }
    r#"
func loadBundledPlan(_ data: NSData) -> NSData? { data }
func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  data.withUnsafeBytes { body($0.bindMemory(to: UInt8.self)) }
}
"#
}

pub(crate) const MAGIC: &[u8; 8] = b"EXACTZ1\0";

/// Return the stored plan.bin bytes and the digest of the original input.
/// Origin products ship their envelope instead of plan.bin.
pub(crate) fn encode(plan: &exact_plan::Plan, envelope: Option<&[u8]>) -> (Vec<u8>, String) {
    if let Some(bytes) = envelope {
        return (Vec::new(), format!("{:x}", Sha256::digest(bytes)));
    }
    let bytes = plan.encode();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    #[cfg(target_os = "macos")]
    let bytes = compress(bytes);
    (bytes, digest)
}

#[cfg(target_os = "macos")]
pub(crate) fn compress(plan: Vec<u8>) -> Vec<u8> {
    #[link(name = "compression")]
    unsafe extern "C" {
        fn compression_encode_buffer(
            dst: *mut u8,
            cap: usize,
            src: *const u8,
            len: usize,
            scratch: *mut std::ffi::c_void,
            alg: u32,
        ) -> usize;
    }
    const COMPRESSION_LZFSE: u32 = 0x801;
    // Reserve two arm64 pages for the reader and signed metadata (LLP 1252 D1).
    const SAVINGS: usize = 32 * 1024;
    if plan.len() <= SAVINGS + 16 || plan.len() > 512 * 1024 * 1024 {
        return plan;
    }
    // The encoder returns zero if the entire payload cannot fit.
    let mut frame = vec![0; plan.len() - SAVINGS];
    frame[..8].copy_from_slice(MAGIC);
    frame[8..16].copy_from_slice(&(plan.len() as u64).to_le_bytes());
    // SAFETY: Source and destination are disjoint and valid for the specified lengths.
    let n = unsafe {
        compression_encode_buffer(
            frame[16..].as_mut_ptr(),
            frame.len() - 16,
            plan.as_ptr(),
            plan.len(),
            std::ptr::null_mut(),
            COMPRESSION_LZFSE,
        )
    };
    if n == 0 {
        return plan;
    }
    frame.truncate(16 + n);
    frame
}
