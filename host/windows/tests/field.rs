#![cfg(windows)]
//! W2 exercises a focused Contract field without admitting unqualified editors
//! in the application runner. The engine cannot process input until released.
#[path = "field/desktop.rs"]
mod desktop;
#[path = "field/echo.rs"]
mod echo;
use desktop::*;
use display::Host;
use exact_windows_editor::{
    tsf::{Binding, Line, Motion, Store},
    Document, Edit, Field,
};
use std::{
    sync::mpsc::{sync_channel, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::Result,
    Win32::{Foundation::*, UI::WindowsAndMessaging::WM_KEYDOWN},
};

type Mounted = (Field, u64, String, RECT);

fn engine(ready: SyncSender<Mounted>, release: Receiver<()>, input: Receiver<Edit>) -> Vec<String> {
    let plan = contract::compile(include_str!("edit.contract")).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (480, 120)).unwrap();
    let node = host.find("editor").unwrap();
    host.set_focus(Some(node));
    host.frame().unwrap();
    let header = &host.snapshot().header;
    let field = Field {
        session: header.session,
        generation: header.generation.into(),
        node,
    };
    let rect = host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|c| c.node == node)
        .unwrap()
        .rect;
    let area = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.w,
        bottom: rect.y + rect.h,
    };
    let displayed = header.revision;
    let initial = host.field_text(node).to_owned();
    let mut value: Vec<u16> = initial.encode_utf16().collect();
    ready.send((field, displayed, initial, area)).unwrap();
    release.recv_timeout(Duration::from_secs(30)).unwrap();
    let mut echoes = Vec::new();
    for edit in input {
        assert_eq!(
            (edit.field, edit.displayed, edit.revision),
            (field, displayed, echoes.len() as u64 + 1)
        );
        value.splice(edit.replaced, edit.inserted.encode_utf16());
        host.enter(node, String::from_utf16(&value).unwrap())
            .unwrap();
        host.frame().unwrap();
        echoes.push(host.text("echo").unwrap());
    }
    echoes
}

#[test]
#[ignore = "requires exclusive use of an unlocked Windows desktop for SendInput"]
fn contract_field_echoes_while_the_engine_is_stalled() -> Result<()> {
    let (mount, ready) = sync_channel(1);
    let (resume, release) = sync_channel(0);
    let (post, input) = sync_channel(256);
    let engine = thread::spawn(move || engine(mount, release, input));
    let (field, revision, value, rect) = ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let window = window()?;
    let hwnd = window.0;
    let store = Store::new(hwnd, Document::new(field, revision, &value).unwrap());
    store.enable_history();
    let binding = Binding::focus(&store)?;
    let line = Line::new()?;
    show(hwnd)?;
    line.paint(&store, rect, 96)?;
    let blank = pixels(hwnd, rect);
    let mut previous = blank.clone();
    let mut times = Vec::new();
    let type_character = |ch| {
        echo::type_character(
            hwnd,
            ch,
            |msg| binding.key(msg.message == WM_KEYDOWN, msg.wParam, msg.lParam),
            |unit, last| {
                assert_eq!(binding.character(unit)?, last);
                Ok(())
            },
        )
    };
    let blocked = Instant::now();
    for ch in ['a', 'é', '東', '🦊'] {
        let input = Instant::now();
        let start = type_character(ch)?;
        line.paint(&store, rect, 96)?;
        unsafe { windows::Win32::Graphics::Gdi::GdiFlush().ok()? };
        times.push((start.elapsed(), input.elapsed()));
        for edit in store.take_edits() {
            post.try_send(edit).unwrap();
        }
        let now = pixels(hwnd, rect);
        assert_ne!(now, previous);
        previous = now;
    }
    assert!(previous.iter().zip(&blank).filter(|(a, b)| a != b).count() > 50);
    store.navigate(Motion::Left, true)?;
    store.delete(false)?;
    let edits = store.take_edits();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].replaced, 3..5);
    for edit in edits {
        post.try_send(edit).unwrap();
    }
    line.paint(&store, rect, 96)?;
    println!("First use (first WM_CHAR to flush, SendInput to flush) {times:?}");
    let mut wanted = ["a", "aé", "aé東", "aé東🦊", "aé東"]
        .map(String::from)
        .to_vec();
    let mut previous = 3; // After removing the emoji from aé東🦊.
    let ink = echo::exercise(
        hwnd,
        rect,
        || store.navigate(Motion::SelectAll, false),
        |ch| {
            let first = type_character(ch)?;
            line.paint(&store, rect, 96)?;
            Ok(first)
        },
        |ch| {
            let mut edits = store.take_edits();
            assert_eq!(edits.len(), 1);
            let edit = edits.pop().unwrap();
            assert_eq!(edit.inserted, ch.to_string());
            assert_eq!(edit.replaced, 0..previous);
            previous = ch.len_utf16();
            wanted.push(ch.to_string());
            post.try_send(edit).unwrap();
        },
    )?;
    assert!(!engine.is_finished());
    drop(post);
    resume.send(()).unwrap();
    println!("Engine held for {:?}", blocked.elapsed());
    assert_eq!(engine.join().unwrap(), wanted);
    ink.check()
}
