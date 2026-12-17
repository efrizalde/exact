use super::*;
use exact_windows_editor::Field;

fn edit(i: usize) -> Edit {
    Edit {
        field: Field {
            session: 1,
            generation: 9,
            node: (i % 2) as u32,
        },
        displayed: (i / TURN) as u64,
        revision: (i / 2 + 1) as u64,
        replaced: i / 2..i / 2,
        inserted: if i.is_multiple_of(2) { "a" } else { "文" }.into(),
        composing: i.is_multiple_of(3),
    }
}

#[test]
fn seeded_held_engine_preserves_the_tail_through_close() {
    let (mut queue, events) = Queue::channel();
    let view = Viewport {
        text_scale: 1.,
        offset: 0,
        pixels: (777, 512),
        dpi: 144,
        #[cfg(windows)]
        contrast: None,
    };
    let total = EVENT_CAPACITY * 5 + 51;
    for i in 0..total {
        queue
            .post(Event::Edit(edit(i)))
            .unwrap_or_else(|err| panic!("event {}: {err}", i + 1));
    }
    // A slot opens before the reply. The resize must still follow every edit.
    assert!(matches!(events.try_recv(), Ok(Event::Edit(e)) if e == edit(0)));
    let last = edit(total - 1);
    queue
        .post(Event::Submit {
            field: last.field,
            displayed: last.displayed,
            revision: last.revision,
        })
        .unwrap();
    let button = exact_windows_form::ButtonId {
        session: 1,
        generation: 9,
        node: 3,
    };
    queue
        .post(Event::Press {
            button,
            displayed: last.displayed,
        })
        .unwrap();
    queue.post(Event::Back).unwrap();
    queue.post(Event::Paint(view)).unwrap();
    queue.post(Event::Close).unwrap();
    for i in 1..total {
        if i % TURN == 0 {
            queue.ready().unwrap();
        }
        assert!(
            matches!(events.try_recv(), Ok(Event::Edit(e)) if e == edit(i)),
            "out of order at {i}"
        );
    }
    assert!(
        matches!(events.try_recv(), Ok(Event::Submit {field, displayed, revision})
        if (field, displayed, revision) == (last.field, last.displayed, last.revision))
    );
    assert!(
        matches!(events.try_recv(), Ok(Event::Press {button: b, displayed}) if b == button && displayed == last.displayed)
    );
    assert!(matches!(events.try_recv(), Ok(Event::Back)));
    assert!(matches!(events.try_recv(), Ok(Event::Paint(v)) if v == view));
    assert!(matches!(events.try_recv(), Ok(Event::Close)));
    assert!(events.try_recv().is_err());
    assert_eq!(queue.waiting.capacity(), 0);
    assert_eq!(queue.bytes, 0);
}

#[test]
fn seeded_partial_drain_charges_only_unsent_text_and_reserves_close() {
    let (mut queue, events) = Queue::channel();
    for i in 0..EVENT_CAPACITY {
        queue.post(Event::Edit(edit(i))).unwrap();
    }
    let large = || {
        let mut e = edit(EVENT_CAPACITY);
        e.inserted = String::with_capacity(TEXT_LIMIT);
        e.inserted.push('x');
        Event::Edit(e)
    };
    queue.post(large()).unwrap();
    queue.ready().unwrap();
    assert!(queue.post(Event::Edit(edit(0))).is_err());
    events.try_recv().unwrap();
    queue.ready().unwrap();
    queue.post(large()).unwrap();
    queue.post(Event::Close).unwrap();
    drop(events);
    assert!(queue.ready().is_err());
    let (mut queue, events) = Queue::channel();
    drop(events);
    assert!(queue.post(Event::Close).is_err());
}

#[test]
fn seeded_backlog_stops_before_the_close_slot() {
    let (mut queue, events) = Queue::channel();
    for i in 0..EVENT_CAPACITY + BACKLOG - 1 {
        queue.post(Event::Edit(edit(i))).unwrap();
    }
    assert!(queue.post(Event::Edit(edit(0))).is_err());
    queue.post(Event::Close).unwrap();
    assert_eq!(events.try_iter().count(), EVENT_CAPACITY);
    queue.ready().unwrap();
    assert_eq!(events.try_iter().count(), TURN);
}
