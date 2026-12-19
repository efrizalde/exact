//! A wheel sample covers motion already waiting for this window (LLP 1197 D1).
use exact_windows::{Display, Input};
use Input::*;

fn list() -> Display {
    let rows = (0..200)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let source = r##"component App
  state picked = -1
  action pick(n: number)
    picked = n
  view
    list virtualized=true listStyle="none" estimated-item-height=24 width="100%" height="100%"
      for n in [ROWS] key=n
        button press=pick(n) height=24 width="100%" background-color="#123456" testId=`row-${n}`
          text `Row ${n} / ${picked}` testId=`label-${n}`
"##
    .replace("ROWS", &rows);
    let plan = contract::compile(&source).unwrap();
    let mut host = Display::boot(plan, (180, 120), 96).unwrap();
    host.dispatch(Expose, |f, _| Ok(f)).unwrap();
    host
}

fn offset(h: &Display) -> f32 {
    h.host.presented().unwrap().scrollers[0].offset
}

#[test]
fn seeded_jump_shows_the_settled_window_and_cancels_the_queued_press() {
    let mut reference = list();
    let mut window = list();
    let step = || Wheel(20, 10, 96.);
    for _ in 0..32 {
        reference.dispatch(step(), |f, _| Ok(f)).unwrap();
    }
    let expected = reference.host.presented().unwrap();
    assert_eq!(offset(&reference), 3072.);
    let targets = window.targets();
    let mut events = (1..32)
        .map(|_| step())
        .chain([Down(20, 10), Up(20, 10)])
        .map(|e| targets.capture(e))
        .collect::<Vec<_>>()
        .into_iter();
    let mut pending = None;
    let event = window
        .sample(targets.capture(step()), &mut pending, || events.next())
        .unwrap();
    let mut frames = 0;
    window
        .deliver(event, |frame, _| {
            assert_eq!(frame.pixels.len(), expected.frame.pixels.len());
            assert!(
                frame.pixels == expected.frame.pixels,
                "blank or stale viewport"
            );
            frames += 1;
            Ok(frame)
        })
        .unwrap();
    assert_eq!(frames, 1);
    assert_eq!(offset(&window), offset(&reference));

    for event in [pending.take().unwrap(), events.next().unwrap()] {
        window.deliver(event, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(
        window.host.text("label-128").as_deref(),
        Some("Row 128 / -1")
    );
    for event in [Down(20, 10), Up(20, 10)] {
        window
            .deliver(targets.capture(event.clone()), |f, _| Ok(f))
            .unwrap();
        reference.dispatch(event, |f, _| Ok(f)).unwrap();
    }
    assert!(window.host.presented().unwrap().frame == reference.host.presented().unwrap().frame);
    assert_eq!(
        window.host.text("label-128").as_deref(),
        Some("Row 128 / 128")
    );
    assert!(events.next().is_none());
}

#[test]
fn seeded_reversal_cursor_move_and_close_keep_order() {
    let mut window = list();
    let targets = window.targets();
    let mut queue = [
        Wheel(20, 10, 24.),
        Wheel(20, 10, -12.),
        Wheel(20, 11, -4.),
        Close,
    ]
    .into_iter()
    .map(|e| targets.capture(e));
    let mut pending = None;
    let mut input = targets.capture(Wheel(20, 10, 24.));
    for expected in [48., 36., 32.] {
        let event = window.sample(input, &mut pending, || queue.next()).unwrap();
        window.deliver(event, |f, _| Ok(f)).unwrap();
        assert_eq!(offset(&window), expected);
        input = pending.take().unwrap();
    }
    assert!(!window
        .deliver(input, |_, _| panic!("redraw on close"))
        .unwrap());
    assert!(queue.next().is_none());
}

#[test]
fn seeded_fractional_turns_keep_rounding_and_bound_the_drain() {
    let mut window = list();
    window.dispatch(Wheel(20, 10, 3072.), |f, _| Ok(f)).unwrap();
    let targets = window.targets();
    let mut remaining = 100;
    let mut pending = None;
    let event = window
        .sample(
            window.targets().capture(Wheel(20, 10, 0.4)),
            &mut pending,
            || {
                remaining -= 1;
                Some(targets.capture(Wheel(20, 10, 0.4)))
            },
        )
        .unwrap();
    window.deliver(event, |f, _| Ok(f)).unwrap();
    assert_eq!(remaining, 37);
    let expected = (0..64).fold(3072_f32, |at, _| at + 0.4);
    assert_ne!(expected, 3072. + 64. * 0.4);
    assert_eq!(offset(&window), expected);
    assert!(pending.is_none());
}

#[test]
fn seeded_edge_stops_before_polling_again() {
    let mut window = list();
    let targets = window.targets();
    let mut polls = 0;
    let event = window
        .sample(
            window.targets().capture(Wheel(20, 10, 4000.)),
            &mut None,
            || {
                polls += 1;
                assert_eq!(polls, 1);
                Some(targets.capture(Wheel(20, 10, 1000.)))
            },
        )
        .unwrap();
    window.deliver(event, |f, _| Ok(f)).unwrap();
    assert_eq!(offset(&window), 200. * 24. - 120.);
    let event = window
        .sample(
            window.targets().capture(Wheel(20, 10, 1.)),
            &mut None,
            || panic!("past end"),
        )
        .unwrap();
    window
        .deliver(event, |_, _| panic!("idle repaint"))
        .unwrap();
}

#[test]
fn seeded_armed_deadline_and_unshown_resize_prevent_sampling() {
    let plan = contract::compile(
        r#"component App:
  state n = 0
  task count mount:
    every(8, tick)
  action tick():
    n = n + 1
  view:
    scroll(height=40):
      text(`Tick ${n}`, height=200)
"#,
    )
    .unwrap();
    let mut clocked = Display::boot(plan, (180, 120), 96).unwrap();
    clocked.host.lend_clock(Box::new(|| 0.)).unwrap();
    clocked.dispatch(Expose, |f, _| Ok(f)).unwrap();
    let deadline = clocked.host.deadline().unwrap();
    let mut resized = list();
    resized.host.resize((180, 144)).unwrap();
    for window in [&mut clocked, &mut resized] {
        let event = window
            .sample(
                window.targets().capture(Wheel(20, 10, 12.)),
                &mut None,
                || panic!("unexpected poll"),
            )
            .unwrap();
        window.deliver(event, |f, _| Ok(f)).unwrap();
        assert_eq!(offset(window), 12.);
    }
    assert_eq!(clocked.host.deadline(), Some(deadline));
}

#[test]
fn seeded_queued_wheel_stops_at_a_new_physical_transform() {
    let mut window = list();
    let targets = window.targets();
    let turns = [24., -8.].map(|d| targets.capture(Wheel(20, 10, d)));
    let [first, before_scale] = turns;
    let event = window.sample(first, &mut None, || None).unwrap();
    window.deliver(event, |f, _| Ok(f)).unwrap();
    window
        .dispatch(Resize((270, 180), 144), |f, _| Ok(f))
        .unwrap();
    let stale = window
        .sample(before_scale, &mut None, || panic!("stale wheel"))
        .unwrap();
    window
        .deliver(stale, |_, _| panic!("retargeted wheel"))
        .unwrap();
    assert_eq!(offset(&window), 24.);
    let current = targets.capture(Wheel(250, 160, -8.));
    let event = window.sample(current, &mut None, || None).unwrap();
    window.deliver(event, |f, _| Ok(f)).unwrap();
    assert_eq!(offset(&window), 16.);
}
