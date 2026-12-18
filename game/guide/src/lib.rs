//! Executable examples for the game author's guide.

#![forbid(unsafe_code)]

// guide:shape
use exact_game_core::*;

pub struct GuideGame;

impl Game for GuideGame {
    type Args = GuideArgs;

    fn registration() -> Registration {
        guide_registration()
    }

    fn setup(world: &mut World, args: &GuideArgs) {
        guide_setup(world, args);
    }

    fn tick(world: &mut World, input: &Input, args: &GuideArgs) {
        guide_tick(world, input, args);
    }

    fn present(read: &Read, present: &mut Present, settings: &Settings) {
        guide_present(read, present, settings);
    }

    fn view(read: &Read, view: &mut ViewTick) {
        guide_view(read, view);
    }
}
// guide:shape:end

// guide:state
use exact_game_audio::{self as audio, Audio, Samples, SoundId, Source, Voice};
use exact_game_clips::{self as clips, Clip, Key, Kind, Library, Mode, Playing};
use exact_game_collide::{self as collide, Collider, Shape as ColliderShape};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_physics_kinematic::{self as kinematic, touching, Character};
use exact_game_spatial::{self as spatial, Extent, Filter, Grid, Layers, Within};

const ACTOR_LAYER: u32 = 1;
const DOT_LAYER: u32 = 2;
const CHIME: CueKind = CueKind::named("guide.chime");
const HUM: SoundId = SoundId::named("guide.hum");

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct GuideArgs {
    pub paused: bool,
    pub dots: u16,
    pub wasteful_query: bool,
}

impl Default for GuideArgs {
    fn default() -> Self {
        Self {
            paused: false,
            dots: 8,
            wasteful_query: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Actor {
    velocity: Vec2,
    voice_started: Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Dot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct GuideClock {
    ticks: u64,
}

components! {
    saved: [Actor, Dot],
    resources: [GuideClock],
    cues: [CHIME],
}

struct GuideGrid;
impl Grid for GuideGrid {
    const CELL: f32 = 2.0;
    const COARSE: u32 = 32;
}

struct GuideLimits;
impl kinematic::Limits for GuideLimits {
    const PAIRS: usize = 32;
}

fn guide_registration() -> Registration {
    let registration = Registration::new()
        .hz(60)
        .pause("paused")
        .list(list())
        .list(exact_game_2d::list())
        .list(exact_game_audio::list())
        .list(exact_game_clips::list())
        .computed::<Library, GuideArgs>(|_| animation_library())
        .list(exact_game_tiles::list())
        .paged::<exact_game_tiles::Layer>()
        .list(exact_game_render_core::list());
    kinematic::register::<GuideLimits>(collide::register::<GuideGrid>(registration))
}

fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}

fn actor(world: &World) -> Entity {
    world.query::<&Actor>().iter().next().unwrap().0
}

fn guide_setup(world: &mut World, args: &GuideArgs) {
    assert!(
        args.dots > 0,
        "dots must be positive; fix: request at least one dot"
    );
    let bob = world.resource::<Library>().id("bob").unwrap();
    world.insert_resource(GuideClock::default());
    world.insert_resource(tile_level());
    touching::begin(world);
    world.spawn((
        Actor {
            velocity: Vec2::ZERO,
            voice_started: Tick(0),
        },
        Transform(at(0.0, 0.0)),
        Collider::new(ColliderShape::Capsule {
            radius: 0.3,
            half_height: 0.0,
        })
        .on(ACTOR_LAYER),
        Character::new(0.3, 0.6).in_plane(Vec3::Z),
        Playing::new(bob, Mode::Loop),
    ));
    for index in 0..args.dots {
        let x = f32::from(index % 8) * 0.2 - 0.7;
        let y = f32::from(index / 8) * 0.2 + 0.5;
        world.spawn((
            Dot,
            Transform(at(x, y)),
            Extent {
                half: Vec3::splat(0.05),
            },
            Layers(DOT_LAYER),
            Collider::sensor(ColliderShape::Sphere { radius: 0.05 })
                .on(DOT_LAYER)
                .touches(ACTOR_LAYER),
        ));
    }
}

pub fn sounds() -> Audio {
    Audio::new().sound(
        "guide.hum",
        Source::Samples(Samples::mono(48_000, vec![0, 6_000, 0])),
    )
}

pub fn two_pass_update(world: &mut World) {
    let entities: Vec<_> = world
        .query::<&Actor>()
        .iter()
        .map(|(entity, _)| entity)
        .collect();
    for entity in entities {
        let x = world.require::<Transform>(entity).0.translation.x;
        world.require_mut::<Actor>(entity).velocity.x = x;
    }
}

pub fn end_a_guard_before_another_read(world: &mut World, entity: Entity) -> Vec3 {
    let mut actor = world.require_mut::<Actor>(entity);
    actor.velocity = Vec2::ZERO;
    drop(actor);
    world.require::<Transform>(entity).0.translation
}

pub fn follow_other_actors(world: &World, target: Entity) {
    world.for_each_with::<Actor>(|entity, mut actor, others| {
        if entity != target {
            actor.velocity = others.get(target).unwrap().velocity;
        }
    });
}

pub fn remove_dot(world: &mut World, entity: Entity) {
    if world.has::<Dot>(entity) {
        assert!(world.despawn(entity));
    }
}
// guide:state:end

// guide:determinism
fn guide_tick(world: &mut World, input: &Input, args: &GuideArgs) {
    let entity = actor(world);
    let tick = world.tick();
    let wobble = world.roll_n(entity, "guide.actor.wobble", tick.0 as u32);
    world.resource_mut::<GuideClock>().ticks = tick.0.wrapping_add(1);
    steer_actor(world, entity);
    apply_input(world, input, entity, wobble);
    count_nearby(world, args, entity);
    move_and_contact(world, entity);
    let (_crossed_top, _height) = advance_animation(world, entity);
    send_outputs(world, input, entity);
}
// guide:determinism:end

// guide:input
use exact_game_input::{AxisConfig, Bindings, Composite};

pub fn bindings() -> Bindings {
    let mut bindings = Bindings::new();
    let axis = AxisConfig::new(0.0, 1.0).unwrap();
    bindings
        .bind_composite(Player(0), "move", Composite::wasd(), axis)
        .unwrap();
    bindings.bind_action(Player(0), "chime", "Space").unwrap();
    bindings
        .bind_action(Player(0), "chime", "MouseLeft")
        .unwrap();
    bindings.validate().unwrap();
    bindings
}

fn apply_input(world: &mut World, input: &Input, entity: Entity, wobble: u64) {
    let [x, y] = input.player(Player(0)).axis("move");
    let nudges = input.messages().iter().filter(|m| m.topic == "guide.nudge");
    let lift: f32 = nudges.filter_map(|m| m.value::<f32>().ok()).sum();
    let _pointer = pointer_in_points(input);
    let jitter = if wobble & 1 == 0 { -0.01 } else { 0.01 };
    world.require_mut::<Actor>(entity).velocity = Vec2::new(x + jitter, y + lift);
}

pub fn pointer_in_points(input: &Input) -> Option<(u32, PointerPhase, Vec2, Vec2)> {
    input
        .player(Player(0))
        .pointers()
        .last()
        .map(|pointer| pointer_values(pointer, 64.0))
}

fn pointer_values(pointer: &Pointer, units: f32) -> (u32, PointerPhase, Vec2, Vec2) {
    let [x, y] = pointer.position;
    let [width, height] = pointer.view_size;
    let point = Vec2::new(x as f32 / units, y as f32 / units);
    let size = Vec2::new(width as f32 / units, height as f32 / units);
    (pointer.view, pointer.phase, point, size)
}
// guide:input:end

// guide:seen
use exact_game_2d::{
    Alignment, Atlas, Blend, Number, Order, PixelArt, Shape as DrawShape, Sprite, Sprites, Text,
};
use exact_game_render_core::Place;

pub fn sprites() -> Sprites {
    Sprites::new(guide_atlas())
        .shapes()
        .numbers()
        .text()
        .pixel_art(pixel_art())
}

pub fn guide_atlas() -> Atlas {
    Atlas::flat(
        1,
        2,
        &[
            [120, 210, 255, 255],
            [255, 210, 90, 255],
            [90, 140, 210, 255],
            [20, 24, 32, 255],
        ],
    )
}

pub fn shape_examples() -> [DrawShape; 6] {
    [
        DrawShape::circle(0.2, [255; 4]),
        DrawShape::ring(0.2, 0.03, [255; 4]),
        DrawShape::arc(0.2, 0.03, 0.0, 1.5, [255; 4]),
        DrawShape::rounded_box(Vec2::splat(0.2), 0.04, [255; 4]),
        DrawShape::line(Vec2::new(0.3, 0.1), 0.03, [255; 4]),
        DrawShape::capsule(Vec2::new(0.3, 0.1), 0.03, [255; 4]),
    ]
}

pub fn text_and_number_options() -> (Text, [Number; 2]) {
    let text = Text::new("READY\nSET", 0.3, [255; 4])
        .alignment(Alignment::Center)
        .line_gap(0.05)
        .layer(3)
        .order(Order::Y)
        .blend(Blend::Alpha);
    let decimal = Number::new(1234, 0.3, [255; 4])
        .digits(6)
        .zero_pad(true)
        .decimals(2)
        .percent(true);
    let clock = Number::new(125, 0.3, [255; 4]).minutes_seconds(true);
    (text, [decimal, clock])
}

pub fn pixel_art() -> PixelArt {
    PixelArt::new([320, 180])
        .integer_scale([20, 18, 28, 255])
        .snapping()
        .parallax(-10, 0.0)
}

fn guide_present(read: &Read, present: &mut Present, _: &Settings) {
    present.each::<Actor>(read, |_, actor, out| {
        out.look(Sprite::cell(0, Vec2::splat(0.6)).layer(2));
        out.look(Voice::new(HUM).gain_track(Track {
            value: 0.2,
            target: 0.5,
            start: actor.voice_started,
            phase: Default::default(),
            ticks: 30,
            curve: Curve::EaseOut,
        }));
    });
    present.each::<Dot>(read, |_, _, out| {
        out.look(
            DrawShape::circle(0.05, [255, 210, 90, 180])
                .blend(Blend::Alpha)
                .order(Order::Y),
        );
    });
    present.global(|out| {
        let clock = out.resource::<GuideClock>(read);
        out.instance("counter")
            .look(Number::new(clock.ticks as i64, 0.3, [255; 4]))
            .look(Place(at(-1.0, 1.0)));
        out.instance("counter-label")
            .look(Text::new("TICKS", 0.3, [255; 4]).alignment(Alignment::End))
            .look(Place(at(-1.1, 1.0)));
    });
    tile_picture(read, present);
}
// guide:seen:end

// guide:cameras
use exact_game_camera::Follow;

fn guide_view(read: &Read, view: &mut ViewTick) {
    let target = read
        .query::<&Actor>()
        .iter()
        .next()
        .map(|(entity, _)| entity);
    if let Some(target) = target {
        view.rig(|| {
            Follow::new(target, Lens::orthographic(6.0))
                .offset(Vec3::new(0.0, 0.0, 10.0))
                .dead_zone(Vec2::splat(0.15))
                .half_life(4.0)
        });
    } else {
        view.camera(Camera::new(at(0.0, 0.0), Lens::orthographic(6.0)));
    }
    if read.tick() == Tick(1) {
        view.cut_camera();
    }
    view.instance("view-label")
        .look(Text::new("VIEW", 0.2, [255; 4]).layer(-10))
        .look(Place(at(-2.7, 1.5)));
}
// guide:cameras:end

// guide:spatial
#[derive(Default)]
struct NearbyScratch {
    requests: Vec<Within>,
    found: Vec<Vec<Entity>>,
}
impl Scratch for NearbyScratch {
    fn clear(&mut self) {
        self.requests.clear();
        // within_each overwrites each used result list; preserve their capacities.
    }
}

fn count_nearby(world: &mut World, args: &GuideArgs, entity: Entity) {
    world.propagate();
    collide::refresh(world);
    let center = world.require::<WorldPose>(entity).0.translation;
    let request = Within {
        center,
        radius: 4.0,
        filter: Filter::layers(DOT_LAYER).except(entity),
    };
    let batches = if args.wasteful_query {
        usize::from(args.dots)
    } else {
        1
    };
    world.with_scratch::<NearbyScratch, _>(|world, scratch| {
        scratch.requests.resize(batches, request);
        scratch
            .found
            .resize_with(scratch.found.len().max(batches), Vec::new);
        let found = &mut scratch.found[..batches];
        spatial::of(world).within_each(&scratch.requests, found);
    });
}
// guide:spatial:end

// guide:contact
fn move_and_contact(world: &mut World, entity: Entity) {
    let velocity = world.require::<Actor>(entity).velocity;
    let motion = Vec3::new(velocity.x, velocity.y, 0.0) / world.hz() as f32;
    let _walked = kinematic::walk(world, entity, motion);
    let changes = touching::update(world);
    for contact in changes.iter() {
        let _pair = (contact.low, contact.high);
        if contact.phase == collide::Phase::Began {
            world.require_mut::<Actor>(entity).voice_started = world.tick();
        }
    }
    for pair in world.resource::<touching::Touching>().pairs() {
        let _pair = (pair.low, pair.high);
    }
}
// guide:contact:end

// guide:steering
use exact_game_steer::{
    arrive, blend_priority, school_each, wander, Limits as SteerLimits, Plane, SchoolRule, Steer,
};

fn steer_actor(world: &mut World, entity: Entity) {
    world.propagate();
    let pose = world.require::<WorldPose>(entity).0;
    let limits = SteerLimits::new(2.0, 4.0, world.hz()).in_plane(Plane::Xy);
    let goal = arrive(pose, Vec3::new(1.0, 0.0, 0.0), 0.8, 0.1, limits);
    let roam = wander(
        pose,
        |n| world.roll_n(entity, "guide.actor.wander", n),
        limits,
    );
    let chosen = blend_priority(pose, &[goal, roam], 0.01, limits);
    world.require_mut::<Actor>(entity).velocity = Vec2::new(chosen.velocity.x, chosen.velocity.y);
}

pub fn steer_school(world: &mut World, movers: &[Entity], output: &mut [Steer]) {
    let limits = SteerLimits::new(2.0, 4.0, world.hz()).in_plane(Plane::Xy);
    let rule = SchoolRule::new(2.0, 8, limits)
        .with_weights(1.5, 0.5, 0.25)
        .with_filter(Filter::layers(ACTOR_LAYER));
    school_each(&spatial::of(world), movers, &rule, output);
}
// guide:steering:end

// guide:clips
fn animation_library() -> Library {
    let bob = Clip::build("bob", 30)
        .channel(
            "height",
            Kind::Number,
            vec![Key::linear(0, 0.0f32), Key::linear(30, 1.0f32)],
        )
        .marker(15, "top")
        .finish()
        .unwrap();
    let dip = Clip::build("dip", 30).marker(1, "start").finish().unwrap();
    Library::new(vec![bob, dip], vec![]).unwrap()
}

fn advance_animation(world: &mut World, entity: Entity) -> (bool, f32) {
    let crossed = clips::advance(world);
    let library = world.resource::<Library>();
    let crossed_top = crossed
        .iter()
        .any(|crossed| library.clip(crossed.clip).markers()[crossed.marker as usize].name == "top");
    let height = world
        .require::<Playing>(entity)
        .sample(&library, 0.0)
        .get::<f32>("height")
        .unwrap();
    (crossed_top, height)
}

pub fn crossfade_marker_order(world: &mut World, entity: Entity) {
    let (bob, dip) = {
        let library = world.resource::<Library>();
        (library.id("bob").unwrap(), library.id("dip").unwrap())
    };
    let mut from = Playing::new(bob, Mode::Loop);
    from.seek(14 * clips::ONE as u32);
    from.set_rate(2 * clips::ONE);
    world.insert(entity, from);
    let mut to = Playing::new(dip, Mode::Loop);
    to.set_rate(2 * clips::ONE);
    clips::fade(world, entity, to, 4, Curve::Linear);
    let crossed = clips::advance(world);
    let library = world.resource::<Library>();
    let names: Vec<_> = crossed
        .iter()
        .map(|crossed| {
            library.clip(crossed.clip).markers()[crossed.marker as usize]
                .name
                .clone()
        })
        .collect();
    assert_marker_order(&names);
}

fn assert_marker_order(names: &[String]) {
    assert_eq!(names, ["top", "start"]);
}

pub fn presentation_track(start: Tick) -> Track<f32> {
    Track {
        value: 0.0,
        target: 1.0,
        start,
        phase: Default::default(),
        ticks: 12,
        curve: Curve::EaseInOut,
    }
}
// guide:clips:end

// guide:outputs
fn send_outputs(world: &mut World, input: &Input, entity: Entity) {
    if input.player(Player(0)).pressed("chime") {
        world.emit("score", world.tick().0);
        world.cue(CHIME, None, ());
        audio::play(world, HUM).at(entity);
    }
}
// guide:outputs:end

// guide:saves
pub fn exercise_state_boundaries() {
    let mut sim = Sim::new::<GuideGame>(GuideArgs::default(), 7, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim.step(2);
    let checkpoint = sim.checkpoint();
    let save = sim.save();
    let mut loaded = Sim::load::<GuideGame>(&save).unwrap();
    sim.step(3);
    loaded.step(3);
    assert_eq!(sim.hash(), loaded.hash());
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.tick(), checkpoint.tick());

    let mut recorded = checkpoint.open();
    let mut recorder = exact_game_replay::Recorder::start(&recorded, 1).unwrap();
    recorded.step(1);
    recorder.observe(&recorded).unwrap();
    let capsule = recorder.finish().unwrap();
    let mut replay =
        exact_game_replay::Replay::open::<GuideGame>(&capsule, Identity::default()).unwrap();
    replay.step_to(recorded.tick()).unwrap();
    assert_eq!(replay.sim().hash(), recorded.hash());
}
// guide:saves:end

// guide:testing
use exact_game_scenario::{
    Budget, BudgetKind, Condition, ConditionValue, Expect, JournalRange, PlayerStart, Scenario,
    Start, Step, ViewStart,
};

fn ticked(read: &Read) -> ConditionValue {
    let ticks = read.resource::<GuideClock>().ticks;
    ConditionValue::new(ticks == 6, ticks.to_string())
}

pub fn scenario() -> Scenario {
    let start = Start::new(&GuideArgs::default(), 7, Identity::default())
        .player(PlayerStart::new(Player(0), &["move", "chime"]))
        .view(ViewStart::new(0, 640.0, 360.0, 1.0));
    let nudge = data::encode(&0.5f32);
    let scenario = Scenario::new("the guide game ticks", start)
        .step(Step::press(Player(0), "chime"))
        .step(Step::pointer(
            Player(0),
            0,
            PointerPhase::Down,
            [120.0, 80.0],
        ))
        .step(Step::message(Player(0), "guide.nudge", nudge))
        .step(Step::advance(1))
        .expect(Expect::cue(
            "guide.chime",
            None,
            1,
            JournalRange::SinceTicks(4),
        ))
        .expect(Expect::message("score", 1, JournalRange::SinceTicks(4)))
        .step(Step::release(Player(0), "chime"))
        .step(Step::save_load())
        .step(Step::rollback(1))
        .step(Step::record_replay())
        .expect(Expect::world(Condition::new("six ticks", ticked)))
        .expect(Expect::budget(Budget {
            kind: BudgetKind::RowsWritten,
            at_most: 32,
        }));
    #[cfg(debug_assertions)]
    let scenario = scenario.prove_scratch();
    scenario
}
// guide:testing:end

// guide:page
use exact_game_tiles::Tiles;
use exact_game_web::{Renderer, WebGame};

/// The game's identity, which a save carries and a load checks: the number of its
/// logic; it reads no simulation content. Its page and its window give this one.
pub const IDENTITY: Identity = Identity {
    logic: 0x6775_6964_6501,
    content: 0,
};

impl WebGame for GuideGame {
    fn producers(renderer: &mut Renderer) {
        renderer.add(Tiles::new(guide_atlas()));
        renderer.add(sprites());
    }
    fn identity() -> Identity {
        IDENTITY
    }
}

#[cfg(target_arch = "wasm32")]
exact_game_web::export!(GuideGame);
#[cfg(target_arch = "wasm32")]
exact_game_web_sound::export!(sounds());
// guide:page:end

// guide:window
use exact_game_native::Options;

/// `fn main() -> std::process::ExitCode { exact_game_native::run(window()) }`
pub fn window() -> Options<GuideGame> {
    let start = exact_game_native::Start::new(IDENTITY, GuideArgs::default());
    let start = start
        .seed(11)
        .producers(<GuideGame as WebGame>::producers)
        .consumer(|run, reader| exact_game_native_sound::consumer(&sounds(), run, reader));
    Options {
        title: "Guide",
        start,
        bindings: Some(bindings()),
        size: [640.0, 360.0],
    }
}
// guide:window:end

// guide:cost
#[cfg(debug_assertions)]
pub fn assert_spatial_cost(args: GuideArgs) {
    let mut sim = Sim::new::<GuideGame>(args, 7, Identity::default()).unwrap();
    let before = sim.edit(|world| spatial::of(world).work());
    sim.step(1);
    let after = sim.edit(|world| spatial::of(world).work());
    let cells = after.cells - before.cells;
    let bound = 48 + u64::from(args.dots) * 2;
    assert!(
        cells <= bound,
        "visited cells {cells} exceed the one-batch bound {bound}"
    );
}

#[cfg(debug_assertions)]
pub fn check_candidate_cost_at_two_sizes() {
    for dots in [8, 64] {
        assert_spatial_cost(GuideArgs {
            dots,
            ..GuideArgs::default()
        });
    }
}
// guide:cost:end

// guide:paged
use exact_game_tiles::{Cell, Layer, Obstacles, TileLayer, ONE_WAY, SOLID};
pub fn paged_values() -> PagedVec<u32> {
    let mut values: PagedVec<u32> = (0..262_144).collect();
    let checkpoint = values.clone();
    *values.get_mut(17).unwrap() = 9;
    assert_eq!(checkpoint.get(17), Some(&17));
    values
}

pub fn tile_level() -> Layer {
    let legend = [
        ('.', Cell::EMPTY),
        (
            '#',
            Cell {
                tile: 1,
                flags: SOLID,
            },
        ),
        (
            '=',
            Cell {
                tile: 2,
                flags: ONE_WAY,
            },
        ),
    ];
    Layer::from_text([0, 0], "....\n.==.\n####", &legend).unwrap()
}

pub fn tile_registration() -> Registration {
    Registration::new()
        .list(exact_game_tiles::list())
        .paged::<Layer>()
}

pub fn tile_picture(read: &Read, present: &mut Present) {
    present.global(|out| {
        let layer = out.resource::<Layer>(read);
        out.instance("ground").look(TileLayer::new(&layer));
    });
}

pub fn walk_on_tiles(
    world: &mut World,
    character: Entity,
    tile_entity: Entity,
    motion: Vec3,
) -> kinematic::Walked {
    let layer = world.resource::<Layer>().clone();
    let obstacles = Obstacles {
        layer: &layer,
        entity: tile_entity,
        on: 1,
    };
    kinematic::walk_against(world, character, motion, &obstacles)
}

// guide:paged:end

// guide:dense
pub fn drift_every_dot(world: &World, dx: f32) {
    world
        .query::<(&Dot, &mut Transform)>()
        .for_each_run(|_, (_, poses)| {
            for pose in poses {
                pose.0.translation.x += dx;
            }
        });
}

pub fn nudge_the_actor(world: &World, dx: f32) {
    world
        .query::<(&Actor, &mut Transform)>()
        .for_each(|(_, mut pose)| pose.0.translation.x += dx);
}

#[cfg(debug_assertions)]
pub fn check_dense_cost_at_two_sizes() {
    for dots in [8, 64] {
        let args = GuideArgs {
            dots,
            ..GuideArgs::default()
        };
        let mut sim = Sim::new::<GuideGame>(args, 7, Identity::default()).unwrap();
        sim.step(1);
        sim.reset_counters();
        sim.edit(|world| drift_every_dot(world, 0.5));
        let work = sim.counters();
        assert_eq!(work.guards_made(), 0, "a dense loop makes no guard");
        assert_eq!(work.mark_passes(), 1, "one pass marks the page");
    }
}
// guide:dense:end

/// The physics chapter's examples, beside the rest so the check reads both.
pub mod physics;

/// The section names whose examples the guide check keeps synchronized.
pub const SECTIONS: [&str; 21] = [
    "shape",
    "state",
    "determinism",
    "input",
    "seen",
    "cameras",
    "spatial",
    "contact",
    "steering",
    "clips",
    "outputs",
    "saves",
    "testing",
    "page",
    "window",
    "cost",
    "paged",
    "dense",
    "physics",
    "physics-tick",
    "physics-check",
];

/// Checks that each named source region occurs unchanged in the guide.
pub fn check_examples(guide: &str, source: &str) -> Result<(), String> {
    for section in SECTIONS {
        let open = format!("// guide:{section}\n");
        let close = format!("// guide:{section}:end");
        let Some((_, after_open)) = source.split_once(&open) else {
            return Err(format!("guide source has no '{section}' example"));
        };
        let Some((example, _)) = after_open.split_once(&close) else {
            return Err(format!("guide source has no end for '{section}' example"));
        };
        let block = format!("```rust\n{example}```");
        if !guide.contains(&block) {
            return Err(format!(
                "guide example '{section}' differs from its compiled source"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        bindings, check_examples, exercise_state_boundaries, scenario, GuideArgs, SECTIONS,
    };
    use exact_game_core::{
        data, Delivery, Identity, InputEvent, InputKind, Player, Pointer, PointerPhase, Policy,
        Settings, Sim, Size, Tick, Transform, View, ViewId,
    };
    use exact_game_input::{ConnectionId, Device, Hub, RawEvent};

    const GUIDE: &str = include_str!("../../GUIDE.md");
    const SOURCE: &str = include_str!("lib.rs");
    const PHYSICS: &str = include_str!("physics.rs");

    #[test]
    fn every_guide_example_is_compiled_and_current() {
        check_examples(GUIDE, &format!("{SOURCE}{PHYSICS}")).unwrap();
        // 1,050 lines, 186 for the physics chapter, two for bloom, four for a new game's commands,
        // six for the lit-3D summary and 3D starter pointer, and two for the public docs notice.
        assert!(
            GUIDE.lines().count() <= 1_250,
            "GUIDE.md exceeds 1,250 lines"
        );
    }

    #[test]
    fn seeded_non_rust_edit_names_its_section() {
        let section = SECTIONS[0];
        let open = format!("// guide:{section}\n");
        let close = format!("// guide:{section}:end");
        let (_, tail) = SOURCE.split_once(&open).unwrap();
        let (example, _) = tail.split_once(&close).unwrap();
        let block = format!("```rust\n{example}```");
        let mutated = GUIDE.replace(&block, "```rust\nthis is not Rust;\n```");
        assert_eq!(
            check_examples(&mutated, SOURCE).unwrap_err(),
            "guide example 'shape' differs from its compiled source"
        );
    }

    #[test]
    fn guide_game_runs_end_to_end() {
        for (code, axis) in [
            ("KeyW", [0.0, 1.0]),
            ("KeyA", [-1.0, 0.0]),
            ("KeyS", [0.0, -1.0]),
            ("KeyD", [1.0, 0.0]),
        ] {
            let mut hub = Hub::new(bindings());
            let keyboard = ConnectionId(1);
            hub.join(keyboard, Device::keyboard("test"), Some(Player(0)), Tick(0))
                .unwrap();
            let [event] = hub
                .raw(
                    keyboard,
                    RawEvent::Key {
                        code: code.into(),
                        down: true,
                    },
                    Tick(0),
                )
                .try_into()
                .unwrap();
            assert_eq!(event.kind, InputKind::Axis("move".into(), axis));
            let mut moved =
                Sim::new::<super::GuideGame>(GuideArgs::default(), 11, Identity::default())
                    .unwrap();
            moved.input(event).unwrap();
            moved.step(1);
            let world = moved.world();
            let entity = world.query::<&super::Actor>().iter().next().unwrap().0;
            let point = world.require::<Transform>(entity).0.translation;
            assert!(
                point.x * axis[0] + point.y * axis[1] > 0.0,
                "{code} moved to {point:?}"
            );
        }
        exercise_state_boundaries();
        scenario().run::<super::GuideGame>().assert();
        #[cfg(debug_assertions)]
        scenario()
            .prove_scratch()
            .run::<super::GuideGame>()
            .assert();
        #[cfg(debug_assertions)]
        super::check_candidate_cost_at_two_sizes();
        #[cfg(debug_assertions)]
        super::check_dense_cost_at_two_sizes();

        let mut sim =
            Sim::new::<super::GuideGame>(GuideArgs::default(), 11, Identity::default()).unwrap();
        sim.input(InputEvent {
            at: Tick(0),
            player: Player(0),
            kind: InputKind::Pressed("chime".into()),
        })
        .unwrap();
        sim.step(1);
        let mut delivery = Delivery::new(sim.lifetime());
        assert_eq!(sim.deliver(&mut delivery, Policy::Live).unwrap().len(), 3);
        sim.edit(|world| {
            super::two_pass_update(world);
            let actor = super::actor(world);
            let _ = super::end_a_guard_before_another_read(world, actor);
            super::follow_other_actors(world, actor);
            let dot = world.query::<&super::Dot>().iter().next().unwrap().0;
            super::remove_dot(world, dot);
            exact_game_collide::refresh(world);
            let mut output = [exact_game_steer::Steer::ZERO];
            super::steer_school(world, &[actor], &mut output);
        });
        sim.present_all(&Settings::default()).unwrap();
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 640.0,
                height: 360.0,
            },
            1.0,
        );
        sim.view(&mut view, &Settings::default());
        assert_eq!(super::presentation_track(Tick(0)).at(Tick(12), 0.0), 1.0);
        assert_eq!(super::guide_atlas().cells(), 4);
        assert_eq!(super::shape_examples().len(), 6);
        let (text, numbers) = super::text_and_number_options();
        assert_eq!(text.string(), "READY\nSET");
        assert!(numbers[0].zero_pad && numbers[1].minutes_seconds);
        assert_eq!(super::sounds().sounds().count(), 1);

        let mut session = exact_game_web::Session::new(1, 1);
        session.bytes = data::encode(&GuideArgs::default());
        session.bytes.extend(11u64.to_le_bytes());
        assert_eq!(session.make::<super::GuideGame>(), 0, "{}", session.message);
        assert_eq!(session.attach(0, 640.0, 360.0, 1.0), 0);
        assert_eq!(session.advance(1), 0);
        assert_eq!(session.report(0, 1.0), 0);

        let held = exact_game_native::Command {
            held: true,
            ticks: 30,
            ..Default::default()
        };
        let (_, drawn) = exact_game_native::held::run(&super::window(), &held).unwrap();
        assert_eq!(drawn.report.tick, Tick(30));
        assert!(drawn.sound.is_some());
    }

    #[test]
    fn seeded_pointer_divided_by_32_is_refused() {
        let pointer = Pointer {
            position: [7_680, 5_120],
            view_size: [40_960, 23_040],
            view: 3,
            phase: PointerPhase::Down,
            ray: None,
        };
        let check = |(view, phase, point, size)| {
            assert_eq!((view, phase), (3, PointerPhase::Down));
            assert_eq!(point, super::Vec2::new(120.0, 80.0));
            assert_eq!(size, super::Vec2::new(640.0, 360.0));
        };
        check(super::pointer_values(&pointer, 64.0));
        assert!(std::panic::catch_unwind(|| check(super::pointer_values(&pointer, 32.0))).is_err());
    }

    #[test]
    fn seeded_wrong_sample_and_marker_order_are_refused() {
        let check = |(crossed, height): (bool, f32)| {
            assert!(crossed);
            assert_eq!(height.to_bits(), (16.0f32 / 30.0).to_bits());
        };
        let mut sim =
            Sim::new::<super::GuideGame>(GuideArgs::default(), 11, Identity::default()).unwrap();
        let sampled = sim.edit(|world| {
            let entity = super::actor(world);
            world
                .require_mut::<super::Playing>(entity)
                .seek(15 * super::clips::ONE as u32);
            super::advance_animation(world, entity)
        });
        check(sampled);
        sim.edit(|world| super::crossfade_marker_order(world, super::actor(world)));
        assert!(std::panic::catch_unwind(|| check((true, 0.25))).is_err());
        let old = vec!["start".into(), "top".into()];
        assert!(std::panic::catch_unwind(|| super::assert_marker_order(&old)).is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_repeated_spatial_batches_break_the_cost_law() {
        let result = std::panic::catch_unwind(|| {
            super::assert_spatial_cost(GuideArgs {
                wasteful_query: true,
                ..GuideArgs::default()
            });
        });
        let message = result
            .unwrap_err()
            .downcast::<String>()
            .map(|message| *message)
            .unwrap_or_default();
        assert!(message.contains("visited cells"));
    }
}
#[cfg(test)]
mod lending_tests;

#[cfg(test)]
mod paged_example {
    use exact_game_core::{Identity, Sim, Transform};

    fn walked_y(remove_platform: bool) -> f32 {
        let mut sim =
            Sim::new::<super::GuideGame>(super::GuideArgs::default(), 11, Identity::default())
                .unwrap();
        sim.edit(|world| {
            if remove_platform {
                world
                    .resource_mut::<super::Layer>()
                    .set([1, 1], super::Cell::EMPTY);
            }
            let character = super::actor(world);
            *world.require_mut::<Transform>(character) = Transform(super::at(1.5, 3.0));
            let tile_entity = world.spawn(());
            super::walk_on_tiles(
                world,
                character,
                tile_entity,
                super::Vec3::new(0.0, -3.0, 0.0),
            );
            world.require::<Transform>(character).0.translation.y
        })
    }

    #[test]
    fn seeded_walk_through_one_way_is_refused() {
        assert_eq!(super::paged_values().get(17), Some(&9));
        assert!(super::tile_level().solid_at([0, 0]));
        assert!(super::tile_level().platform_at([1, 1]));
        super::tile_registration();
        let check = |y| assert!(y > 2.0, "the walk passed through the one-way cell");
        check(walked_y(false));
        assert!(std::panic::catch_unwind(|| check(walked_y(true))).is_err());
    }
}
