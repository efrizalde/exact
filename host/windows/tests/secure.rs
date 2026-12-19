#![cfg(windows)]
//! A separate UIA client queries only this test's password window.
#[path = "field/desktop.rs"]
mod desktop;

use desktop::{pixels, send, show, window};
use display::Host;
use exact_windows_editor::{
    tsf::{Binding, Line, Store},
    Document, Field,
};
use exact_windows_password::{Element, Focus, Password};
use std::{
    cell::Cell,
    os::windows::io::AsRawHandle,
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        System::{Com::*, DataExchange::GetClipboardSequenceNumber, Variant::VT_BSTR},
        UI::{
            Accessibility::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            TextServices::*,
            WindowsAndMessaging::*,
        },
    },
};
use windows_core::{implement, w, Interface};

#[implement(ITfEditSession)]
struct Reader {
    context: ITfContext,
    length: Rc<Cell<Option<u32>>>,
}

impl ITfEditSession_Impl for Reader_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        let mut read = 0;
        unsafe {
            let start = self.context.GetStart(cookie)?;
            start.GetText(cookie, TF_TF_IGNOREEND, &mut [0; 32], &mut read)?;
        }
        self.length.set(Some(read));
        Ok(())
    }
}

fn read_length(context: ITfContext, client: u32) -> Result<u32> {
    let length = Rc::new(Cell::new(None));
    let reader: ITfEditSession = Reader {
        context: context.clone(),
        length: length.clone(),
    }
    .into();
    unsafe {
        context
            .RequestEditSession(client, &reader, TF_ES_SYNC | TF_ES_READ)?
            .ok()?;
    }
    length.get().ok_or(E_UNEXPECTED.into())
}

fn verify_disabled(doc: &ITfDocumentMgr, client: u32) -> Result<()> {
    unsafe {
        let top = doc.GetTop()?;
        assert_eq!(top, doc.GetBase()?);
        let compartments: ITfCompartmentMgr = top.cast()?;
        for key in [
            GUID_COMPARTMENT_KEYBOARD_DISABLED,
            GUID_COMPARTMENT_EMPTYCONTEXT,
        ] {
            let state = compartments.GetCompartment(&key)?.GetValue()?;
            assert_eq!(i32::try_from(&state)?, 1);
        }
        assert_eq!(read_length(top, client)?, 0);
    }
    Ok(())
}

const TEST: &str = "password_is_private_and_ordinary_input_returns";
const CLIENT: &str = "EXACT_PASSWORD_TEST_WINDOW";

fn read_from_client(target: &str) -> Result<()> {
    let (pid, handles) = target.split_once('/').unwrap();
    let (handle, reference) = handles.split_once('/').unwrap();
    let native = HWND(reference.parse::<usize>().unwrap() as _);
    let owner = pid.parse::<u32>().unwrap();
    let hwnd = HWND(handle.parse::<usize>().unwrap() as _);
    unsafe {
        let mut current = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut current));
        assert_ne!(current, std::process::id());
        assert_eq!(current, owner);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let field = automation.ElementFromHandle(hwnd)?;
            assert_eq!(field.CurrentProcessId()? as u32, owner);
            assert_eq!(field.CurrentControlType()?, UIA_EditControlTypeId);
            assert!(field.CurrentIsPassword()?.as_bool());
            assert_eq!(field.CurrentName()?.to_string(), "Passphrase");
            let control = automation.ElementFromHandle(native)?;
            assert_eq!(control.CurrentProcessId()? as u32, owner);
            assert!(control.CurrentIsPassword()?.as_bool());
            // The client can substitute its empty default for a provider
            // error. Check the property with defaults disabled as well.
            for element in [&control, &field] {
                let pattern: IUIAutomationValuePattern =
                    element.GetCurrentPatternAs(UIA_ValuePatternId)?;
                match pattern.CurrentValue() {
                    Ok(value) => assert!(value.is_empty()),
                    Err(e) => assert_eq!(e.code(), E_ACCESSDENIED),
                }
                match element.GetCurrentPropertyValueEx(UIA_ValueValuePropertyId, true) {
                    Ok(v) => assert!(automation.CheckNotSupported(&v)?.as_bool()),
                    Err(e) => assert_eq!(e.code(), E_ACCESSDENIED),
                }
                if let Ok(v) = element.GetCurrentPropertyValue(UIA_ValueValuePropertyId) {
                    assert!(
                        v.is_empty()
                            || (v.vt() == VT_BSTR
                                && v.Anonymous.Anonymous.Anonymous.bstrVal.is_empty())
                    );
                }
            }
            assert!(field
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .is_err());
        }
        CoUninitialize();
    }
    Ok(())
}

fn check_client(hwnd: HWND) {
    let native = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!("test-only"),
            WS_POPUP | WINDOW_STYLE(ES_PASSWORD as u32),
            0,
            0,
            180,
            30,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let target = format!(
        "{}/{}/{}",
        std::process::id(),
        hwnd.0 as usize,
        native.0 as usize
    );
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", TEST, "--nocapture"])
        .env(CLIENT, target)
        .spawn()
        .unwrap();
    let handle = HANDLE(child.as_raw_handle());
    let deadline = Instant::now() + Duration::from_secs(12);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the UIA client timed out");
        }
        unsafe {
            MsgWaitForMultipleObjectsEx(Some(&[handle]), 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut msg = MSG::default();
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    unsafe {
        DestroyWindow(native).unwrap();
    }
    assert!(child.wait().unwrap().success());
}

unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let field = &*(data as *const Element);
    field
        .message(msg, w, l)
        .unwrap_or_else(|| DefSubclassProc(hwnd, msg, w, l))
}

struct Mounted(HWND, Box<Element>);

impl Mounted {
    fn new(hwnd: HWND, label: String) -> Result<Self> {
        let element = Box::new(Element::new(hwnd, label));
        unsafe {
            SetWindowSubclass(hwnd, Some(dispatch), 1, &*element as *const _ as usize).ok()?;
        }
        Ok(Self(hwnd, element))
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.0, Some(dispatch), 1);
        }
    }
}

fn type_unit(hwnd: HWND, unit: u16) -> u16 {
    send(
        hwnd,
        KEYBDINPUT {
            wScan: unit,
            dwFlags: KEYEVENTF_UNICODE,
            ..Default::default()
        },
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    unsafe {
        loop {
            assert!(Instant::now() < deadline, "waiting for password input");
            let mut msg = MSG::default();
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            } else if msg.hwnd == hwnd && msg.message == WM_CHAR {
                return msg.wParam.0 as u16;
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

// Both associations can change during an IMM32 switch. Restore them in
// the same order used when activating a password field.
fn interrupt_services(
    focus: &Focus,
    mask: &Store,
    thread: &ITfThreadMgr,
    normal: &ITfDocumentMgr,
    hwnd: HWND,
    legacy: HIMC,
) -> Result<()> {
    unsafe {
        let disabled = thread.GetFocus()?;
        assert!(focus.character(0xd83e, mask)?.is_none());
        thread.SetFocus(normal)?;
        assert_eq!(
            focus.character(0xdd8a, mask).unwrap_err().code(),
            E_ACCESSDENIED
        );
        thread.SetFocus(&disabled)?;
        assert!(focus.character(0xdd8a, mask)?.is_none());
        assert!(ImmAssociateContext(hwnd, legacy).is_invalid());
        assert_eq!(
            focus.character(65, mask).unwrap_err().code(),
            E_ACCESSDENIED
        );
        assert_eq!(ImmAssociateContext(hwnd, HIMC::default()), legacy);
        thread.SetFocus(&disabled)?;
        assert_eq!(focus.character(65, mask)?, Some('A'));
    }
    Ok(())
}

#[test]
#[ignore = "requires exclusive use of an unlocked Windows desktop"]
fn password_is_private_and_ordinary_input_returns() -> Result<()> {
    if let Ok(target) = std::env::var(CLIENT) {
        return read_from_client(&target);
    }
    let plan = contract::compile(include_str!("password.contract")).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (480, 120)).unwrap();
    let node = host.find("passphrase").unwrap();
    host.set_focus(Some(node));
    host.frame().unwrap();
    assert!(host.companion().nodes[&node].secure);
    let header = &host.snapshot().header;
    let field = Field {
        session: header.session,
        generation: header.generation.into(),
        node,
    };
    let displayed = header.revision;
    let label = host.snapshot().name(node).unwrap().to_string();
    let mut password = Password::new(field, displayed, host.field_text(node), 32).unwrap();
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let line = Line::new()?;
    let rect = RECT {
        left: 16,
        top: 16,
        right: 464,
        bottom: 54,
    };
    // Secure entry must also work as the very first field on this STA.
    {
        let first = Focus::acquire(hwnd)?;
        let mask = password.display(hwnd)?;
        assert_eq!(first.character(65, &mask)?, Some('A'));
        assert_eq!(first.character(3, &mask)?, None);
    }
    let ordinary = Store::new(
        hwnd,
        Document::new(
            Field {
                node: node + 1,
                ..field
            },
            displayed,
            "",
        )
        .unwrap(),
    );
    let binding = Binding::focus(&ordinary)?;
    let thread: ITfThreadMgr =
        unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)? };
    let normal = unsafe { thread.GetFocus()? };
    ordinary.insert("open")?;
    assert_eq!(
        unsafe { read_length(normal.GetTop()?, binding.client())? },
        4
    );
    ordinary.take_edits();
    let previous = match unsafe { thread.AssociateFocus(hwnd, &normal) } {
        Ok(manager) => Some(manager),
        Err(e) if e.code() == S_OK => None,
        Err(e) => return Err(e),
    };
    let legacy = unsafe { ImmCreateContext() };
    assert!(!legacy.is_invalid());
    let saved = unsafe { ImmAssociateContext(hwnd, legacy) };
    {
        let mounted = Mounted::new(hwnd, label)?;
        let focus = Focus::acquire(hwnd)?;
        unsafe {
            let doc = thread.GetFocus()?;
            assert_ne!(doc, normal);
            verify_disabled(&doc, binding.client())?;
            assert!(ImmGetContext(hwnd).is_invalid());
        }
        focus.paint(&password, &line, rect, 96)?;
        let empty = pixels(hwnd, rect);
        let mut value = Vec::new();
        for unit in "a\u{301}🦊東".encode_utf16() {
            let mask = password.display(hwnd)?;
            if let Some(ch) = focus.character(type_unit(hwnd, unit), &mask)? {
                let edit = password
                    .insert(ch.encode_utf8(&mut [0; 4]))
                    .unwrap()
                    .unwrap();
                assert_eq!((edit.field, edit.displayed), (field, displayed));
                value.splice(edit.replaced, edit.inserted.encode_utf16());
            }
        }
        assert_eq!(password.mask().text, "•••");
        focus.paint(&password, &line, rect, 96)?;
        let masked = pixels(hwnd, rect);
        assert_ne!(masked, empty);
        let other = Password::new(field, displayed, "xyz", 32).unwrap();
        focus.paint(&other, &line, rect, 96)?;
        assert_eq!(masked, pixels(hwnd, rect));
        focus.paint(&password, &line, rect, 96)?;
        host.enter(node, String::from_utf16(&value).unwrap())
            .unwrap();
        host.frame().unwrap();
        assert!(host.field_text(node) == "a\u{301}🦊東");
        assert!(ordinary.take_edits().is_empty());
        check_client(hwnd);
        password.select(0..value.len()).unwrap();
        unsafe {
            let sequence = GetClipboardSequenceNumber();
            for msg in [WM_COPY, WM_CUT, WM_UNDO] {
                assert_eq!(SendMessageW(hwnd, msg, None, None).0, 0);
            }
            assert_eq!(GetClipboardSequenceNumber(), sequence);
            assert!(ImmGetContext(hwnd).is_invalid());
            verify_disabled(&thread.GetFocus()?, binding.client())?;
        }
        let mask = password.display(hwnd)?;
        interrupt_services(&focus, &mask, &thread, &normal, hwnd, legacy)?;
        assert_eq!(password.mask().selection, 0..3);
        assert!(unsafe { mounted.1.provider().GetPatternProvider(UIA_TextPatternId) }.is_err());
    }
    unsafe {
        assert_eq!(thread.GetFocus().expect("previous TSF focus"), normal);
        assert_eq!(
            thread
                .AssociateFocus(hwnd, previous.as_ref())
                .expect("previous association"),
            normal
        );
        assert_eq!(ImmAssociateContext(hwnd, saved), legacy);
        ImmDestroyContext(legacy).ok()?;
    }
    assert!(binding.character('x' as u16)?);
    assert_eq!(ordinary.take_edits()[0].inserted, "x");
    assert_eq!(
        unsafe { read_length(normal.GetTop()?, binding.client())? },
        5
    );
    Ok(())
}
