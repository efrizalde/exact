<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Write a game

Every Rust block below is the exact text between a named marker in `game/guide/src/lib.rs`. Read the blocks in order as one small game. The guide crate compiles them together, runs their scenario and direct checks, and rejects any block that differs from its source marker while naming its section.

## Pinned Bun

- Install the version in the root `package.json` with `curl -fsSL https://bun.com/install | BUN_INSTALL="$HOME/.bun-<version>" bash -s "bun-v<version>"`, replacing both `<version>`s.
- Run commands with `$HOME/.bun-<version>/bin/bun`, after `bun install --frozen-lockfile` at the repository root: a page build refuses a bundler other than the `rolldown` that `package.json` pins.

## A new game

- **Create a game.** From the engine checkout, run `bun game/dev/game.mjs new <dir>` with a destination outside the checkout. The default starter is 2D. Add `--starter 3d` for a sunlit courtyard. Use lowercase letters, digits and single hyphens for the directory name. The copy gets its own crate and page names, logic number, workspace and lock. Its manifest pins the engine commit and names dependencies through the `engine` link. Use `--member` for a fixture under `game/` that shares the engine workspace.
- **Check your work.** From the game's directory, `./game test [filter]` runs hostless tests and lists names if the filter matches none. `./game prove` compares the native and Wasm runs of the drive from `tests/game.rs`. `./game inspect` captures start and settled frames or `--shot NAME:TICKS[:INPUT]` and `inspect/*.script` shots in `target/inspect/` and reports lighting, clipping and pixel changes. Add [`--grouped`](guide/SPATIAL.md#compare-several-shots-from-one-replay) to reuse the host for shots with the same input. `./game ship` tests, proves, builds stable and nightly pages against `page-records.json` and prints the directory to publish. For a custom page, [list its scripts and styles in `page.mjs`](web/README.md#include-files-in-a-custom-page). Add [`--webgpu hardware` or `--webgpu software`](web/README.md#check-a-release-in-chromium) to draw each release in Chromium. `./game guide` prints the linked engine's guide.
- **Switch engines.** `./game engine --at <path>` links a checkout of the recorded commit. To change the pin, check out the target first with `git -C engine checkout <commit>`, then run `./game engine "$(git -C engine rev-parse HEAD)"`. The tool checks the checkout, profiles, package fields, lock and toolchain. It runs `test` and `prove` under `target/<commit>/`. If they fail it restores the manifest, lock and toolchain file. Relink the previous checkout or restore its commit. Older checkouts run their own tools. Bare Cargo can reuse older code or shaders behind the link. For a direct build on a verified checkout, use `pin=$(git -C engine rev-parse HEAD) && cargo build --release --locked --target-dir "target/manual-$pin"`.

## 1. The shape of a game

`Args` is host- or scenario-supplied data. `registration` fixes the schema, tick rate, capabilities, and pause field before a world exists. `setup` writes the initial world once. `tick` receives `World`, `Input`, and `Args`; its authority is saved state plus deterministic caches rebuilt from saved state. It may write saved components and resources. `present` receives only `Read` and declares looks; it cannot change the simulation. `view` also receives `Read`, but configures one attached viewer's camera and a retained set of world-space looks seen by that view alone. What a person sees must be declared in `present` or that view set; it is never inferred from a component.

```rust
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
```

What goes wrong: register each list once. A duplicate is refused as “the list `NAME` is registered twice”.

## 2. State

A saved component belongs to an entity; a resource is one saved value for the world; a look is presentation only; a cue is output. Register the generated `list()`. Spawn bundles with `spawn`, add and remove one component with `insert` and `remove`, and remove an entity with `despawn`. Queries run in entity order.

A borrow or query guard remains live until it is dropped. For a `Copy` component, `for_each_with::<C>` lends each callback one writer and `OtherRows<C>`: `get(entity)` copies another row, and `iter()` walks the other rows for a search. Earlier writes in the loop are visible immediately. Pass that reader into a function to read while holding the writer. Stale generations and missing rows return `None`; the current row is refused with “read it through the writer”. This does not permit an arbitrary `get_mut` guard across a function taking `&World` to read that same component. Pass the lending reader instead; read the same row through the writer. Non-`Copy` components keep guarded access: collect ids or values, end that query, then write in a second pass. A root's `WorldPose` is its `Transform`, so a read of `WorldPose`, of any entity, holds `Transform` too: no query reads or filters on `WorldPose` and writes `Transform`, no loop that writes `Transform` reads `WorldPose`, and no `Transform` is written while a borrow or a query of `WorldPose` is live. Each is refused, naming both columns and both lines, with the fix that applies there. Read the world poses first and keep the values (`let at = w.require::<WorldPose>(e).0;`, or a query of `&WorldPose` collected), then write. A `.with::<WorldPose>()` filter on a query that writes `Transform` keeps every row, so drop it; a `.without::<WorldPose>()` filter keeps none, so the query writes nothing. A dense traversal holds every row it writes, so no filter parts it from a query of `WorldPose`: end one first.

```rust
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
```

What goes wrong: a conflict names both sites, for example: “`Actor` of entity 0v0 is written by the borrow at game.rs:10, so it cannot be read at game.rs:11”. Two queries that may overlap say: “end the first, or add `.without::<…>()` so the two cannot overlap”.

## 3. Chance, time, and determinism

Use `world.tick()`, `world.hz()`, and keyed `roll` or `roll_n`. A roll key is a stable description of the decision, and the entity plus ordinal distinguishes uses. A roll is addressed by the world's seed, its purpose, its key, its ordinal and a tick: `roll` and `roll_n` take the world's tick, and `roll_at(tick, key, purpose)` and `roll_n_at` the tick an event is due, so a game that processes an event late draws what its own tick would have. The simulation hash covers tick, rate, seed, chance mix, arguments, entity allocation, saved components and resources, pending input, emitted-output digest, and saved capability state. Looks, cameras, settings, derived caches, wall time, addresses, threads, and host math do not belong in it. State wrapping deliberately must use an operation such as `wrapping_add`; release builds check accidental overflow too.

A tick must not read a clock, random source, filesystem, network, thread schedule, address, `TypeId`, or padding. There is no fallback API for those inputs: make them stamped input, arguments, or saved state. Time away is not played: the page host tells the world a duration on restore or return from hiding, admitted at a tick and recorded for replay; the tick simulates it (LLP 1183.000 F8).

```rust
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
```

What goes wrong: every profile checks accidental integer overflow and reports “attempt to add with overflow”. For a timer that follows elapsed play across capped ticks, see the [runnable level timer](session/examples/elapsed_level.rs). Run `cargo run --manifest-path game/Cargo.toml -p exact-game-session --example elapsed_level` from the repository root.

## 4. Input

Bind `WheelTravel` with `bind_axis` for signed wheel lines per tick. A downward scroll of 100 CSS pixels gives `[0.0, -6.25]` at the default scale. The axis returns to its held value on the next tick. A game binds `PointerMotion` with `bind_axis`. Give it `AxisConfig::new(0.0, sensitivity)` in axis units per device unit, or the default scale of one. The session sums motion under capture, rounds once to sixty-fourths and adds it to the held level for one tick. Right and up increase the axis. Bind `WheelUp`, `WheelDown`, `WheelLeft` or `WheelRight` with `bind_action` and read `pressed`. Sixteen logical pixels make a wheel line. The page reads `movementX` and `movementY` in CSS pixels, right and down positive. It requests ordinary pointer lock so the platform keeps the player's acceleration setting (`unadjustedMovement` defaults to false). On macOS, AppKit reports motion in points. On Windows, Raw Input reports mouse counts for relative devices. Wayland supplies unaccelerated deltas in surface coordinates. On X11, XInput2 supplies raw valuator deltas. Both hosts pass Y through. The motion binding reverses it once to produce an up-positive axis. One scale can therefore turn different angles for the same hand movement. A game can set a different `AxisConfig::scale` in each host's bindings. Grey box uses the same scale on both.

Build one `Bindings` table per control scheme, and state it once, as `pub fn bindings() -> Bindings` beside the game's `IDENTITY`: the window's `Options` takes it as `Some(bindings())`, and so will the page's export. A game that states none (`None`) takes no device input; `Some` of empty bindings takes pointer contacts and binds no action. A host hands the session its device events (keys by `code`, the pointer in the host's pixels, a pad's buttons and axes, focus), and the session applies the bindings: what they mean is admitted at the next tick, a loss of focus releases everything held, and a rebinding (`Session::rebind`) releases what it no longer binds as it was, at the tick it is applied. A rebinding is the host's, not the world's: store it with the game's settings (`to_text` and `Bindings::parse` natively) and rebind with it when the game starts. Loading, restoring, rewinding and entering playback withdraw the device rules. The restored world releases actions, zeros axes and cancels contacts. A live host then presses the keys and buttons still down under its current bindings. Capture requires a fresh gesture. `pressed` and `released` are edges, `held` is a level, and `axis` returns two components. Use `pressed` for fast taps. `Player(0)` is merely the first player; bind every participating player.

Use W3C `KeyboardEvent.code` names for keys and `MouseLeft`, `MouseRight`, `MouseMiddle`, `MouseBack` or `MouseForward` for pointer buttons. Standard gamepads use `Gamepad*` names. On a device page, pair `gamepad: true` with `exact_game_web::export_gamepad!();` beside `export_devices!`. Export `gamepadShape` from `exact_game_web::devices::Physical::shape()` in the page schema as Grey box does. `Control::ALL` lists every accepted name. A refusal suggests the nearest spelling, such as `Space` for `KeySpace`.

Read raw contacts beside actions and axes with `input.player(player).pointers()`. It yields this tick's events in order. Each has `Down`, `Move`, `Up`, or `Cancel`; a `view` id; position and view size in integer sixty-fourths of a point; and an optional quantized world ray. Divide the two integer coordinates by 64 for points, as `pointer_in_points` does below. The coordinates use the named view and do not change with pixel scale. A UIKit game can also read two independent contacts on one surface. See [two-finger input on iOS](guide/TWO-FINGER.md).

A value sent into the world (the seed to buy, the item to sell) is a message, not an action: the host sends a typed value with `Sim::send(topic, value)` (a scenario with `Step::message`), and the tick reads `input.messages()` in the order sent; two in one tick both apply. `.pause("paused")` names a boolean field of `Args`. While true, ticks do not run; held releases still land, output waits, and no tick backlog accumulates.

```rust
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
```

Use `export_devices!(bindings(), wheel)` for wheel zoom during an absolute drag. A direction such as `WheelUp` consumes wheel travel over the canvas while the cursor stays visible and the page can scroll elsewhere. Use `export_devices!(bindings(), motion)` for captured look or `export_devices!(bindings(), pointer)` for look and wheel. Clicking the canvas requests capture. A resume control can call `game.grabPointer()` during its gesture. Use the page option `onPointerLockLost` to show the game's pause control. Grey box uses 0.0025 radians per device unit and 0.03125 radians per tick on I, J, K and L. WASD and the arrows walk relative to the player's heading. For simultaneous movement, look and buttons, see [touch controls](web/README.md#simultaneous-touch-controls).

## 5. What is seen

The one thing to know is that `present` declares the complete appearance from saved causes. It is given a `Read` and the settings, not the game's `Args`: what it needs from them, the setup writes into a resource.

To draw plain boxes and spheres, follow [Light a native view](guide/SPATIAL.md#light-a-native-view). Lit models (LLP 1183.007) use `assets! { pub FOX: Model = "models/fox.glb"; }` and `ModelLook::of(FOX)`; `.material(index).base(rgba).emissive(rgb).metallic(m).roughness(r)` overrides one named material for that instance, in a payload the instance has anyway. Export binary glTF with embedded geometry and relative PNG pictures. Static node placements flatten by material; `ModelAssets::socket` retains named transforms as shared metadata. The host creates `ModelAssets::new(shelf, catalogue)`, gives a clone to `Solids::models` before adding the producer, and uses a lit view and `Post::builtins().lit()`. Give the model an `.import` file containing `group "orchard"` (`start` is the default). After registration, `assets.group("orchard", bound)` requests record digests through `wanted`; feed them with `record`, then call `step` and submit `renderer.upload()` after every step, including the last. The bound is at least 256 bytes. Until a model's group has arrived its look draws its stand-in, `.stand_in(Solid::new(shape, material))` (one of the producer's first 256 shapes), and with none a magenta cube a part; the producer chooses at each frame, so nothing is rewritten when the group arrives. A pass is given a batch only where an owner draws. A picture another group already wrote is not written again, and a catalogue that places two pictures on one layer of a pool is refused, naming both. Base colour and emission use sRGB mip arrays. Normal, metallic-roughness (blue and green) and occlusion (red) use linear mip arrays. The normal follows the material’s normal scale and the mesh’s UVs. Occlusion strength controls how much the picture dims the environment. A look overrides material factors and keeps all five picture slots. The bake also accepts skins and node animation through `gltf::bake_at(bytes, path, hz)`; `BakedModel::clips` supplies simulation clips, while `asset::animation::AnimatedModel` borrows presentation curves. Animation names pair by `ClipId` and length. Declare root motion with `animations[i].extras.exact.rootMotion` (one scene-root node containing all unskinned binding nodes and influencing joints), and markers with `extras.exact.markers` (`time` in seconds and `name`). `exact_game_clips_indexed::sample_nodes` writes local poses; `asset::skeleton::compose` writes model matrices and the inverse-bound palette into caller slices. For skinning or moving rigid nodes, use `Solids::animated_models(assets, instance_capacity, matrix_rows_per_instance)`. To size the rows for this builder or `socket_models`, open each baked model with `AnimatedModel::read` and take the largest `node_count() + joint_count()` across models. If a model needs more rows, `ModelArrival::step` returns `Refused::AnimationRows` (`E0840`). Add the returned producer and keep its `AnimationState`, whose `assets()` handle starts animated group arrivals, register `animation_list()`, and emit `Animate::from(&FrameClips::read(library, Playback::Playing(playing)))` beside `ModelLook`. Frame phase advances the previous tick's playback; phase one uses the current state exactly. New owners hold their first state until their next tick. Keep the returned `AnimationState` to read a node matrix at a frame phase. Fades use `Playback::Fading` and blends use `Playback::Blending`; invalid clip pairs report a code and keep the rest pose. For a carried model or light, use `Solids::socket_models` instead of `animated_models`, register `socket_list()`, and emit `AtJoint::new(host_entity, "hand")` beside its look. `.offset(pose)` applies an explicit joint-local offset; the attachment owner's own pose is ignored. The host belongs to the world unless `.in_view(id)` names the same view as the attachment. World hosts may carry view attachments; a world attachment cannot read a view host. Chains, cycles, absent hosts and missing names report `A-socket-*` codes and draw nothing; an arriving host hides its attachments until ready. The attachment can itself emit `Animate`. Names resolve again when the host model changes, and colour, sun depth, reports and local lights share its composed frame position. For a carried light, call `socket_models(...)` then `socket_lamps()` before registration; ordinary `lamps()` beside sockets and lamps enabled before `socket_models` are refused. For local light without sockets, enable `Solids::lamps()` and list `exact_game_3d::lamp_list()`; declare `Lamp::new(colour, candela, range)` or `Spot::new(colour, candela, range, inner, outer)` at the scope's pose (`Place` on an instance). Cones follow negative Z, in radians. Each view uses the nearest 256 local lights. They cast no shadows by default. To enable shadows, register `local_shadow_list()` alongside `lamp_list()`. Call `solids.local_shadows(LocalShadows::new())` after `lamps()` or `socket_lamps()` and before adding the producer to the renderer. Add `.look(LampShadow)` beside each `Spot` or `Lamp` that should cast shadows. The default atlas holds 16 tiles. A `Spot` needs one tile and a `Lamp` needs six.

A page or a session arrives a game's model groups through `Session::shelve_with(catalogue, add)`: `add` is given an `Adding`, which adds producers and nothing else (a new device generation, and the target format that changes with one, are the session's), refuses a catalogue that lacks a model the game draws, before it adds the producer, and returns the game's `Arrives`, whose `step` is given the bytes the host's `Session::layer_bound` allows (a mebibyte unless set) and spends them across every group it writes in that step. A host gives records through `Session::arrives`, a guarded call of the session; `wanted`, `record` and `absent` refuse such a shelf. The session runs no tick and shows no frame until every group is written and an upload has put it on the device (`src/host.rs` and `src/art.rs` of Plant Life). A model whose geometry another shares is better drawn as that one with its material overridden: one model is one batch. A page whose art is generated names what makes it in its `page.mjs` (`made`), which the bake's refusal of a missing file repeats; Plant Life's page is built from nothing by `bun game/fixtures/plant-life/build.mjs`.

A sprite chooses region, size, tint, layer, order, blend, pivot, and flips. `Atlas::new(size, grid, rgba)` divides an image into uniform cells; `Atlas::flat` below makes four cells in two columns. Shapes have `circle`, `ring`, `arc`, `rounded_box`, `line`, and `capsule` constructors, plus fill, outline, layer, order, and blend. `Text` adds alignment, line gap, glyph set and the same drawing styles. `Number` adds digit count, zero padding, decimals, percent and minutes-seconds formats. Draw order inside one producer is blend class, layer, order mode, order value, then a stable owner/part tie-break. Use `Blend::Alpha` for translucent colour.

Across producers, `layer` orders opaque and cutout looks through depth: at one world `z` a higher layer is in front, whichever producer draws it and whichever was added first. Layers -127 to 127 are distinct, and they tie on a view's two planes: a positive layer never carries a look past the near plane, so a look on or just inside it is drawn there, tied with the layers above, and every layer of a look on the far plane draws at depth zero. Looks keep their `z` order whatever their layers when they are an eighth of a unit apart in an orthographic view, and in a perspective view when they are farther apart than 1/16,500 of their distance from the camera. `order` does not cross producers: two producers' looks on one layer at one `z` draw in the order the producers were added. Blended looks (`Blend::Alpha`, `Blend::Add`, and `Text` and `Number` unless made opaque) test depth without writing it, so an opaque or cutout look in front of one, nearer or on a higher layer at its `z`, hides it from any producer, and otherwise they draw in the order their producers were added.

The built-in text set is monospaced 5x7 printable ASCII. Lines break only at `\n`; start, centre, and end alignment are about the look's anchor. A missing character uses the set's replacement cell and appears in the look report. `Text` holds at most 128 UTF-8 bytes inline. It does no shaping, reordering, or localization. Put longer reading text or another script in an app node pinned to the world.

An edit writes each glyph whose cell or position changed and the summary when its bounds or counts changed: at most the resulting text's character count plus one. Replacing an equal-advance character writes one glyph; inserting at the front, changing a proportional advance, changing a kerned pair, or changing a centred line's length may move the suffix or the whole line. An unchanged text writes nothing.

A game-provided `GlyphSet` is an RGBA image plus one cell, finite advance, and pen offset per character, a line height and baseline, a replacement character, and an optional sorted pair-kerning table. Register it through `Sprites::glyph_set`; converting a font file and rasterizing it happen in a tool, not in the engine.

Pictures from files (LLP 1183.006) are declared once in `assets!`: `pub KEEPER: Picture = "art/keeper.png";` names a picture under `assets/`, and `pub SIGN_BOARD: Rectangle = "art/sign.png#board";` one of its named rectangles. The settings beside a file (`art/sign.png.import`) cut it: `grid 4 1`, or `rect "board" 0 0 24 12 pivot 12 12` a line, the pivot from the rectangle's top left in its pixels; `filter linear` or `nearest` chooses its sampling (the manifest's by default). The bake refuses a rectangle's name that is not in its picture's settings, naming the nearest. For layered animation, [import an Aseprite sheet and its tags](asset-bake/ASEPRITE.md).

`Sprite::of(KEEPER).frame(n)` shows a cell of a grid, counted along rows, about the sprite's `pivot` (its centre unless set), as a computed atlas's cell is; `Sprite::of(SIGN_BOARD)` shows a named rectangle about the pivot its settings state. A `Rectangle` is data a game's Rust holds: a component may hold one, and a save keeps its picture and its name's key; scene and table text do not name one as `path#name`. A rectangle renamed since is a missing one: the bake refuses a declaration that names the old name, and a saved one draws its placeholder, with a development warning naming its picture. Add the producer with `Sprites::new(atlas).pictures(&shelf)`; pictures of either sampling and the computed atlas are one ordered batch, and a linear rectangle carries its own border, so its edge never samples a neighbour. A look whose picture has not arrived, or whose frame is past its sheet, draws nothing in a delivery and a rectangle of magenta in a development build; a frame past its sheet warns once in development, naming its picture and its frame. A pending sprite or kept tile already has its pose, order and subscriptions; the next sync after the shelf is ready changes only its picture payload, even with no present. A producer whose sprite pictures precede the first look can use `pictures_with::<false>` (or `kept_with::<false>` for a kept atlas, `Tiles::of_with::<false>` for tiles) to omit waiting; an earlier sprite look is refused.

A picture baked with `tiles` or `glyphs` beside it is kept whole, the size of its file, as its producer's own texture, and is declared `Texture`: `pub GROUND: Texture = "art/tiles.png";`. The bake refuses a `Picture` that names such a file (a sprite does not draw it) and a `Texture` that names any other. `Tiles::of(&shelf, GROUND)` takes it where `Tiles::new` takes an `Atlas`, with the same cells; a tile past its cells, as in a save made before the picture was baked again smaller, draws the placeholder. A second atlas draws a look of its own, since one producer draws a look: `Tiles::of(&shelf, WALLS).drawing::<Walls>()`, where `Walls` holds a `TileLayer` and implements `TileLook`. `Sprites::glyph_picture(&shelf, LETTERS, set)` adds a `GlyphSet` whose cells are in the picture's pixels; any number of sets may share a picture, and one producer draws from four pictures at most. Each picture is one array of its producer's, in whatever order producers are added; a picture two producers keep is written into both, and is two arrays: write `keepers 2` beside its `tiles` or `glyphs`, so the bake's ledger counts both. A development build refuses a keeper its settings do not state when the producer is added. They arrive with the pictures of `start`, and the first frame waits for them. `game/fixtures/easel` shows each.

Pixel-art grids are attached by `ViewId` and are off by default. `PixelArt::new([320, 180]).integer_scale(bars)` chooses the largest whole surface multiple and centres it. `.snapping()` rounds camera and look placement on the virtual grid at draw time. `.parallax(layer, factor)` scales camera translation for that producer's layer, where `1` is the world and `0` is fixed to the view. Register the path with `Sprites::pixel_art(options.clone())`, then call `options.attach(&mut renderer, view.id())` for each pixel-art view. World poses and interpolation stay unchanged, and an ordinary view of the same world keeps ordinary projection. For live sheet edits over a cached background, run the [Metal sprite editor](native/examples/atlas/README.md).

A view declares full-screen effects with `view.post` in the order they run. Register only the effect types the game uses: `exact_game_post::list()` and `Post::new().effect::<Vignette>()` install `Vignette`; `grade_list`, `tone_map_list`, and `outline_list` register the other built-ins when used. An effect receives and returns linear-light colour. The post wrapper performs the piecewise sRGB conversion once into the chain and once out, so an identity chain returns every colour byte exactly. `Outline` reads geometry that supplies a depth-only pipeline; a sprite-only view has no such depth and remains unchanged. A registered effect's pipeline variants are created the frame a view first draws them, so a chain with many effects starts as fast as one with few; `Renderer::materialize_pipelines()` creates them all on the first frame instead.

For a halo around lit lanterns, add `bloom_list()` to the game’s registration and `.effect::<Bloom>()` to its post producer. Call `view.post(Bloom { threshold: 0.9, intensity: 0.22, radius: 1.8 })` before `Grade` and `ToneMap`. The threshold selects bright input, intensity scales its added light, and radius is a percentage of view height. A page that always draws through its post producer can declare it once, `post!(lit; builtins, Bloom)`, and build its renderer with `Renderer::for_post`: the page then links one frame path where the builder links two.

Write a `Track` once when its cause happens instead of rewriting a look every tick. Today the only built-in look fields that directly take tracks are `audio::Voice.gain` and `audio::Voice.pitch`; `gain_track` and `pitch_track` set them. Built-in `Sprite`, `Shape`, and `Number` have no tracked fields. A custom look may hold tracks, but its producer must evaluate them. Declare its track fields with `tracks: [Flash(alpha, scale), Glow(0)]` instead of `looks:`. The macro generates `Look::until` in every build as their latest finite deadline; it returns `None` for an empty field list or an end beyond the tick range. Name every field: tracks before a semicolon and ordinary fields after it, for example `tracks: [Flash(alpha, scale; tint)]`. An omitted field fails compilation by name; track types are checked in both profiles. Full type paths match, and a type listed in both sections is emitted once. Ordinary `looks: [Still]` declarations retain their empty implementation and `None` deadline.

A scope call is identified by its turn. Call every scope in every present, in one order; put conditions inside scopes, and use `each` for a scope per entity. Development builds refuse a changed place or component; all builds refuse a changed component or call count. Restore and load start the sequence over. `each::<C>` reruns for an owner when its supplied row, membership, settings, or a recorded read changes. `out.resource` records a resource read. `read.before(tick)` answers whether the clock is before a deadline and wakes the scope when it reaches it; several reads retain the earliest future deadline. Use it for a finite look or the next quantized animation step, and `tick()` when the picture changes every tick. `global` likewise reruns when one of its recorded reads or the settings changes. Only `each_always` reruns every present. A read made while no scope is running belongs to the whole present, so a change reruns every scope. One scope owns all looks it declares for that owner; do not declare the same look of one owner from two scopes.

Built-in `Text` and `Number` place their baseline at the owner's local `y = 0`. `size` is the eight-row line height; capitals and digits occupy seven rows. Text aligns its pen by `Alignment`; numbers anchor their advance at the right.

```rust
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
```

What goes wrong: opaque translucent colour says “Shape fill has alpha below 255 with Blend::Opaque: choose Blend::Alpha”. An undeclared scope read says “the look `NAME` of OWNER differs when every scope runs: its scope reads something it does not declare; read a resource through `out.resource`, or use `each_always`”.

### Particles

Register `exact_game_fx::list()` and install `Sprites::new(atlas).particles_with(EFFECTS, options)`. Stating the game’s tick-rate constant with `effects! { hz: HZ; ... }` checks and packs content at compile time, removing the runtime compiler and packer; omitting `hz` compiles at installation at its supplied rate. Declare content with `effects! { pub SPARKS = Effect::burst(24).life(36).speed(2.0, 5.0).size(0.18, 0.0).additive(); }`. In the owner's presentation scope, read the saved cause and declare `Emit::burst(SPARKS).at(bell.rang_at).layer(5)`. Never use the tick when presentation happened as the cause. Lantern Field's bell shows this path in its page and window. `Effect::picture(first_cell, frames)` spreads atlas cells over the life; no picture gives a round dot, opaque through 0.35 of its radius and fading to its rim. `Effect::frames(&[Frame::Rect([x, y, width, height]), Frame::Picture { picture, frame }])` selects explicit regions; `Frame::Cell(cell)` can join the sequence. A constant table without explicit frames excludes region resolution. A zero ring-entry budget excludes the history implementation; a density change is then rejected and its owner reported.

For a local stream use `Effect::rate(72.0).life(90).sphere(1.0)` and `Emit::stream(EMBERS).density(fire.fuel).extent(fire.radius)`. Density is in 0..1; a birth keeps the density of its own tick. Extent scales the origin's volume, not speed or size. State a slot budget that fits all simultaneous generations: Lantern Field uses 24 slots and zero ring entries; changing density needs ring entries. Admission keeps a whole owner or names it as omitted. Every effect slot runs six vertices, including dead slots. The default admission limit is 16,384; the limit allocates no vertices itself. Choose the smaller budget your game needs. A restore presents before the renderer reads. Bursts and constant-density local streams reproduce from their declarations; retained density history reproduces within its restore depth. A load or a fork starts another history, giving older births its initial density. `Sprites::particles_reported_with(EFFECTS, options)` also links the CPU report: every living particle in draw order with its own size, colour and birth at the displayed time. Drawing-only installations omit it. The kind is linked only by installation; its shaders are compacted at compile time. Section 3 of LLP 1183.010 records the kind’s byte ceilings and what they buy.

### Lit 3D

For lit 3D worlds, pair `exact_game_3d::Solids` with `exact_game_post::post!(lit; builtins, AmbientOcclusion, ContactShadows, Bloom)` and call `renderer.light(ViewId(0))`. Enable only what the scene uses: `solids.shadows(Shadows::new().quality(ShadowQuality::High))` for 3-cascade sun shadows with 12-tap IGN Vogel-disk PCF, receiver-plane depth bias, and 10% cascade cross-fading, `solids.effects()` for procedural triplanar PBR `SurfacePattern`s (`Stone`, `Brick`, `Planks`, `Shingles`, `Stucco`, `Cobble`, `Grass`, animated `Water`), sunlit sky `Atmosphere::clouds`, wind sway, horizon dusk glow, Fresnel rim, procedural grids, clearcoat, linear fog, and surface FX (`effects_list()`), `solids.translucency()` for backlit foliage (`Material::translucency`), `solids.lamps()` for clustered `Lamp`/`Spot` lights (`lamp_list()`), `solids.glows()` for GPU-evaluated `Glow` tracks (`glow_list()`), `solids.ibl(EnvironmentMap)` for HDRI sky and reflection lighting, and `Particles3D` / `Emitter3D` (`particles_list()`) for 3D particles.

Use curated presets and architectural shapes instead of flat boxes and hand-guessed lux/EV numbers: `Shape::{beveled_cuboid, wedge, gable_roof, arch, extrude_polygon, lathe, heightfield, grass_tuft}` build beveled and organic geometry with unit normals; `Lighting::{golden_hour, day, overcast, twilight, night}()` emits calibrated `Sun`, `Fill`, `Environment`, and `Atmosphere` (including clouds) in one call (`lighting.present_with_atmosphere(out)`); and `LookPreset::{golden_hour, daylight, twilight, night}(lighting.exposure).contact_shadows(ContactShadows::sun(...)).apply(view)` applies horizon-based GTAO `AmbientOcclusion`, screen-space `ContactShadows`, `Grade`, `Bloom`, `ToneMap::filmic()`, and `Vignette` in linear-HDR order. See [Spatial physics and pictures](guide/SPATIAL.md#make-a-3d-scene-look-great) for executable lit-3D recipes and `game/starter/3d` (`--starter 3d`) for a complete runnable courtyard starter. After changing geometry, materials, camera framing, or lighting, run `./game inspect` (optionally with `--shot name:ticks[:script]` or scripts under `inspect/*.script`), check its luminance/clipping/delta report, and inspect the saved PNGs in `target/inspect/` before finishing.

## 6. Cameras

Camera motion belongs to a view and stays out of saves. Use `view.size_pixels()` in `Game::view` to [cull static scenery per view](guide/SPATIAL.md#cull-static-scenery-per-view), even when the window changes size while paused. A custom producer can [share one mesh between near and distant views](guide/SPATIAL.md#share-one-mesh-between-near-and-distant-views) and [lower the world resolution while keeping the HUD sharp](guide/SPATIAL.md#lower-the-world-resolution-and-keep-the-hud-sharp). For a large library of static models, try [packing meshes losslessly at build time](guide/SPATIAL.md#pack-static-meshes-for-delivery).

Call `view.camera` to set the camera directly. [Approaching Storm's detached cameras](fixtures/storm/README.md) use `./game inspect --example review` to capture several regions at the same tick. For a stateful rig, call `view.rig`. A `Follow` rig can add offset, dead zone, smoothing, look-ahead, and bounds. `cut_camera` skips interpolation across the current change. Each viewer owns its rig and camera history independently.

`view.look` and `view.instance` replace that view's retained overlay, demonstrated by `view-label` below. “Overlay” means view-specific looks drawn through the same camera unless a screen-space producer draws them. For a camera-independent screen-space HUD over any 2D or lit 3D view, register `exact_game_2d::hud_list()` and add `Sprites::screen_hud()` beside `Post` (`Post::builtins()` or `Post::new().lit()`): `HudRect`, `HudSprite`, `HudText`, and `HudNumber` draw post-tonemap and depth-free in `"post.hud"` using logical-point coordinates `(0, 0)` top-left to `(size_points.width, size_points.height)` bottom-right, with `HudAnchor::place(view.size_points(), view.safe_area(), box_size, offset)` for safe-area placement and optional `.clip([x, y, w, h])` scissoring. (For crisp virtual-pixel games, `PixelArt` parallax-0 layers also remain supported.)

```rust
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
```

What goes wrong: invalid rig geometry fails at construction. A dead zone outside the unit rectangle says “dead zone fractions must be in 0.0..=1.0”.

## 7. Where things are

The one thing to know is that a spatial query costs the occupants of every cell it reaches, not only its answers.

Choose `Grid::CELL` near the common query radius and collider size at the game's actual density. A much larger cell scans crowds; a much smaller cell makes one request reach many keys. `COARSE` moves very broad boxes to a shared coarse list. `Layers` are bits; `Filter::layers(mask)` keeps shared bits and `.except(entity)` removes an owner.

Use the batched forms—`within_each`, `in_box_each`, `nearest_each`, `ray_each`, and `ray_first_each`—as the ordinary path. Supply one result vector per request. Single-request `*_into` forms also reuse a vector; convenience forms such as `within` allocate. Keep game buffers with `world.with_scratch::<T, _>(|world, scratch| ...)`, where `T: Scratch + Default`. The first use each tick calls `clear`; later uses share that tick's contents. An unused scratch is not cleared. The callback can propagate and query the world. Use distinct wrapper types for distinct buffers; nesting the same type is refused.

Scratch is never saved, hashed, captured or available to presentation. `clear` must erase everything a tick could read from an earlier tick. A buffer may retain contents only if every use overwrites them before reading, as `SchoolScratch` does. Capacity survives. Saved causes belong in components and resources, never scratch. The spatial index remains a separate derived capability with its own rebuild proof.

In development, `sim.prove_scratch(n)` compares every tick with a reference made by saving and loading, rebuilding derived and capability state, then resetting scratch to `Default`. This costs a save/load, a second tick and two hashes per checked tick, so a development scenario can leave it on at that cost. `Settings { prove_scratch: true, ..Settings::default() }` does this during advance; a scenario opts in with `.prove_scratch()`. A mismatch names the first tick and every scratch type used there; when several were used the report does not isolate the culprit. These controls are absent from delivery builds.

In a development build, keep the read handle and call `view.work()` before and after a query to read a snapshot of rows, cells, runs, entries, selections and growths. It exposes no reset or mutation authority and is absent from delivery builds.

```rust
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
```

What goes wrong: a nonpositive or nonfinite cell fails with “a grid's cell is a positive, finite number of world units”.

## 8. Movement and contact

The one thing to know is that colliders describe space, while the kinematic tier moves characters and remembers trigger pairs.

Give an entity `Transform` and `Collider`. A sensor does not block; its `on` and `touches` masks decide trigger eligibility. `walk` continuously moves a root `Character` by this tick's motion and returns grounding, hit, and penetration facts. Call `touching::begin` once in setup and `touching::update` once per tick. The saved `Touching` list means “overlapped at the last update”; returned contacts say `Began` or `Ended`. A `Heightfield` shown to `touching::update_with` is known by its grid and its `version`, not its heights: change the version, from state the game saves, whenever its heights change; a development build reads a window of at most 4,096 samples each update and refuses heights that changed under one version.

`Contact` has `low`, `high`, and `phase`; saved `touching::Pair` has `low` and `high`. The entities are ordered, not “self” and “other”. A `Character` capsule is centred at its entity's translation: its bottom is `translation.y - height / 2`; `skin` is the gap the walk keeps from surfaces.

For direct tests use batched `raycast_each`, `overlap_each`, `overlapping_each`, and `sweep_each`; filters choose layers, exclusions, and sensor treatment.

```rust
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
```

What goes wrong: bad character data names the entity and asks for “a radius above zero, a height of at least twice its radius, a slope from zero to below a right angle, a step and a snap of at least zero, a skin above zero and below its radius, and a plane, if any, of a finite normal that is not zero”.

## 9. Steering

The one thing to know is that steering computes a desired velocity and facing; the game decides how to apply them.

Construct `Limits` with speed, turn rate, and tick rate, then optionally choose the XY or XZ plane. Behaviours include seek, arrive, flee, pursue, evade, wander, follow, and avoid. Use a weighted blend when all suggestions contribute; use a priority blend when the first meaningful suggestion wins. A school reads all member poses before the caller applies any output, so pass the full entity slice and an equally sized output slice.

```rust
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
```

What goes wrong: an invalid arrival radius says “arrive: `slow_radius` (…) must be 0 or greater than `reached` (…); set `slow_radius` above `reached` or to 0.0”.

## 10. Clips and tracks

The one thing to know is to put animation in saved time only when a tick needs its result. See [Layer a gesture over a run](guide/SPATIAL.md#layer-a-gesture-over-a-run) for two clips with separate clocks.

A tick-known clip lives in the content resource `Library`, is identified by name hash, and advances through saved `Playing`; its library digest belongs in each save's content identity. `advance` groups crossed markers by entity and then by run, with travel order only within a run. In a crossfade the source run's markers precede the destination's, and an entity's ordinary runs precede its blend-space run. Resolve `clip` through the library and index `clip.markers()` with `marker`; sample a run and call `Sampled::get::<T>(channel)` for a channel value, as `advance_animation` does. An optional root channel moves the entity. A presentation-only clip is art: keep it outside `Library` and sample it with `sample` or `Cursor`. `Track` and `Spring` evaluate in closed form without per-tick integration, and `Track::retarget` starts exactly between ticks.

```rust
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
```

What goes wrong: a zero-length clip is refused with “clip `NAME`: a length of 0 ticks; make it 1 to 65535”.

## 11. What leaves a tick

Output leaves only after confirmation. `emit(topic, value)` makes a durable typed message. `cue(kind, source, value)` describes an ephemeral event. Speculative ticks retain both until `confirm` makes them eligible. A `Delivery` cursor consumes each once per history under its policy. Use a look for a continuing effect. For sound, `audio::play` emits the `exact.audio.play` cue for a one-shot, a `Voice` look describes a continuing sound and a `Listener` look places the listener.

`SoundId::named` hashes a name. `Audio::sound` maps it to `Samples`, an `Oscillator` or `Noise`. A WAV under `assets/` bakes to sixteen-bit samples. Convert compressed audio to WAV before baking. To try lossless packing for `sfx/bell.wav`, put `pack-pcm` on its own line in `assets/sfx/bell.wav.import`. Compare Brotli sizes with and without the setting. Smooth tones often shrink, while noise can grow. Both formats store two bytes per sample. Decode either once at bank registration with [`record::sound` and `samples_into`](asset/src/record.rs).

`Audio::filter(name, Filter::low_pass(hz))` sets a one-pole filter. Choose low-pass, high-pass or both. `Audio::distance(name, model)` selects Web Audio's inverse, linear or exponential attenuation. By default the sound is unfiltered and falls as `1 / max(d, 1)`. Rollback preserves each continuing voice's phase and filter memory, so playback may briefly differ from a run without rollback. Loading restarts every voice. A hostless scenario observes outputs silently. Sections [14](#14-a-page) and [15](#15-a-window) connect the bank to the two hosts.

```rust
fn send_outputs(world: &mut World, input: &Input, entity: Entity) {
    if input.player(Player(0)).pressed("chime") {
        world.emit("score", world.tick().0);
        world.cue(CHIME, None, ());
        audio::play(world, HUM).at(entity);
    }
}
```

What goes wrong: a recorder refuses speculative observation as “observe requires confirmation; use the rollback recorder”. A mix can also clip on every replay and still match its digest. After `Mixer::render`, check `peak_dbfs` and `clipped_samples` on `AudioFacts::from_rendered(&mix)`. To [find the sounds playing at the peak](audio/src/mixer.rs), replay the same commands with `Mixer::render_unclamped`.

## 12. Saves, checkpoints, and replays

A save is canonical durable bytes and may be loaded by a compatible build. A checkpoint shares pages with one live history and is for cheap rollback; it is not a save. `restore` stays in the same history, while `checkpoint.open()` starts a new one. A replay capsule starts from a save or arguments and records confirmed input plus periodic hashes; `Replay` validates identity, schema, input shapes, chance mix, and tick rate before playback.

`Registration::continues(current, old, steps)` lists a direct route from a saved identity to this build. Each old identity is listed once, and every list targets the same current identity. Lists never chain: if release A changes a `u32` from seconds to ticks in B, and B changes ticks to milliseconds in C, C's list for A must include both conversions. C's separate list for B contains only the second. Registering A to B beside B to C is refused, as are duplicate sources and an identity continuing itself.

Construct an opaque step with `data::migrate::<Old, New>(f)`, `data::renamed(old_id, new_id)`, or `data::dropped(id)`. A typed step is a pure `fn(Old) -> Option<New>` over one record; `None` removes the row. Steps over several components belong to a later interface. `Sim::load_reported` returns record and top-level field-tag counts: values supplied by a step are changed, while fields schema evolution fills are defaulted. Nested reporting is not yet available. Keep bytes written by each release and pass them to `exact-game-save-check::check` with their report, continuation drive and hash; it compares ordinary and reported loads before driving and checks the resaved identity. Hold confirmation before speculative work.

```rust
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
```

What goes wrong: restoring past output that already left is refused as “a checkpoint at tick … is at or before the confirmed tick …: what left the world then cannot be taken back; open the checkpoint as a new history”. A mismatched capsule says “capsule schema differs; use the recorded schema”.

## 13. Testing a game

The one thing to know is that a scenario is data: a frozen start, ordered drives, and read-only observations. For a test of the displayed animation, see [Check a boot between ticks](guide/SPATIAL.md#check-a-boot-between-ticks).

Start from arguments, a save, or a capsule. The example presses and releases an action, points into view 0, saves and loads, rolls back and resimulates, and records and replays. Run a scenario with `scenario().run::<G>()`, which returns a `Report`: call `report.assert()` in tests or check `report.passed()` for a boolean verdict (`report.summary.passed` is the passed-line count). Expectations inspect world conditions and what left ticks: cues, messages, looks (`Expect::look(Look::entity(entity, view).inside_view())`, which requires attaching render producers via `.renderer(|| { let mut r = Renderer::new(Default::default(), 0, 1); <G as WebGame>::producers(&mut r); r })`), budgets, or pinned world/output digests. A wait is bounded and reports the last observed value. `press` presses, releases and runs one tick; `release` releases and runs one; `hold` presses, runs its ticks and releases; `message` sends and runs one; `axis` sets an axis, which holds until another sets it, and runs one; `advance` runs its ticks. Retain seeded failures and show the scenario rejects each. `scenario.drive()` encodes a new-world start, fixed input steps and pin ticks; `drive::<G>` is the common native and wasm entry. Both refuse a drive with no pin, or with pins that are not at distinct, increasing ticks. `run::<G>` needs no pin. Add `.expect(Expect::pin(Default::default()))` after the last step to compare that tick across targets. State cost laws as counted ceilings and test at sizes at least eightfold apart.

To run one encoded drive natively and as wasm, give `game/scripts/architectures` a package and its write/run example: `game/scripts/architectures --histories exact-game-starter-2d drive` (`./game prove` from a game's directory). The example is one call, `exact_game_scenario::drive_program::<Game>(drive)`, which only writes or runs the encoded drive (`game/starter/2d/examples/drive.rs`); the script builds and loads the package's cdylib. With `--histories` each architecture runs the drive three ways, which must give the same pins: uninterrupted; saved and loaded back at its start and at every pin (`loaded`); and started again in a process that already ran it (`restarted`). A game with a page writes no hook: under the script's `cfg(exact_architecture)`, `exact_game_web::export!` expands the drive's exports too, so such a game does not also write `drive_exports!`. A crate with no page writes `exact_game_scenario::drive_exports!(Game);` in its `src/lib.rs` under `cfg(all(target_arch = "wasm32", exact_architecture))`, with no `unsafe` of its own, and declares `cfg(exact_architecture)` under its `[lints.rust]` check-cfg list.

```rust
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
```

What goes wrong: constructing with `Scenario::named` but no start is refused as “scenario has no start; construct it with `Scenario::new`”.

## 14. A page

`export!` supplies the wasm ABI; the page's JavaScript in `game/web` owns the browser clock, device, surface and raw events, and no game edits it. A game's page is a description beside its crate, `page.mjs`, and one command.

1. **The crate.** `[lib] crate-type = ["rlib", "cdylib"]`. Put `exact-game-native` under `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`, gate the window entry with `not(target_arch = "wasm32")` and `exact_game_web::export!(Game)` with `target_arch = "wasm32"`. A game that sounds also depends on `exact-game-web-sound` and invokes `exact_game_web_sound::export!(sounds())`. List its directory in `game/Cargo.toml`'s members.
2. **`WebGame`**: `producers` and `identity`, as below; the window's `Start` takes the same identity.
3. **`examples/schema.rs`** calls `exact_game_web::schema::print::<MyGame>(SEED);` for a page without a bridge. A [page with a HUD](web/README.md#the-page-schema) uses `schema::Bridge`. Both print `developmentCommands`, `input`, `argumentsShape`, `tickRate`, `seed`, and `export const names = {...};` (every list, column, look, resource, record and variant id to its name, naming each `PagedMap` and its `Entry` under the resource that owns it, as physics resources need, and refusing any other record under their ids). A game that sounds adds `examples/sounds.rs`, its bus and sound ids (`0x` and sixteen hex digits) to their names.
4. **`page.mjs`**, beside the crate's `Cargo.toml`, whose default export is the page. `name` is what `--game` takes; `package` is that crate's `[package].name`; `title`; `tier` is what the page links, and the build takes the ceiling under brotli from it and refuses a tier lower than the links: `simple` (160 KiB: the core and the 2D kinds), `sound` (208 KiB: those and sound), `capabilities` (220 KiB: colliders, the walk, steering, the spatial index, cameras and screen effects, without sound) or `whole` (300 KiB: the capability crates with sound, clips, tiles, scenes and device input). `start` is the game's `Args` over the options the page gives `open`, written `options => ({ ... })`. It must stand alone: the worker evaluates the object by itself, where only `options` and `BigInt` are in scope, so a constant of the module, `this`, `import` or a call but `BigInt(…)` is refused at its line and column; write the value inline. `keys` maps a key code to the action the page sends as `Pressed` and `Released`. A whole-tier page may instead play by the game's own bindings, as its window does: `devices: true` in place of `keys`, and `exact_game_web::export_devices!(bindings())` beside `export!`; the page then sends each key, the pointer and its buttons, and focus to the session's device rules, and `game.rebind(rows)` binds again from the page (`act KeyF` a line, or a target and four keys for an axis). It adds 20 KiB to the tier's ceiling (`DEVICES` in `game/web/pages.mjs`); Grey box (`game/fixtures/greybox`) is the example. The rest have defaults: `html` (the shared page), `seed` (the seed the page's worlds start from, held equal to the one `examples/schema.rs` prints; a game that is a workspace of its own states it), `dist` (`web/dist`), `record` (the rows `<name>-nightly` and `<name>-stable` of `game/web/bytes-recorded.json`), `check` (a check page: the `example` that builds its probes and the `wasm` it writes; `instrument: true` checks them on the engine's instrumented copy of the page, otherwise on the game's own page, which loads them by query; a `module` the page imports beside `open` needs its `exports`), and by toolchain `namesHeld` and `allowances`. A page with `store` (`{ save, settings, persist }`, named as the store allows) keeps a save the game refuses to load: `onError` reports the refusal, its bytes go in the store's own place under the save's name and the identity they were written under, where no author's name reaches, and a fresh world takes the save's place. The page reads them with `refused()` (`{ save, identity, bytes }`, or `null`) and removes them with `forgetRefused()`; nothing else replaces or removes them, the reset `forget()` included. Where they cannot be kept (one is kept already, or storage refuses), nothing is written: the refused save stays where it is, both refusals are reported, and the session runs fresh with every keep and setting refused until `forget()`, which permanently discards the refused save that could not be kept. A page asks for time away with `away: { topic: 'garden.away', most: 86400000 }`; export that topic as `U64` milliseconds. With `store`, the host captures its attended wall time with the world and admits the gap before the next tick in ordered spans at most `most`. Visible frames attend even while paused, and a backward clock changes nothing. When a prior save has no `wall`, a valid `resume.page.at` supplies it once. Startup tells after arrival and visibility reconciliation. In an away session, `save()` returns `{ bytes, wall }` and `load()` requires that pair; failed loads install neither field.
   A game whose refusals are typed (a `refusals!` table, as `game/fixtures/lantern-field/src/refusal.rs`) adds `refusals: { file: 'src/refusal.rs', count: 2, marker: 'use 1 for the normal field' }`: `file` is the table, relative to the description's directory; `count` is the number of rows it declares, and the build refuses another; its page's `refusals.json` is the engine's rows and these, no other game's. `marker` is a phrase of one of its sentences, which no delivery of the game may hold; without it that check does not run.
5. **One command.** `bun game/web/build.mjs --game NAME --record` builds the delivery and records its reading and ledger; `--toolchain stable --record` does the same on stable. From then `bun game/web/build.mjs --game NAME --check` holds the page to its record and tier; a row over its tier states `"tierAllowance": {"bytes", "for"}`, whole kibibytes above its excess and why, and its tier's limit is the ceiling, that and the 512 a record allows for the checkout. `--record` never changes an allowance; `game/web/tests/bytes.test.mjs` holds their table. Add `--development --serve` to open it (delivery builds require a pinned optimizer for the host platform in `game/scripts/optimizer.mjs`); `--help` lists the games. For a standalone game use `--game <dir>` from the linked engine checkout. The build uses the game's manifest, lock and `target/`, and keeps `page-records.json` beside `page.mjs`. A page may set `assets: 'assets'`, `looks: 'content'`, or both, relative to `page.mjs`. Supply `examples/description.rs` to write the exported description to its first argument. If a separate package declares the looks or pictures, set `lookPackage` to its name and put the example there. Declare pictures in `Game::finalize_description` and export `exact_game_web::export!(TheGame, supplied)` and `exact_game_web_pictures::export!(TheGame)`. For looks add `exact_game_web::export_looks!(Listed)`. The engine checks both inputs together. Development loads a separate `looks` file and deliveries compile those rows into Wasm. For a standalone page with `looks`, `./game prove` checks the same inputs and compiles the rows into the proof's Wasm library. The drive still starts from arguments alone.
6. **The page's HTML** (`html`, or the shared page) needs one UTF-8 declaration at the start of the head. Both `<meta charset="utf-8">` and `<meta charset="UTF-8" />` work. Remove any earlier `http-equiv="Content-Type"` declaration. The build ignores declarations inside comments and templates. The build inserts two elements that begin the start as the page is parsed: `<link rel="modulepreload" href="./host.mjs">` and an inline script that starts `./worker.mjs`, whose device is asked for as it loads. They go right after the charset tag, or, when the head holds a `<base>` or a `<meta http-equiv="Content-Security-Policy">`, after the last of those, so that both resolve and are governed as the page's own scripts are. The build reads the head as HTML does: a comment, a `template`, a quoted attribute value and the text of a `script`, `style`, `title` or `noscript` hold no element of the head's. Where it cannot read the head with confidence (a comment or such an element left open, a head whose end it does not find), it inserts nothing, says why in its output, and the page starts its worker at `open`. The script resolves the worker against the document's base URL, as the page's `import { open } from './host.mjs'` resolves the host; `open` resolves the worker against its own module's URL, takes the early worker only when the two URLs are the same, and otherwise ends it and starts its own. Keep `host.mjs` and `worker.mjs` together, as the build writes them. A worker no `open` took ends at `pagehide`, and a start that fails ends its worker. A policy that forbids inline scripts (a `script-src` without `'unsafe-inline'`, whether in a `meta` or a response header) refuses the inserted script: the page still starts, at `open`, without the head start.

Belfry's description, the worked example:

```js
/** Belfry's page: a climb past bells with tiles, clips, capabilities and sound, a whole 2D game's tier, with its own HTML. */
export default {
  name: 'belfry',
  package: 'exact-game-belfry',
  title: 'Belfry',
  tier: 'whole',
  html: 'web/index.html',
  shaders: 'tiles, sprites, shapes, numbers and text in fixture.wasm; sounds are generated by the mixer module; the atlas is generated at startup',
  start: options => ({ paused: false, soot_speed: options.sootSpeed ?? 0.85, cinder_interval: options.cinderInterval ?? 80 }),
  keys: { ArrowRight: 'right', KeyD: 'right', ArrowLeft: 'left', KeyA: 'left', Space: 'gust', ArrowUp: 'gust', KeyW: 'gust', KeyR: 'restart' },
  // Names its delivery still holds until their owners change: the engine's hand-written shapes, the tiles' and the paged map's,
  // looks declared by type name; stable also keeps panic messages' type names. Each only falls.
  namesHeld: {
    nightly: ['Colour', 'Entity', 'Entry', 'Frame', 'Layer', 'Number', 'PagedMap', 'Pose', 'Quat', 'Rotation', 'Shape', 'Sprite', 'Text', 'TileLayer', 'Vec2', 'Vec3'],
    stable: ['Cell', 'Colour', 'Entity', 'Entry', 'Frame', 'Layer', 'Number', 'PagedMap', 'Pose', 'Quat', 'Rotation', 'RunState', 'Shape', 'Sprite', 'Text', 'TileLayer', 'Vec2', 'Vec3', 'WorldPose'],
  },
  allowances: { stable: { sort: 25_858 } },
};
```

The build refuses a description before compiling, naming the field and its form: a field missing, a tier unknown, a package that is not the crate beside it or no member of the workspace, a `start` not written `options => ({ ... })` or not standing alone, a `check.module` with no `check.exports`; and after compiling, a tier lower than the delivery links. A delivery with no row names the `--record` command. Two refusals ask for a line in the description: a name the delivery holds that the sidecar owns (`namesHeld`, a list that only falls; stable keeps panic messages' type names), and a kind of function over its ceiling, such as float formatting (`allowances`, stating what links it). Belfry's clips use typed refusals, and its delivery's paged differences keep canonical key and cell data without float formatting. Tile query errors still retain float formatting on stable.

For a standalone game, [check the first draw in GPU Chromium](web/README.md#check-a-release-in-chromium) with `bun game/web/check.mjs --game <directory>` from the engine checkout. For a game-specific check, a module beside the page hands `checkPage(name, { check })` (`game/web/tests/page.mjs`) a function of a browser, the page's origin and the profile. Belfry's `web/check.mjs` drives ten seconds of keys through the held page and compares the world's hash and the frame's digest with its pins, then holds the canvas to the frame with `assertPresented` (a region the first room colours). Each seed (`--seed key-does-nothing`, `start-dropped`, `unpresented`) must make it fail on every profile.

To draw a published sprite with Canvas 2D from a single offline HTML file, follow the [device-free page example](web/examples/canvas2d/README.md). For a HUD in HTML, declare `const COUNT: Publication<Record> = Publication::named("count")`, register `publish::list()`, and state `out.look(Publish::new(COUNT, &record))` in `present.global`, reading saved state through the scope. Add `exact_game_web::export_bridge!()` beside the game export and `export_messages!()` when the page takes events; a custom `calls!` list that exports `bridge_new` must also export `bridge_history(s, reader) -> u64`, returning `reader.history(s)`. In `examples/schema.rs`, call `exact_game_web::schema::Bridge::new(&ACTIONS).publication(COUNT).print::<MyGame>(SEED);`. Add `.message_in(ADD)` for a topic the page sends and `.message_out(ADDED)` for one it receives, as in [the counter](fixtures/bridge/examples/schema.rs). A game's own page uses `open(canvas, { keyTarget, onPublish, onMessage, onError })`; an embedding app asks for `embed: { html, command }` in `page.mjs`, imports `mount` from the built `embed.mjs`, and passes `keyTarget`, named argument literals, `onRecord(record, sequence)`, `onError(reason)` and optional `onRefused(reason)`. `mount` returns `{ ready, post(text), close() }` at once: `ready` resolves `true` after the callback for the first snapshot’s end mark, with an empty record when nothing is publishable, resolves `false` when closed first, and rejects on startup failure; `post` returns `true` when taken and `false` when refused, reporting refusals only to `onRefused`; `close` never waits. The adjacent `bridge.json` lists served files, the command, and every publication's plain shape, largest canonical encoding and nested limits, or `plain: null` for a tuple or enum with fields. Publications retain the latest bytes, withdraw when omitted, restate on attachment or restore, and are absent from hashes, saves and capsules; strings default to 4,096 UTF-8 bytes, sequences to 256 items, a packet to 64 KiB and the assembled record to 262,144 bytes of the publications’ canonical encodings, checked by the worker before posting. A published `None` remains `null`; only a withdrawal deletes the field. Snapshots span packets as needed and are assembled before their end mark calls the page. Packets name their history so a load or restore drops a held older record. A 64-bit integer outside ±(2^53 − 1) is refused at its field path. The worker holds one packet until its acknowledgement, which follows `onRecord` when a record is delivered; it coalesces waiting publications by name. In a HUD that returns a `Result`, use the same declaration as the publisher and write `let Some(record) = sim.looks().read_publication(COUNT)? else { return Ok(()) };`. Only a missing value skips the draw. Propagate or log the error. Calling `.ok()?` on a decode result hides a mismatched record as a missing value. A native embedder calls `Session::publications()` then `take_publications(&mut reader, callback)` after presenting. A live page advances from `performance.now()`; hold it with `game.clock("held")` before `advance(n)`.

```rust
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
```

What goes wrong: explicit advance under the live clock says “clock live; fix: hold it before explicit advance”. If an animation stops when you release a key, [request frames while the camera is still](web/README.md#animate-with-a-still-camera).

## 15. A window

The window runs the same world as the page. `exact_game_native::run` takes the game's `Options` (its start, made from the game's `Identity` and its arguments, with its seed and the producers that draw it; its `Bindings`; its view's size in points) and reads the command line. A save carries the identity, and a load of another game's save is refused. With no flags it opens a window. For a native pixel assertion and software-adapter setup, see [Check the delivered pixels](guide/SPATIAL.md#check-the-delivered-pixels). The window's thread only forwards events; a world thread owns the world and the device, ticks, draws and presents in turn, and rests, submitting nothing, while nothing changes. The window hands its keys (by their W3C names), buttons, pointer and focus to the session, which applies the game's `Bindings` as section 4 says; a pointer arrives in sixty-fourths of a point of the view. For native controls above a game on macOS, see [AppKit drag ownership](native/tests/overlay/README.md). The [UIKit map preview](fixtures/drift/examples/uikit/README.md) runs on simulator and device. It draws before play and pauses the game as you preview independent maps. The [AppKit window](session/examples/appkit/README.md) drives two sessions from one display link and restores each tick and phase.

Install `exact_game_native_sound::consumer` on `Start` with the page's `Audio` bank. The live window opens the default output after the first turn. Use `world.volume(exact_game_audio::BusId::MASTER.0, 350)?` to set [listener volume](web/README.md#sound) to 35%. A held run opens no device and records the mix digest before listener volume.

`--held --ticks N` draws the same frames on each run, without a window or clock. `--input FILE` gives it a script, one step a line: `30 key KeyD down`, `40 pointer 100 80 down` (pixels of the view, negative outside it), `41 lock granted`, `42 motion 0.0625 -2` (relative host units), `43 wheel 0 0.75` (lines), `44 lock lost`, `45 focus lost`, `50 size 400x300 2` (points at a scale), `55 args <hex>` (the game's arguments in the core's encoding, which is how a paused game resumes), `60 draw 0.5`. `--hash`, `--screenshot PNG`, `--report JSON` and `--save FILE` give what it ran to. A save holds the world. Loading releases its device controls and discards pending travel. A live host presses the keys and buttons physically down, and capture requires a new gesture. `--offscreen --seconds T` runs the live clock on an offscreen target and prints the frames' timings.

```rust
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
```

To time the same route, run `--seconds 20 --input FILE` in a window or add `--offscreen`. Use a start without a persistent store and a script of device events only. The script replaces physical input. Each event reaches its tick even when one frame spans several ticks. Allow time to run past the last event. To check the final simulation hash, repeat with `--held --input FILE --ticks N --hash`, using the reported tick for `N` and the printed `--size` and `--scale`. Keep the window size fixed because pointer positions are in pixels.

## 16. When it is slow or large

Run `./game inspect --report --json` for each screenshot's final frame. In `shots[].render_workload`, `render_passes` and `draws` count submitted commands. `direct_indices` and `direct_vertices` count indexed and nonindexed inputs respectively, multiplied by instances. The `indirect_draws` subset has unknown input counts. For animated models, `./game inspect --report` shows current and peak slots, the limit and the number of owners drawing in their rest pose because the slots ran out. When slots open up, waiting owners resume automatically. Read `shots[].look_report.capacities` for each pool and `rejections` for counts by producer and code. Each retained `ModelLook` uses one slot, including rigid scenery and view overlays. The peak covers all views since the producer was created. To fix `A-animate-capacity`, raise the instance capacity in `animated_models` or `socket_models`, or retain fewer owners. Each extra slot reserves 48 GPU bytes per configured matrix row. Socket models also reserve 64 GPU bytes per slot. For timing, measure renderer `sync` and `frame` separately. Check scenario budgets and core counters for row writes, propagation and page copies, and the delivery build for code, data and compressed bytes.

1. A cell far from the common query radius scans crowds or many keys. Match the cell to radius and density, then batch.
2. A look rewritten every tick makes presentation and uploads dirty. Save its cause once and use a track or a scope dependency. Presentation-only values use `authored! { Listed { params: [], tables: [], looks: [Style => KEYS] } }`, `looks of Style` text and `out.look_row::<Style>(key)` or `view.look_row::<Style>(key)`. Set `Game::look_bake` to `authoring::look_bake::<Self, Listed>()`: its listing owns the constants and checks their description before the session is made. A game never conditions its listing or its reads on a build flag. Bare `looks: [Style]` declares no keys; an undeclared read raises typed E0751 even if its row exists. As with any refusal raised in a present, the session is poisoned and refuses further calls; the last complete frame remains published. A native host catches the refusal and a page host catches its instance's trap; the process keeps running. Reopen a checkpoint or make a new session after fixing the declaration.
The page build exports `authoring::describe`, bakes `--look-rust PATH --look-package PACKAGE`, and passes `EXACT_LOOK_ROWS_<PACKAGE>` and `EXACT_LOOK_DESCRIPTION_<PACKAGE>` (uppercase, hyphens replaced by underscores). A delivery listing look types without its bake is a compile error. A development session installs a replacement `LookPart`; look hints guide controls without constraining values. A page names its `looks` directory, exports `export_looks!(Listed)` and supplies a native `description` example. For buttons, derive `Data` on one `#[development_commands]` enum, list it in `Game::finalize_description` with `development! { description.commands::<Commands>(); }`, and read `input.development::<Commands>()` inside `development!` in the tick. The serving panel generates controls from fields and hints, checks their extents and answers each press with its admitted tick. Commands are replayable input; they change no look text or revision and cannot enter a capsule yet. Commands exist with `debug_assertions` or `--cfg exact_game_development`; every other build is a delivery, on every target. Retiring a command reserves its tag forever. A save with that command pending still loads and the game handles its unreadable payload at the next tick; Plant Life cues `Unreadable` once and leaves every other world quantity unchanged.
3. Allocation every tick obscures and enlarges work. Use `World::with_scratch` for game buffers and `school_each_buffered` for schools. Spatial cells retain empty run capacity and reuse it for new layer masks. Cell slots and run vectors keep their peak capacities until the index is rebuilt or dropped; a shrinking world does not give them back. New occupancy peaks can still allocate. The allocation law warms the whole digest script, restores and replays it, and checks the maximum over its warm ticks.

The executable law below checks visited cells for one spatial batch at 8 and 64 dots. Its retained seed repeats the batch once per dot.

```rust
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
```

What goes wrong: the repeated-batch seed is refused because its visited cells exceed the fixed 48 plus two per dot.

## 17. Paged state and tiles

`PagedVec<T>` and `PagedMap<K, V>` hold plain `Data + Copy` values; keys also implement `Ord`. Reads borrow a value, and vector writers mark on mutable dereference. Clones retain page references. `get`, `insert`, `remove` and key-ordered `iter` are the map interface. A vector's `push` into a shared partial tail copies that tail; at a page boundary it copies no existing page.

For a resource containing paged fields, implement both `PagedResource::paged_hash` and `paged_difference`, covering every saved field, and call `Registration::paged` after registering its list. `PagedDifference::vector` and the map's `first_difference` carry enclosing field tags. `Sim::first_difference` compares retained paged roots; the free `first_difference` compares external saves. Both name the index or key, comparing a common prefix before reporting a missing value. A paged registration suppresses the whole-resource warning.

`==` and `changes` answer from canonical saved contents, so a tick may use both. Vector equality includes NaNs and length; maps compare pairs independently of their physical slots. Changes visit exactly differing or missing indexes or keys in ascending order, omitting write-backs and moved unchanged keys. Shared subtrees cost one probe; unshared equal vectors compare every row once. A different cached hash proves inequality; an equal hash still requires comparison. A map whose mutation unwinds refuses further operations; open a checkpoint. Removing a key reuses its physical slot and retires an empty tail page. A map's contents are its entries as a save writes them, the key as it was inserted and its value: where `K`'s order reads less of a key than its encoding holds, replacing a stored key by one the order calls equal is a difference, and an `insert` over a stored key writes the value and keeps the key. What is not content must not reach a tick's state: a development build's work counters measure what one process shared and copied, and two borrowed rows' addresses say which pages a history shares; neither survives a load.

For sequential work, `read_page(start)` borrows a dense slice to the page's end. `write_page(start)` lends a guard for that span: its first mutable dereference copies the page if shared and marks the span once. Neither guard allows a structural change while it lives.

Tile queries cross cells along the motion, cache each chunk, and refuse after 65,536 candidate cells; shorten the query on refusal. Rays use collision ray semantics. `solid_at` excludes one-way platforms; `platform_at` asks whether one is present. Overlap blocks a platform only from above. Hits sort by distance, entity, then cell; a collider precedes tiles of the same entity.

A tile layer has sparse 8 by 8 chunks in signed cell coordinates, with y increasing upward. Text lists its top row first. Tile ids are one-based atlas cells; zero is invisible. Flags are `SOLID`, `ONE_WAY`, `FLIP_X` and `FLIP_Y`. `set`, `get`, `fill` and `rectangle` read or write saved cells. Empty cells are implicit. The vector and text examples below run in the guide's check.

```rust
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

```

Insert the layer during setup. Declare its `TileLayer` look from `present`, then add `Tiles::new(atlas)` to the renderer. The producer retains page marks and rebuilds only changed chunks. `TileLayer.layer` places tiles in front of or behind every other 2D look at their `z`, as section 5 says, and `order` sorts them within the tile producer. Keep `Tiles::report_index()` before moving the producer into the renderer, then call `chunk_report(&report.seen, &index)` for chunk rectangles and tile counts. The default `TileLayer.blend = Blend::Opaque` is cutout: atlas alpha below one half draws nothing, and surviving texels replace colour and write depth. Set `blend` to `Blend::Alpha` or `Blend::Add` for the same blending a shape uses. Fully opaque atlases keep the opaque shader.

`solid_at`, `overlap`, `ray` and `sweep_box` answer in cell/world units. Their contacts use the collision crate's normal, distance, point, depth and exactness, with the cell coordinate alongside. `Obstacles { layer, entity, on }` lets `kinematic::walk_against` use the same character solver for tiles and world colliders; `ONE_WAY` accepts downward crossings from above. Because `walk_against` needs `&mut World`, clone the `Layer` resource first, then let `Obstacles` borrow that cheap shared-page snapshot, as `walk_on_tiles` does. Collision coordinates must remain within 4,194,304 cells of the origin so adjacent cell edges stay distinct in the collision interface.

Text errors identify a bad legend, ragged rows, an unknown cell spelling or coordinate overflow; correct that input before installing the layer. Numeric tile refusals name these fixes: `E0401` orders rectangle bounds, `E0402` removes unknown flags, `E0403` supplies a valid collision shape, `E0404` reduces collision coordinates, `E0405` supplies a finite ray and positive direction length, and `E0406` splits a layer whose draw-part ids are exhausted.

## 18. When every entity moves

A loop that writes every row it visits can say so. `for_each_run` hands the closure each run of consecutive rows present in every term: the first entity's index and one slice a term, `&[C]` for a term read and `&mut [C]` for one written. A page whose every row matches is one run of 512. In exchange it marks every row of every written term it lends, changed or not, under one revision taken after its last call, and pays for a page once instead of a guard and a mark a row.

Use it where nearly every row is written each tick: a field of spinning cubes, a swarm. Keep `for_each` where a loop writes a few of the rows it visits, as `nudge_the_actor` below does: there the dense form would mark rows that did not change, and every reader of marks (presentation, the pose step, the renderer, the spatial index) would redo their work.

```rust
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
```

What it cannot do is what a slice cannot express. Each written column is held whole while it runs, so reaching another row of one through the world, even one the query does not match, is refused as a conflicting hold, naming both lines; read other columns freely, except `WorldPose` while it writes `Transform` (§2). It cannot change which entities exist, and it takes no `Option<&C>` term. A loop whose result depends on the order of rows within a slice is still caught by the order test (`Sim::permuted`), under which runs are one row long and come in the permuted order, and a development watch on a row inside a run reports its change as a guard's would.

## 19. Physics

Choose a tier: `exact-game-physics-2d` for a plane (bodies move in x and y and turn about z), `exact-game-physics-3d` for space. Both have the same calls, each in its own vectors (`apply_impulse` takes a `Vec2` in the plane and a `Vec3` in space). Register the tier, and in `setup` install its resources with `initialize` and the capacities of the world (`Limits`). `Limits::default()` is an empty world: give every capacity the content needs, or size them all with `Limits::sized(bodies, contacts, swept)`, where `contacts` counts each part's candidates (every part whose bounds meet it in a tick, touching or not). A step over a capacity is refused with `StepError::Capacity`, naming the `Limits` field that ran out, what it needed and its limit; the refused step writes nothing. Impacts are a report, not a capacity: a step with more strikes than `max_impacts` is accepted, `Impacts` keeps the first `max_impacts` in canonical order, and only tools read how many were dropped, so a game that counts hits undercounts on such a tick unless `max_impacts` holds every strike a tick can make.

A body is a root entity and one collider part for each shape. Checkpoints, forks, saves and rollbacks carry these components with the rest of the world. Loading rebuilds the physics indices. `spawn_body` takes a `BodyDef` (its motion, pose, velocities, damping, material, mass, whether it may sleep and whether it is swept) and the shapes (`BodyShape`: its source, its pose in the body, its layers and what it touches). Both are plain values: set their public fields after `new` (`def.swept = true`, `shape.layers = 0`). A planar pose turns about z: `rotation: Quat::from_axis_angle(Vec3::Z, radians)`. A source is a primitive (`Shape::Sphere`, `Shape::Capsule` or `Shape::Box`) in either tier, or a sealed shape from the world's table, which each tier holds in its own form and a game installs with `w.insert_resource`: in the plane, convex polygons and chains (`Shapes2D::seal(polygons, chains)?`, each a `Vec<Vec<Vec2>>`); in space, convex hulls and triangle meshes (`Shapes3D::seal` of `ConvexHull3D` and `TriMesh3D`). `ShapeSource::convex(i)` names a polygon or a hull, `ShapeSource::terrain(i)` a chain or a mesh. A joint holds an anchor of each of two roots, each in its root's frame, at a distance: `spawn_joint(w, JointDef::pin(a, b))` pins their origins together and `JointDef::distance(a, b, length)` holds them apart, rigidly until `hertz` is set (at most a quarter of the substep rate), which makes a spring damped by `damping_ratio`; a spring whose solver coefficients would not be finite is refused ("joint coefficients"), by `spawn_joint` and by the step alike. Each call validates its arguments before it writes a row. Mass comes from the solid shapes at a density unless given. Keep the entities in the game's own saved state, as `Shelf` does. The [spatial examples](guide/SPATIAL.md) show a compound with local offsets, a fast body, joint anchors and the two steps to seal a hull or mesh.

- **Static sampled terrain.** Import `exact_game_physics_heightfields::{self as heightfields, Heightfield}` and select `heightfields::register` at registration. The usual spatial `step` then walks the cells a mover can reach. Use `heightfields::register_rolling` to include rolling resistance. Seal the ground with `TriMesh3D::heightfield([nx, nz], [x0, z0], [dx, dz], &heights)?`, put the mesh in `Shapes3D`, and give a static body its `ShapeSource::terrain` ordinal. Supply one height per vertex, in rows along +X. Each cell splits diagonally from (min X, min Z) to (max X, max Z). The surface is one-sided and supports bodies approaching from its local +Y side. Keep the grid within 65,536 cells and its local coordinates within ±2²⁰. Place it in the world with the body’s pose. Contacts and strikes resolve to the binary32 spacing of the placed coordinates. At a world height of 2²⁰ the next greater height is ⅛ unit away.
- **Cylinder substitute and point-built hulls.** Import `exact_game_physics_hulls::AddedHulls`. `ConvexHull3D::prism(radius, half_height)?` gives a 24-sided solid along local Y with flat caps and up to 0.856% radial shortfall plus rounding. `ConvexHull3D::from_points(points)?` accepts up to 64 points spanning a volume and up to 64 boundary faces. Both enter the hull table and use `ShapeSource::convex`.

```rust
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_physics_2d::{self as physics, BodyDef, BodyShape, Motion};

/// The game's own record of its bodies: a resource, so saved and hashed with them.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Shelf {
    pub paddle: Entity,
    pub boxes: [Entity; 3],
    pub paddle_x: f32,
    /// Ticks in which a contact between two bodies began.
    pub touches: u32,
    /// The body a ray along the floor found at the last tick.
    pub seen: Option<Entity>,
}

components! { resources: [Shelf] }

/// The capacities of this world: the default is an empty world, which refuses
/// its first body's step.
pub fn limits() -> physics::Limits {
    physics::Limits {
        max_entity_slots: 64,
        max_bodies: 16,
        max_colliders: 16,
        max_active_pairs: 64,
        max_manifolds: 64,
        max_touching_pairs: 64,
        max_constraint_rows: 1024,
        max_impacts: 64,
        max_scratch_bytes: 1 << 20,
        max_map_row_slots: 256,
        ..Default::default()
    }
}

pub fn at(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.),
        ..Pose::IDENTITY
    }
}

pub fn block(x: f32, y: f32) -> BodyShape {
    BodyShape::new(physics::Shape::Box {
        half: Vec3::new(x, y, 0.5),
    })
}

pub struct ShelfGame;

impl Game for ShelfGame {
    type Args = ();

    fn registration() -> Registration {
        physics::register(Registration::new().list(list()))
    }

    fn setup(w: &mut World, _: &()) {
        physics::initialize(w, Some(limits()));
        let floor = BodyDef::new(Motion::Static, at(0., -0.5));
        physics::spawn_body(w, floor, &[block(10., 0.5)]).unwrap();
        let paddle = BodyDef::new(Motion::Kinematic, at(-3., 0.3));
        let paddle = physics::spawn_body(w, paddle, &[block(0.3, 0.3)]).unwrap();
        let boxes = [0., 1., 2.].map(|i| {
            let def = BodyDef::new(Motion::Dynamic, at(0., 0.5 + i));
            physics::spawn_body(w, def, &[block(0.5, 0.5)]).unwrap()
        });
        let shelf = Shelf {
            paddle,
            boxes,
            paddle_x: -3.,
            touches: 0,
            seen: None,
        };
        w.insert_resource(shelf);
    }

    fn tick(w: &mut World, input: &Input, _: &()) {
        shelf_tick(w, input);
    }
}
```

A tick drives its bodies, calls `step` once, then reads what the step left. A kinematic body follows its `move_kinematic` target and pushes dynamic bodies out of its way (`step_with_pushes` also names those it pushed, by a contact or by a swept response, published as an impact or not). A swept kinematic path may meet a fixed solid or another prescribed body within the lesser of contact slop and the larger inscribed radius of the two parts (zero radius for a chain or mesh face). This permits a resting slide on a thin surface and keeps two thin slabs from passing through each other. If the paths force the solids deeper, `step` returns `StepError::IncompatiblePrescribedPaths(pair)` with the two body keys. For a trapped dynamic body, `PrescribedSqueeze { contact, sources }` names the contacting roots and the prescribed root driving each, in the same order. The world still holds its pre-step poses and targets. Change the target that closes the gap, or move the other blocker clear, then retry the step. A dynamic body takes forces, torques and impulses; a nonzero one wakes it. A body that has moved slower than the sleep speeds for the quiet ticks (`PhysicsConfig`) falls asleep, unless its `BodyDef` does not allow sleep, a body of its island (the bodies it touches, and theirs) is still awake, or it touches a kinematic body that is moving: its velocity row carries `FLAG_ASLEEP`, and the step does no work for it until a contact, a force or an edit wakes it. A step of a world asleep writes no row and copies no page; a cold rebuild of its indices (`begin_cold_rebuild`) still does work for every body, asleep or not. For a swept step keep each linear and angular rate component, and its travel per substep, within 8,388,608. Root and target coordinates are limited to 2,097,152. The centre of mass and the collider reach used for support are limited to 134,217,728. A solid needs an inscribed radius of at least 1/1,048,576. Chains and mesh faces can have zero thickness. `SweepDomain { body, bound, value_bits }` identifies a root outside these limits and the bound it crossed.

`PublishedContacts` holds the contacts that began and ended at the step, by collider part (`c.low`, `c.high`, `c.phase`; `body_of(w, c.low)` is a part's body); a swept bounce that begins and ends within one step is an impact and never a contact. A query (`ray_first`, `query` with a ray, a sweep, an overlap of a shape, a point or a region, or the nearest) reads the world as it stands, the last step's index and the rows edited since, and writes nothing, so a tick may ask as often as it likes; each ask is work, which tools count in a development build (`query_counted(&mut sim, …)`). A swept body (`def.swept = true`) is advanced to its first impact within each substep. `Impacts` holds the strikes (`impacts.iter()`; an `Impact` names its parts as keys, `body_of(w, i.low.to_entity())`, with its `normal` and `impulse`): a swept pair that was open when the step gathered it and has not been struck that tick, closing faster than `linear_sleep_speed`, or a resting or already struck pair closing faster than `restitution_threshold`. A swept ball landing on a floor reports a strike. A ball resting, rolling or sliding on that floor reports none. An ordinary unswept ball landing on an unswept floor can begin a contact with zero impacts. Use a `Began` contact to count ordinary landings. A swept strike and the persistent contact it leads to can arrive on different ticks; a catch rule that needs both should remember the strike in saved state. A game reads a body's mass, centre and inertia with `mass_properties_of`, whether it sleeps with `is_asleep`, its parts with `body_parts`, a part's body with `body_of`, and sets damping after spawn with `set_damping`.

```rust
pub fn shelf_tick(w: &mut World, input: &Input) {
    let mut shelf = *w.resource::<Shelf>();
    let player = input.player(Player(0));
    // A kinematic body moves to the pose it is given, pushing what is in its way.
    if player.held("push") {
        shelf.paddle_x += 0.02;
        let pose = physics::KinematicMotion::Pose(at(shelf.paddle_x, 0.3));
        physics::move_kinematic(w, shelf.paddle, pose).unwrap();
    }
    // A dynamic body is moved by forces and impulses; a nonzero one wakes it.
    if player.pressed("hop") {
        physics::apply_impulse(w, shelf.boxes[2], Vec2::new(0., 4.), None).unwrap();
    }
    physics::step(w).unwrap();
    // Contacts began and ended at this step, between colliders.
    let contacts = w.resource::<physics::PublishedContacts>();
    let began = contacts.0.iter().any(|c| c.phase == physics::Phase::Began);
    shelf.touches += u32::from(began);
    // Queries read the step's result and write nothing.
    let filter = physics::QueryFilter {
        except: Some(physics::EntityKey::from_entity(shelf.paddle)),
        ..physics::QueryFilter::ALL
    };
    let origin = Vec3::new(-6., 0.2, 0.);
    let hit = physics::ray_first(w, origin, Vec3::X, 12., filter).unwrap();
    shelf.seen = hit.map(|hit| hit.body.to_entity());
    if *w.resource::<Shelf>() != shelf {
        *w.resource_mut::<Shelf>() = shelf;
    }
}

/// Whether every box sleeps: a body that has stayed under the sleep speeds for
/// the configured quiet ticks stops being stepped until something wakes it.
pub fn asleep(w: &Read) -> bool {
    let shelf = *w.resource::<Shelf>();
    shelf.boxes.iter().all(|&e| {
        let v = w.get::<physics::Velocity2D>(e).unwrap();
        v.flags & physics::FLAG_ASLEEP != 0
    })
}
```

A save carries every body, contact impulse and touching pair, and what an edit made since the last step still owes the next one; a load continues to the same hash. A fork with a zero byte budget is admitted when nothing is owed.

```rust
pub fn press(sim: &mut Sim, action: &str) {
    let at = sim.tick();
    let kind = InputKind::Pressed(action.into());
    let player = Player(0);
    sim.input(InputEvent { at, player, kind }).unwrap();
}

/// The stack settles and sleeps; the paddle wakes it; a save taken while it
/// moves loads and continues to the same hash; a fork runs the same.
pub fn check_the_shelf() {
    let mut sim = Sim::new::<ShelfGame>((), 1, Identity::default()).unwrap();
    sim.step(90);
    assert!(asleep(&sim.world()), "the stack comes to rest");
    press(&mut sim, "push");
    sim.step(150);
    assert!(!asleep(&sim.world()), "the paddle wakes the stack");
    let mut loaded = Sim::load::<ShelfGame>(&sim.save()).unwrap();
    // A fork copies no physics bytes when no edit is owed.
    let budget = ForkBudget {
        ticks: 120,
        bytes: 0,
    };
    let mut fork = sim.fork(budget).unwrap();
    for other in [&mut loaded, &mut fork] {
        other.step(120);
    }
    sim.step(120);
    assert_eq!(loaded.hash(), sim.hash());
    assert_eq!(fork.hash(), sim.hash());
    let shelf = *sim.world().resource::<Shelf>();
    assert!(shelf.touches > 0 && shelf.seen.is_some(), "{shelf:?}");
}
```

What determinism asks of the author:

- Read the world and what `step` returns, never the capability. Every field of the returned report is a function of the saved state and the tick's inputs, the same after a load. The work counters, how the indices were obtained and the impacts past capacity differ after a load or a rollback: they are in `tool_report(&mut sim)`, which a tick cannot call, since it holds the world and not the simulation (`rebuilt_equals` and `query_counted` take the simulation too).
- Write a body's rows only through the tier's calls. A row written back as it is changes nothing (binary32 equality, so a zero of either sign is one value): a pose, velocity or motion kind written each tick keeps a resting pile asleep, and a joint row changed and restored before the step keeps its warm impulse. A row changed at one tick and restored at the next still wakes its body, as the save between would.
- Keep entities in saved state, and iterate in entity order. Remove a body with `remove_body`, which takes its parts with it.
- Damp what should stop. A ball rolls until damping, a wall or rolling resistance stops it: register with `register_rolling` and call `set_rolling_resistance(w, root, arm)?`, which gives every collider the root owns, however deep, `RollingResistance { arm }`, an angular impulse against the spin across the contact of at most `arm` times its normal impulse. The step reads the column on colliders and refuses a nonzero arm written on a root that is no collider, as `spawn_body`'s roots are not ("rolling resistance on a root with no collider"): call the setter on the root instead. A world registered with `register` holds no rolling column and pays nothing for it.

`game/fixtures/wharf` (the plane) and `game/fixtures/cairn` (space: swept balls, a compound, a hull, a mesh and a level of several boxes) are whole games on the physics, with scenarios, rollbacks, pictures and pages.
