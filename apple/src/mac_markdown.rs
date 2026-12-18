//! Borrow UTF-8 source for one operation. All editor offsets on the wire are UTF-16.
use exact_markdown::{wire, Range};
use std::ffi::{c_char, CStr, CString};

/// An empty command requests styles. A missing selection hides syntax outside editing.
///
/// # Safety
/// The source points to `len` readable bytes. Command and argument are terminated C strings.
/// Release a non-null result exactly once with `exact_mac_markdown_free`.
#[no_mangle]
pub unsafe extern "C" fn exact_mac_markdown(
    source: *const c_char,
    len: usize,
    start: u32,
    end: u32,
    command: *const c_char,
    argument: *const c_char,
) -> *mut c_char {
    let bytes = unsafe { std::slice::from_raw_parts(source.cast(), len) };
    let (Ok(source), Ok(command), Ok(argument)) = (
        std::str::from_utf8(bytes),
        unsafe { CStr::from_ptr(command) }.to_str(),
        unsafe { CStr::from_ptr(argument) }.to_str(),
    ) else {
        return std::ptr::null_mut();
    };
    let selection = Range::new(start, end);
    let json = if command.is_empty() {
        wire::style(source, (start != u32::MAX).then_some(selection))
    } else if command == "selection" {
        wire::selection(source, selection)
    } else {
        wire::edit(source, selection, command, argument)
    };
    CString::new(json).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// `json` is an outstanding allocation from `exact_mac_markdown`.
#[no_mangle]
pub unsafe extern "C" fn exact_mac_markdown_free(json: *mut c_char) {
    drop(unsafe { CString::from_raw(json) });
}

#[cfg(test)]
mod tests;
