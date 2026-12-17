//! Authored scenes beside the generated pairs: several bodies in one event, a
//! carried body, a stack, a prescribed mover, a sliding spinner, the clamp and
//! cold-rebuild work laws. Each tick of a scene is judged by the harness.
use super::harness::*;
use super::matrix::{ADVANCES, H};
use super::*;

pub(crate) struct Stage {
    pub sim: Sim,
    pub tracked: Vec<Tracked>,
}

impl Stage {
    pub fn new(build: impl FnOnce(&mut World) -> Vec<Tracked>) -> Self {
        let mut sim = scene();
        let tracked = sim.edit(|w| {
            configure(w);
            build(w)
        });
        Self { sim, tracked }
    }

    /// Steps `ticks` times and judges each.
    pub fn run(&mut self, ticks: usize) -> Verdict {
        let mut verdict = Verdict::default();
        for _ in 0..ticks {
            verdict.merge(self.tick());
        }
        verdict
    }

    pub fn tick(&mut self) -> Verdict {
        let before: Vec<_> = self
            .tracked
            .iter()
            .map(|t| free_of(&self.sim, t.entity))
            .collect();
        self.sim.step(1);
        let after: Vec<_> = self
            .tracked
            .iter()
            .map(|t| end_pose(&self.sim, t.entity))
            .collect();
        let hits = hits_of(&mut self.sim);
        judge(&self.tracked, &before, &after, &hits, PLANAR, H)
    }

    pub fn rows(&self) -> Vec<Vec<u8>> {
        self.tracked
            .iter()
            .map(|t| rows_of(&self.sim, t.entity))
            .collect()
    }
}

pub(crate) fn clean(v: &Verdict, what: &str) {
    assert!(
        v.penetration <= SLOP + 1e-5 && v.crossing.is_empty() && v.unanswered.is_empty(),
        "{what}: {v:?}"
    );
}

pub(crate) fn track(w: &mut World, at: Vec3, (shape, solid): (Shape, Solid), kind: u8) -> Tracked {
    let e = body(w, at.x, at.y, kind, shape);
    let swept = kind == MotionKind::DYNAMIC;
    if swept {
        enable_sweep(w, e);
    }
    Tracked::new(e, solid, swept)
}

fn launch(w: &mut World, t: &Tracked, linear: Vec3, angular: f32) {
    set_spin(w, t.entity, linear, angular);
}

#[test]
#[ignore = "the three-body event runs hourly"]
fn three_bodies_meet_in_one_event() {
    let run = |reverse: bool| {
        let mut s = Stage::new(|w| {
            let mut out: Vec<Tracked> = [-1.2, 0., 1.2]
                .map(|x| track(w, Vec3::new(x, 0., 0.), rounded(0.2), MotionKind::DYNAMIC))
                .to_vec();
            let order: Vec<usize> = if reverse {
                vec![2, 1, 0]
            } else {
                vec![0, 1, 2]
            };
            for i in order {
                let v = [80., 0., -80.][i];
                launch(w, &out[i], Vec3::X * v, 0.);
            }
            out.truncate(3);
            out
        });
        let verdict = s.run(3);
        clean(&verdict, "three bodies in one event");
        assert!(verdict.known >= 2, "both launches meet the middle body");
        (s.sim.hash(), s.rows())
    };
    assert_eq!(run(false), run(true), "delivery order changes the event");
}

#[test]
#[ignore = "simultaneous substep-end impacts run hourly"]
fn simultaneous_impacts_at_the_substep_end_both_respond() {
    let mut s = Stage::new(|w| {
        let mut out = vec![];
        for y in [0., 3.] {
            let ball = track(w, Vec3::new(0., y, 0.), rounded(0.25), MotionKind::DYNAMIC);
            launch(w, &ball, Vec3::X * 60., 0.);
            out.push(ball);
            // The wall's face is exactly one substep of travel away.
            let wall = track(
                w,
                Vec3::new(1.25 + 0.5, y, 0.),
                cuboid(Vec3::new(0.5, 1., 0.5)),
                MotionKind::STATIC,
            );
            out.push(wall);
        }
        out
    });
    let pairs: Vec<[Entity; 2]> = [0, 2]
        .map(|i| [s.tracked[i].entity, s.tracked[i + 1].entity])
        .to_vec();
    let mut totals = [0; 2];
    for tick in 0..3 {
        clean(&s.tick(), "simultaneous impacts");
        let hits = hits_of(&mut s.sim);
        let counts = [0, 1].map(|k| {
            hits.iter()
                .filter(|h| pairs[k].contains(&h.low) && pairs[k].contains(&h.high))
                .count()
        });
        assert_eq!(
            counts[0], counts[1],
            "tick {tick}: one projectile lost its impact"
        );
        totals[0] += counts[0];
        totals[1] += counts[1];
    }
    assert!(totals[0] > 0, "neither projectile met its wall");
    let [a, b] = [0, 2].map(|i| free_of(&s.sim, s.tracked[i].entity).linear.x);
    assert_eq!(
        a.to_bits(),
        b.to_bits(),
        "the two projectiles differ: {a} {b}"
    );
}

#[test]
#[ignore = "the carried-body path witness runs hourly"]
fn a_carried_body_does_not_cross_a_third() {
    for cap in [0, ADVANCES] {
        let mut s = Stage::new(|w| {
            w.resource_mut::<Limits>().max_ccd_advances = cap;
            let wall = track(
                w,
                Vec3::new(-1.3, 0., 0.),
                cuboid(Vec3::new(0.1, 0.6, 0.5)),
                MotionKind::KINEMATIC,
            );
            let mut pose = w.require::<Transform>(wall.entity).0;
            pose.translation.x = 2.;
            w.insert(wall.entity, KinematicTarget { active: 1, pose });
            let passenger = track(
                w,
                Vec3::new(-1.0, 0., 0.),
                rounded(0.2),
                MotionKind::DYNAMIC,
            );
            let third = track(w, Vec3::new(0.8, 0., 0.), rounded(0.2), MotionKind::DYNAMIC);
            // The third body meets the passenger alone, not the wall.
            let mut out = vec![wall, passenger, third];
            for (t, layers) in out.iter_mut().zip([(1, 1), (3, 3), (2, 2)]) {
                let mut c = *w.require::<Collider>(t.entity);
                (c.on, c.touches) = layers;
                w.insert(t.entity, c);
                t.layers = layers;
            }
            out
        });
        let verdict = s.tick();
        let between = -witness::solid_separation(
            &s.tracked[1]
                .solid
                .placed(end_pose(&s.sim, s.tracked[1].entity)),
            &s.tracked[2]
                .solid
                .placed(end_pose(&s.sim, s.tracked[2].entity)),
            PLANAR,
        )
        .0;
        assert!(
            verdict.crossing.is_empty() && between <= SLOP + 1e-5,
            "cap {cap}: the carried passenger crosses the third body: {verdict:?}, depth {between}"
        );
    }
}

#[test]
#[ignore = "the swept stack runs hourly"]
fn a_swept_stack_under_a_fast_ball_holds() {
    let mut s = Stage::new(|w| {
        restore_gravity(w);
        let mut out = vec![track(
            w,
            Vec3::new(0., -0.5, 0.),
            cuboid(Vec3::new(4., 0.5, 2.)),
            MotionKind::STATIC,
        )];
        for k in 0..3 {
            out.push(track(
                w,
                Vec3::new(0., 0.25 + 0.5 * k as f32, 0.),
                cuboid(Vec3::new(0.25, 0.25, 0.25)),
                MotionKind::DYNAMIC,
            ));
        }
        let ball = track(
            w,
            Vec3::new(0.05, 3., 0.),
            rounded(0.1),
            MotionKind::DYNAMIC,
        );
        launch(w, &ball, Vec3::Y * -240., 0.);
        out.push(ball);
        out
    });
    clean(&s.run(90), "swept stack");
}

#[test]
#[ignore = "the prescribed mover witness runs hourly"]
fn a_prescribed_mover_with_an_offset_centre_hits_a_swept_ball() {
    for centre in [Vec3::ZERO, Vec3::new(0.3, -0.2, 0.)] {
        let mut s = Stage::new(|w| {
            let wall = track(
                w,
                Vec3::new(-2., 0., 0.),
                cuboid(Vec3::new(0.1, 0.8, 0.5)),
                MotionKind::KINEMATIC,
            );
            set_centre(w, wall.entity, centre);
            let mut pose = w.require::<Transform>(wall.entity).0;
            pose.translation.x = 2.;
            pose.rotation = turn(0.2);
            w.insert(wall.entity, KinematicTarget { active: 1, pose });
            let ball = track(w, Vec3::ZERO, rounded(0.06), MotionKind::DYNAMIC);
            vec![wall, ball]
        });
        let verdict = s.tick();
        clean(&verdict, "prescribed mover");
        assert!(verdict.known > 0, "the mover meets the ball");
    }
}

/// A centred swept ball sliding and spinning on a frictionless floor keeps
/// moving along it, and a reload in the middle continues alike.
#[test]
#[ignore = "the sliding spinner runs hourly"]
fn a_touching_spinner_keeps_sliding() {
    let build = || {
        Stage::new(|w| {
            let floor = track(
                w,
                Vec3::new(0., -0.5, 0.),
                cuboid(Vec3::new(40., 0.5, 2.)),
                MotionKind::STATIC,
            );
            let ball = track(w, Vec3::new(0., 0.2, 0.), rounded(0.2), MotionKind::DYNAMIC);
            for e in [floor.entity, ball.entity] {
                w.insert(
                    e,
                    Material {
                        friction: 0.,
                        restitution: 0.,
                    },
                );
            }
            launch(w, &ball, Vec3::X * 3., 20.);
            vec![floor, ball]
        })
    };
    let mut s = build();
    clean(&s.run(10), "sliding spinner");
    let save = s.sim.save();
    clean(&s.run(20), "sliding spinner");
    let x = end_pose(&s.sim, s.tracked[1].entity).translation.x;
    assert!(x > 1.2, "the spinner advanced only {x} in 30 ticks");
    assert!(
        spin_of(&s.sim, s.tracked[1].entity).abs() > 1.,
        "the spin was lost"
    );
    let mut loaded = Stage {
        sim: Sim::load::<super::Scene>(&save).unwrap(),
        tracked: s.tracked.clone(),
    };
    loaded.run(20);
    assert_eq!(
        loaded.rows(),
        s.rows(),
        "the reloaded spinner continues differently"
    );
}

#[test]
#[ignore = "the zero-time clamp witness runs hourly"]
fn stationary_clamp_cannot_retry_a_prescribed_blocker() {
    let mut sim = scene();
    let [fixed, mobile, press] = sim.edit(|w| {
        configure(w);
        w.resource_mut::<Limits>().max_ccd_advances = 0;
        let fixed = body(w, 1., 0., MotionKind::STATIC, block(0.1, 1.));
        let e = w.spawn(());
        populate(
            w,
            e,
            Launch {
                at: Vec3::ZERO,
                linear: Vec3::X * 60.,
                angular: 0.,
                offset: 0.,
                swept: true,
                ..Launch::other()
            },
        );
        let wall = body(w, -2., 0., MotionKind::KINEMATIC, block(0.1, 1.));
        let mut pose = w.require::<Transform>(wall).0;
        pose.translation.x = 0.7;
        w.insert(wall, KinematicTarget { active: 1, pose });
        [fixed, e, wall].map(EntityKey::from_entity)
    });
    let before = sim.save();
    for _ in 0..2 {
        let Err(StepError::PrescribedSqueeze { contact, sources }) = sim.edit(step) else {
            panic!("expected prescribed squeeze");
        };
        assert!([contact.low, contact.high].contains(&mobile));
        assert!(sources.contains(&fixed) && sources.contains(&press));
        assert_eq!(sim.save(), before);
    }
}

/// The cold walk's selection visits and enumerated candidates per tick, at
/// quota one, over four ticks: pairs of a sleeper on its own block, and a
/// floor under every sleeper, each at two sizes eightfold apart.
fn cold_visits(full_walk_seed: bool) -> Vec<(bool, usize, usize, usize, usize)> {
    let mut seen = Vec::new();
    for floor in [false, true] {
        for count in [64, 512] {
            let mut sim = scene();
            sim.edit(|w| {
                configure(w);
                if floor {
                    let width = count as f32 * 1.5 + 2.;
                    body(
                        w,
                        width * 0.5 - 1.,
                        -0.5,
                        MotionKind::STATIC,
                        block(width * 0.5, 0.5),
                    );
                }
                for i in 0..count {
                    let x = i as f32 * 1.5;
                    if !floor {
                        body(w, x, -0.5, MotionKind::STATIC, block(0.5, 0.5));
                    }
                    let e = body(w, x, 0.5, MotionKind::DYNAMIC, block(0.5, 0.5));
                    mark_asleep(w, e);
                }
            });
            sim.step(1);
            sim.edit(begin_cold_rebuild);
            sim.edit(|w| {
                w.capability_mut::<PhysicsTier>().state.1.cold_walk_seed = full_walk_seed;
            });
            for tick in 0..4 {
                sim.step(1);
                let (visits, listed) = sim.edit(|w| {
                    let b = &w.capability::<PhysicsTier>().state.1;
                    (b.cold_visits, b.cold_listed)
                });
                println!(
                    "cold floor={floor} rows={count} tick={tick} visits={visits} listed={listed}"
                );
                seen.push((floor, count, tick, visits, listed));
            }
        }
    }
    seen
}

/// The law, at quota one: each tick makes at most two selection visits, and
/// enumerates only when it enters a low collider: at most three candidates
/// for a block under one sleeper, and the floor's every sleeper once.
fn assert_cold_visits(seen: &[(bool, usize, usize, usize, usize)]) {
    for &(floor, count, tick, visits, listed) in seen {
        assert!(
            visits <= 2,
            "quota 1 and zero wakes visited {visits} colliders"
        );
        let bound = match (floor, tick) {
            (true, 0) => count + 1,
            (true, _) => 0,
            (false, _) => 3,
        };
        assert!(
            listed <= bound,
            "tick {tick} enumerated {listed} over {bound}"
        );
    }
    let entered = seen.iter().find(|s| s.0 && s.1 == 512 && s.2 == 0).unwrap();
    assert!(
        entered.4 >= 512,
        "the floor listed {} of 512 sleepers",
        entered.4
    );
}

#[test]
#[ignore = "cold rebuild cost witness runs hourly"]
fn cold_rebuild_visits_follow_quota() {
    assert_cold_visits(&cold_visits(false));
}

/// A walk over every sleeping collider that keeps one candidate is counted
/// where the candidates are enumerated.
#[test]
#[ignore = "negative controls for the hourly corpus"]
#[should_panic(expected = "quota 1 and zero wakes visited 130 colliders")]
fn seeded_full_cold_walk_exceeds_quota() {
    assert_cold_visits(&cold_visits(true));
}

pub(crate) fn assert_clamp_iterations(
    iterations: u64,
    dynamic: u64,
    pairs: u64,
    cap: u32,
    h: f32,
    shortest: f64,
) {
    // Each changing trajectory starts a fresh arc. The first uncharged
    // advance is at least the shortest observed. Six more double its span.
    let mut span = shortest;
    let mut per_arc = 2;
    while span < f64::from(h) {
        span *= 2.;
        per_arc += 6;
    }
    let arcs = 1 + dynamic * (u64::from(cap) + 5) * (pairs + 1);
    // A prescribed pair the budget leaves uncertified is set aside once.
    let bound = per_arc * arcs + pairs;
    assert!(
        iterations <= bound,
        "CCD iterations {iterations} exceed {bound}"
    );
}

#[test]
#[ignore = "negative controls for the hourly corpus"]
#[should_panic(expected = "CCD iterations 4 exceed 3")]
fn seeded_retry_exceeds_clamp_bound() {
    assert_clamp_iterations(3, 0, 1, 0, 1., 1.);
    assert_clamp_iterations(4, 0, 1, 0, 1., 1.);
}

#[derive(Clone, Copy, PartialEq)]
enum BarMotion {
    Contact,
    Held,
    Free,
}

fn turning_bar(motion: BarMotion) -> (Stage, f32) {
    let mut s = Stage::new(|w| {
        let bar = track(
            w,
            Vec3::ZERO,
            cuboid(Vec3::new(0.5, 0.02, 0.5)),
            MotionKind::DYNAMIC,
        );
        launch(w, &bar, Vec3::new(0., -0.25, 0.), 85.);
        let ball_y = if motion == BarMotion::Free { 2. } else { 0.07 };
        let ball = track(w, Vec3::Y * ball_y, rounded(0.05), MotionKind::STATIC);
        w.capability_mut::<PhysicsTier>()
            .state
            .2
            .ccd
            .geometry
            .hold_turning_seed = motion == BarMotion::Held;
        vec![bar, ball]
    });
    let start = end_pose(&s.sim, s.tracked[0].entity).rotation;
    clean(&s.tick(), "turning bar");
    let end = end_pose(&s.sim, s.tracked[0].entity).rotation;
    (s, 2. * (start.inverse() * end).w.abs().min(1.).acos())
}

/// A bar that starts touching a ball and turns is not carried through it.
#[test]
#[ignore = "the rotating separation witness runs hourly"]
fn separating_witness_is_not_clear_with_angular_travel() {
    turning_bar(BarMotion::Contact);
}

/// The bar moves away from its first touch before the ball blocks further rotation.
#[test]
#[ignore = "the rotating support-plane witness runs hourly"]
fn a_touching_turning_bar_keeps_turning() {
    assert_bar_turn(BarMotion::Contact);
}

#[test]
#[ignore = "negative control for the hourly turning witness"]
#[should_panic(expected = "the bar turned only 0 rad")]
fn seeded_turning_hold_stops_the_bar() {
    assert_bar_turn(BarMotion::Held);
}

fn assert_bar_turn(motion: BarMotion) {
    let (s, turned) = turning_bar(motion);
    let centre = end_pose(&s.sim, s.tracked[0].entity).translation;
    println!("bar centre {centre:?}, angle {turned}");
    assert!(turned > 0.05, "the bar turned only {turned} rad");
    within_ball_clearance(centre, turned);
}

// In the plane of the turn, the ball must stay above the bar's upper
// face. For the angles traversed here its projection lies on the bar.
fn within_ball_clearance(centre: Vec3, turned: f32) {
    let dx = -f64::from(centre.x);
    let dy = 0.07 - f64::from(centre.y);
    assert!(dx.hypot(dy) < 0.5);
    let limit = ((0.02 + 0.05 - f64::from(SLOP)) / dx.hypot(dy))
        .min(1.)
        .acos()
        - dx.atan2(dy);
    assert!(
        f64::from(turned) <= limit + 1e-4,
        "bar rotation {turned} exceeds clearance {limit}"
    );
}

#[test]
#[ignore = "negative control for the hourly turning witness"]
#[should_panic(expected = "exceeds clearance")]
fn a_freely_turning_bar_fails_the_clearance_check() {
    assert_bar_turn(BarMotion::Free);
}
