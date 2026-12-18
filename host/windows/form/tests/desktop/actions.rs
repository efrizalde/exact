use super::*;
use windows::Win32::UI::Accessibility::*;

const CLIENT: &str = "EXACT_TEST_REVIEW_BUTTON";

#[test]
#[ignore = "run alone on Windows with the form window hidden"]
fn seeded_hidden_submit_honors_key_order_and_undo() {
    if let Ok(handle) = std::env::var(CLIENT) {
        unsafe {
            let button = HWND(handle.parse::<usize>().unwrap() as _);
            let mut pid = 0;
            GetWindowThreadProcessId(button, Some(&mut pid));
            assert_ne!(pid, std::process::id());
            assert_ne!(pid, 0);
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let result = inspect(button, pid);
            CoUninitialize();
            result.unwrap();
        }
        return;
    }
    let source = include_str!("../../contact.contract");
    let plan = FormPlan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    unsafe {
        exact_windows::with_window(Some(root), |hwnd| {
            check_form(HWND(hwnd), plan, Trial::Submit).map_err(|e| e.to_string())
        })
        .unwrap();
        UnregisterClassW(
            w!("ExactField"),
            Some(GetModuleHandleW(None).unwrap().into()),
        )
        .unwrap();
    }
}

pub(super) unsafe fn check_submit(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
) -> Result<()> {
    let field = &window.children().fields[2];
    assert!(!IsWindowVisible(window.hwnd).as_bool());
    window.activate(2);
    assert_eq!(GetFocus(), field.hwnd);
    let type_digit = |ch: char| field.handle(window, WM_CHAR, WPARAM(ch as usize), LPARAM(1));
    let enter = |flags| {
        field.key(
            window,
            &MSG {
                hwnd: field.hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_RETURN.0 as usize),
                lParam: LPARAM(flags),
                ..Default::default()
            },
        )
    };
    type_digit('4')?;
    assert!(enter(1)?);
    type_digit('5')?;
    assert!(enter(0x40000002)?);
    let drain = |form: &mut Form| {
        let mut count = 0;
        for event in events.try_iter() {
            match event {
                Event::Edit(edit) => form.edit(edit).unwrap(),
                Event::Submit {
                    field,
                    displayed,
                    revision,
                } => {
                    form.submit(field, displayed, revision).unwrap();
                    count += 1;
                }
                Event::Paint(_) => (),
                Event::Press { button, displayed } => {
                    form.press(button, displayed).unwrap();
                    count += 1;
                }
                Event::Back | Event::Close => panic!("unexpected navigation during submit"),
            }
        }
        count
    };
    assert_eq!(drain(form), 1);
    let presented = |text: &str, reviewed: &str, form: &mut Form| {
        for _ in 0..3 {
            let page = form.stage().unwrap();
            if !form.present(page.painted).unwrap() {
                assert!(page
                    .labels
                    .iter()
                    .any(|l| l.text == format!("Reviewing party of {reviewed}")));
                assert!(page.labels.iter().any(|l| l.text == text));
                return;
            }
        }
        panic!("pending form revision");
    };
    presented("45", "4", form);
    assert_eq!(field.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    assert_eq!(drain(form), 0);
    presented("4", "4", form);
    assert_eq!(GetFocus(), field.hwnd);

    let button = window.children().buttons[0].hwnd;
    let fields = &window.children().fields;
    let key = |key: VIRTUAL_KEY, flags| MSG {
        hwnd: button,
        message: WM_KEYDOWN,
        wParam: WPARAM(key.0 as usize),
        lParam: LPARAM(flags),
        ..Default::default()
    };
    type_digit('2')?;
    window.tab(Some(field.hwnd), false)?;
    assert_eq!(GetFocus(), fields[3].hwnd);
    window.tab(Some(fields[3].hwnd), false)?;
    assert_eq!(GetFocus(), button);
    assert_eq!(window.last.get(), button);
    window.command(WPARAM(0), LPARAM(field.hwnd.0 as isize))?;
    window.command(WPARAM(1), LPARAM(button.0 as isize))?;
    window.command(WPARAM(0), LPARAM(0))?;
    SendMessageW(button, BM_CLICK, None, None);
    assert_eq!(drain(form), 1);
    presented("42", "42", form);

    assert!(window.button_key(&key(VK_TAB, 1))?);
    assert_eq!(GetFocus(), fields[0].hwnd);
    window.tab(Some(fields[0].hwnd), true)?;
    assert_eq!(GetFocus(), button);
    assert!(window.button_key(&key(VK_RETURN, 1))?);
    assert!(window.button_key(&key(VK_RETURN, 0x40000001))?);
    assert_eq!(drain(form), 1);
    assert!(!window.button_key(&key(VK_SPACE, 1))?);
    SendMessageW(
        button,
        WM_KEYDOWN,
        Some(WPARAM(VK_SPACE.0 as usize)),
        Some(LPARAM(1)),
    );
    SendMessageW(
        button,
        WM_KEYUP,
        Some(WPARAM(VK_SPACE.0 as usize)),
        Some(LPARAM(0xc0000001)),
    );
    assert_eq!(drain(form), 1);
    check_access(button);
    Ok(())
}

unsafe fn check_access(button: HWND) {
    use std::os::windows::io::AsRawHandle;
    use std::process::Command;
    use std::time::{Duration, Instant};

    let mut client = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            thread::current().name().unwrap(),
            "--nocapture",
        ])
        .env(CLIENT, (button.0 as usize).to_string())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(40);
    while client.try_wait().unwrap().is_none() {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if left == 0 {
            let _ = client.kill();
            let _ = client.wait();
            panic!("timed out reading the button through UI Automation");
        }
        let mut msg = MSG::default();
        if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            assert_ne!(msg.message, WM_QUIT);
            DispatchMessageW(&msg);
        } else {
            MsgWaitForMultipleObjectsEx(
                Some(&[HANDLE(client.as_raw_handle())]),
                left as u32,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
    assert!(client.wait().unwrap().success());
}

unsafe fn inspect(button: HWND, pid: u32) -> Result<()> {
    let start = std::time::Instant::now();
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    let ready = start.elapsed();
    let review = automation.ElementFromHandle(button)?;
    let found = start.elapsed();
    assert_eq!(review.CurrentProcessId()? as u32, pid);
    assert_eq!(review.CurrentControlType()?, UIA_ButtonControlTypeId);
    assert_eq!(review.CurrentName()?.to_string(), "Review");
    review.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?;
    eprintln!(
        "UI Automation client ready at {ready:?}, button at {found:?}, properties at {:?}",
        start.elapsed()
    );
    Ok(())
}

#[test]
#[ignore = "run alone on Windows with the form window hidden"]
fn seeded_search_finds_the_first_and_last_windows_text_ranges() -> Result<()> {
    reflow::run(include_str!("../../letter.contract"), Trial::Search)
}

pub(super) unsafe fn check_search(window: &Window) -> Result<()> {
    assert!(!IsWindowVisible(window.hwnd).as_bool());
    window.activate(1);
    let note = &window.children().fields[1];
    let store = note.store();
    let text: ITextProvider2 = note
        .automation()
        .GetPatternProvider(UIA_TextPattern2Id)?
        .cast()?;
    // The first block ends inside the first fox going forward and
    // starts inside the last fox going backward.
    let left = "a".repeat(4099);
    let right = "b".repeat(4096);
    let middle = "é🦊".repeat(4096);
    let draft = format!("{left}🦊Oak{middle}🦊OAK{right}");
    store.navigate(exact_windows_editor::tsf::Motion::SelectAll, false)?;
    store.insert(&draft)?;
    let full = text.DocumentRange()?;
    let needle = "🦊oak".into();
    assert!(full.FindText(&needle, false, false).is_err());
    let first = full.FindText(&needle, false, true)?;
    let last = full.FindText(&needle, true, true)?;
    assert_eq!(first.GetText(-1)?.to_string(), "🦊Oak");
    assert_eq!(last.GetText(-1)?.to_string(), "🦊OAK");
    let inside = full.Clone()?;
    inside.MoveEndpointByRange(
        TextPatternRangeEndpoint_Start,
        &first,
        TextPatternRangeEndpoint_End,
    )?;
    inside.MoveEndpointByRange(
        TextPatternRangeEndpoint_End,
        &last,
        TextPatternRangeEndpoint_Start,
    )?;
    assert!(inside.FindText(&needle, true, true).is_err());
    let long = inside.FindText(&middle.as_str().into(), false, false)?;
    assert_eq!(long.GetText(-1)?.to_string(), middle);
    first.Select()?;
    store.insert("elm")?;
    assert_eq!(last.GetText(-1)?.to_string(), "🦊OAK");
    assert!(full
        .FindText(&needle, false, true)?
        .Compare(&last)?
        .as_bool());
    assert!(store.undo()?);
    assert!(full
        .FindText(&needle, false, true)?
        .Compare(&first)?
        .as_bool());
    Ok(())
}
