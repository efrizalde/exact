use super::*;

#[test]
fn seeded_wall_time_tracks_clock_corrections_and_zone_changes() {
    let time = WallTime {
        epoch_at_zero: 1_700_000_000_000.,
        utc_offset: -480.,
    };
    let mut sample = Sample {
        time,
        zone: "America/Los_Angeles".into(),
    };
    let mut next = sample.clone();
    next.time.epoch_at_zero += 0.5;
    assert!(!sample.update(next.clone()));
    assert_eq!(sample.time, time);
    next.time.epoch_at_zero += 3_600_000.;
    assert!(sample.update(next.clone()));
    assert_eq!(sample.time, next.time);
    next.time.epoch_at_zero -= 30_000.;
    assert!(sample.update(next.clone()));
    next.zone = "America/Vancouver".into();
    assert!(sample.update(next.clone()));
    next.time.utc_offset = -420.;
    assert!(sample.update(next.clone()));
    assert_eq!(sample.time.utc_offset, -420.);
    assert!(!sample.update(next));
}

#[test]
fn seeded_elapsed_time_uses_the_same_origin_as_the_wall_sample() {
    let now = gtk4::glib::DateTime::from_unix_utc(1_700_000_000).unwrap();
    let time = super::super::wall_at(&now, 3250., 3252.).unwrap();
    assert_eq!(time.epoch_at_zero, 1_699_999_996_749.);
    assert_eq!(time.utc_offset, 0.);
    let plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert!(Clock::new(&plan).unwrap().is_none());
}

#[test]
fn seeded_late_wake_updates_the_departure_once() {
    use super::super::backend::Backend;
    let plan = contract::compile(
        r#"type Clock = { epochAtZero: number }
component App:
  resource clock = exactTime() as shape Clock
  state seededEpoch = 1787915400000
  derive realOffset = clock.epochAtZero - seededEpoch
  derive departure = seededEpoch + 600000 + realOffset
  view:
    text departure.toString() testId="departure"
"#,
    )
    .unwrap();
    let mut host = seeded_clock_host(plan);
    assert_eq!(host.text("departure").as_deref(), Some("1700000600000"));
    assert_eq!(Backend::deadline(&mut host), Some(1000.));
    Backend::wake(&mut host, 12_500.).unwrap();
    assert_eq!(Backend::deadline(&mut host), Some(13_500.));
    host.frame().unwrap();
    let epoch = host.wall.as_ref().unwrap().sample.time.epoch_at_zero;
    assert_ne!(epoch, 1_700_000_000_000.);
    let departure = host.text("departure").unwrap().parse::<f64>().unwrap();
    assert!((departure - epoch - 600_000.).abs() < 0.01);
}

#[test]
fn seeded_countdown_starts_at_wall_time_without_a_clock_resource() {
    let plan = contract::compile(
        r#"component App:
  view:
    time datetime=1700000300000 format="countdown" testId="remaining"
"#,
    )
    .unwrap();
    assert!(plan.resources.is_empty());
    let mut host = seeded_clock_host(plan);
    assert_eq!(host.text("remaining").as_deref(), Some("05:00"));
    host.lend_clock(Box::new(|| 1_000.)).unwrap();
    host.wake(1_000.).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("remaining").as_deref(), Some("04:59"));
}

fn seeded_clock_host(plan: exact_plan::Plan) -> crate::Host {
    let mut clock = Clock::new(&plan).unwrap().unwrap();
    clock.sample.time.epoch_at_zero = 1_700_000_000_000.;
    let mut host: crate::Host = crate::Host::start_measured(
        plan,
        (1, "/", |engine| clock.boot(engine)),
        (),
        (),
        (400, 300),
        exact_linux_api::desktop_links(),
        Box::new(crate::font::Measurer),
    )
    .unwrap();
    host.wall = Some(clock);
    host.settle().unwrap();
    host.frame().unwrap();
    host
}
