//! Saves a build of `main` wrote, continued here tick by tick. Each fixture
//! holds the save at a boundary with a pending kinematic move, then for 120
//! ticks the uncompressed save digest and the digest of every placement. A
//! scene's same-typed fields hold distinct values (two dampings, gravity
//! scale, friction, restitution), so a reader that exchanged their meanings
//! moves the bodies otherwise, which the placement digests show even where
//! the saved bytes cannot.
use crate::common::*;
use exact_game_data::Hasher;

pub(crate) const TICKS: usize = 120;

/// A body whose same-typed fields all differ.
pub(crate) fn distinct(w: &mut World, x: f32, y: f32, shape: BodyShape, salt: f32) -> Entity {
    let mut def = BodyDef::new(
        Motion::Dynamic,
        Pose {
            translation: Vec3::new(x, y, 0.),
            ..Pose::IDENTITY
        },
    );
    def.gravity_scale = 0.8 + salt;
    def.linear_damping = 0.3 + salt;
    def.angular_damping = 0.7 + salt;
    def.material = Material {
        friction: 0.4 + salt,
        restitution: 0.25 + salt,
    };
    spawn_body(w, def, &[shape]).unwrap()
}

/// The earlier scene: a box and a ball on a floor and a kinematic block with
/// a move pending at the boundary.
pub(crate) fn scene_boundary() -> Sim {
    let mut sim = scene();
    let mover = sim.edit(|w| {
        floor(w);
        distinct(w, -1., 0.53, BodyShape::new(block(0.5, 0.5)), 0.);
        let ball = distinct(w, -0.1, 2., BodyShape::new(circle(0.2)), 0.05);
        velocity(w, ball, -0.5, -4.);
        body(w, 2., 0.2, MotionKind::KINEMATIC, block(0.4, 0.2))
    });
    sim.step(12);
    sim.edit(|w| {
        let mut pose = w.require::<Transform>(mover).0;
        pose.translation.x += 0.25;
        move_kinematic(w, mover, KinematicMotion::Pose(pose)).unwrap();
    });
    sim
}

pub(crate) fn save_digest(sim: &Sim) -> u64 {
    let mut hash = Hasher::new();
    hash.bytes(&sim.save_uncompressed());
    hash.finish()
}

/// Every placement in entity order.
pub(crate) fn placement_digest(sim: &Sim) -> u64 {
    let mut hash = Hasher::new();
    sim.world().query::<&Transform>().for_each_entity(|e, t| {
        hash.u64(u64::from(EntityKey::from_entity(e).index));
        let p = t.0;
        for x in [p.translation.x, p.translation.y, p.translation.z] {
            hash.u64(u64::from(x.to_bits()));
        }
        for x in [p.rotation.x, p.rotation.y, p.rotation.z, p.rotation.w] {
            hash.u64(u64::from(x.to_bits()));
        }
    });
    hash.finish()
}

/// Prints a fixture from the build that runs it.
pub(crate) fn record(mut sim: Sim) {
    for chunk in sim.save_uncompressed().chunks(32) {
        let hex: String = chunk.iter().map(|b| format!("{b:02x}")).collect();
        println!("save {hex}");
    }
    for _ in 0..TICKS {
        sim.step(1);
        println!(
            "tick {:016x} {:016x}",
            save_digest(&sim),
            placement_digest(&sim)
        );
    }
}

pub(crate) struct Fixture {
    pub save: Vec<u8>,
    pub ticks: Vec<(u64, u64)>,
}

pub(crate) fn parse(text: &str) -> Fixture {
    let mut save = Vec::new();
    let mut ticks = Vec::new();
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let mut words = line.split(' ');
        match words.next() {
            Some("save") => {
                let hex = words.next().expect("save bytes");
                for pair in hex.as_bytes().chunks(2) {
                    let pair = std::str::from_utf8(pair).unwrap();
                    save.push(u8::from_str_radix(pair, 16).unwrap());
                }
            }
            Some("tick") => {
                let mut next = || u64::from_str_radix(words.next().unwrap(), 16).unwrap();
                ticks.push((next(), next()));
            }
            _ => panic!("fixture row {line:?}"),
        }
    }
    assert_eq!(ticks.len(), TICKS);
    Fixture { save, ticks }
}

/// The live scene writes the fixture's bytes, the loaded save writes them
/// again, and both continue as the earlier build did. `edit` runs on the
/// loaded world before its first tick, as a seed; with an edit only the
/// loaded placements are compared, since the edit is in its saved rows.
/// Returns the first tick that differs and which world differed.
pub(crate) fn first_divergence(
    fixture: &Fixture,
    mut live: Sim,
    edit: Option<fn(&mut World)>,
) -> Option<(usize, &'static str)> {
    assert_eq!(
        live.save_uncompressed(),
        fixture.save,
        "this build writes the earlier bytes"
    );
    let compact = exact_game_core::compact_save(&fixture.save).unwrap();
    assert_eq!(live.save(), compact, "compact encoding of the earlier save");
    let mut loaded = Sim::load::<Scene>(&fixture.save).unwrap();
    assert_eq!(loaded.save(), compact, "compact encoding after loading");
    assert_eq!(
        loaded.save_uncompressed(),
        fixture.save,
        "and writes them again after a load"
    );
    if let Some(edit) = edit {
        loaded.edit(edit);
    }
    for (tick, &(save, placements)) in fixture.ticks.iter().enumerate() {
        loaded.step(1);
        live.step(1);
        let tick = tick + 1;
        if placement_digest(&loaded) != placements {
            return Some((tick, "loaded"));
        }
        if edit.is_none() && save_digest(&loaded) != save {
            return Some((tick, "loaded save"));
        }
        if placement_digest(&live) != placements || save_digest(&live) != save {
            return Some((tick, "live"));
        }
    }
    None
}

#[test]
#[ignore = "prints the fixture from the build that runs it"]
fn record_scene() {
    record(scene_boundary());
}

/// Both the live scene and its saved boundary produce every pinned tick.
pub(crate) fn check_scene(current: Option<(usize, &str)>) {
    let mut fixture = parse(crate::SCENE);
    if let Some((first, observations)) = current {
        assert_eq!(
            first_divergence(&fixture, scene_boundary(), None),
            Some((first, "loaded")),
            "the rolling contact first changes the saved placement at this tick"
        );
        let rolling = parse(observations);
        assert_eq!(rolling.ticks[..first - 1], fixture.ticks[..first - 1]);
        fixture.ticks = rolling.ticks;
    }
    assert_eq!(first_divergence(&fixture, scene_boundary(), None), None);
}

/// A reader that took each body's angular damping for its linear damping,
/// and the reverse, reads the same bytes and moves the bodies otherwise.
#[test]
fn a_reader_exchanging_two_dampings_is_refused() {
    let mut fixture = parse(crate::SCENE);
    if let Some(text) = crate::CURRENT {
        fixture.ticks = parse(text).ticks;
    }
    assert_eq!(first_divergence(&fixture, scene_boundary(), None), None);
    let found = first_divergence(&fixture, scene_boundary(), Some(crate::exchange_dampings));
    println!("exchanged dampings diverge at {found:?}");
    assert_eq!(found, Some((1, "loaded")));
}
