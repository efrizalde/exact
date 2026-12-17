use windows::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub(crate) fn send(hwnd: HWND, key: KEYBDINPUT) {
    unsafe {
        let root = GetAncestor(hwnd, GA_ROOT);
        assert!(!root.is_invalid());
        assert_eq!(GetForegroundWindow(), root);
        assert_eq!(GetFocus(), hwnd);
        for key in [VK_MENU, VK_SHIFT, VK_CONTROL, VK_LWIN, VK_RWIN] {
            assert!(GetAsyncKeyState(key.0.into()) >= 0);
        }
        let event = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    dwFlags: key.dwFlags | flags,
                    ..key
                },
            },
        };
        let events = [event(KEYBD_EVENT_FLAGS(0)), event(KEYEVENTF_KEYUP)];
        assert_eq!(SendInput(&events, size_of::<INPUT>() as i32), 2);
    }
}
