//! Only the complete bundle lives long enough for the worker to borrow it.
//! Large transient copies use a private mapping so dropping them after decode
//! returns their pages even when the allocator keeps freed slabs.
use alloc::vec::Vec;

pub struct BootBytes(Storage);

enum Storage {
    Bundled(&'static [u8]),
    Heap(Vec<u8>),
    #[cfg(target_os = "macos")]
    Mapped(*mut u8, usize),
}

// SAFETY: a private anonymous mapping has a single owner and no thread-affine state.
#[cfg(target_os = "macos")]
unsafe impl Send for Storage {}

#[cfg(target_os = "macos")]
impl Drop for Storage {
    fn drop(&mut self) {
        if let Self::Mapped(ptr, len) = *self {
            // SAFETY: the original address and length are owned until this drop.
            unsafe { libc::munmap(ptr.cast(), len) };
        }
    }
}

impl From<&[u8]> for BootBytes {
    fn from(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self(Storage::Heap(Vec::new()));
        }
        if let Some(bundle) = crate::bundled_plan(bytes) {
            return Self(Storage::Bundled(bundle));
        }
        #[cfg(target_os = "macos")]
        if bytes.len() >= 1024 * 1024 {
            let len = bytes.len();
            // SAFETY: a new anonymous mapping cannot overlap the borrowed input.
            let addr = unsafe {
                libc::mmap(
                    core::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_ANON | libc::MAP_PRIVATE,
                    -1,
                    0,
                )
            };
            if addr != libc::MAP_FAILED {
                let ptr = addr.cast::<u8>();
                // SAFETY: addr is a writable mapping of `len` bytes distinct from `bytes`.
                unsafe { ptr.copy_from_nonoverlapping(bytes.as_ptr(), len) };
                return Self(Storage::Mapped(ptr, len));
            }
        }
        Self(Storage::Heap(bytes.to_vec()))
    }
}

impl core::ops::Deref for BootBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &self.0 {
            Storage::Bundled(bytes) => bytes,
            Storage::Heap(bytes) => bytes,
            #[cfg(target_os = "macos")]
            // SAFETY: From initialized the entire mapping. Only Drop unmaps it.
            Storage::Mapped(ptr, len) => unsafe { core::slice::from_raw_parts(*ptr, *len) },
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn only_large_transient_plans_use_a_private_mapping() {
    let input = vec![42; 1024 * 1024];
    let small = BootBytes::from(&input[..input.len() - 1]);
    assert!(matches!(small.0, Storage::Heap(_)));
    let large = BootBytes::from(input.as_slice());
    assert!(matches!(large.0, Storage::Mapped(..)));
    assert_eq!(&*large, input);
}
