#![cfg(windows)]
#[path = "field/window.rs"]
mod desktop;
use desktop::{show, window};
use exact_windows_editor::{
    tsf::{Binding, Line, Motion, Store},
    Document, Field,
};
use std::time::Instant;
use windows::{core::Result, Win32::Foundation::RECT};

#[test]
#[ignore = "measure the single-line editor on a dedicated Windows desktop in release mode"]
fn single_line_local_paint_cost() -> Result<()> {
    let window = window()?;
    let hwnd = window.0;
    let field = Field {
        session: 1,
        generation: 1,
        node: 1,
    };
    let store = Store::new(hwnd, Document::new(field, 1, "").unwrap());
    let binding = Binding::focus(&store)?;
    let line = Line::new()?;
    let rect = RECT {
        left: 16,
        top: 16,
        right: 464,
        bottom: 54,
    };
    show(hwnd)?;
    line.paint(&store, rect, 96)?;
    let mut timings = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for n in 0..55 {
        for (slot, ch) in ['a', 'é', '東', '🦊'].into_iter().enumerate() {
            store.navigate(Motion::SelectAll, false)?;
            let mut encoded = [0; 2];
            let units = ch.encode_utf16(&mut encoded);
            let start = Instant::now();
            for &unit in units.iter() {
                binding.character(unit)?;
            }
            line.paint(&store, rect, 96)?;
            unsafe { windows::Win32::Graphics::Gdi::GdiFlush().ok()? };
            let elapsed = start.elapsed();
            let edits = store.take_edits();
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].inserted, ch.to_string());
            if n == 0 {
                println!("first {ch} {elapsed:?}");
            }
            if n >= 5 {
                timings[slot].push(elapsed);
            }
        }
    }
    for (name, mut times) in ["ASCII", "accent", "CJK", "emoji"].into_iter().zip(timings) {
        times.sort_unstable();
        println!(
            "{name} n=50 p50={:?} p95={:?} max={:?}",
            times[24], times[47], times[49]
        );
    }
    Ok(())
}
