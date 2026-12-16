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

#[test]
fn formatting_menu_and_edit_share_utf16_ranges() {
    let run = |text: &str, start, end, action: &str| -> serde_json::Value {
        let action = CString::new(action).unwrap();
        unsafe {
            let result = exact_mac_markdown(
                text.as_ptr().cast(),
                text.len(),
                start,
                end,
                action.as_ptr(),
                c"".as_ptr(),
            );
            assert!(!result.is_null());
            let json = CString::from_raw(result);
            serde_json::from_slice(json.as_bytes()).unwrap()
        }
    };
    let selected = run("A **🌊** B", 4, 6, "newline");
    assert_eq!(selected["replacements"], serde_json::json!([[2, 8, "\n"]]));
    assert_eq!(selected["selection"], serde_json::json!([3, 3]));
    let collapsed = run("A **🌊** B", 6, 6, "newline");
    assert_eq!(collapsed["replacements"], serde_json::json!([[8, 8, "\n"]]));
    assert_eq!(collapsed["selection"], serde_json::json!([9, 9]));
    assert_eq!(run("🎵 note", 3, 7, "selection")["formats"], "");
    let edit = run("🎵 note", 3, 7, "bold");
    assert_eq!(edit["selection"], serde_json::json!([5, 9]));
    assert_eq!(
        edit["replacements"],
        serde_json::json!([[3, 3, "**"], [7, 7, "**"]])
    );
    assert_eq!(run("🎵 **note**", 5, 9, "selection")["formats"], "bold");
    assert!(run("```\nnote\n```", 4, 8, "selection")["unavailable"]
        .as_str()
        .unwrap()
        .split_whitespace()
        .any(|f| f == "bold"));
}
