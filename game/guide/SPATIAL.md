<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Spatial physics and pictures

## Build a compound and drive its load

A body owns one entity per collider. For a deck and a rail, make two `BodyShape` values, offset the rail in the root's frame, and pass both to one `spawn_body`. With `exact_game_physics_3d` imported as `physics`, the placements look like this.

```rust
use exact_game_core::{math::{Pose, Vec3}, Entity, World};
use exact_game_physics_3d::{self as physics, BodyDef, BodyShape, JointDef, Motion, Shape, StepError};

fn rig(w: &mut World, pose: Pose, weight: Entity, length: f32) -> Result<Entity, StepError> {
    let deck = BodyShape::new(Shape::Box { half: Vec3::new(0.82, 0.10, 0.65) });
    let mut rail = BodyShape::new(Shape::Box { half: Vec3::new(0.06, 0.20, 0.65) });
    rail.pose.translation = Vec3::new(0.76, 0.30, 0.);
    let ferry = physics::spawn_body(w, BodyDef::new(Motion::Kinematic, pose), &[deck, rail])?;
    let mut joint = JointDef::distance(ferry, weight, length);
    joint.anchors[0] = rail.pose.translation;
    physics::spawn_joint(w, joint)?;
    Ok(ferry)
}

fn drop_parcel(w: &mut World, pose: Pose) -> Result<Entity, StepError> {
    let mut def = BodyDef::new(Motion::Dynamic, pose);
    def.linear_velocity = -Vec3::Y * 120.;
    def.swept = true;
    physics::spawn_body(w, def, &[BodyShape::new(Shape::Sphere { radius: 0.1 })])
}
```

Use `physics::body_parts(w, ferry)` to find the entities to dress. Each part's `Transform` is local to the root. Collect the entities before inserting a component on them.

Each joint anchor is local to its own root. The second anchor defaults to the weight's origin. Initial velocity is in world units per second. A swept strike can precede a lasting contact by a tick. Save the strike if a rule needs both.

A contact frequency must be positive and at most a quarter of the substep rate. When a step refuses `contact_hertz`, `StepError::FrequencyRange(range)` gives the inclusive limit for that world as `range.max_hz()` in Hz. At 30 Hz with one substep the limit is about 7.5 Hz.

## Seal a mesh or hull

A triangular plate facing up has its vertices in this order. The first seal checks the individual mesh. The second puts it in the world's indexed shape table.

```rust
use exact_game_core::{math::{Pose, Vec3}, Entity, World};
use exact_game_physics_3d::{self as physics, BodyDef, BodyShape, Motion, ShapeSource,
                            Shapes3D, StepError, TriMesh3D};

fn build_plate(w: &mut World) -> Result<Entity, StepError> {
    let plate = TriMesh3D::seal(vec![Vec3::ZERO, Vec3::Z, Vec3::X], vec![[0, 1, 2]])?;
    w.insert_resource(Shapes3D::seal(vec![], vec![plate])?);
    let surface = BodyShape::new(ShapeSource::terrain(0));
    physics::spawn_body(w, BodyDef::new(Motion::Static, Pose::IDENTITY), &[surface])
}
```

For a solid, `ConvexHull3D::seal(vertices, faces)?` takes one vector of outward-wound vertex indices per face. Supply the hulls in the first vector of `Shapes3D::seal(hulls, meshes)?`. Hulls and meshes each start at index zero. A body can contain both primitive parts and parts made with `BodyShape::new(ShapeSource::convex(0))`.

## Light a native view

Start from `bun game/dev/game.mjs new <dir> --starter 3d` for a complete sunlit 3D courtyard starter, or wire `Solids` and `Post` directly. Register `exact_game_3d::list()` and the optional lists for any features you turn on (`effects_list()`, `lamp_list()`, `glow_list()`, `particles_list()`), plus the post lists (`exact_game_post::list()`, `grade_list()`, `tone_map_list()`, `ao_list()`, `contact_shadows_list()`, `bloom_list()`). In the producers function, register shapes and materials, enable shadows and effects, add the solids and lit post producers, and request lighting for the host's view.

```rust
use exact_game_3d::{Lighting, Material, ShadowQuality, Shadows, Shape, Solid, Solids};
use exact_game_core::{math::Vec3, GlobalOut, ViewId, ViewTick};
use exact_game_post::{AmbientOcclusion, Bloom, ContactShadows, LookPreset, Post};
use exact_game_render_core::Renderer;

fn light_deck(renderer: &mut Renderer) -> Solid {
    let mut solids = Solids::new();
    solids.shadows(
        Shadows::new()
            .size(1024)
            .distance(40.0)
            .quality(ShadowQuality::High),
    );
    solids.effects();
    solids.dither_discard(false);
    let deck = solids.shape(Shape::cuboid(Vec3::new(0.82, 0.10, 0.65)));
    let teal = solids.material(
        Material::new([0.05, 0.40, 0.36])
            .roughness(0.32)
            .clearcoat(0.35),
    );
    renderer.add(solids);
    renderer.add(
        Post::builtins()
            .effect::<AmbientOcclusion>()
            .effect::<ContactShadows>()
            .effect::<Bloom>()
            .lit(),
    );
    renderer.light(ViewId(0));
    Solid::new(deck, teal)
}

fn present_mood(out: &mut GlobalOut<'_>) {
    Lighting::golden_hour().present_with_atmosphere(out);
}

fn view_mood(view: &mut ViewTick<'_>) {
    let lighting = Lighting::golden_hour();
    let d = lighting.sun.direction;
    LookPreset::golden_hour(lighting.exposure)
        .contact_shadows(ContactShadows::sun([d.x, d.y, d.z]))
        .apply(view);
}
```

Use the same ids in each entity's `Solid::new(deck, teal)` look. A fixed palette can name its slots and check the ids returned at producer setup.

`Lighting` ships five physically calibrated rigs — `day()`, `golden_hour()`, `overcast()`, `twilight()`, and `night()` — each pairing a `Sun` (shadows on by default; call `.shadows(false)` if your producer has no cascades), opposing sky `Fill`, `Environment` sky/fog, matching `Atmosphere` (wind, horizon dusk glow, Fresnel rim), and recommended `exposure` EV. Use `lighting.present(out)` when you do not enable `solids.effects()` so `Atmosphere` is never linked.

`LookPreset` applies effects in linear-HDR order: `AmbientOcclusion` (horizon-based GTAO over scene depth before exposure) -> optional `ContactShadows` (screen-space sun grounding at sub-texel scale) -> `Grade` (linear EV exposure with a non-negative black floor) -> `Bloom` (selective glow only above the exposed threshold) -> `ToneMap::filmic()` -> `Vignette`. Use `apply_builtins(view)` with `post!(lit; builtins)` to omit `AmbientOcclusion`, `ContactShadows`, and `Bloom` completely from a web delivery.

## Cull static scenery per view

For a moving camera or irregular terrain, try `Solids::cull()` before `renderer.add(solids)` to skip chunks outside the view. Run `./game inspect --shot wide:60 --report` before and after the change. A draw can submit fewer instances, so `direct indices` can fall even when `draws` stays the same.

For a fixed camera and a regular row, you can select the visible instances yourself. This viaduct has 129 piers over a kilometre. The portrait view below needs nine. Keep the total for the HUD in `present.global` and choose which piers to draw in `Game::view`. The session calls it when a view attaches or changes size, even while paused. Key each pier by its permanent position in the row so it keeps its identity as neighbours enter and leave.

The camera looks down −Z with a 90° vertical field of view. At depth `d` the picture extends `d × width / height` metres to either side. Use the far face of the pier and add its half-width so a corner can enter before the centre. Dividing by the spacing gives the number of piers on either side of the centre pier without scanning the row.

The native test in `main` builds frames without a GPU. It checks that a pier crosses each edge of the picture at all three sizes. Then it checks a second camera aimed at pier 12. Both cameras need nine piers in portrait, but they need different piers.

```rust
use exact_game_3d::{Fill, Material, MaterialId, Shape, ShapeId, Solid, Solids, Sun};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_native::{Session, Start};
use exact_game_post::Post;
use exact_game_render_core::Place;

const PIERS: i32 = 129;
const SPACING: f32 = 8.0;
const DEPTH: f32 = 71.5;
const HALF_WIDTH: f32 = 1.0;
const HALF_DEPTH: f32 = 0.5;

#[derive(Clone, Copy, Default, Data)]
struct Args {
    paused: bool,
}

struct Viaduct<const CENTRE: i32, const ALL: bool>;
impl<const CENTRE: i32, const ALL: bool> Game for Viaduct<CENTRE, ALL> {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
            .pause("paused")
            .list(publish::list())
            .list(exact_game_render_core::list())
            .list(exact_game_3d::list())
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(_: &mut World, _: &Input, _: &Args) {}

    fn present(_: &Read, present: &mut Present, _: &Settings) {
        present.global(|out| {
            out.look(Publish::new(Publication::named("piers"), &PIERS));
            out.instance("sun")
                .look(Sun::new(Vec3::new(-0.4, -1.0, -0.3), 12.0));
            out.instance("fill")
                .look(Fill::new(Vec3::new(0.6, -0.4, 0.5), 2.0));
        });
    }

    fn view(_: &Read, view: &mut ViewTick) {
        let lens = Lens::perspective(std::f32::consts::FRAC_PI_2, 0.1);
        let eye = Pose {
            translation: Vec3::X * (CENTRE as f32 * SPACING),
            ..Pose::IDENTITY
        };
        view.camera(Camera::new(eye, lens));
        let [width, height] = view.size_pixels();
        let aspect = width as f32 / height as f32;
        let span = (DEPTH + HALF_DEPTH) * aspect + HALF_WIDTH;
        let radius = (span / SPACING) as i32;
        let end = PIERS / 2;
        let piers = if ALL {
            -end..=end
        } else {
            (CENTRE - radius).max(-end)..=(CENTRE + radius).min(end)
        };
        for i in piers {
            let pose = Pose {
                translation: Vec3::new(i as f32 * SPACING, 0.0, -DEPTH),
                ..Pose::IDENTITY
            };
            view.instance(&i)
                .look(Place(pose))
                .look(Solid::new(ShapeId(0), MaterialId(0)));
        }
    }
}

fn check(session: &mut Session, id: ViewId, count: usize) {
    let report = session.report(id, 1.0).unwrap();
    assert_eq!(report.tick, Tick(0));
    assert!(report.rejected.is_empty());
    assert_eq!(report.seen.len(), count);
    assert!(report.seen.iter().all(|seen| seen.overlay));
    for edge in [0.0, report.pixels[0] as f32] {
        assert!(report.seen.iter().any(|seen| {
            let [left, _, right, _] = seen.placed.rect;
            left < edge && edge < right
        }));
    }
    session.frame(id, 1.0).unwrap();
}

fn session<const CENTRE: i32, const ALL: bool>() -> Session {
    let start = Start::<Viaduct<CENTRE, ALL>>::new(Identity::default(), Args { paused: true });
    start
        .producers(|renderer| {
            let mut solids = Solids::new();
            let pier = Shape::cuboid(Vec3::new(HALF_WIDTH, 5.0, HALF_DEPTH));
            assert_eq!(solids.shape(pier), ShapeId(0));
            let stone = Material::new([0.6, 0.4, 0.2]);
            assert_eq!(solids.material(stone), MaterialId(0));
            renderer.add(solids);
            renderer.add(Post::builtins().lit());
            renderer.light(ViewId(0));
            renderer.light(ViewId(1));
        })
        .session(None)
        .unwrap()
}

fn check_second_camera(size: [f32; 2]) {
    let id = ViewId(0);
    let mut all = session::<12, true>();
    let mut selected = session::<12, false>();
    all.attach(id, size, 1.0).unwrap();
    selected.attach(id, size, 1.0).unwrap();
    assert_eq!(all.hash().unwrap(), selected.hash().unwrap());
    let reference = all.report(id, 1.0).unwrap();
    let actual = selected.report(id, 1.0).unwrap();
    assert!(reference.rejected.is_empty() && actual.rejected.is_empty());
    assert_eq!(reference.seen.len(), PIERS as usize);
    let owners: std::collections::BTreeSet<_> = actual.seen.iter().map(|p| &p.owner).collect();
    assert_eq!(owners.len(), 9);
    let [width, height] = reference.pixels.map(|n| n as f32);
    let mut overlaps = 0;
    for pier in reference.seen {
        let [left, top, right, bottom] = pier.placed.rect;
        if right > 0.0 && left < width && bottom > 0.0 && top < height {
            overlaps += 1;
            assert!(owners.contains(&pier.owner), "missing {:?} at {:?}", pier.owner, pier.placed.rect);
        }
    }
    assert_eq!(overlaps, owners.len(), "piers in the reference picture");
}

fn main() {
    let (main, side) = (ViewId(0), ViewId(1));
    let mut session = session::<0, false>();
    assert!(session.sim().unwrap().is_paused());
    let save = session.save().unwrap();
    let hash = session.hash().unwrap();
    let desktop = [1280.0, 720.0];
    let portrait = [390.0, 900.0];
    session.attach(main, desktop, 1.0).unwrap();
    let mut hud = session.publications();
    let mut values = Vec::new();
    session
        .take_publications(&mut hud, &mut |event| {
            let total = data::decode::<i32>(event.bytes().unwrap()).unwrap();
            values.push((event.name(), total));
        })
        .unwrap();
    assert_eq!(values, [("piers", PIERS)]);

    session.attach(side, portrait, 1.0).unwrap();
    check(&mut session, main, 33);
    check(&mut session, side, 9);
    session.resize(main, portrait, 1.0).unwrap();
    check(&mut session, main, 9);
    session.resize(main, [3200.0, 720.0], 1.0).unwrap();
    check(&mut session, main, 81);
    check(&mut session, side, 9);
    session.detach(main).unwrap();
    session.attach(main, desktop, 1.0).unwrap();
    check(&mut session, main, 33);
    assert_eq!(session.save().unwrap(), save);
    assert_eq!(session.hash().unwrap(), hash);
    session
        .take_publications(&mut hud, &mut |_| panic!("HUD changed"))
        .unwrap();
    check_second_camera(portrait);
}
```

Run `cargo test --manifest-path game/Cargo.toml -p exact-game-guide --doc` to exercise both views at tick zero. In the panorama the leftmost and rightmost visible piers have centres 320 metres from the axis, outside the picture at their depth. Their inner corners still show.

To check a native game, save these lines as `resize.script` in its directory.

```text
0 size 390x900 1
0 draw 1
0 size 3200x720 1
```

Run `cargo run -- --held --ticks 0 --input resize.script --screenshot resized.png`. The explicit draw renders the portrait view offscreen. The final draw captures the panorama at the same tick. Compare it with a fresh draw from `cargo run -- --held --ticks 0 --size 3200x720 --screenshot wide.png`.

If you select chunks yourself, include geometry needed during interpolation and any offscreen shadow casters or reflections. Each view owns a separate set of these records. Keep shared scenery in `present` when all views need it.

### Find scenery missing from a second camera

If a game drops a pier before submitting it, the renderer has nothing to report for that pier. In a test, compare two reports at the same tick, phase, lens and camera pose. Turn off the game's early selection for the reference. For each pier whose projected bounds overlap the picture, check that its owner appears in the selected view. The bounds identify candidates even if another object covers them.

Check that nine piers overlap this portrait shot. If the camera points past the bridge, the test could otherwise pass without checking a single owner.

Try selecting `-radius..=radius` for both cameras. The count still passes, but the second camera loses piers 8 through 16. Choose the [review camera](../fixtures/storm/README.md) before selecting scenery. The gameplay camera can still control aiming.

## Lower the world resolution and keep the HUD sharp

On a 1280 × 720 page at device pixel ratio 2, the default canvas has 2560 × 1440 pixels.
Leave the page's `renderScale` at 1. With `scene_scale(view, 80)`, the world uses
2048 × 1152 pixels. The HUD still draws at 2560 × 1440. Keep camera framing, pointer
and touch coordinates, and safe-area placement in their usual units. Never multiply
input coordinates by the scene percentage.

Use `ScaledScene` for a custom producer that writes display colours in `Role::Color`.
It occupies the renderer's one post slot. Lit views and effect chains need `Post`
and their own depth and colour transfers.

```rust
use exact_game_2d::{HudAnchor, HudText, Sprites};
use exact_game_core::{Registration, ViewTick, math::Vec2};
use exact_game_post::{ScaledScene, scene_scale, scene_scale_list};
use exact_game_render_core::{Renderer, SampleCount};
use exact_game_web::Capabilities;

fn registration() -> Registration {
    Registration::new()
        .list(scene_scale_list())
        .list(exact_game_2d::hud_list())
}

fn renderer(capabilities: Capabilities, generation: u32, lifetime: u64) -> Renderer {
    Renderer::for_post(capabilities, generation, lifetime)
}

fn producers(renderer: &mut Renderer) {
    renderer.msaa(SampleCount::Four);
    renderer.add(ScaledScene::default());
    renderer.add(Sprites::screen_hud());
}

fn overlay(view: &mut ViewTick, percent: u8) {
    scene_scale(view, percent);
    let origin = HudAnchor::TopLeft.place(
        view.size_points(), view.safe_area(), Vec2::new(80., 20.), Vec2::splat(8.),
    );
    view.instance("score").look(HudText::new("12", origin, 16., [255; 4]));
}
```

Add your world looks and producer to these registrations. Call `overlay` from
`Game::view` after choosing the camera. The percentage applies to each dimension,
rounded down to at least one pixel. For a 3840 × 2160 view, 40 gives a 1536 × 864
world. Use 100 or omit `scene_scale` to draw straight to the view. Only a smaller
world needs a colour texture and a bilinear fullscreen draw. At 4× MSAA the
world resolves before filtering. The HUD needs neither depth nor a resolve.

Choose the percentage before the first draw to save texture memory. Switching
to 100 releases the scaled target. After a full-size draw the renderer can keep
the view's full-size depth and multisample attachments for reuse until resize
or detach, even if you lower the percentage again.

On the web, implement both `WebGame::renderer` and `WebGame::producers` as above.
Use the [3D starter's page configuration](../starter/3d/page.mjs) as a reference.
The 2D starter's `check.singleView` requires a fixed renderer without the pipeline
variants needed here. Give custom looks a public label such as
`r.named_look::<Layer>("landscape")` to keep Rust type names in the sidecar.

Name the passes in `Producer::register`. A world producer uses `r.passes(&["color"])`.
A producer without a pass list can also draw during the HUD pass. If one producer
owns both, use `r.passes(&["color", "post.hud"])` and choose batches by `pass.name()`
in `Producer::draw`. Keep depth-tested foreground and sprites in `"color"`. Draw
screen controls in `"post.hud"`, where the origin is the top left in logical points.
`pass.view_pixels()` gives the presentation size in both passes. In WGSL,
`exact_globals.viewport` gives the current pass size.

The [working example](../post/tests/lit_scene/scaled.rs) draws a world, a safe-area
marker and text with the same schedule on native and WebGPU. Run
`cargo test --manifest-path game/Cargo.toml -p exact-game-post --test suite scale::`
to check its pixels, resizes and target lifetimes.

## Draw a ripple at a world position

This post effect draws a ring that expands across visible surfaces for one
second after an impact. Use it with a perspective lens. Dividing the near
distance by `depth.x` gives the distance along the camera's forward axis.
To measure along a unit ray, multiply by the length of the ray that advances
one unit along that axis. The difference grows towards the edges of the view.

```rust
use exact_game_core::{components, Data};
use exact_game_post::{Effect, ParameterKind, Parameters, Post, SnippetField};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Ripple {
    seconds: f32,
    impact: [f32; 4],
}
components! { looks: [Ripple], }

impl Effect for Ripple {
    const NAME: &'static str = "ripple";
    const DEPTH: bool = true;
    const GLOBALS: bool = true;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField { name: "seconds", blend: ParameterKind::Blend },
        SnippetField { name: "impact", blend: ParameterKind::Step },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.seconds);
        out.vec4(self.impact);
    }
    const WGSL: &'static str = r#"
struct Ray { eye: vec3f, direction: vec3f, distance: f32 }

fn scene_ray(point: vec2f, depth: f32) -> Ray {
    let m = transpose(exact_globals.view_proj);
    let x = m[0].xyz;
    let y = m[1].xyz;
    let w = m[3].xyz;
    let axes = mat3x3f(cross(y, w), cross(w, x), cross(x, y));
    let basis = axes * (1.0 / dot(x, axes[0]));
    let eye = basis * -vec3f(m[0].w, m[1].w, m[3].w);
    let ndc = (point - 0.5) * vec2f(2.0, -2.0);
    let ray = basis * vec3f(ndc, 1.0);
    let scale = length(ray);
    return Ray(eye, ray / scale, scale * m[2].w / depth);
}

fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let age = p[0].x - p[1].w;
    if (depth.x == 0.0 || age < 0.0 || age >= 1.0) { return colour; }
    let ray = scene_ray(point, depth.x);
    let hit = ray.eye + ray.direction * ray.distance;
    let offset = abs(distance(hit, p[1].xyz) - age * 2.0);
    let ring = 1.0 - smoothstep(0.02, 0.08, offset);
    return vec4f(colour.rgb + vec3f(ring * (1.0 - age)), colour.a);
}
"#;
}

let _ = Post::new().effect::<Ripple>();
```

Add the module's `list()` to the game's registration and `.effect::<Ripple>()`
to its post producer. Import `exact_game_post::ViewPost` and call
`view.post(Ripple { seconds, impact: [x, y, z, start] })` in `Game::view`.
Pass the impact's world position and its start time in simulation seconds.
Use `start = -1.0` for an empty slot.

`scene_ray` inverts the clip X, Y and W rows together so it also works with
`Lens::with_shift`. Skip sky pixels before dividing by depth. For an orthographic
lens, follow the [aerial effect](../post/src/aerial.wgsl) and start each ray at
its pixel on the near plane.

When a new impact replaces an old one, `Step` keeps the old position and start
time together until phase one. Blending that slot would draw a ring between
the two hits. Keep the clock on `Blend` so each ring expands between ticks.
For overlapping rings, use up to seven stepped fields alongside the clock
in the eight available slots. Reuse an expired slot first.

## Share one mesh between near and distant views

Two triangles form a wall. A third adds trim that's too small to see from far away. The trim comes between the wall triangles in draw order, so append the two wall triangles to the index list in their original order and winding. All seven vertices stay in one buffer. If the faces you want are already consecutive, use their range directly.

In `Producer::register`, pass the seven packed positions and a pipeline with the same `Float32x3` layout to `wall_batches`. Keep both batches on the producer. In `Producer::draw`, choose one for the current view.

```rust
use exact_game_render_core::{Batch, Pass, PipelineId, Registrar, VertexFormat};

fn wall_batches(r: &mut Registrar<'_>, pipeline: PipelineId, positions: Vec<u8>) -> [Batch; 2] {
    let mut indices = vec![0, 1, 2, 4, 5, 6, 0, 2, 3];
    let split = indices.len() as u32;
    let distant = [0, 1, 2, 0, 2, 3];
    indices.extend(distant);
    let mesh = r.geometry(&[VertexFormat::Float32x3], positions, Some(indices));
    let wall = Batch::new(pipeline, mesh);
    [
        wall.clone().range(0, split),
        wall.range(split, distant.len() as u32),
    ]
}

fn draw_wall(pass: &mut Pass<'_>, [near, far]: &[Batch; 2], distant: bool) {
    let batch = if distant { far } else { near };
    pass.draw(batch.clone());
}
```

`Batch::range(first, count)` counts index elements. Here the near draw uses `(0, 9)` and the distant draw uses `(9, 6)`. Omitting the range draws both lists. Switching ranges reuses the uploaded buffers and preserves every vertex attribute, including normals and texture coordinates in layouts that supply them.

The renderer packs the whole list into 16-bit indices when its largest index is at most 65,535. In this example the distant list adds 12 bytes. The same ranges work with 32-bit indices.

## Pack static meshes for delivery

If a game embeds many rigid models, try packing each bake separately. Lantern Isle's crate has 1,008 vertices but only 15 distinct values on each position axis. The [runnable example](../asset-bake/tests/models/packing.rs) reduces its 42,600-byte bake to 10,132 bytes before compression. Run it from the repository root to compare every restored byte with the glTF bake.

```sh
cargo test --locked --manifest-path game/Cargo.toml -p exact-game-asset-bake --test gltf packing -- --nocapture
```

1. **In your game's `build.rs`**, pass the rigid record from `gltf::bake` to `pack`. Keep `exact-game-asset-bake` in build dependencies. Read each four-byte vertex field as a separate column of little-endian words. Using bits as keys keeps `-0.0` distinct from `0.0`. Vertices that share a position keep their own colours, normals and UVs.
2. **Keep the face order.** For each triangle `(a, b, c)`, store `(a − previous_a, b − a, c − a)` with wrapping `u32` subtraction. Start with `previous_a = 0` for each model. One repeating triangle pattern takes one dictionary entry even when its first vertex changes.
3. **Pack each column independently.** Assign slots in first-use order. A slot takes one byte for up to 256 entries and two bytes for up to 65,535. Skip the dictionary when it would save no bytes or overflow the count. Store wrapping differences between consecutive values and between consecutive slots. Group the low bytes together, then the next byte of each difference. This groups repeated bytes for Brotli.
4. **Index the archive by model.** Store the byte range, original length and whether you packed it. Both forms start with the same header. Give a separate collision hull its own range so a physics load can skip the render mesh.
5. **Load only the requested range.** For packed data, give `restore` that slice and a destination of the original length. It reconstructs the record and calls `ModelRecord::read`. Keep the destination alive while the model borrows it. For an original record, call `ModelRecord::read` directly.

The asset catalogue still names the original records. Keep the original when packing costs more. Compare compressed delivery including reader code, peak memory and time to first draw on the target. Reuse a destination buffer once the previous model's borrows end.

To measure your own rigid `.glb` files, use the same asset root as the game. Picture handles depend on paths relative to that root. Give an absolute path because Cargo runs the test in the crate directory.

```sh
EXACT_MODEL_CORPUS=/path/to/assets cargo test --locked --manifest-path game/Cargo.toml \
  -p exact-game-asset-bake --test gltf external_models_bake -- --ignored --exact --nocapture
```

`CORPUS_PACKING` counts each distinct baked model once and reports raw and packed bytes before compression. The test checks every restored record against its bake after timing the import. Pictures and the archive index are outside both totals.

## Catch a character walking in place

A walker can take a step to avoid a neighbour and step back on the next tick. Both steps advance the walk cycle, but the walker ends up where they started. Test how far the character gets along the route while the legs are moving.

On a straight stretch of the route, record the starting position and the direction of the lane. Each tick, pair the position after collision handling with the distance used to advance the walk cycle. In [the run example](#layer-a-gesture-over-a-run) this distance is `metres_per_tick`. Sum the increments because the clip position wraps at the end of a stride.

```rust
use exact_game_core::math::Vec3;

fn stalled(start: Vec3, lane: Vec3, steps: impl IntoIterator<Item = (Vec3, f32)>) -> bool {
    assert!(lane.length_squared() > 0.0, "choose a direction along the route");
    let mut end = start;
    let mut walked = 0.0;
    for (at, metres) in steps {
        end = at;
        walked += metres;
    }
    let progress = (end - start).dot(lane.normalize_or_zero());
    walked >= 0.5 && progress < walked * 0.25
}

let start = Vec3::ZERO;
let lane = Vec3::X * 5.0;
let blocked = (1..=60).map(|i| (Vec3::Z * ((i % 2) as f32 * 0.02), 0.02));
assert!(stalled(start, lane, blocked));
assert!(stalled(start, lane, [(Vec3::Z, 1.0)]));
assert!(stalled(start, lane, [(-Vec3::X, 1.0)]));
assert!(!stalled(start, lane, [(Vec3::Z * 0.1, 0.1)]));
let clear = (1..=60).map(|i| (Vec3::X * (i as f32 * 0.02), 0.02));
assert!(!stalled(start, lane, clear));
assert!(!stalled(start, lane, [(start, 0.0); 60]));

let turn = start + lane;
let detour = |forward: f32| {
    let side = 0.5 - forward;
    let at = turn + Vec3::Z * side;
    [(at, side), (at - Vec3::X * forward, forward)]
};
assert!(stalled(turn, -lane, detour(0.1)));
assert!(!stalled(turn, -lane, detour(0.125)));
```

Check one second at a time (60 ticks here). This example flags a stall when the walker covers at least half a metre but advances less than a quarter of that distance along the lane. Choose the limits for your route. On failure, log the character, tick and both distances.

Reset the check at each planned turn so a return trip cannot cancel the outward walk. Both detours on the way back cover half a metre. The first advances only 10 cm along the lane. The second advances 12.5 cm and passes.

## Layer a gesture over a run

To reach over one shoulder without breaking stride, export only root and leg curves in `run` and only upper-body curves in `reach`. Keep the distance into the current stride and the number of ticks since the reach began in the game’s own state. In this example a stride covers two metres, so the distance wraps at two. In `present`, emit the returned `Animate` beside `ModelLook`.

`seek` sets the position in units of `ONE` per clip tick. `set_rate` tells the renderer how far to advance the run between game ticks. The reach keeps the default rate of one clip tick per game tick.

```rust
use exact_game_3d::Animate;
use exact_game_clips::{Clip, Fading, FrameClips, Library, Mode, Playback, Playing, ONE};
use exact_game_core::Curve;

fn gesture(lib: &Library, metres: f32, metres_per_tick: f32, age: u32) -> Animate {
    let mut run = Playing::new(lib.id("run").unwrap(), Mode::Loop);
    let units_per_metre = lib.clip(run.clip()).length() as f32 * ONE as f32 / 2.0;
    run.seek((metres * units_per_metre) as u32);
    run.set_rate((metres_per_tick * units_per_metre) as i32);

    let mut reach = Playing::new(lib.id("reach").unwrap(), Mode::Once);
    reach.seek(age.min(lib.clip(reach.clip()).length()) * ONE as u32);
    let mix = Fading { from: run, elapsed: 32_768, ticks: 65_536, ease: Curve::Linear };
    Animate(FrameClips::read(lib, Playback::Fading(&reach, &mix)))
}

let run = Clip::build("run", 32).finish().unwrap();
let reach = Clip::build("reach", 12).finish().unwrap();
let lib = Library::new(vec![run, reach], vec![]).unwrap();
let Animate(clips) = gesture(&lib, 0.5, 0.125, 3);
let tick = ONE as u64;
for part in [0, tick - 1] {
    let mut pair = clips.at(part as f32 / tick as f32);
    let legs = pair.next().unwrap();
    let arms = pair.next().unwrap();
    assert_eq!(legs.position, 8 * tick + 2 * part);
    assert_eq!(arms.position, 3 * tick + part);
    for weight in [legs.weight, arms.weight] {
        assert!((weight - 0.5).abs() <= 1.0 / 65_536.0);
    }
}
```

The example uses a fade so the clips can run at different speeds. Each tick starts halfway through a long fade. The weights move by at most 1/65,536 between ticks and reset to 0.5 at the next tick. Keep the curves separate so this small change cannot move a joint.

`Animate` samples each node’s translation, rotation and scale separately. If only one clip with positive weight supplies a curve, it has full influence. If none does, that channel keeps its rest value. For a transition where both clips should affect the same joint, let the fade advance normally. For example, to fade from a run to a stop, key the legs at rest in `idle`. If you omit those curves, the legs keep running until the run weight reaches zero.

### Trace the clips on a joint and its parents

A wrist can keep swinging during a reach because the run still keys the wrist or one of its parents. In a test, [find the model and baked node](#check-a-boot-between-ticks), then call `trace_clips(sim.looks(), owner, rig, node)` after `renderer.advance`.

For a keyed instance, use the owner from `looks.instances::<ModelLook>()`. If you set the looks directly on an entity with `out.look`, pass `&Owner::Entity(entity)` as the second argument. Add `-- --show-output` to your `cargo test` command to see the trace when the test passes.

```rust
use exact_game_3d::Animate;
use exact_game_asset::{animation::AnimatedModel, model::NONE};
use exact_game_clips::ONE;
use exact_game_core::{Looks, Owner};

fn trace_clips(looks: &Looks, owner: &Owner, rig: AnimatedModel<'_>, mut node: u32) {
    let (Animate(clips), _) = looks.row::<Animate>(owner).expect("owner needs Animate");
    let mut active = Vec::new();
    for frame in clips.at(0.0_f32) {
        let clip = (0..rig.clip_count())
            .map(|i| rig.clip(i).unwrap())
            .find(|c| c.id == frame.id)
            .expect("clip missing from this model");
        assert_eq!(clip.length, frame.length, "clip length changed");
        if frame.weight > 0.0 {
            active.push((clip, frame.position as f64 / f64::from(ONE)));
        }
    }

    while node != NONE {
        let part = rig.node(node).unwrap();
        eprintln!("{node} {}", part.name);
        for (clip, tick) in &active {
            for (i, channel) in ["translation", "rotation", "scale"].into_iter().enumerate() {
                if !clip.curve(node, i as u32).unwrap().is_empty() {
                    eprintln!("  {channel} {} at tick {tick}", clip.name);
                }
            }
        }
        node = part.parent;
    }
}
```

At frame phase one the renderer reads the current `Animate` at offset zero. The trace lists each local channel keyed by a clip with positive weight. A key at rest counts. A channel with no entry keeps its rest value.

For example, if the wrist lists `rotation run at tick 8.25` and the shoulder lists `rotation reach at tick 3`, check whether the run should still turn the wrist. If the wrist should follow the shoulder alone, remove its rotation keys from the run.

## Make a 3D scene look great

Every lit-3D feature is opt-in so a game pays only for what it enables:

- **Soft directional shadows & screen-space grounding:** `Shadows::new().quality(ShadowQuality::High)` upgrades sun cascades from 4-tap PCF to 12-tap IGN-rotated Vogel-disk PCF with UV-space receiver-plane depth bias (acne-free slopes) and 10% cascade cross-fading + outer fadeout; pair with opt-in `ContactShadows::sun(dir)` (`contact_shadows_list()`) and horizon-based GTAO `AmbientOcclusion` (`ao_list()`) to ground curbs, foliage, and architectural corners.

- **Procedural PBR surface patterns & animated water (`solids.effects()`, `effects_list()`):** `Material::pattern(SurfacePattern::{Stone, Brick, Planks, Shingles, Stucco, Cobble, Grass, Water}, scale_m, strength)` applies world-space triplanar albedo, roughness variation, and analytic bump normals (or animated dual-scroll ripple normals and caustics for `Water`) with zero external texture files.
- **Beveled, architectural & organic `Shape` builders:** `Shape::beveled_cuboid` (edges catch sun specular highlights), `Shape::arch`, `Shape::gable_roof`, `Shape::wedge`, `Shape::extrude_polygon`, `Shape::lathe`, `Shape::heightfield`, `Shape::grass_tuft` (baked root-to-tip AO ready for `.sway(...)` + `.translucency(...)`), `Shape::boulder` (deterministic displaced icosphere rock), `Shape::canopy` (multi-lobe organic foliage crown with upward-biased normals and interior-to-crown AO), and `Shape::ribbon` (miter-bevel-capped swept path ribbon for streams, roads, and banners).
- **Sky clouds, atmosphere & foliage translucency:** `Atmosphere::clouds = [coverage, softness, drift_speed, scale]` draws sunlit drifting clouds on the sky dome and reflects them in water and glossy surfaces (enabled automatically on `Lighting` presets). Combine with `Material::grid`, `Material::clearcoat`, `Material::sway`, `Material::rim`, `Material::surface_fx(SurfaceEffect::{Gold, Rainbow, Shocked})`, `solids.translucency()` + `Material::translucency(0.0..=1.0)` for backlit foliage/grass, and `solids.dither_discard(false)` to retain hardware early-Z / HSR on opaque surfaces.
- **Image-based lighting (`solids.ibl(map)`):** load an HDRI sky & GGX specular reflection map with `EnvironmentMap::from_bytes(bytes)?`.
- **Local lights, emissive tracks & 3D particles:** enable `solids.lamps()` for clustered `Lamp` and `Spot` lights (`lamp_list()`), `solids.glows()` for GPU-evaluated emissive `Glow` tracks (`glow_list()`), and add a `Particles3D` producer (`particles_list()`) for deterministic GPU `Emitter3D` bursts and streams.

```rust
use exact_game_3d::{
    Emitter3D, Glow, Lamp, Lighting, Material, ParticleBlend, ParticleShape, Particles3D, Shape,
    Solid, Solids, SpawnShape, Spot, SurfaceEffect, SurfacePattern,
};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{Curve, GlobalOut, Phase, Tick, Track};
use exact_game_render_core::{Place, Renderer};

fn ground(x: f32, z: f32) -> f32 {
    0.02 * (x * x + z * z).min(40.0)
}

fn register_rich_scene(renderer: &mut Renderer) -> (Solid, Solid) {
    let mut solids = Solids::new();
    solids.effects();
    solids.translucency();
    solids.dither_discard(false);
    solids.lamps();
    solids.glows();
    let terrain = solids.shape(Shape::heightfield(16, 16, 40.0, 40.0, ground));
    let _wall = solids.shape(Shape::beveled_cuboid(Vec3::new(2.0, 1.0, 0.3), 0.06));
    let _arch = solids.shape(Shape::arch(2.0, 2.8, 0.35, 0.5, 16));
    let _roof = solids.shape(Shape::gable_roof(1.2, 1.1, 1.4, 0.2));
    let _pedestal = solids.shape(Shape::lathe(&[[0.4, 0.0], [0.25, 0.6], [0.38, 0.85]], 16));
    let grass = Shape::grass_tuft(8, 0.32, 0.48);
    let root = grass.vertices.iter().map(|v| v.position.y).reduce(f32::min);
    assert_eq!(root, Some(0.0));
    let tuft = solids.shape(grass);
    let _boulder = solids.shape(Shape::boulder(1.15, 2, 17));
    let _canopy = solids.shape(Shape::canopy(1.8, 2.2, 5, 42));
    let _stream = solids.shape(Shape::ribbon(
        &[
            Vec3::new(-6.0, 0.05, -2.0),
            Vec3::new(-1.0, 0.05, 0.5),
            Vec3::new(4.5, 0.05, -1.2),
        ],
        0.55,
        0.08,
    ));
    let stone = solids.material(
        Material::new([0.66, 0.60, 0.51])
            .roughness(0.84)
            .pattern(SurfacePattern::Stone, 1.25, 0.75),
    );
    let _water = solids.material(
        Material::new([0.07, 0.32, 0.42])
            .roughness(0.08)
            .clearcoat(0.92)
            .pattern(SurfacePattern::Water, 1.0, 0.90),
    );
    let foliage = solids.material(
        Material::new([0.22, 0.44, 0.14])
            .roughness(0.74)
            .sway(0.10)
            .translucency(0.65),
    );
    let _gilded = solids.material(
        Material::new([0.90, 0.72, 0.28])
            .metallic(0.85)
            .roughness(0.25)
            .surface_fx(SurfaceEffect::Gold),
    );
    renderer.add(solids);
    renderer.add(Particles3D::new());

    let _lamp = Lamp::new([1.0, 0.68, 0.30], 24_000.0, 10.0);
    let _spot = Spot::new([1.0, 0.92, 0.78], 40_000.0, 14.0, 0.25, 0.45);
    let _glow = Glow::new(Track {
        value: [0.0; 3],
        target: [60_000.0, 32_000.0, 10_000.0],
        start: Tick(0),
        phase: Phase::ZERO,
        ticks: 30,
        curve: Curve::EaseOut,
    });
    let _embers = Emitter3D::stream(32, 7)
        .life(0.8, 1.8)
        .spawn(SpawnShape::Sphere(0.35))
        .velocity(Vec3::new(0.0, 1.4, 0.0), 0.35)
        .colour([1.0, 0.75, 0.25, 0.9], [1.0, 0.25, 0.05, 0.0])
        .size(0.10, 0.02)
        .shape(ParticleShape::Sparkle)
        .blend(ParticleBlend::Additive);
    (Solid::new(terrain, stone), Solid::new(tuft, foliage))
}

fn clumps() -> [(&'static str, Place); 2] {
    [("low", 0.0), ("high", 5.0)].map(|(key, x)| {
        let translation = Vec3::new(x, ground(x, 0.0), 0.0);
        (key, Place(Pose { translation, ..Pose::IDENTITY }))
    })
}

fn present_grass(out: &mut GlobalOut<'_>, terrain: &Solid, tuft: &Solid) {
    Lighting::day().shadows(false).present_with_atmosphere(out);
    out.instance("slope").look(terrain.clone());
    for (key, place) in clumps() {
        out.instance(key).look(place).look(tuft.clone());
    }
}

let mut renderer = Renderer::for_post(Default::default(), 1, 1);
let (terrain, tuft) = register_rich_scene(&mut renderer);
assert_eq!(clumps().map(|(_, place)| place.0.translation.y), [0.0, 0.5]);
```

To keep grass rooted on a slope, place each clump at ground level. The two clumps above sit on grid vertices at heights 0 and 0.5 m. Between vertices, use the height of the terrain triangle because the mesh can sit above or below the curve returned by `ground`. Both have roots at local Y = 0, where wind has no effect. Keep clumps small on steep ground because each has a flat base.

Register `exact_game_3d::list()`, `exact_game_3d::effects_list()` and `exact_game_render_core::list()` for the solids and lighting, atmosphere and placement. Call `present_grass(out, &terrain, &tuft)` in the global presentation scope.

Wind uses the instance origin’s X and Z for phase. Bend grows with positive local height as `y * sqrt(y)`. Baking the whole hillside into one mesh gives every blade the same phase and makes uphill roots bend. A shorter `Shape::grass_tuft` bends less. Shrinking a tuft with `Place` leaves the wind offset unchanged, so reduce `Material::sway` if needed.

To iterate visually without opening a window, run `cargo run -- --held --ticks 60 --screenshot frame.png` and inspect the rendered PNG directly.

## See which surfaces a post effect reaches

A wet paving effect can paint a bright stripe across a wall that passes
through the same height as the ground. To see which pixels the effect
selects, temporarily use its blend weight to tint the scene magenta.
Capture the same tick and camera angle with each mask.

For example, take a custom `Effect` that reads depth and computes each
pixel's world position, as in the [aerial effect](../post/src/aerial.wgsl).
This example uses Y up and paving within 5 cm of zero. The cross product
of changes in position across neighbouring pixels estimates the surface
normal. Compute it before branching on depth so all neighbours take part.
Keep `world` finite even for sky pixels, then exclude them from the mask.

```wgsl
let face = cross(dpdx(world), dpdy(world));
let flatness = abs(face.y) / max(length(face), 1e-8);
let band = select(0.0, 1.0, depth.x > 0.0 && abs(world.y) < 0.05);
let wet = band * smoothstep(0.6, 0.9, flatness);
let tint = vec3f(colour.a, 0.0, colour.a);
return vec4f(mix(colour.rgb * 0.25, tint, wet), colour.a);
```

Try `band` in place of `wet` in the last line. The wall lights up along
with the paving. Switch back to `wet` and the stripe disappears. Use that
same weight when you restore the reflection. The estimate can be unreliable
at silhouettes and cannot distinguish materials on equally flat surfaces.

## Compare several shots from one replay

With `--grouped`, the inspector advances one simulation and reuses the GPU resources. This example draws ticks 30 and 90 once each. The report compares `early` with `late`, then `again` with `early`. Both names for tick 90 get their own files.

```sh
./game inspect --grouped --report --size 1280x720 \
  --shot late:90 --shot early:30 --shot again:90
```

To replay the same input at every shot, append the script path to each name and tick, as in `--shot late:90:turn.script --shot early:30:turn.script`. The last event must be at or before the earliest shot. Events on that tick run before capture. With `--ticks 10,20,30 --input turn.script`, the first shot still runs without input.

Each script path gets its own host. Shots without a script share another. Each `--playtest` save always opens separately. If the host keeps a persistent save, omit `--grouped`.

For a pixel comparison, use the same set of capture ticks on both runs. Earlier draws can affect later pixels even when the world hashes match. Reusing GPU resources can also change command digests. Omit `--grouped` to isolate each shot from earlier draws.

## Find the closest pass in an animation

A boot can clear both ends of a moving rail and still catch its toe in the middle.
In a replay test, advance the renderer one tick at a time. Call
[`sample_boot`](#check-a-boot-between-ticks) once for the toe and once for each
end of the rail. If a second character carries the rail, sample its ends on
that character. Compare the three world positions at the same tick and phase.

Project the toe onto the rail’s centre line. Clamp the fraction so that a toe
beyond either end is measured against that end. Keep the smallest gap and
where it occurred so you can replay that pose. Here the rail rises as the toe
dips, bringing them closest halfway through tick 7.

```rust
use exact_game_core::{math::Vec3, Tick};
fn rail_gap(toe: Vec3, a: Vec3, b: Vec3) -> f32 {
    let edge = b - a;
    let offset = toe - a;
    let length2 = edge.length_squared();
    assert!(length2 > 0.0, "the rail needs two distinct ends");
    let along = (offset.dot(edge) / length2).clamp(0.0, 1.0);
    (offset - edge * along).length()
}
for x in [-2.0, 2.0] {
    assert_eq!(rail_gap(Vec3::X * x, -Vec3::X, Vec3::X), 1.0);
}
// sample_boot returns each point’s positions at phases 0, 0.5 and 1.
let toe = [Vec3::Y, Vec3::new(0.5, 0.625, 0.0), Vec3::Y];
let centre = [Vec3::ZERO, Vec3::Y * 0.5, Vec3::ZERO];
let a = centre.map(|v| v - Vec3::X);
let b = centre.map(|v| v + Vec3::X);
let motion = [
    (Tick(6), [Vec3::Y; 3], [-Vec3::X; 3], [Vec3::X; 3]),
    (Tick(7), toe, a, b),
];
let mut closest = (f32::INFINITY, Tick(0), 0.0);
for (tick, toe, a, b) in motion {
    for (i, phase) in [0.0_f32, 0.5, 1.0].into_iter().enumerate() {
        let gap = rail_gap(toe[i], a[i], b[i]);
        if gap < closest.0 {
            closest = (gap, tick, phase);
        }
    }
}
let (gap, tick, phase) = closest;
assert!(gap > 0.1, "toe to rail {gap} m at {tick:?}, phase {phase}");
assert_eq!(closest, (0.125, Tick(7), 0.5));
```

Choose the threshold in world units to cover the rail radius and the clearance
the toe needs. Repeat for the heel and sole. A closer pass can occur between
samples. For a fast swing, sample more phases with `AnimationState::node`
because joining the two tick positions with a straight line can miss the arc.

## Check a boot between ticks

After `renderer.advance`, sample a point on the sole at the start, middle and end of a tick. This test follows one world instance with a `Place` that moves continuously and keeps a positive scale. Pass the loaded catalogue and records, the character’s `Model`, a node name such as `"Boot.R"` and the sole’s offset in that node’s local coordinates.

```rust
use exact_game_3d::{AnimationState, ModelLook};
use exact_game_asset::{animation::AnimatedModel, Catalogue, Model};
use exact_game_core::{math::{Lerp, Vec3}, Sim};
use exact_game_render_core::Place;

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn sample_boot(
    sim: &Sim, animation: &AnimationState, catalogue: &Catalogue<'_>,
    records: &[(u64, &[u8])], model: Model, name: &str, offset: Vec3,
) -> [Vec3; 3] {
    let looks = sim.looks();
    let (owner, _) = unique(looks.instances::<ModelLook>().filter(|(_, l)| l.model == model))
        .expect("expected one instance of the character model");
    let digest = catalogue.find(model.0).unwrap().digest;
    let (_, bytes) = records.iter().find(|(d, _)| *d == digest).unwrap();
    let rig = AnimatedModel::read(bytes).unwrap();
    let node = unique((0..rig.node_count()).filter(|&i| rig.node(i).unwrap().name == name))
        .expect("expected one node with that name on the character");

    let (now, before) = looks.row::<Place>(owner).unwrap();
    let start = before.unwrap_or(now).0.admitted();
    [0.0, 0.5, 1.0].map(|phase| {
        let boot = animation.node(None, owner, (sim.tick(), phase), node).unwrap();
        start.lerp(now.0.admitted(), phase).transform(boot.point(offset))
    })
}

assert_eq!(unique([3].into_iter()), Some(3));
assert_eq!(unique([3, 5].into_iter()), None);
```

`AnimationState::node` takes the baked node index. A skin’s joint index, the source glTF index or a different model’s node of the same name can all point elsewhere. If several characters share a model, use a game-specific look to select the character before calling `unique`. For a view instance, pair `view.looks()` with `Some(view.id())`.

Check the sole’s height above ground midway through a swing. Seeking each tick with `Playing::set_rate(0)` holds the previous animation pose until phase one even as the owner moves. Keep gameplay contact checks in the simulation.

## Draw a cable between two animated characters

`AtJoint` follows one host. For a cable held by two characters, sample both
grips in `Producer::frame`. A hand can swing in an arc between ticks. Moving
the cable end along a straight line between tick positions misses that arc.

Give each character’s world instance a `CableEnd` look with its end number
(0 or 1), model and grip offset in the hand node’s local coordinates.
Pass the `AnimationState` from `Solids::animated_models` to your cable producer.
In `Producer::register`, call `r.look::<CableEnd>()` and reserve two `vec4f` values with
`r.frame_buffer(5, 32, exact_gpu_device::Stages::Vertex)`.

In `Producer::sync`, process `changes.of::<CableEnd>()` for the world
(`out.view().is_none()`). [Look up the node](#check-a-boot-between-ticks)
on the character’s model when it first appears or changes. Store a `Grip` for
each end and subscribe to its pose with `out.set(owner, 0, Draw::new(end).told_pose())`.
When the look disappears, clear the grip for that owner and call `out.remove(owner, 0)`.

When a change of scale mirrors a character, `Solids` uses the new scale
for the whole tick. It does the same when the character flips back.
Keep interpolating position and rotation so the cable stays in the hand.

```rust
use exact_game_3d::AnimationState;
use exact_game_core::{math::{Lerp, Pose, Vec3}, Owner};
use exact_game_render_core::{FrameAt, FrameData};

struct Grip {
    owner: Owner,
    node: u32,
    offset: Vec3,
}

fn character_pose(before: Pose, now: Pose, phase: f32) -> Pose {
    let mirrored = |s: Vec3| (s.x < 0.) ^ (s.y < 0.) ^ (s.z < 0.);
    let mut pose = before.lerp(now, phase);
    if mirrored(before.scale) != mirrored(now.scale) {
        pose.scale = now.scale;
    }
    pose
}

fn cable_ends(points: [Option<Vec3>; 2]) -> [f32; 8] {
    match points {
        [Some(a), Some(b)] => [a.x, a.y, a.z, 1., b.x, b.y, b.z, 1.],
        _ => [0.; 8],
    }
}

fn write_cable(
    animation: &AnimationState, at: &FrameAt, data: &mut FrameData<'_>,
    grips: &[Option<Grip>; 2],
) {
    let point = |grip: &Option<Grip>| {
        let grip = grip.as_ref()?;
        let (before, now) = data.pair(None, &grip.owner, 0)?;
        let joint = animation.node(None, &grip.owner, (at.tick, at.phase), grip.node)?;
        Some(character_pose(before, now, at.phase).transform(joint.point(grip.offset)))
    };
    let ends = cable_ends(grips.each_ref().map(point));
    data.write(5, 0, ends.map(f32::to_le_bytes).as_flattened());
}

let mut now = Pose::IDENTITY;
now.translation = Vec3::X * 6.;
now.scale.x = -1.;
let grip = character_pose(Pose::IDENTITY, now, 0.5).transform(Vec3::X);
assert_eq!(grip, Vec3::X * 2.);
now.scale.x = 3.;
assert_eq!(character_pose(Pose::IDENTITY, now, 0.5).scale.x, 2.);

assert_eq!(cable_ends([Some(grip), Some(Vec3::Y)]), [2., 0., 0., 1., 0., 1., 0., 1.]);
assert_eq!(cable_ends([Some(grip), None]), [0.; 8]);
assert_eq!(cable_ends([None, Some(grip)]), [0.; 8]);
```

Register a strip of triangles with a linear colour pipeline for the lit scene.
In `Producer::draw`, use `pass.draw(batch.clone().keys(0..1))` so only end 0
draws the strip. The renderer plans the draw before calling `frame`, so call
`write_cable` even when a grip is missing. In the vertex shader, read group 1,
binding 5. Collapse the strip to a point if the first value’s `w` is zero.
Otherwise, interpolate between the two world positions along the strip.
For a sag of `s` metres at the middle, subtract `4 * s * t * (1 - t)` from
world Y as `t` goes from 0 to 1. Both ends stay on the grips.

## Check the delivered pixels

A scenario can check an entity's projected size with `Look::entity(entity, 0).inside_view().at_least(width, height)`. Attach the game's producers to its renderer as in [chapter 13 of Write a game](../GUIDE.md#13-testing-a-game). To check actual pixels as well, pass a normal held command to the native runner.

```rust
use exact_game_core::Game;
use exact_game_native::{held, Command, Options};

fn check_parcel<G: Game>(options: &Options<G>, input: &str, parcel: [u32; 2]) -> Result<(), String> {
    let flags = ["--held", "--ticks", "231", "--input", input, "--screenshot", "delivery.png"];
    let command = Command::parse(flags.map(String::from))?;
    let (_world, drawn) = held::run(options, &command)?;
    let [width, height] = drawn.report.pixels;
    let rgba = drawn.picture.expect("screenshot requested");
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    let [x, y] = parcel;
    assert!(x < width && y < height);
    let i = (4 * (y * width + x)) as usize;
    let [r, g, b] = [rgba[i], rgba[i + 1], rgba[i + 2]];
    assert!(r > 170 && r > g.saturating_add(30) && g > b.saturating_add(25), "gold parcel");
    Ok(())
}
```

Choose a pixel inside the expected parcel at the held viewport size. The first return value gives access to the same simulation through `sim()`. Check the colour of the parcel and its carrier in a region around their destination, and the carrier's absence at its starting location. The runner returns the readback in memory. The CLI's separate write step writes the PNG.

On Linux, “no adapter” can mean the Vulkan loader or driver is missing from the process's search path. An existing software Vulkan installation also works headlessly. Put its loader directory on `LD_LIBRARY_PATH` and point `VK_ICD_FILENAMES` at its ICD JSON for the run.
