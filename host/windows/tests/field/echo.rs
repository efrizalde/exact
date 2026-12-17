//! Observe just the typed character in the foreground test window.
use super::send;
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        Graphics::{DirectWrite::*, Gdi::*},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

fn next_char(hwnd: HWND, key: &impl Fn(&MSG) -> Result<bool>) -> Result<u16> {
    let deadline = Instant::now() + Duration::from_secs(3);
    unsafe {
        loop {
            assert!(Instant::now() < deadline, "waiting for WM_CHAR");
            let mut msg = MSG::default();
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                MsgWaitForMultipleObjectsEx(None, 50, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                continue;
            }
            if msg.hwnd == hwnd {
                if msg.message == WM_CHAR {
                    return Ok(msg.wParam.0 as u16);
                }
                if matches!(msg.message, WM_KEYDOWN | WM_KEYUP) && key(&msg)? {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub(super) fn type_character(
    hwnd: HWND,
    ch: char,
    key: impl Fn(&MSG) -> Result<bool>,
    edit: impl Fn(u16, bool) -> Result<()>,
) -> Result<Instant> {
    let mut encoded = [0; 2];
    let units = ch.encode_utf16(&mut encoded);
    let mut first = None;
    for (index, &unit) in units.iter().enumerate() {
        send(
            hwnd,
            KEYBDINPUT {
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE,
                ..Default::default()
            },
        );
        let typed = next_char(hwnd, &key)?;
        assert_eq!(typed, unit);
        first.get_or_insert_with(Instant::now);
        edit(typed, index + 1 == units.len())?;
    }
    Ok(first.unwrap())
}

const WIDTH: i32 = 24;
const HEIGHT: i32 = 24;

struct Probe {
    hwnd: HWND,
    origin: POINT,
    copy: IDWriteBitmapRenderTarget,
}

impl Probe {
    fn new(hwnd: HWND, rect: RECT) -> Result<Self> {
        assert!(rect.right - rect.left >= WIDTH && rect.bottom - rect.top >= HEIGHT);
        let origin = POINT {
            x: rect.left,
            y: rect.top,
        };
        let copy = unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            factory
                .GetGdiInterop()?
                .CreateBitmapRenderTarget(None, WIDTH as u32, HEIGHT as u32)?
        };
        Ok(Self { hwnd, origin, copy })
    }

    fn read(&self, desktop: bool) -> Result<Vec<COLORREF>> {
        unsafe {
            let owner = GetAncestor(self.hwnd, GA_ROOT);
            assert_eq!(GetForegroundWindow(), owner);
            let mut at = self.origin;
            if desktop {
                ClientToScreen(self.hwnd, &mut at).ok()?;
                // WindowFromPoint skips the STATIC window used for this field.
                let root = GetDesktopWindow();
                for x in [at.x, at.x + WIDTH - 1] {
                    for y in [at.y, at.y + HEIGHT - 1] {
                        let mut point = POINT { x, y };
                        ScreenToClient(root, &mut point).ok()?;
                        assert_eq!(
                            ChildWindowFromPointEx(root, point, CWP_SKIPINVISIBLE),
                            owner
                        );
                        if owner != self.hwnd {
                            assert_eq!(WindowFromPoint(POINT { x, y }), self.hwnd);
                        }
                    }
                }
            }
            let target = (!desktop).then_some(self.hwnd);
            let src = GetDC(target);
            assert!(!src.is_invalid());
            let dc = self.copy.GetMemoryDC();
            let result = BitBlt(dc, 0, 0, WIDTH, HEIGHT, Some(src), at.x, at.y, SRCCOPY);
            ReleaseDC(target, src);
            result?;
            Ok((0..WIDTH * HEIGHT)
                .map(|i| GetPixel(dc, i % WIDTH, i / WIDTH))
                .collect())
        }
    }
}

struct Expected {
    ink: Vec<COLORREF>,
    caret: RECT,
}

impl Expected {
    fn read(probe: &Probe) -> Result<Self> {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetGUIThreadInfo(0, &mut info)? };
        assert_eq!(info.hwndCaret, probe.hwnd);
        let mut caret = info.rcCaret;
        caret.left -= probe.origin.x;
        caret.right -= probe.origin.x;
        Ok(Self {
            ink: probe.read(false)?,
            caret,
        })
    }

    fn matches(&self, pixels: &[COLORREF]) -> bool {
        self.ink.iter().zip(pixels).enumerate().all(|(i, (a, b))| {
            let x = i as i32 % WIDTH;
            (self.caret.left..self.caret.right).contains(&x) || a == b
        })
    }
}

pub(super) struct LastInk(Probe, Expected);

impl LastInk {
    pub(super) fn check(&self) -> Result<()> {
        assert!(
            self.1.matches(&self.0.read(false)?),
            "the reply erased the last character"
        );
        Ok(())
    }
}

pub(super) fn exercise(
    hwnd: HWND,
    rect: RECT,
    select: impl Fn() -> Result<()>,
    write: impl Fn(char) -> Result<Instant>,
    mut verify: impl FnMut(char),
) -> Result<LastInk> {
    let probe = Probe::new(hwnd, rect)?;
    let hz = unsafe {
        let dc = GetDC(Some(hwnd));
        assert!(!dc.is_invalid());
        let hz = GetDeviceCaps(Some(dc), VREFRESH);
        ReleaseDC(Some(hwnd), dc);
        hz
    };
    assert!(hz > 1, "a display refresh rate is needed for paced input");
    println!("Display refresh {hz} Hz");
    let mut expected = Vec::<Expected>::new();
    let mut samples = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for round in 0..=50 {
        for (slot, ch) in ['a', 'é', '東', '🦊'].into_iter().enumerate() {
            select()?;
            if round > 0 {
                // Vary the injection time across the reported refresh period.
                // Only the matching pixels below establish when the edit appeared.
                let phase = (round * 17 + slot * 13) % 50;
                thread::sleep(Duration::from_micros(
                    1_000_000 * phase as u64 / (50 * hz as u64),
                ));
            }
            let start = Instant::now();
            let first = write(ch)?;
            unsafe { GdiFlush().ok()? };
            let local = Instant::now();
            if round == 0 {
                let new = Expected::read(&probe)?;
                for other in &expected {
                    assert!(!new.matches(&other.ink) && !other.matches(&new.ink));
                }
                expected.push(new);
            }
            let mut reads = 0;
            loop {
                reads += 1;
                if expected[slot].matches(&probe.read(true)?) {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(2),
                    "desktop still missing {ch}"
                );
            }
            if round > 0 {
                samples[slot].push((local - first, local - start, start.elapsed(), reads));
            }
            verify(ch);
        }
    }
    for (name, times) in ["ASCII", "accent", "CJK", "emoji"].into_iter().zip(samples) {
        let percentile = |read: fn(&(Duration, Duration, Duration, usize)) -> Duration, index| {
            let mut v: Vec<_> = times.iter().map(read).collect();
            v.sort_unstable();
            v[index]
        };
        let dispatch = percentile(|s| s.0, 47);
        let flush = percentile(|s| s.1, 47);
        let median = percentile(|s| s.2, 24);
        let tail = percentile(|s| s.2, 47);
        let max = percentile(|s| s.2, 49);
        let reads = times.iter().map(|s| s.3).sum::<usize>();
        println!("{name} n=50 character to flush p95 {dispatch:?}, input to flush p95 {flush:?}, input to desktop p50 {median:?} p95 {tail:?} max {max:?}, reads {reads}");
    }
    Ok(LastInk(probe, expected.pop().unwrap()))
}
