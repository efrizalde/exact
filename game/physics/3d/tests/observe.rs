//! What a host observes of each tick, printed for comparison between two builds:
//! the uncompressed save digest, the step report or the refusal and its reason, the
//! published events, and the store writes the step made in revision order. The
//! worlds reach the edges of binary32 and of admission. Run it in two trees and
//! compare the outputs line by line (`observe` in the physics hourly rows).
mod common;
use common::*;
use std::cell::RefCell;

thread_local! {
    static OUTCOME: RefCell<Option<String>> = const { RefCell::new(None) };
}

struct Observed;
impl Game for Observed {
    type Args = ();
    fn registration() -> Registration {
        register(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(limits()));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let outcome = match step(w) {
            Ok(report) => format!("{report:?}"),
            Err(e) => format!("refused {e:?}"),
        };
        OUTCOME.with(|o| *o.borrow_mut() = Some(outcome));
    }
}

fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

/// The writes of `C` after `before`, each at the revision of its latest mark.
fn writes<C: exact_game_core::Stored>(
    sim: &Sim,
    name: &str,
    before: u64,
    after: u64,
    out: &mut Vec<(u64, String)>,
) {
    use exact_game_core::Revision;
    let world = sim.world();
    let changed: Vec<Entity> = world.changed::<C>(Revision(before)).collect();
    for e in changed {
        let (mut low, mut high) = (before, after);
        // The mark is the least revision `r` for which `e` is not changed after `r`.
        while low < high {
            let mid = low + (high - low) / 2;
            if world.changed::<C>(Revision(mid)).any(|x| x == e) {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        out.push((low - before, format!("{name} {}:{}", e.index, e.generation)));
    }
}

/// Observe `ticks` ticks; print and return the lines, and how many ticks were
/// accepted.
fn observe(
    label: &str,
    sim: &mut Sim,
    ticks: u32,
    mut edit: impl FnMut(&mut World, u32),
) -> (Vec<String>, u32) {
    let (mut lines, mut accepted) = (Vec::new(), 0);
    for t in 0..ticks {
        sim.edit(|w| edit(w, t));
        let before = sim.world().revision().0;
        OUTCOME.with(|o| *o.borrow_mut() = None);
        sim.step(1);
        let after = sim.world().revision().0;
        let mut outcome = OUTCOME.with(|o| o.borrow_mut().take()).unwrap_or_default();
        accepted += u32::from(!outcome.starts_with("refused"));
        // A host reads the work counters and the indices' provenance through
        // the tools report; the tick read the rest.
        if let Some(open) = outcome
            .strip_prefix("StepReport")
            .and_then(|_| outcome.strip_suffix(" }"))
        {
            let tools = tool_report(sim);
            outcome = format!(
                "{open}, work: {:?}, indices: {:?} }}",
                tools.work, tools.indices
            );
        }
        let mut out = Vec::new();
        writes::<Transform>(sim, "pose", before, after, &mut out);
        writes::<Velocity3D>(sim, "velocity", before, after, &mut out);
        writes::<JointImpulse3D>(sim, "joint", before, after, &mut out);
        writes::<KinematicTarget>(sim, "target", before, after, &mut out);
        writes::<Forces3D>(sim, "forces", before, after, &mut out);
        out.sort();
        let world = sim.world();
        let events = format!(
            "{:?} {:?}",
            world.resource::<PublishedContacts>().0,
            *world.resource::<Impacts>()
        );
        lines.push(format!(
            "obs {label} {t} save={:016x} events={:016x} {outcome}",
            digest(&sim.save_uncompressed()),
            digest(events.as_bytes())
        ));
        let order: Vec<String> = out.into_iter().map(|(r, s)| format!("{r}={s}")).collect();
        lines.push(format!("obs {label} {t} writes {}", order.join(" ")));
    }
    for line in &lines[lines.len() - 2 * ticks as usize..] {
        println!("{line}");
    }
    (lines, accepted)
}

/// A world's authored rows.
type Build = Box<dyn Fn(&mut World)>;

/// A small deterministic generator.
struct Draw(u64);
impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.next() % items.len() as u64) as usize]
    }
    /// An ordinary value seven times in eight, an extreme one otherwise.
    fn mix<T: Copy>(&mut self, ordinary: &[T], extreme: &[T]) -> T {
        if self.next().is_multiple_of(8) {
            self.pick(extreme)
        } else {
            self.pick(ordinary)
        }
    }
}

const INVERSE: ([f32; 3], [f32; 6]) =
    ([0.5, 1., 2.], [1e-45, 1.2e-38, 1e-20, 1e20, 3e38, f32::MAX]);
const INERTIA: ([f32; 3], [f32; 5]) = ([0., 6., 6.], [1e-45, 1e-30, 1e30, 3e38, f32::MAX]);
const SPEED: ([f32; 4], [f32; 6]) = ([0., -0., 1., -1.], [1e-45, -1e-45, 1e30, -1e30, 1e19, 100.]);

fn moving(w: &mut World, e: Entity, d: &mut Draw) {
    let linear = [0; 3].map(|_| d.mix(&SPEED.0, &SPEED.1));
    let angular = [0; 3].map(|_| d.mix(&SPEED.0, &SPEED.1));
    set(
        w,
        e,
        Velocity3D {
            linear,
            angular,
            ..Default::default()
        },
    );
}

fn generated(w: &mut World, seed: u64) -> Vec<Entity> {
    let mut d = Draw(seed.wrapping_mul(0x9e3779b97f4a7c15) | 1);
    if d.next().is_multiple_of(2) {
        no_gravity(w);
    }
    let floor_kind = d.pick(&[0u8, 1]);
    let floor = body(
        w,
        0.,
        -0.5,
        floor_kind,
        Shape::Box {
            half: Vec3::new(50., 0.5, 50.),
        },
    );
    if floor_kind == 1 {
        moving(w, floor, &mut d);
    }
    let mut bodies = vec![floor];
    let n = 2 + d.next() % 10;
    for i in 0..n {
        let depth = d.pick(&[0., -0., 0.01, -0.01, 0.3]);
        let shape = match d.next() % 4 {
            0 => circle(0.5),
            1 => Shape::Capsule {
                radius: 0.25,
                half_height: 0.25,
            },
            _ => block(0.5, 0.5),
        };
        let column = (i % 3) as f32 * (1. - depth);
        let y = 0.5 - depth + (i / 3) as f32 * (1. - depth);
        let kind = d.pick(&[2u8, 2, 2, 2, 1, 0]);
        let e = body(w, column, y, kind, shape);
        let inv = d.mix(&INVERSE.0, &INVERSE.1);
        let inertia = d.mix(&INERTIA.0, &INERTIA.1);
        set(
            w,
            e,
            MassProps3D {
                inv_mass: inv,
                inv_inertia: [inertia, inertia, inertia, 0., 0., 0.],
                ..Default::default()
            },
        );
        w.insert(
            e,
            Material {
                friction: d.pick(&[0., 0.5, 1.]),
                restitution: d.pick(&[0., 0., 1.]),
            },
        );
        if d.next().is_multiple_of(5) {
            set(
                w,
                e,
                RigidBody3D {
                    motion_kind: kind,
                    ccd_mode: 1,
                    ..Default::default()
                },
            );
        }
        if d.next().is_multiple_of(2) {
            moving(w, e, &mut d);
        }
        if d.next().is_multiple_of(6) {
            let child = w.spawn((
                Transform(Pose {
                    translation: Vec3::new(0., 0., 0.75),
                    ..Pose::IDENTITY
                }),
                Collider::new(block(0.25, 0.25)),
            ));
            w.set_parent(child, Some(e)).unwrap();
        }
        bodies.push(e);
    }
    // Joints, created in the reverse of their endpoints' order.
    let joints = d.next() % 4;
    for k in (0..joints).rev() {
        let a = bodies[(1 + 2 * k as usize) % bodies.len()];
        let b = bodies[(2 + 2 * k as usize) % bodies.len()];
        if a == b {
            continue;
        }
        let e = w.spawn(());
        set(
            w,
            e,
            Joint3D {
                endpoints: [a, b].map(EntityKey::from_entity),
                rest_length: d.pick(&[0., 0.5, 2.]),
                hertz: d.pick(&[0., 5.]),
                damping_ratio: 1.,
                ..Default::default()
            },
        );
    }
    bodies
}

/// Two frictionless boxes in face contact at rest, each of the largest finite
/// inverse mass, with locked rotation and no gravity.
fn largest_inverse_mass(w: &mut World) {
    no_gravity(w);
    for x in [0., 1.] {
        let e = body(w, x, 0., 2, block(0.5, 0.5));
        set(
            w,
            e,
            MassProps3D {
                inv_mass: f32::MAX,
                ..Default::default()
            },
        );
        w.insert(
            e,
            Material {
                friction: 0.,
                restitution: 0.,
            },
        );
    }
}

/// Two disjoint jointed pairs whose joints are created in the reverse of their
/// islands' order, each joint stretched so its impulse changes.
fn reversed_joints(w: &mut World) {
    no_gravity(w);
    let pairs: Vec<[Entity; 2]> = (0..2)
        .map(|i| {
            let y = i as f32 * 5.;
            [0., 3.].map(|x| body(w, x, y, 2, circle(0.2)))
        })
        .collect();
    for p in pairs.iter().rev() {
        let e = w.spawn(());
        set(
            w,
            e,
            Joint3D {
                endpoints: p.map(EntityKey::from_entity),
                rest_length: 2.,
                hertz: 5.,
                damping_ratio: 1.,
                ..Default::default()
            },
        );
    }
}

/// A box at rest on a kinematic floor whose velocity holds negative zeros.
fn negative_zero_floor(w: &mut World) {
    no_gravity(w);
    let f = body(w, 0., -0.5, 1, block(5., 0.5));
    set(
        w,
        f,
        Velocity3D {
            linear: [-1., -1., -1.],
            angular: [-1., -1., -1.],
            ..Default::default()
        },
    );
    let e = body(w, 0., 0.5, 2, block(0.5, 0.5));
    set(
        w,
        e,
        Velocity3D {
            linear: [-0., -0., -0.],
            angular: [-0., -0., -0.],
            ..Default::default()
        },
    );
    let s = body(w, 3., 0.5, 2, circle(0.5));
    set(
        w,
        s,
        RigidBody3D {
            motion_kind: 2,
            ccd_mode: 1,
            ..Default::default()
        },
    );
    velocity(w, s, -0., -30.);
}

fn sim() -> Sim {
    Sim::new::<Observed>((), 0, Identity::default()).unwrap()
}

/// The least scratch limit, to `step` bytes, at which a stack's first tick is
/// accepted: a world at the edge of admission.
fn scratch_edge(build: &dyn Fn(&mut World)) -> u32 {
    let (mut low, mut high) = (0u32, 64 << 20);
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        let mut s = sim();
        s.edit(|w| {
            build(w);
            w.resource_mut::<Limits>().max_scratch_bytes = mid;
        });
        OUTCOME.with(|o| *o.borrow_mut() = None);
        s.step(1);
        let ok = OUTCOME
            .with(|o| o.borrow().clone())
            .is_some_and(|o| !o.starts_with("refused"));
        if ok {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

#[test]
fn an_exhausted_fast_turn_completes_and_reloads_at_the_same_pose() {
    let mut live = sim();
    live.edit(|w| {
        generated(w, 39);
    });
    live.step(1);
    let mut loaded = Sim::load::<Observed>(&live.save()).unwrap();
    live.step(1);
    loaded.step(1);
    assert_eq!(live.save(), loaded.save());
}

#[test]
#[ignore = "prints the observation of two builds for comparison"]
fn observe_worlds() {
    let seeds: u64 = std::env::var("PHYSICS_OBSERVE_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(600);
    let mut s = sim();
    s.edit(largest_inverse_mass);
    observe("largest-inverse-mass", &mut s, 8, |_, _| {});
    let mut s = sim();
    s.edit(reversed_joints);
    observe("reversed-joints", &mut s, 8, |_, _| {});
    let mut s = sim();
    s.edit(negative_zero_floor);
    observe("negative-zero-floor", &mut s, 30, |_, _| {});
    let mut accepted = 0;
    for seed in 0..seeds {
        let mut s = sim();
        s.edit(|w| {
            generated(w, seed);
        });
        accepted += observe(&format!("generated-{seed}"), &mut s, 30, |_, _| {}).1;
    }
    // The comparison is worth what the product accepts of the generated worlds.
    println!("obs generated accepted {accepted} of {} ticks", seeds * 30);
    assert!(
        u64::from(accepted) * 2 >= seeds * 30,
        "fewer than half the generated ticks are accepted"
    );
    let piles: [(&str, Build); 3] = [
        (
            "stack",
            Box::new(|w| {
                stack(w, 4, 6, false);
            }),
        ),
        (
            "pile",
            Box::new(|w| {
                stack(w, 3, 3, true);
            }),
        ),
        (
            "floor",
            Box::new(|w| {
                resting(w, 120);
                floor(w);
            }),
        ),
    ];
    for (name, build) in piles {
        let edge = scratch_edge(&*build);
        println!("obs scratch-{name} edge={edge}");
        let mut s = sim();
        s.edit(|w| {
            build(w);
            w.resource_mut::<Limits>().max_scratch_bytes = edge;
        });
        observe(&format!("scratch-{name}"), &mut s, 20, |_, _| {});
    }
}

/// The worlds whose observation differed from the build before batches while
/// batches kept a NaN in maximum and minimum or published joints in batch order, and
/// a kinematic floor holding negative zeros under a resting box and a swept hit.
fn continued() -> Vec<(String, Build)> {
    let mut worlds: Vec<(String, Build)> = vec![
        (
            "largest-inverse-mass".into(),
            Box::new(largest_inverse_mass),
        ),
        ("reversed-joints".into(), Box::new(reversed_joints)),
        ("negative-zero-floor".into(), Box::new(negative_zero_floor)),
    ];
    for seed in [
        4, 9, 64, 106, 115, 119, 121, 122, 134, 147, 151, 179, 184, 190, 211, 215, 228, 307, 391,
        408, 478, 518, 559, 565,
    ] {
        worlds.push((
            format!("generated-{seed}"),
            Box::new(move |w: &mut World| {
                generated(w, seed);
            }),
        ));
    }
    worlds
}

fn saves() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/main-saves")
}

/// A save as hexadecimal text, 64 digits a line.
fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let lines: Vec<&str> = digits
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    lines.join("\n") + "\n"
}

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|d| u8::from_str_radix(std::str::from_utf8(d).unwrap(), 16).unwrap())
        .collect()
}

/// The observation's file: work counters count in development builds alone.
fn expected(name: &str) -> std::path::PathBuf {
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    saves().join(format!("{name}.{profile}.obs"))
}

/// The save after one tick (none where that tick is refused) and the observation of
/// the next twenty ticks of the loaded save.
fn continuation(name: &str, build: &dyn Fn(&mut World)) -> (Vec<u8>, Vec<String>) {
    let mut s = sim();
    s.edit(build);
    let mut first = s.save_uncompressed();
    OUTCOME.with(|o| *o.borrow_mut() = None);
    s.step(1);
    let refused = OUTCOME
        .with(|o| o.borrow().clone())
        .is_none_or(|o| o.starts_with("refused"));
    if !refused {
        first = s.save_uncompressed();
    }
    let mut loaded = Sim::load::<Observed>(&first).unwrap();
    (first, observe(name, &mut loaded, 20, |_, _| {}).0)
}

#[test]
#[ignore = "records the continuation fixtures from the build that saves them"]
fn record_continuations() {
    std::fs::create_dir_all(saves()).unwrap();
    for (name, build) in continued() {
        let (save, lines) = continuation(&name, &*build);
        std::fs::write(saves().join(format!("{name}.save.hex")), hex(&save)).unwrap();
        std::fs::write(expected(&name), lines.join("\n") + "\n").unwrap();
    }
}

#[test]
fn saved_worlds_continue_with_the_pinned_observations() {
    let mut differ = Vec::new();
    for (name, _) in continued() {
        let save =
            unhex(&std::fs::read_to_string(saves().join(format!("{name}.save.hex"))).unwrap());
        let expected = std::fs::read_to_string(expected(&name)).unwrap();
        let mut loaded = Sim::load::<Observed>(&save).unwrap();
        assert_eq!(loaded.save_uncompressed(), save, "{name}: loaded boundary");
        let compact = exact_game_core::compact_save(&save).unwrap();
        assert_eq!(loaded.save(), compact, "{name}: compact boundary");
        if let Some(index) = first_difference::rate_bound(&name) {
            let mut trial = Sim::load::<Observed>(&save).unwrap();
            let refusal = trial.edit(step).unwrap_err();
            assert!(
                matches!(refusal, exact_game_physics_core::StepError::SweepDomain {
                body, bound: exact_game_physics_core::SweepBound::Rate, value_bits,
            } if body.index == index && f64::from_bits(value_bits) > f64::from(exact_game_physics_core::SWEEP_MAX_RATE))
            );
            assert_eq!(trial.save_uncompressed(), save);
            assert_eq!(trial.save(), compact);
        }
        let (lines, _) = observe(&name, &mut loaded, 20, |_, _| {});
        if let Some(change) = first_difference::pinned(&name) {
            let original =
                std::fs::read_to_string(self::expected(&format!("saved-{name}"))).unwrap();
            let saved: Vec<_> = original.lines().collect();
            assert_eq!(saved.len(), lines.len(), "{name}");
            if let Err(why) = change.compare(&saved, &lines) {
                differ.push(format!("{name}: {why}: {}", change.reason));
            }
        }
        if lines.iter().map(String::as_str).ne(expected.lines()) {
            differ.push(name);
        }
    }
    assert!(differ.is_empty(), "continuations differ: {differ:?}");
}

#[path = "observe/first_difference.rs"]
mod first_difference;
