use super::*;
use serde_json::json;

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
            serde_json::from_slice(CString::from_raw(result).as_bytes()).unwrap()
        }
    };
    let selected = run("A **🌊** B", 4, 6, "newline");
    assert_eq!(selected["replacements"], json!([[2, 8, "\n"]]));
    assert_eq!(selected["selection"], json!([3, 3]));
    let collapsed = run("A **🌊** B", 6, 6, "newline");
    assert_eq!(collapsed["replacements"], json!([[8, 8, "\n"]]));
    assert_eq!(collapsed["selection"], json!([9, 9]));
    assert_eq!(run("🎵 note", 3, 7, "selection")["formats"], "");
    let edit = run("🎵 note", 3, 7, "bold");
    assert_eq!(edit["selection"], json!([5, 9]));
    assert_eq!(edit["replacements"], json!([[3, 3, "**"], [7, 7, "**"]]));
    assert_eq!(run("🎵 **note**", 5, 9, "selection")["formats"], "bold");
    let code = run("```\nnote\n```", 4, 8, "selection");
    let blocked = code["unavailable"].as_str().unwrap();
    assert!(blocked.split_whitespace().any(|f| f == "bold"));
}
