use exact_game_core::{Identity, Player};
use exact_game_durable::Store;
use exact_game_native::{held, Bindings, Command, DirectoryStore, Event, Options, Start};
use exact_game_web_fixture::{Args, Drift, IDENTITY};
use std::path::{Path, PathBuf};

struct Directory(PathBuf);
impl Directory {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-game-kept-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rebound() -> Bindings {
    let mut bindings = Bindings::new();
    bindings.bind_action(Player(0), "right", "KeyD").unwrap();
    bindings
}

fn options(path: &Path) -> Options<Drift> {
    options_for(path, IDENTITY)
}

fn options_for(path: &Path, identity: Identity) -> Options<Drift> {
    Options {
        title: "kept",
        start: Start::new(identity, Args::default()).store(path),
        bindings: Some(exact_game_drift::bindings()),
        size: [64.0; 2],
    }
}

fn store(path: &Path) -> DirectoryStore {
    DirectoryStore::open(path).unwrap()
}

#[test]
fn timed_input_refuses_a_store_before_restore_can_change_it() {
    use exact_game_native::{spawn, Note};
    use std::sync::mpsc;

    let directory = Directory::new("timed");
    // Restoring an unreadable save would discard it.
    store(&directory.0).put("whole-save", b"truncated").unwrap();
    let input = directory.0.join("input");
    std::fs::write(&input, "0 key KeyD down").unwrap();
    let command = Command {
        seconds: Some(1.0),
        input: Some(input),
        ..Command::default()
    };
    let (events, rx) = mpsc::channel();
    let (notes, result) = mpsc::channel();
    events.send(Event::Close).unwrap();
    let display = |_| Ok(Box::new(()) as Box<dyn exact_game_native::Display>);
    let tell = move |note| notes.send(note).unwrap();
    let world = spawn(options(&directory.0), &command, display, rx, None, tell).unwrap();
    world.join().unwrap();
    let saved = store(&directory.0).get("whole-save").unwrap();
    assert_eq!(saved.as_deref(), Some(b"truncated".as_slice()));
    let note = result.recv().unwrap();
    assert!(
        matches!(&note, Note::Stopped(why) if why.contains("persistent save")),
        "{note:?}"
    );
}

#[test]
fn a_new_host_opens_the_world_and_settings_with_no_key_held() {
    let directory = Directory::new("survives");
    let command = Command {
        held: true,
        ticks: 2,
        ..Command::default()
    };
    let (hash, save) = {
        let (mut world, _) = held::run(&options(&directory.0), &command).unwrap();
        world.apply(Event::Rebind(rebound())).unwrap();
        world.apply(Event::Key("KeyD".into(), true)).unwrap();
        world.volume(7, 425).unwrap();
        let pair = (world.session.hash().unwrap(), world.session.save().unwrap());
        world.persist().unwrap();
        pair
    };
    assert_eq!(
        DirectoryStore::open(&directory.0).unwrap().names().unwrap(),
        ["whole-save"]
    );
    let (mut world, _) = held::run(
        &options(&directory.0),
        &Command {
            held: true,
            ..Command::default()
        },
    )
    .unwrap();
    assert_eq!(world.session.hash().unwrap(), hash);
    assert_eq!(world.session.save().unwrap(), save);
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 425);
    assert!(!world
        .held()
        .iter()
        .any(|held| matches!(held, exact_game_native::Held::Key(code) if code == "KeyD")));
}

/// A new host opens the kept world with its named action released.
#[test]
fn a_hosted_action_needs_a_press_from_the_new_host() {
    let directory = Directory::new("hosted");
    let name = "open inventory";
    let hash = {
        let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
        let action = exact_game_session::DeviceEvent::Action(name.into(), true);
        world.session.device(action).unwrap();
        world.persist().unwrap();
        world.session.hash().unwrap()
    };
    let command = Command {
        held: true,
        ..Command::default()
    };
    let (mut world, _) = held::run(&options(&directory.0), &command).unwrap();
    assert_eq!(world.session.hash().unwrap(), hash);
    assert_eq!(store(&directory.0).names().unwrap(), ["whole-save"]);
    assert!(!world
        .held()
        .iter()
        .any(|held| matches!(held, exact_game_native::Held::Action(held) if held == name)));
}

#[test]
fn a_setting_changed_after_a_keep_survives_with_the_kept_world() {
    settings_after_keep(false);
}

fn settings_after_keep(capture: bool) {
    let directory = Directory::new(if capture {
        "captured-setting"
    } else {
        "settings-after-keep"
    });
    let command = Command {
        held: true,
        ticks: 2,
        ..Command::default()
    };
    let (save, hash) = {
        let (mut world, _) = held::run(&options(&directory.0), &command).unwrap();
        world.persist().unwrap();
        let kept = (world.session.save().unwrap(), world.session.hash().unwrap());
        world.session.advance(1).unwrap();
        world.apply(Event::Rebind(rebound())).unwrap();
        world.volume(7, 725).unwrap();
        if capture {
            world.persist().unwrap();
        }
        kept
    };
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.session.save().unwrap(), save);
    assert_eq!(world.session.hash().unwrap(), hash);
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 725);
}

#[test]
fn a_truncated_save_is_dropped_and_a_fresh_game_starts() {
    let directory = Directory::new("truncated");
    store(&directory.0).put("whole-save", &[1, 2]).unwrap();
    held::run(&options(&directory.0), &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
}

#[test]
fn another_identity_is_dropped_and_a_fresh_game_starts() {
    let directory = Directory::new("identity");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.persist().unwrap();
    drop(world);
    let other = Identity {
        logic: IDENTITY.logic.wrapping_add(1),
        ..IDENTITY
    };
    held::run(&options_for(&directory.0, other), &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
}

#[test]
fn malformed_embedded_settings_are_dropped_and_defaults_start() {
    let directory = Directory::new("settings");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.persist().unwrap();
    drop(world);
    let mut storage = store(&directory.0);
    let mut blob = storage.get("whole-save").unwrap().unwrap();
    let save_len = u64::from_le_bytes(blob[9..17].try_into().unwrap()) as usize;
    blob[25 + save_len] = 0xff;
    storage.put("whole-save", &blob).unwrap();
    held::run(&options(&directory.0), &Command::default()).unwrap();
    assert!(store(&directory.0).names().unwrap().is_empty());
}

#[test]
fn settings_without_a_keep_relaunch_at_a_fresh_world() {
    let directory = Directory::new("settings-only");
    let (mut world, _) = held::run(
        &options(&directory.0),
        &Command {
            ticks: 3,
            ..Command::default()
        },
    )
    .unwrap();
    world.apply(Event::Rebind(rebound())).unwrap();
    world.volume(7, 725).unwrap();
    drop(world);
    let (world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 0);
    assert_eq!(
        world.session.settings().bindings().unwrap().to_text(),
        rebound().to_text()
    );
    assert_eq!(world.session.settings().volumes()[0].level, 725);
}

#[test]
fn successive_keeps_and_settings_preserve_the_last_keep() {
    let directory = Directory::new("successive");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.session.advance(2).unwrap();
    world.persist().unwrap();
    world.session.advance(1).unwrap();
    world.persist().unwrap();
    world.session.advance(1).unwrap();
    world.volume(7, 725).unwrap();
    drop(world);
    let (world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(world.sim().tick().0, 3);
    assert_eq!(world.session.settings().volumes()[0].level, 725);
}

#[test]
fn forget_preserves_settings_and_later_settings_cannot_restore_the_world() {
    forgotten(false);
}

fn forgotten(retain: bool) {
    let directory = Directory::new(if retain {
        "retained-world"
    } else {
        "forgotten"
    });
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.session.advance(2).unwrap();
    world.volume(7, 425).unwrap();
    world.persist().unwrap();
    let cached = store(&directory.0).get("whole-save").unwrap().unwrap();
    world.forget().unwrap();
    let (fresh, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(fresh.sim().tick().0, 0);
    assert_eq!(fresh.session.settings().volumes()[0].level, 425);
    drop(fresh);
    world.volume(7, 725).unwrap();
    if retain {
        let mut storage = store(&directory.0);
        let latest = storage.get("whole-save").unwrap().unwrap();
        let save_len = u64::from_le_bytes(cached[9..17].try_into().unwrap()) as usize;
        let old_settings = u64::from_le_bytes(cached[17..25].try_into().unwrap()) as usize;
        let mut blob = cached[..17].to_vec();
        blob.extend_from_slice(&latest[17..25]);
        blob.extend_from_slice(&cached[25..25 + save_len]);
        blob.extend_from_slice(&latest[25..]);
        blob.extend_from_slice(&cached[25 + save_len + old_settings..]);
        storage.put("whole-save", &blob).unwrap();
    }
    drop(world);
    let (fresh, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    assert_eq!(fresh.sim().tick().0, 0);
    assert_eq!(fresh.session.settings().volumes()[0].level, 725);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_settings_capturing_the_current_world_are_refused() {
    assert!(std::panic::catch_unwind(|| settings_after_keep(true)).is_err());
}

#[test]
#[cfg(debug_assertions)]
fn seeded_settings_restoring_a_forgotten_world_are_refused() {
    assert!(std::panic::catch_unwind(|| forgotten(true)).is_err());
}

#[test]
fn a_new_window_starts_without_the_old_turn_or_wheel_fraction() {
    use exact_game_core::InputKind;
    let directory = Directory::new("pending-travel");
    let open = || {
        held::run(&options(&directory.0), &Command::default())
            .unwrap()
            .0
    };
    let mut live = open();
    let mut bindings = rebound();
    bindings
        .bind_axis(Player(0), "look", "PointerMotion", Default::default())
        .unwrap();
    bindings
        .bind_action(Player(0), "right", "WheelDown")
        .unwrap();
    live.apply(Event::Rebind(bindings)).unwrap();
    live.apply(Event::PointerLock(true)).unwrap();
    live.apply(Event::Wheel([0.0, 0.75])).unwrap();
    live.session.advance(1).unwrap();
    live.apply(Event::Motion([0.0625, -2.0])).unwrap();
    live.persist().unwrap();
    let mut loaded = open();

    loaded.apply(Event::PointerLock(true)).unwrap();
    for (world, continued) in [(&mut live, true), (&mut loaded, false)] {
        let _recording = world.sim().record_inputs();
        world.apply(Event::Wheel([0.0, 0.25])).unwrap();
        world.session.advance(1).unwrap();
        let queued = world.sim().inputs_queued(0).unwrap();
        assert_eq!(continued,queued.iter().any(
            |(_, e)| matches!(&e.kind, InputKind::Axis(n,v) if n == "look" && *v == [0.0625, 2.0])
        ));
        assert_eq!(
            continued,
            queued
                .iter()
                .any(|(_, e)| matches!(&e.kind, InputKind::Pressed(n) if n == "right"))
        );
    }
    assert_ne!(live.session.hash().unwrap(), loaded.session.hash().unwrap());
}

#[test]
fn volume_preserves_held_input_and_a_failed_write_keeps_the_last_level() {
    let directory = Directory::new("volume");
    let (mut world, _) = held::run(&options(&directory.0), &Command::default()).unwrap();
    world.apply(Event::Rebind(rebound())).unwrap();
    world.apply(Event::Key("KeyD".into(), true)).unwrap();
    let keys = world.held().to_vec();
    assert!(keys
        .iter()
        .any(|held| matches!(held, exact_game_native::Held::Key(code) if code == "KeyD")));
    let before = (world.session.hash().unwrap(), world.session.save().unwrap());
    world.volume(7, 350).unwrap();
    assert_eq!(world.held(), keys);
    assert_eq!(
        (world.session.hash().unwrap(), world.session.save().unwrap()),
        before
    );

    let mut storage = store(&directory.0);
    storage.put("whole-save", b"truncated").unwrap();
    assert!(world.volume(7, 0).is_err());
    assert_eq!(world.session.settings().volumes()[0].level, 350);
    assert_eq!(storage.get("whole-save").unwrap().unwrap(), b"truncated");
    assert_eq!(world.held(), keys);
}
