//! The native host's checks that need no GPU and no window (items 1, 4, 5, 6, 7,
//! 9 and 10 of its acceptance). Each `seeded_` test is a failure a check refuses.
mod common;

use common::*;
use exact_game_core::{Identity, PointerPhase, Settings, Sim, Size, View, ViewId};
#[cfg(debug_assertions)]
use exact_game_durable::Step;
#[cfg(debug_assertions)]
use exact_game_native::DirectorySeed;
use exact_game_native::{held, Event, Next, Note, Renderer, Seed, Side, Start, World, VIEW};
use exact_gpu_device::{Capabilities, Handle, PresentTarget, SurfaceId};
use std::sync::mpsc;
use std::time::Duration;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded failure was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

// 1. The same world as every other host.

const DRAWS: [(u64, f32); 3] = [(1, 0.5), (20, 0.25), (41, 0.75)];

/// The frames a hostless renderer draws for the fixture's held drive, and its hash.
fn reference(ticks: u64) -> (Vec<(u64, f32, u64)>, u64) {
    let mut sim = Sim::new::<Drift>(
        DriftArgs::default(),
        exact_game_drift::SEED,
        Identity::default(),
    )
    .unwrap();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 0);
    drift_producers(&mut renderer);
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 544.0,
            height: 544.0,
        },
        1.0,
    );
    let target = PresentTarget::Surface {
        surface: SurfaceId(0),
        texture: Handle::new(0, 1),
    };
    let settings = Settings::default();
    renderer.advance(&mut sim, &mut [&mut view], 0, &settings);
    let mut frames = vec![];
    for (at, phase) in DRAWS.into_iter().chain([(ticks, 1.0)]) {
        let n = at - sim.tick().0;
        renderer.advance(&mut sim, &mut [&mut view], n, &settings);
        frames.push((
            at,
            phase,
            held::digest(&renderer.frame(&sim, &view, phase, target.clone())),
        ));
    }
    (frames, sim.hash())
}

fn same_world(seed: Option<Seed>) -> Check {
    let script = scratch("draws.txt");
    let text: String = DRAWS
        .iter()
        .map(|(at, phase)| format!("{at} draw {phase}\n"))
        .collect();
    std::fs::write(&script, text).unwrap();
    let command = exact_game_native::Command {
        input: Some(script),
        seed,
        ..held(60)
    };
    let (_, drawn) = held::run(&drift(DriftArgs::default()), &command)?;
    ensure!(
        format!("{:016x}", drawn.hash) == web_pin(),
        "the world hash {:016x} is not the web's pin {}",
        drawn.hash,
        web_pin()
    );
    let (frames, hash) = reference(60);
    ensure!(hash == drawn.hash, "the hostless renderer's world differs");
    ensure!(
        drawn.frames == frames,
        "the frames' digests differ from a hostless renderer's: {:?} against {frames:?}",
        drawn.frames
    );
    Ok(())
}

#[test]
fn one_the_fixture_is_the_same_world_and_frames_as_a_hostless_renderer() {
    same_world(None).unwrap();
}

#[test]
fn a_report_counts_only_the_successful_final_draw() {
    use exact_game_render_core::{
        Changes, Pass, Producer, Records, Registrar, Reported, Role, ViewMath,
    };
    use std::sync::atomic::Ordering;

    // The scripted draw and the missed presentation have only meshes. The retry adds sprites.
    struct Retry(exact_game_2d::Sprites, Count);
    impl Producer for Retry {
        fn register(&mut self, r: &mut Registrar<'_>) {
            self.0.register(r);
        }
        fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
            self.0.sync(changes, out);
        }
        fn draw(&self, role: Role, pass: &mut Pass<'_>) {
            match self.1.frames() {
                1 => self.1.missed.store(1, Ordering::SeqCst),
                2 => self.0.draw(role, pass),
                _ => {}
            }
        }
        fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
            self.0.report(view, out);
            if out.view().is_none() {
                out.capacity("A-animate-capacity", 2, 3, 3, 1);
                out.capacity("other", 1, 1, 4, 0);
                for index in 0..2 {
                    out.reject(
                        &exact_game_core::Owner::Entity(exact_game_core::Entity {
                            index,
                            generation: 0,
                        }),
                        "example",
                    );
                }
            }
        }
    }

    let count = Count::default();
    let display = count.clone();
    let mut options = drift(DriftArgs::default());
    options.start = options.start.producers(move |r| {
        r.add(Retry(exact_game_drift::sprites(), display.clone()));
        r.add(exact_game_drift::meshes());
    });
    let script = scratch("earlier.script");
    std::fs::write(&script, "1 draw 0.25\n").unwrap();
    let command = exact_game_native::Command {
        input: Some(script),
        report: Some(scratch("shot.json")),
        ..held(2)
    };
    let (_send, events) = mpsc::channel();
    let mut time = Simulated::new(Duration::from_secs(1), vec![]);
    let window = Some((
        Box::new(count.clone()) as Box<dyn exact_game_native::Display>,
        &events,
    ));
    let (_, drawn) = held::run_on(&options, &command, window, &mut time).unwrap();
    assert_eq!((count.frames(), count.presented()), (3, 2));
    let json = held::json(&drawn);
    assert!(
        json.contains(r#""code":"A-animate-capacity","used":2,"peak":3,"capacity":3,"refused":1"#)
    );
    assert!(json.contains(r#""code":"other","used":1"#));
    assert!(json.contains(r#""code":"example","count":2"#));
    let work = drawn.render_workload.unwrap();
    assert_eq!(work.render_passes, 1);
    assert_eq!(work.direct_indices, 3 * 3 * 6);
    assert!(work.direct_vertices > 0);
}

#[cfg(debug_assertions)]
#[test]
fn grouped_inspect_draws_each_target_once_after_its_events() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let script = scratch("turn.script");
    std::fs::write(&script, "0 size 320x180 2\n0 key KeyD down\n0 draw 0.25\n").unwrap();
    let run = |options: &_, command: &_, display: Count| {
        let (_send, events) = mpsc::channel();
        held::run_on(
            options,
            command,
            Some((Box::new(display), &events)),
            &mut std::time::Instant::now(),
        )
    };
    for shots in [2, 16] {
        let starts = Arc::new(AtomicUsize::new(0));
        let registrations = starts.clone();
        let mut options = drift(DriftArgs::default());
        options.start = options.start.producers(move |r| {
            registrations.fetch_add(1, Ordering::Relaxed);
            drift_producers(r);
        });
        let report = scratch("shot.json");
        let command = exact_game_native::Command {
            input: Some(script.clone()),
            report: Some(report.clone()),
            capture_at: (0..shots - 1).map(|i| i * 3).chain([60]).collect(),
            ..held(60)
        };
        let count = Count::default();
        let (_, last) = run(&options, &command, count.clone()).unwrap();
        assert_eq!(starts.load(Ordering::Relaxed), 1);
        assert_eq!(count.frames(), shots + 1);
        assert_eq!(last.frames.len(), 2);
        assert_eq!(last.frames[0].1, 0.25);
        assert_eq!(last.frames[1].0, 60);
        let fresh = |tick| {
            let mut single = held(tick);
            single.input = Some(script.clone());
            single.report = Some(report.clone());
            run(&drift(DriftArgs::default()), &single, Count::default())
                .unwrap()
                .1
        };
        assert_eq!(last.hash, fresh(60).hash);
        for &tick in &command.capture_at[..shots as usize - 1] {
            let json =
                std::fs::read_to_string(report.with_added_extension(tick.to_string())).unwrap();
            let expected = fresh(tick);
            assert_eq!(expected.report.pixels, [640, 360]);
            assert!(json.contains(&format!(r#""hash":"{:016x}""#, expected.hash)));
            assert_eq!(json.matches("\"digest\"").count(), 2);
            if tick == 0 {
                assert_eq!(json, held::json(&expected));
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn grouped_inspect_refuses_ambiguous_targets_and_input_past_the_first_capture() {
    let parse = |targets: &str| {
        exact_game_native::Command::parse(
            format!("--held --hash --screenshot out.png --capture-at {targets}")
                .split_whitespace()
                .map(String::from),
        )
    };
    for bad in [
        "",
        "3,",
        "4,4",
        "4,2",
        "1 --ticks 0",
        "1 --ticks 1",
        "-1",
        "abc",
        "1 --window",
        "1 --reload-stdio",
        "1 --load s",
        "1 --save s",
        "1 --frames f",
        "1 --capture-at 5",
    ] {
        assert!(parse(bad).unwrap_err().contains("--capture-at"));
    }
    let command = parse("1,5,9").unwrap();
    assert_eq!(command.ticks, 9);
    assert_eq!(command.capture_at, [1, 5, 9]);
    let (_send, events) = mpsc::channel();
    let run = |options: &_, command: &_| {
        held::run_on(
            options,
            command,
            Some((Box::new(()), &events)),
            &mut std::time::Instant::now(),
        )
        .map(drop)
    };
    let mut kept = drift(DriftArgs::default());
    let store = scratch("store");
    kept.start = kept.start.store(&store);
    refused(run(&kept, &parse("0").unwrap()), "persistent");
    refused(run(&kept, &command), "persistent");
    assert!(!store.exists());
    let script = scratch("later.script");
    std::fs::write(&script, "1 key KeyD down\n2 key KeyD up\n").unwrap();
    let options = drift(DriftArgs::default());
    let check = |mut command: exact_game_native::Command| {
        command.screenshot = None;
        command.input = Some(script.clone());
        run(&options, &command)
    };
    for grouped in [parse("1").unwrap(), command] {
        assert_eq!(
            check(grouped).unwrap_err(),
            "script tick 2 is past the earliest shot at 1; fix: move the earliest shot to the last script event or give later shots their own script"
        );
    }
    check(parse("2,5,9").unwrap()).unwrap();
    assert_eq!(
        check(held(1)).unwrap_err(),
        "script tick 2 is past the run's end at 1; fix: raise --ticks"
    );
    check(held(2)).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_one_a_phase_from_the_wall_clock_is_refused() {
    refused(same_world(Some(Seed::WallPhase)), "digests differ");
}

#[test]
fn one_the_examples_give_the_pinned_hashes() {
    assert_eq!(
        run_example("drift", &["--held", "--ticks", "60", "--hash"]).trim(),
        web_pin()
    );
    let printed = run_example("lantern-field", &["--held", "--ticks", "600", "--hash"]);
    assert_eq!(printed.trim(), format!("{LANTERN_PIN:016x}"));
    let (_, drawn) = held::run(&lantern(), &held(600)).unwrap();
    assert_eq!(drawn.hash, LANTERN_PIN);
}

// 4. The clock is the session's, and its laws are checked with it.

// 5. Rest.

fn world(args: DriftArgs, scale: f32, seed: Option<Seed>, count: &Count) -> Result<World, String> {
    let options = drift(args);
    let mut session = options.start.session(seed)?;
    session.attach(VIEW, [544.0 / scale, 544.0 / scale], scale)?;
    Ok(World::new(session, options.bindings, Box::new(count.clone()))?.seeded(seed))
}

const TICK: Duration = Duration::from_nanos(16_666_667);

/// Turns until the world rests, at most a second of turns.
fn settle(world: &mut World, now: &mut Duration) -> Check {
    for _ in 0..60 {
        *now += TICK;
        if world.turn(*now)? == Next::Wait {
            return Ok(());
        }
    }
    Err("the world did not come to rest".into())
}

/// Turns until exactly one more tick has run.
fn one_tick(world: &mut World, now: &mut Duration) -> Check {
    let before = world.sim().tick().0;
    for _ in 0..5 {
        *now += TICK;
        world.turn(*now)?;
        let ran = world.sim().tick().0 - before;
        ensure!(ran <= 1, "{ran} ticks ran in one tick's time");
        if ran == 1 {
            return Ok(());
        }
    }
    Err("no tick ran after an input".into())
}

fn rest(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(
        DriftArgs {
            rest: true,
            ..DriftArgs::default()
        },
        1.0,
        seed,
        &count,
    )?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now).or_else(|e| if seed.is_some() { Ok(()) } else { Err(e) })?;
    let before = count.frames();
    for turn in 0..120 {
        world.apply(Event::Redraw)?;
        now += TICK;
        ensure!(
            world.turn(now)? == Next::Wait,
            "turn {turn} at rest did not wait on events"
        );
    }
    ensure!(
        count.frames() == before,
        "{} frames were submitted at rest",
        count.frames() - before
    );
    world.apply(Event::Key("KeyD".into(), true))?;
    one_tick(&mut world, &mut now)?;
    ensure!(count.frames() > before, "an input did not wake the world");
    Ok(())
}

#[test]
fn five_at_rest_nothing_is_submitted_and_an_input_wakes_the_world() {
    rest(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_five_a_loop_that_always_draws_is_refused() {
    refused(rest(Some(Seed::AlwaysDraws)), "at rest did not wait");
}

#[test]
fn five_the_world_thread_blocks_at_rest_until_an_event_arrives() {
    // In simulated time: 120 redraws at a second, at rest; a key down at two.
    let second = Duration::from_secs(1);
    let mut script: Vec<_> = (0..120).map(|_| (second, Event::Redraw)).collect();
    script.push((2 * second, Event::Key("KeyD".into(), true)));
    let time = Simulated::new(3 * second, script);
    let count = Count {
        now: Some(time.now.clone()),
        ..Count::default()
    };
    let args = DriftArgs {
        rest: true,
        ..DriftArgs::default()
    };
    let (_events, rx) = mpsc::channel();
    let note = world(args, 1.0, None, &count).unwrap().run_by(rx, time);
    let Note::Closed(summary) = note else {
        panic!("the world did not close")
    };
    let at_rest = count.between(second, 2 * second);
    assert_eq!(at_rest, 0, "frames were submitted at rest");
    assert!(
        count.between(2 * second, 3 * second) > 0,
        "an input did not wake the world thread"
    );
    assert!(
        summary.resting > 0 && summary.frames >= 2 && summary.times.is_empty(),
        "{summary:?}"
    );
}

// 6. Input reaches a tick.

fn input(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(
        DriftArgs {
            rest: true,
            ..DriftArgs::default()
        },
        1.0,
        seed,
        &count,
    )?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let x = first_x(&world);
    world.apply(Event::Key("KeyD".into(), true))?;
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world) == x + 0.25,
        "a press did not move the body at the next tick"
    );
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world) == x + 0.5,
        "a held key did not move the body"
    );
    world.apply(Event::Key("KeyD".into(), false))?;
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world) == x + 0.5,
        "a released key still moved the body"
    );
    world.apply(Event::Key("KeyD".into(), true))?;
    one_tick(&mut world, &mut now)?;
    world.apply(Event::Focus(false))?;
    one_tick(&mut world, &mut now)?;
    ensure!(
        first_x(&world) == x + 0.75,
        "a focus loss did not release the held key"
    );
    Ok(())
}

#[test]
fn six_a_key_moves_the_fixture_at_the_next_tick_until_released_or_focus_is_lost() {
    input(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_an_event_stamped_late_is_refused() {
    refused(
        input(Some(Seed::StampLate)),
        "did not move the body at the next tick",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_a_focus_loss_that_keeps_keys_held_is_refused() {
    refused(input(Some(Seed::FocusKeepsHeld)), "did not release");
}

fn pointer(seed: Option<Seed>) -> Check {
    for scale in [1.0f32, 2.0] {
        let count = Count::default();
        let mut world = world(
            DriftArgs {
                rest: true,
                ..DriftArgs::default()
            },
            scale,
            seed,
            &count,
        )?;
        let mut now = Duration::ZERO;
        settle(&mut world, &mut now)?;
        let (x, y) = (200.0 * scale as f64, 100.0 * scale as f64);
        world.apply(Event::Pointer([x, y], PointerPhase::Down))?;
        one_tick(&mut world, &mut now)?;
        let got = world.sim().world().resource::<Receipt>().pointer;
        ensure!(
            got == [200 * 64, 100 * 64],
            "at scale {scale} a press at (200, 100) points arrived as {got:?} sixty-fourths"
        );
    }
    Ok(())
}

#[test]
fn six_a_pointer_press_carries_its_position_in_view_units_at_two_scales() {
    pointer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_six_a_pointer_in_pixels_is_refused() {
    refused(pointer(Some(Seed::PointerInPixels)), "at scale 2");
}

// 7. Resize and scale.

fn resize(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let mut world = world(
        DriftArgs {
            rest: true,
            ..DriftArgs::default()
        },
        1.0,
        seed,
        &count,
    )?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let before = world.session.report(VIEW, 1.0)?;
    world.apply(Event::Size([1088, 1088], 2.0))?;
    world.turn(now + TICK)?;
    let pixels = world.session.view(VIEW)?.size_pixels();
    ensure!(
        pixels == [1088, 1088],
        "the view is {pixels:?} pixels after a move to scale 2"
    );
    ensure!(
        count.resized.lock().unwrap().last() == Some(&[1088, 1088]),
        "the surface did not follow the view"
    );
    let after = world.session.report(VIEW, 1.0)?;
    ensure!(
        after.seen.len() == before.seen.len(),
        "the view draws other records after a resize"
    );
    for (a, b) in before.seen.iter().zip(&after.seen) {
        let scaled = a
            .placed
            .rect
            .iter()
            .zip(b.placed.rect)
            .all(|(a, b)| (a * 2.0 - b).abs() < 0.01);
        ensure!(
            scaled,
            "a rectangle {:?} became {:?}, not twice its size",
            a.placed.rect,
            b.placed.rect
        );
    }
    world.apply(Event::Size([800, 600], 2.0))?;
    world.turn(now + TICK * 2)?;
    let (size, scale) = (
        world.session.seat(VIEW)?.size,
        world.session.seat(VIEW)?.scale,
    );
    ensure!(
        (size.width, size.height, scale) == (400.0, 300.0, 2.0),
        "the view is {size:?} at {scale}"
    );
    ensure!(
        count.resized.lock().unwrap().last() == Some(&[800, 600]),
        "the surface did not follow the view"
    );
    Ok(())
}

#[test]
fn seven_the_view_and_surface_follow_size_and_scale_and_the_report_scales() {
    resize(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_seven_a_resize_that_keeps_the_scale_is_refused() {
    refused(
        resize(Some(Seed::ResizeIgnoresScale)),
        "after a move to scale 2",
    );
}

// 9. A panic in the game.

fn panic(seed: Option<Seed>) -> Check {
    let (events, rx) = mpsc::channel();
    let args = DriftArgs {
        panic_at: 3,
        ..DriftArgs::default()
    };
    let mut world = world(args, 1.0, seed, &Count::default())?;
    let first = world.run_by(rx, Simulated::new(Duration::from_secs(2), vec![]));
    let mut side = Side::new(events, None, exact_game_native::shared::<()>(), ());
    let Note::Stopped(message) = &first else {
        return Err(format!("the world closed: {first:?}"));
    };
    ensure!(
        message.contains("fixture panic at tick 3"),
        "the note is {message:?}"
    );
    let (title, exit) = side.note(&first);
    ensure!(
        title.is_some_and(|t| t.contains("fixture panic at tick 3")) && !exit,
        "the window was not told once"
    );
    side.forward(Event::Redraw);
    ensure!(
        side.close(),
        "the event side did not answer a close after the world stopped"
    );
    Ok(())
}

#[test]
fn nine_a_panic_in_the_game_stops_the_world_once_and_a_close_is_answered() {
    panic(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_nine_a_world_that_keeps_ticking_after_a_panic_is_refused() {
    refused(panic(Some(Seed::PanicKeepsTicking)), "the world closed");
}

// 10. Save and load across a restart.

const BEFORE: &str = "5 key KeyD down\n12 key KeyD up\n";
const AFTER: &str = "35 key KeyA down\n41 key KeyA up\n";
/// The fixture with its left mouse button bound to `right`, a pad's south button
/// to `gust` and its left stick to `steer`.
fn drift_with_button() -> exact_game_native::Options<Drift> {
    let mut options = drift(DriftArgs::default());
    let bindings = options
        .bindings
        .as_mut()
        .expect("the fixture states bindings");
    let player = exact_game_core::Player(0);
    bindings.bind_action(player, "right", "MouseLeft").unwrap();
    bindings
        .bind_action(player, "gust", "GamepadSouth")
        .unwrap();
    let axis = exact_game_input::AxisConfig::new(0.25, 1.0).unwrap();
    bindings
        .bind_axis(player, "steer", "GamepadLeftStick", axis)
        .unwrap();
    options
}

fn continues(seed: Option<Seed>) -> Check {
    let (before, after) = (BEFORE, AFTER);
    let (first, second, whole, save) = (
        scratch("a.txt"),
        scratch("b.txt"),
        scratch("ab.txt"),
        scratch("30.save"),
    );
    std::fs::write(&first, before).unwrap();
    std::fs::write(&second, after).unwrap();
    std::fs::write(&whole, format!("{before}{after}")).unwrap();
    let options = drift_with_button();
    let script = |path: &std::path::PathBuf| Some(path.clone());
    let command = exact_game_native::Command {
        input: script(&first),
        save: Some(save.clone()),
        seed,
        ..held(30)
    };
    let (mut world, drawn) = held::run(&options, &command)?;
    held::write(&command, &mut world, &drawn)?;
    ensure!(
        std::fs::read(&save).unwrap() == world.session.save()?,
        "the path save includes host data"
    );
    for end in [45, 60] {
        let command = exact_game_native::Command {
            input: script(&second),
            load: Some(save.clone()),
            seed,
            ..held(end - 30)
        };
        let (_, resumed) = held::run(&options, &command)?;
        let (_, unbroken) = held::run(
            &options,
            &exact_game_native::Command {
                input: script(&whole),
                ..held(end)
            },
        )?;
        ensure!(
            resumed.hash == unbroken.hash,
            "after {before:?} and a load, tick {end} hashes {:016x}; a run that never stopped hashes {:016x}",
            resumed.hash,
            unbroken.hash
        );
    }
    Ok(())
}

#[test]
fn ten_a_save_loaded_by_another_run_continues_with_an_unbroken_runs_hashes() {
    continues(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ten_a_load_that_starts_over_is_refused() {
    // Started over at tick 0, the continued run hashes otherwise or finds its
    // script's ticks past its end: either refuses it.
    refused(continues(Some(Seed::LoadStartsOver)), "tick");
}

#[cfg(debug_assertions)]
/// Writes a save at `ticks` of `script`; returns the save's path.
fn saved(script: &str, ticks: u64, seed: Option<Seed>) -> Result<std::path::PathBuf, String> {
    let (input, save) = (scratch("r.txt"), scratch("r.save"));
    std::fs::write(&input, script).unwrap();
    let command = exact_game_native::Command {
        input: Some(input),
        save: Some(save.clone()),
        seed,
        ..held(ticks)
    };
    let (mut world, drawn) = held::run(&drift_with_button(), &command)?;
    held::write(&command, &mut world, &drawn)?;
    Ok(save)
}

#[cfg(debug_assertions)]
fn interrupted_path_save(seed: Option<DirectorySeed>) -> Check {
    let options = drift_with_button();
    for stop in [Step::FileFlush, Step::Rename, Step::DirectoryFlush] {
        let save = saved("", 30, None)?;
        let old = held::run(
            &options,
            &exact_game_native::Command {
                load: Some(save.clone()),
                ..held(0)
            },
        )?
        .1
        .hash;
        let command = exact_game_native::Command {
            save: Some(save.clone()),
            ..held(31)
        };
        let (mut world, drawn) = held::run(&options, &command)?;
        let new = drawn.hash;
        let _ = held::write_seeded(&command, &mut world, &drawn, seed, Some(stop));
        let loaded = held::run(
            &options,
            &exact_game_native::Command {
                load: Some(save),
                ..held(0)
            },
        )
        .map_err(|e| format!("a stop at {stop:?} loaded neither whole generation: {e}"))?
        .1
        .hash;
        ensure!(
            loaded == old || loaded == new,
            "a stop at {stop:?} loaded neither whole generation"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn an_interrupted_path_save_preserves_a_whole_generation_at_each_boundary() {
    interrupted_path_save(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_in_place_path_save_is_refused() {
    refused(
        interrupted_path_save(Some(DirectorySeed::WriteInPlace)),
        "loaded neither whole generation",
    );
}

#[cfg(debug_assertions)]
fn committed_path_save(seed: DirectorySeed) -> Check {
    let options = drift_with_button();
    let save = saved("", 30, None)?;
    let command = exact_game_native::Command {
        save: Some(save.clone()),
        ..held(31)
    };
    let (mut world, drawn) = held::run(&options, &command)?;
    let expected = drawn.hash;
    let result = held::write_seeded(&command, &mut world, &drawn, Some(seed), None);
    ensure!(
        result.is_ok(),
        "the directory open failed after rename and the save in place was refused: {result:?}"
    );
    let loaded = held::run(
        &options,
        &exact_game_native::Command {
            load: Some(save),
            ..held(0)
        },
    )?
    .1
    .hash;
    ensure!(loaded == expected, "the committed envelope did not load");
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_path_save_committed_before_directory_open_failure_succeeds() {
    committed_path_save(DirectorySeed::DirectoryOpenFails).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_directory_open_failure_returned_after_rename_is_refused() {
    refused(
        committed_path_save(DirectorySeed::DirectoryOpenFailureReturned),
        "save in place was refused",
    );
}

#[test]
fn ten_the_example_continues_across_a_process_restart() {
    examples_continue(BEFORE, AFTER);
}

fn examples_continue(before: &str, after: &str) {
    let (first, second, whole, save) = (
        scratch("pa.txt"),
        scratch("pb.txt"),
        scratch("pab.txt"),
        scratch("p30.save"),
    );
    std::fs::write(&first, before).unwrap();
    std::fs::write(&second, after).unwrap();
    std::fs::write(&whole, format!("{before}{after}")).unwrap();
    let path = |p: &std::path::PathBuf| p.to_str().unwrap().to_string();
    run_example(
        "drift",
        &[
            "--held",
            "--ticks",
            "30",
            "--input",
            &path(&first),
            "--save",
            &path(&save),
        ],
    );
    let resumed = run_example(
        "drift",
        &[
            "--held",
            "--ticks",
            "30",
            "--load",
            &path(&save),
            "--input",
            &path(&second),
            "--hash",
        ],
    );
    let unbroken = run_example(
        "drift",
        &[
            "--held",
            "--ticks",
            "60",
            "--input",
            &path(&whole),
            "--hash",
        ],
    );
    assert_eq!(resumed, unbroken);
}

// 3. A start carries the game's identity, its saves carry it, and a load checks it.

fn identity(seed: Option<Seed>) -> Check {
    let ours = Identity {
        logic: 7,
        content: 11,
    };
    let start = |identity| {
        let start = Start::<Drift>::new(identity, DriftArgs::default());
        start
            .seed(exact_game_drift::SEED)
            .producers(drift_producers)
    };
    let mut session = start(ours).session(seed)?;
    session.advance(3)?;
    let save = session.save()?;
    let carried = Sim::inspect(&save).map_err(|e| e.to_string())?.identity;
    ensure!(
        carried == ours,
        "the save carries {carried:?}, not {ours:?}"
    );
    let mut same = start(ours).session(seed)?;
    same.load(&save)?;
    let other = Identity {
        logic: 7,
        content: 12,
    };
    let mut another = start(other).session(seed)?;
    let refusal = another.load(&save).err();
    ensure!(
        refusal
            .as_ref()
            .is_some_and(|e| e.sentence.contains("fix: load a save this game wrote")),
        "a save of other content loaded: {refusal:?}"
    );
    Ok(())
}

#[test]
fn three_a_start_carries_the_games_identity_and_a_load_checks_it() {
    identity(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_start_that_drops_the_identity_is_refused() {
    refused(identity(Some(Seed::IdentityDropped)), "the save carries");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_three_a_load_that_ignores_the_identity_is_refused() {
    refused(
        identity(Some(Seed::LoadAnyIdentity)),
        "other content loaded",
    );
}

// 5 (of the fixes). A paused held run ends with a refusal that says how to resume.

fn paused(seed: Option<Seed>) -> Check {
    let command = exact_game_native::Command { seed, ..held(1) };
    let ended = held::run(&lantern_with(true), &command).map(drop);
    let refusal = ended.err().unwrap_or_default();
    ensure!(
        refusal.contains("is paused at tick 0") && refusal.contains("`0 args "),
        "a paused held run asked for a tick ended with {refusal:?}"
    );
    Ok(())
}

#[test]
fn a_paused_held_run_is_refused_with_how_to_resume_it() {
    paused(None).unwrap();
    // The fix the refusal names resumes it.
    let start = held::script("0 args 00").unwrap();
    assert_eq!(start[0].1, held::Line::Args(vec![0]));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_paused_run_that_ends_quietly_is_refused() {
    refused(paused(Some(Seed::PausedEndsQuietly)), "ended with \"\"");
}

// 6 (of the fixes). A size applies before the pointer events that follow it,
// live as held.

fn size_then_pointer(seed: Option<Seed>) -> Check {
    let count = Count::default();
    let rest = DriftArgs {
        rest: true,
        ..DriftArgs::default()
    };
    let mut world = world(rest, 1.0, seed, &count)?;
    let mut now = Duration::ZERO;
    settle(&mut world, &mut now)?;
    let start = world.sim().tick().0;
    let script = scratch("size-pointer.txt");
    let text = format!("{start} size 544x544 2\n{start} pointer 200 100 down\n");
    std::fs::write(&script, &text).unwrap();
    world.apply(Event::Size([1088, 1088], 2.0))?;
    world.apply(Event::Pointer([200.0, 100.0], PointerPhase::Down))?;
    one_tick(&mut world, &mut now)?;
    let live = world.sim().world().resource::<Receipt>().pointer;
    let command = exact_game_native::Command {
        input: Some(script),
        seed,
        ..held(start + 1)
    };
    let (held, _) = held::run(&drift(rest), &command)?;
    let held = held.sim().world().resource::<Receipt>().pointer;
    ensure!(
        live == [6400, 3200] && held == live,
        "a press at (200, 100) pixels after a size at scale 2 records {live:?} live and {held:?} held, not [6400, 3200]"
    );
    Ok(())
}

#[test]
fn a_size_applies_before_the_pointer_events_after_it_live_as_held() {
    size_then_pointer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pointer_read_before_the_size_is_refused() {
    refused(
        size_then_pointer(Some(Seed::PointerBeforeSize)),
        "records [12800, 6400] live",
    );
}

// 7 (of the fixes). Pointer positions are the web host's to the unit, outside
// the view too.

/// Positions in pixels at a scale, and the sixty-fourths of a point the web host
/// records for them: `Math.round(points * 64)`, a half toward positive infinity.
const POSITIONS: [(f64, [f64; 2], [i32; 2]); 8] = [
    (1.0, [-1.0 / 128.0, -3.0 / 128.0], [0, -1]),
    (1.0, [1.0 / 128.0, 3.0 / 128.0], [1, 2]),
    (1.0, [-1.0, -200.25], [-64, -12816]),
    (1.0, [-5.0 / 128.0, 5.0 / 128.0], [-2, 3]),
    (1.0, [600.0, 10.0 / 64.0], [38400, 10]),
    (2.0, [-1.0 / 64.0, 3.0 / 64.0], [0, 2]),
    (2.0, [-3.0 / 64.0, -2.0], [-1, -64]),
    (2.0, [1200.5, -0.5], [38416, -16]),
];

fn positions(seed: Option<Seed>) -> Check {
    for (scale, [x, y], want) in POSITIONS {
        let count = Count::default();
        let rest = DriftArgs {
            rest: true,
            ..DriftArgs::default()
        };
        let mut world = world(rest, scale as f32, seed, &count)?;
        let mut now = Duration::ZERO;
        settle(&mut world, &mut now)?;
        world.apply(Event::Pointer([x, y], PointerPhase::Down))?;
        one_tick(&mut world, &mut now)?;
        let live = world.sim().world().resource::<Receipt>().pointer;
        let script = scratch("position.txt");
        let size = format!("0 size {}x{} {scale}", 544.0 / scale, 544.0 / scale);
        std::fs::write(&script, format!("{size}\n0 pointer {x} {y} down\n")).unwrap();
        let command = exact_game_native::Command {
            input: Some(script),
            seed,
            ..held(1)
        };
        let (held, _) = held::run(&drift(rest), &command)?;
        let held = held.sim().world().resource::<Receipt>().pointer;
        ensure!(
            live == want && held == want,
            "at scale {scale} a pointer at ({x}, {y}) pixels records {live:?} live and {held:?} held, not {want:?}"
        );
    }
    Ok(())
}

#[test]
fn pointer_positions_are_the_web_hosts_to_the_unit_outside_the_view_too() {
    positions(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_half_rounded_away_from_zero_is_refused() {
    refused(positions(Some(Seed::PointerRoundsAway)), "not [0, -1]");
}

#[test]
fn the_command_line_and_the_script_refuse_what_they_cannot_read() {
    let parse =
        |args: &[&str]| exact_game_native::Command::parse(args.iter().map(|a| a.to_string()));
    assert!(parse(&["--held", "--ticks", "60", "--size", "400x300", "--scale", "2"]).is_ok());
    assert!(parse(&["--ticks", "60"])
        .unwrap_err()
        .contains("add --held"));
    assert!(parse(&["--bogus"])
        .unwrap_err()
        .contains("is not an option"));
    assert!(parse(&["--size", "400"])
        .unwrap_err()
        .contains("needs a value"));
    assert!(held::script("3 key KeyW sideways")
        .unwrap_err()
        .contains("line 1"));
    assert!(held::script("9 draw 1\n3 draw 1")
        .unwrap_err()
        .contains("order lines by tick"));
    let script = held::script("# a comment\n0 size 200x100 2\n4 pointer 10 20 down # pixels\n5 focus lost\n6 button MouseLeft up").unwrap();
    assert_eq!(script.len(), 4);
    assert_eq!(
        script[0],
        (0, held::Line::Event(Event::Size([400, 200], 2.0)))
    );
}

/// A display whose device compiles no source: it keeps each frame it is shown and
/// the manifest it was given.
/// What the display was shown, and the manifest it was given.
type Held = (Vec<exact_gpu_device::Frame>, Option<Vec<u8>>);

#[derive(Clone, Default)]
struct Keyed(std::sync::Arc<std::sync::Mutex<Held>>);

impl exact_game_native::Display for Keyed {
    fn show(
        &mut self,
        frame: exact_gpu_device::Frame,
        _: bool,
    ) -> Result<exact_game_native::Shown, String> {
        self.0.lock().unwrap().0.push(frame);
        Ok(exact_game_native::Shown::Done(None))
    }
    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }
    fn paced(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "a device that compiles no source".into()
    }
    fn compiles_source(&self) -> bool {
        false
    }
    fn register_shaders(&mut self, manifest: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().1 = Some(manifest.to_vec());
        Ok(())
    }
}

/// A world whose device compiles no source is refused with the fix until it is
/// given the game's bundle; with it, the device holds the bundle's manifest and
/// every module a frame makes is made by key (LLP 1187 D3).
#[test]
fn a_device_that_compiles_no_source_is_sent_keys() -> Check {
    let bundle = drift_bundle(None, b"manifest");
    let options = drift(DriftArgs::default());
    let mut session = options
        .start
        .clone()
        .shaders(bundle.clone())
        .session(None)?;
    session.attach(VIEW, [64.0; 2], 1.0)?;
    let keyed = Keyed::default();
    let mut world = World::new(session, options.bindings, Box::new(keyed.clone()))?;
    let refusal = world.shaders(None).unwrap_err();
    ensure!(refusal.contains("Start::shaders"), "{refusal}");
    world.shaders(Some(&bundle))?;
    world.draw(1.0, false, &mut |_| ())?;
    let held = keyed.0.lock().unwrap();
    ensure!(
        held.1.as_deref() == Some(b"manifest".as_slice()),
        "{:?}",
        held.1
    );
    let commands = held.0.iter().flat_map(|f| &f.commands);
    let (mut texts, mut baked) = (0, 0);
    for c in commands {
        match c {
            exact_gpu_device::Command::CreateShaderModule(..) => texts += 1,
            exact_gpu_device::Command::CreateBakedShaderModule(..) => baked += 1,
            _ => (),
        }
    }
    ensure!((texts, baked) == (0, 2), "{texts} texts and {baked} keys");
    Ok(())
}

/// A display whose device compiles no source and refuses the next manifest it is
/// given when told to: what it was shown, and each manifest it registered.
/// What a picky display was shown, each manifest it registered, and whether it
/// refuses the next.
type Seen = (Vec<exact_gpu_device::Frame>, Vec<Vec<u8>>, bool);

#[derive(Clone, Default)]
struct Picky(std::sync::Arc<std::sync::Mutex<Seen>>);

impl exact_game_native::Display for Picky {
    fn show(
        &mut self,
        frame: exact_gpu_device::Frame,
        _: bool,
    ) -> Result<exact_game_native::Shown, String> {
        self.0.lock().unwrap().0.push(frame);
        Ok(exact_game_native::Shown::Done(None))
    }
    fn resize(&mut self, _: [u32; 2]) -> Result<(), String> {
        Ok(())
    }
    fn paced(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "a device that compiles no source and may refuse a manifest".into()
    }
    fn compiles_source(&self) -> bool {
        false
    }
    fn register_shaders(&mut self, manifest: &[u8]) -> Result<(), String> {
        let mut held = self.0.lock().unwrap();
        if std::mem::take(&mut held.2) {
            return Err("the device refuses this manifest".into());
        }
        held.1.push(manifest.to_vec());
        Ok(())
    }
}

/// The drift fixture's bundle: its table, with these checks' keys, then `manifest`.
fn drift_bundle(drop: Option<&str>, manifest: &[u8]) -> Vec<u8> {
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.record_selections().unwrap();
    drift_producers(&mut renderer);
    let keys = renderer.shader_table(exact_game_render_core::text_key);
    let mut keys = keys.unwrap();
    keys.0.retain(|s, _| Some(s.name.as_str()) != drop);
    [keys.encode(), manifest.to_vec()].concat()
}

fn picky_world() -> Result<(World, Picky), String> {
    let options = drift(DriftArgs::default());
    let start = options.start.clone().shaders(drift_bundle(None, b"whole"));
    let mut session = start.session(None)?;
    session.attach(VIEW, [64.0; 2], 1.0)?;
    let picky = Picky::default();
    let world = World::new(session, options.bindings, Box::new(picky.clone()))?;
    Ok((world, picky))
}

/// Texts and keys the frames shown so far created modules from.
fn created(picky: &Picky) -> (usize, usize) {
    let held = picky.0.lock().unwrap();
    let (mut texts, mut keys) = (0, 0);
    for c in held.0.iter().flat_map(|f| &f.commands) {
        match c {
            exact_gpu_device::Command::CreateShaderModule(..) => texts += 1,
            exact_gpu_device::Command::CreateBakedShaderModule(..) => keys += 1,
            _ => (),
        }
    }
    (texts, keys)
}

/// A bundle whose table the session refuses leaves the device without its
/// manifest, and a corrected bundle is then taken (LLP 1187 D3).
#[test]
fn a_bundle_the_session_refuses_leaves_the_device_as_it_was() -> Check {
    let (mut world, picky) = picky_world()?;
    let refusal = world.shaders(Some(&drift_bundle(Some("sprites"), b"short")));
    ensure!(
        refusal.as_ref().is_err_and(|e| e.starts_with("sprites [")),
        "{refusal:?}"
    );
    let registered = picky.0.lock().unwrap().1.len();
    ensure!(
        registered == 0,
        "the device registered {registered} manifests"
    );
    world.shaders(Some(&drift_bundle(None, b"whole")))?;
    world.draw(1.0, false, &mut |_| ())?;
    ensure!(
        picky.0.lock().unwrap().1 == [b"whole".to_vec()],
        "registered"
    );
    ensure!(created(&picky) == (0, 2), "{:?}", created(&picky));
    Ok(())
}

/// A manifest the device refuses leaves the session without keys, and a retry
/// the device accepts installs them.
#[test]
fn a_manifest_the_device_refuses_leaves_the_session_as_it_was() -> Check {
    let (mut world, picky) = picky_world()?;
    picky.0.lock().unwrap().2 = true;
    let refusal = world.shaders(Some(&drift_bundle(None, b"whole")));
    ensure!(
        refusal
            .as_ref()
            .is_err_and(|e| e.contains("refuses this manifest")),
        "{refusal:?}"
    );
    world.shaders(Some(&drift_bundle(None, b"whole")))?;
    world.draw(1.0, false, &mut |_| ())?;
    ensure!(created(&picky) == (0, 2), "{:?}", created(&picky));
    Ok(())
}
