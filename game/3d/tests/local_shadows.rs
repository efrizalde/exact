//! Live GPU and unit verification of `LLP 1232.004`: shared depth-atlas tile
//! scheduling in `render-core` and opt-in shadowed local lights (`Spot` and `Lamp`).
#![cfg(all(debug_assertions, not(target_arch = "wasm32")))]

use exact_game_2d::{Atlas, PixelArt, Sprites};
use exact_game_3d::{
    lamp_list, local_shadow_list, Environment, EnvironmentMap, Lamp, LampShadow, LocalShadowFault,
    LocalShadowWork, LocalShadows, Material, MaterialId, ModelAssets, Shadows, Shape, ShapeId,
    Solid, Solids, Spot, Sun,
};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Sim, Size as CoreSize, View, ViewId, ViewTick, World,
};
use exact_game_post::{Grade, Post, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::{
    PassTarget, Place, RenderFault, Renderer, ScheduledPass, TARGET_FORMAT,
};
use exact_gpu_device::{
    Capabilities, Command, DepthLoad, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount,
    Size, SubmissionId, Texture, TextureDesc, TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
enum LocalScene {
    /// Spot light shining along -Z onto a back wall with a central pillar blocker.
    #[default]
    SpotWall,
    FadedPillar,
    /// Point Lamp surrounded by 6 walls and 6 blockers (one along each axis +X,-X,+Y,-Y,+Z,-Z),
    /// viewed toward axis `face` (0..6).
    LampCubeFace {
        face: u8,
        shadowed: bool,
    },
    /// Two shadowed Spots placed side-by-side: Spot 0's tile is fully blocked (dark),
    /// Spot 1's tile lights a wall right at its left UV border (tests PCF inset clamping).
    AdjacentTileSeam,
    /// Exhaustion scene: 2 shadowed Lamps (6 tiles each) + 1 shadowed Spot (1 tile).
    Exhaustion,
    /// Invalid shadowed Spot with outer = PI/2 (> 80 deg).
    InvalidSpotCone,
    /// Invalid shadowed Lamp with range <= 0.05.
    InvalidLampRange,
    /// Unshadowed Spot with outer = PI/2 (must remain valid!).
    UnshadowedWideSpot,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Args {
    scene: LocalScene,
    with_sun: bool,
}

components! { resources: [Args], }

fn look_at(eye: Vec3, target: Vec3, up_hint: Vec3) -> Pose {
    let back = (eye - target).normalize_or_zero();
    let right = up_hint.cross(back).normalize_or_zero();
    let up = back.cross(right);
    Pose {
        translation: eye,
        rotation: Quat::from_columns(right, up, back),
        scale: Vec3::ONE,
    }
}

struct LocalShadowGame;

impl Game for LocalShadowGame {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_3d::list())
            .list(lamp_list())
            .list(local_shadow_list())
            .list(exact_game_3d::effects_list())
            .list(exact_game_post::list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::tone_map_list())
            .list(exact_game_render_core::list())
            .list(exact_game_2d::list())
            .list(list())
    }

    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(*args);
    }

    fn tick(_: &mut World, _: &Input, _: &Args) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let args = *w.resource::<Args>();
        p.global(|out| {
            out.instance("env").look(Environment {
                ambient: 0.0,
                zenith: [0.0; 3],
                horizon: [0.0; 3],
                ground: [0.0; 3],
                ..Environment::day()
            });
            if args.with_sun {
                out.instance("sun").look(Sun {
                    direction: Vec3::new(0.2, -1.0, -0.3).normalize_or_zero(),
                    illuminance: 0.05,
                    colour: [1.0; 3],
                    shadows: true,
                });
            }
            let put_box =
                |out: &mut exact_game_core::GlobalOut<'_>, name: &str, pos: Vec3, scale: Vec3| {
                    let faded = args.scene == LocalScene::FadedPillar && name == "pillar";
                    out.instance(name)
                        .look(Place(Pose {
                            translation: pos,
                            scale,
                            ..Pose::IDENTITY
                        }))
                        .look(Solid::new(ShapeId(0), MaterialId(u32::from(faded))));
                };
            match args.scene {
                LocalScene::SpotWall | LocalScene::FadedPillar => {
                    // Back wall at z = -3.0 facing +Z.
                    put_box(
                        out,
                        "wall",
                        Vec3::new(0.0, 0.0, -3.1),
                        Vec3::new(10.0, 10.0, 0.2),
                    );
                    // Central vertical pillar at z = -1.5 blocking the center of the spot beam.
                    put_box(
                        out,
                        "pillar",
                        Vec3::new(0.0, 0.0, -1.5),
                        Vec3::new(0.45, 3.0, 0.2),
                    );
                    out.instance("spot")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 0.0, 1.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Spot::new([1.0, 1.0, 1.0], 80.0, 12.0, 0.55, 0.95))
                        .look(LampShadow);
                }
                LocalScene::LampCubeFace { face, shadowed } => {
                    let axes = [
                        Vec3::new(1.0, 0.0, 0.0),
                        Vec3::new(-1.0, 0.0, 0.0),
                        Vec3::new(0.0, 1.0, 0.0),
                        Vec3::new(0.0, -1.0, 0.0),
                        Vec3::new(0.0, 0.0, 1.0),
                        Vec3::new(0.0, 0.0, -1.0),
                    ];
                    let dir = axes[face as usize];
                    let wall_scale = if dir.x.abs() > 0.5 {
                        Vec3::new(0.2, 8.0, 8.0)
                    } else if dir.y.abs() > 0.5 {
                        Vec3::new(8.0, 0.2, 8.0)
                    } else {
                        Vec3::new(8.0, 8.0, 0.2)
                    };
                    let blocker_scale = if dir.x.abs() > 0.5 {
                        Vec3::new(0.2, 0.7, 0.7)
                    } else if dir.y.abs() > 0.5 {
                        Vec3::new(0.7, 0.2, 0.7)
                    } else {
                        Vec3::new(0.7, 0.7, 0.2)
                    };
                    put_box(out, "wall", dir * 3.1, wall_scale);
                    put_box(out, "blocker", dir * 1.4, blocker_scale);
                    let mut lamp = out
                        .instance("lamp")
                        .look(Place(Pose::IDENTITY))
                        .look(Lamp::new([1.0, 1.0, 1.0], 70.0, 12.0));
                    if shadowed {
                        lamp = lamp.look(LampShadow);
                    }
                    let _ = lamp;
                }
                LocalScene::AdjacentTileSeam => {
                    // Wall at z = -3.0; Spot 0 (tile 0, nearer camera) is fully occluded right in
                    // front of its lens so tile 0 is filled with near depth; Spot 1 (tile 1,
                    // immediately to the right in the atlas) shines unobstructed onto the wall.
                    // We inspect the wall right at Spot 1's left UV edge (u ~ 0.002), adjacent
                    // to tile 0's right edge!
                    put_box(
                        out,
                        "wall",
                        Vec3::new(0.0, 0.0, -3.1),
                        Vec3::new(16.0, 10.0, 0.2),
                    );
                    // Blocker sealing Spot 0 completely (far off-screen at x = -20).
                    put_box(
                        out,
                        "occluder-0",
                        Vec3::new(-20.0, 0.0, 0.5),
                        Vec3::new(4.0, 4.0, 0.2),
                    );
                    // Spot 0 closer to camera (allocated tile 0) — fully dark tile.
                    out.instance("spot-0")
                        .look(Place(Pose {
                            translation: Vec3::new(-20.0, 0.0, 1.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Spot::new([1.0, 1.0, 1.0], 10.0, 8.0, 0.4, 0.7))
                        .look(LampShadow);
                    // Spot 1 slightly farther from camera (allocated tile 1 = right of tile 0) —
                    // completely unobstructed on the wall at z = -3.0.
                    // With outer = 0.7854 (45 deg), fov = 90 deg, at distance 4.0 m the left edge
                    // of tile 1 (u = 0) hits the wall at x = -4.0!
                    out.instance("spot-1")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 0.0, 1.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Spot::new(
                            [1.0, 1.0, 1.0],
                            600.0,
                            14.0,
                            0.76,
                            core::f32::consts::FRAC_PI_4,
                        ))
                        .look(LampShadow);
                }
                LocalScene::Exhaustion => {
                    put_box(
                        out,
                        "floor",
                        Vec3::new(0.0, -1.0, 0.0),
                        Vec3::new(8.0, 0.2, 8.0),
                    );
                    out.instance("lamp-a")
                        .look(Place(Pose {
                            translation: Vec3::new(0.0, 1.0, 0.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Lamp::new([1.0; 3], 30.0, 8.0))
                        .look(LampShadow);
                    out.instance("lamp-b")
                        .look(Place(Pose {
                            translation: Vec3::new(2.0, 1.0, 0.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Lamp::new([1.0; 3], 30.0, 8.0))
                        .look(LampShadow);
                    out.instance("spot-c")
                        .look(Place(Pose {
                            translation: Vec3::new(3.0, 1.0, 0.0),
                            ..Pose::IDENTITY
                        }))
                        .look(Spot::new([1.0; 3], 30.0, 8.0, 0.3, 0.6))
                        .look(LampShadow);
                }
                LocalScene::InvalidSpotCone => {
                    out.instance("bad-spot")
                        .look(Place(Pose::IDENTITY))
                        .look(Spot::new(
                            [1.0; 3],
                            10.0,
                            5.0,
                            0.5,
                            core::f32::consts::FRAC_PI_2,
                        ))
                        .look(LampShadow);
                }
                LocalScene::InvalidLampRange => {
                    out.instance("bad-lamp")
                        .look(Place(Pose::IDENTITY))
                        .look(Lamp::new([1.0; 3], 10.0, 0.02))
                        .look(LampShadow);
                }
                LocalScene::UnshadowedWideSpot => {
                    put_box(
                        out,
                        "floor",
                        Vec3::new(0.0, -1.0, 0.0),
                        Vec3::new(4.0, 0.2, 4.0),
                    );
                    out.instance("wide-spot")
                        .look(Place(Pose::IDENTITY))
                        .look(Spot::new(
                            [1.0; 3],
                            10.0,
                            5.0,
                            0.5,
                            core::f32::consts::FRAC_PI_2,
                        ));
                }
            }
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let args = *w.resource::<Args>();
        let cam = match args.scene {
            LocalScene::SpotWall | LocalScene::FadedPillar => Camera::new(
                look_at(
                    Vec3::new(-1.2, 0.0, 2.0),
                    Vec3::new(0.0, 0.0, -3.0),
                    Vec3::Y,
                ),
                Lens::perspective(0.95, 0.1),
            ),
            LocalScene::LampCubeFace { face, .. } => {
                // Position the camera just to the side of the blocker so both the shadowed
                // center of the wall and the brightly lit outer band of the wall are visible!
                let (eye, target, up) = match face {
                    0 => (Vec3::new(-0.5, 1.2, 0.0), Vec3::new(3.0, 0.0, 0.0), Vec3::Y),
                    1 => (Vec3::new(0.5, 1.2, 0.0), Vec3::new(-3.0, 0.0, 0.0), Vec3::Y),
                    2 => (Vec3::new(1.2, -0.5, 0.0), Vec3::new(0.0, 3.0, 0.0), Vec3::Z),
                    3 => (Vec3::new(1.2, 0.5, 0.0), Vec3::new(0.0, -3.0, 0.0), Vec3::Z),
                    4 => (Vec3::new(1.2, 0.0, -0.5), Vec3::new(0.0, 0.0, 3.0), Vec3::Y),
                    _ => (Vec3::new(1.2, 0.0, 0.5), Vec3::new(0.0, 0.0, -3.0), Vec3::Y),
                };
                Camera::new(look_at(eye, target, up), Lens::perspective(1.05, 0.1))
            }
            LocalScene::AdjacentTileSeam => {
                // Camera closer to Spot 0 (-20, 0, 1) than Spot 1 (0, 0, 1) is NOT needed;
                // put camera at (-11, 0, 1) looking at (-3.97, 0, -3.0) so dist(cam, spot-0) = 9.0
                // < dist(cam, spot-1) = 11.0 (guaranteeing Spot 0 gets tile 0 and Spot 1 gets tile 1)
                // while framing x = -3.97 (Spot 1's left tile boundary u ≈ 0.004) dead center!
                Camera::new(
                    look_at(
                        Vec3::new(-11.0, 0.0, 1.0),
                        Vec3::new(-3.94, 0.0, -3.0),
                        Vec3::Y,
                    ),
                    Lens::perspective(0.04, 0.1),
                )
            }
            _ => Camera::new(
                look_at(Vec3::new(0.0, 2.0, 4.0), Vec3::ZERO, Vec3::Y),
                Lens::perspective(0.8, 0.1),
            ),
        };
        v.camera(cam);
        v.post(Grade::default());
        v.post(ToneMap {
            curve: ToneCurve::Reinhard,
        });
    }
}

fn submit_sync(dev: &mut WgpuDevice, seq: &mut u64, frame: &Frame) {
    *seq += 1;
    let id = SubmissionId(*seq);
    dev.submit(id, frame);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut committed = false;
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Committed if r.submission == id => committed = true,
                ReplyBody::DeviceLost { generation } => panic!("device lost gen {generation}"),
                ReplyBody::Refused(err) => panic!("frame refused: {err:?}"),
                ReplyBody::Fault { reason, .. } => panic!("device fault: {reason}"),
                _ => {}
            }
        }
        if committed && !dev.pending() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {id:?}");
        std::thread::yield_now();
    }
}

fn readback(
    dev: &mut WgpuDevice,
    seq: &mut u64,
    tex: Handle<Texture>,
    size: [u32; 2],
) -> Vec<[u8; 4]> {
    *seq += 1;
    let id = SubmissionId(*seq);
    let tag = 0x8100 + *seq;
    dev.submit(
        id,
        &Frame {
            commands: vec![Command::ReadTexture {
                texture: tex,
                into: tag,
            }],
            bytes: Vec::new(),
        },
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Readback { id: got, bytes, .. } if got == tag => {
                    let stride = bytes.len() / size[1] as usize;
                    let mut out = Vec::with_capacity((size[0] * size[1]) as usize);
                    for y in 0..size[1] as usize {
                        for x in 0..size[0] as usize {
                            let o = y * stride + x * 4;
                            out.push([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
                        }
                    }
                    return out;
                }
                ReplyBody::Refused(err) => panic!("readback refused: {err:?}"),
                ReplyBody::Fault { reason, .. } => panic!("readback fault: {reason}"),
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "timed out reading back");
        std::thread::yield_now();
    }
}

fn render_scene(
    size: [u32; 2],
    args: Args,
    cascades: u32,
    cfg: LocalShadows,
    local_seed: Option<LocalShadowFault>,
    render_fault: Option<RenderFault>,
    pixel_art: bool,
) -> (Vec<[u8; 4]>, Frame) {
    let mut dev = pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("wgpu");
    let mut seq = 0u64;
    let tex = Handle::new(1, 1);
    submit_sync(
        &mut dev,
        &mut seq,
        &Frame {
            commands: vec![Command::CreateTexture(
                tex,
                TextureDesc {
                    size: Size {
                        width: size[0],
                        height: size[1],
                    },
                    format: TARGET_FORMAT,
                    usage: TextureUsage::RENDER_ATTACHMENT
                        | TextureUsage::TEXTURE_BINDING
                        | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            )],
            bytes: Vec::new(),
        },
    );

    let mut solids = Solids::new();
    solids.shape(Shape::cuboid(Vec3::splat(0.5)));
    solids.material(Material::new([0.85, 0.85, 0.85]).roughness(0.9));
    if args.scene == LocalScene::FadedPillar {
        solids.effects();
        solids.material(Material::new([0.85; 3]).opacity(0.0));
    }
    if cascades > 0 {
        solids.shadows(Shadows::new().cascades(cascades).size(64));
    }
    solids.lamps();
    solids.local_shadows(cfg);
    if let Some(seed) = local_seed {
        solids.local_shadow_seed(seed);
    }

    let mut renderer = Renderer::for_post(Capabilities::default(), 1, 32);
    if pixel_art {
        let mut sprites = Sprites::new(Atlas::flat(1, 1, &[[255; 4]]));
        sprites = sprites.pixel_art(PixelArt::new([32, 32]).integer_scale([0, 0, 0, 255]));
        renderer.add(sprites);
    }
    renderer.add(solids);
    renderer.add(Post::builtins().lit());
    renderer.light(ViewId(0));
    if pixel_art {
        PixelArt::new([32, 32])
            .integer_scale([0, 0, 0, 255])
            .attach(&mut renderer, ViewId(0));
    }
    if let Some(fault) = render_fault {
        renderer.inject(fault);
    }

    let mut sim = Sim::new::<LocalShadowGame>(args, 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        CoreSize {
            width: size[0] as f32,
            height: size[1] as f32,
        },
        1.0,
    )
    .lit();
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let frame = renderer.frame(&sim, &view, 1.0, PresentTarget::SharedTexture(tex));
    submit_sync(&mut dev, &mut seq, &frame);
    let pixels = readback(&mut dev, &mut seq, tex, size);
    (pixels, frame)
}

fn rect_mean(
    img: &[[u8; 4]],
    width: usize,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
) -> f32 {
    let mut sum = 0.0f32;
    let mut n = 0usize;
    for y in ys {
        for x in xs.clone() {
            sum += img[y * width + x][0] as f32;
            n += 1;
        }
    }
    sum / n.max(1) as f32
}

#[test]
fn invalid_tile_rect_and_config_bounds_are_refused() {
    // 1. LocalShadows configuration bounds.
    let bad_configs = [
        LocalShadows::new().tile_size(0),
        LocalShadows::new().tile_size(1),
        LocalShadows::new().tile_size(2),
        LocalShadows::new().tile_size(4),
        LocalShadows::new().tile_size(7),
        LocalShadows::new().tile_size(12),
        LocalShadows::new().tile_size(4096),
        LocalShadows::new().atlas_size(128).tile_size(256),
        LocalShadows::new().atlas_size(300).tile_size(64),
        LocalShadows::new().atlas_size(16384).tile_size(256),
        LocalShadows::new()
            .atlas_size(256)
            .tile_size(64)
            .max_tiles(0),
        LocalShadows::new()
            .atlas_size(256)
            .tile_size(64)
            .max_tiles(17),
        LocalShadows::new()
            .atlas_size(2048)
            .tile_size(64)
            .max_tiles(65),
        LocalShadows::new().bias(-0.001),
        LocalShadows::new().bias(f32::NAN),
        LocalShadows::new().normal_bias(-0.01),
        LocalShadows::new().normal_bias(f32::INFINITY),
    ];
    for cfg in bad_configs {
        let res = std::panic::catch_unwind(|| {
            let mut s = Solids::new();
            s.lamps();
            s.local_shadows(cfg);
        });
        assert!(
            res.is_err(),
            "accepted invalid LocalShadows config: {cfg:?}"
        );
    }

    // 2. local_shadows before lamps() must be refused.
    let no_lamps = std::panic::catch_unwind(|| {
        let mut s = Solids::new();
        s.local_shadows(LocalShadows::new());
    });
    assert!(no_lamps.is_err(), "accepted local_shadows without lamps()");

    // 3. Invalid shadowed Spot (outer = PI/2 > 80 deg) and shadowed Lamp (range = 0.02) refused;
    //    unshadowed wide Spot remains valid.
    for bad_scene in [LocalScene::InvalidSpotCone, LocalScene::InvalidLampRange] {
        let res = std::panic::catch_unwind(|| {
            let mut s = Solids::new();
            s.shape(Shape::cuboid(Vec3::splat(0.5)));
            s.material(Material::new([0.8; 3]));
            s.lamps();
            s.local_shadows(LocalShadows::new());
            let mut r = Renderer::for_post(Capabilities::default(), 1, 8);
            r.add(s);
            r.add(Post::builtins().lit());
            r.light(ViewId(0));
            let mut sim = Sim::new::<LocalShadowGame>(
                Args {
                    scene: bad_scene,
                    with_sun: false,
                },
                1,
                Identity::default(),
            )
            .unwrap();
            let mut v = View::new(
                ViewId(0),
                CoreSize {
                    width: 32.0,
                    height: 32.0,
                },
                1.0,
            )
            .lit();
            r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        });
        assert!(
            res.is_err(),
            "accepted invalid shadowed light {bad_scene:?}"
        );
    }

    // Unshadowed PI/2 Spot succeeds.
    let mut s = Solids::new();
    s.shape(Shape::cuboid(Vec3::splat(0.5)));
    s.material(Material::new([0.8; 3]));
    s.lamps();
    s.local_shadows(LocalShadows::new());
    let mut r = Renderer::for_post(Capabilities::default(), 1, 8);
    r.add(s);
    r.add(Post::builtins().lit());
    r.light(ViewId(0));
    let mut sim = Sim::new::<LocalShadowGame>(
        Args {
            scene: LocalScene::UnshadowedWideSpot,
            with_sun: false,
        },
        1,
        Identity::default(),
    )
    .unwrap();
    let mut v = View::new(
        ViewId(0),
        CoreSize {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    )
    .lit();
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());

    // 4. ScheduledPass::tile overflow-safe validation refuses empty, out-of-bounds, and u32::MAX rects.
    for bad_rect in [
        [0, 0, 0, 16],
        [0, 0, 16, 0],
        [64, 0, 1, 16],
        [48, 0, 17, 16],
        [u32::MAX, 0, 2, 2],
        [1, 0, u32::MAX, 1],
    ] {
        let res = std::panic::catch_unwind(|| {
            let mut s = Solids::new();
            s.shape(Shape::cuboid(Vec3::splat(0.5)));
            s.material(Material::new([0.8; 3]));
            let mut r = Renderer::for_post(Capabilities::default(), 1, 8);
            r.add(s);
            r.add(Post::builtins().lit());
            r.light(ViewId(0));
            let mut sim = Sim::new::<LocalShadowGame>(
                Args {
                    scene: LocalScene::UnshadowedWideSpot,
                    with_sun: false,
                },
                1,
                Identity::default(),
            )
            .unwrap();
            let mut v = View::new(
                ViewId(0),
                CoreSize {
                    width: 64.0,
                    height: 64.0,
                },
                1.0,
            )
            .lit();
            r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
            let passes = [
                ScheduledPass::depth_only()
                    .named("bad.tile")
                    .target(PassTarget::Depth("bad.tile", [64, 64]))
                    .tile(bad_rect),
                ScheduledPass::color(),
            ];
            let _ = r.frame_scheduled(
                &sim,
                &v,
                1.0,
                PresentTarget::SharedTexture(Handle::new(1, 1)),
                &passes,
            );
        });
        assert!(res.is_err(), "accepted invalid tile rect {bad_rect:?}");
    }
}

#[test]
fn spot_shadow_occludes_wall_behind_pillar() {
    let cfg = LocalShadows::new()
        .atlas_size(512)
        .tile_size(128)
        .max_tiles(4);

    // 1. Works across 0, 1, and 3 sun cascades (including zero-cascade comparison sampler!).
    // A fully faded pillar still casts into the local atlas, even without sun cascades.
    for (scene, cascades) in [
        (LocalScene::SpotWall, 0),
        (LocalScene::SpotWall, 1),
        (LocalScene::SpotWall, 3),
        (LocalScene::FadedPillar, 0),
    ] {
        let (img, _) = render_scene(
            [64, 64],
            Args {
                scene,
                with_sun: cascades > 0,
            },
            cascades,
            cfg,
            None,
            None,
            false,
        );
        // Camera at (-1.2, 0, 2.0) looks past the pillar at (0, 0, -1.5) onto the wall at z = -3.0:
        // the pillar's shadow sits squarely at the center of the wall (x = 30..36), while the
        // outer wall (x = 8..16) is brightly lit!
        let shadow_band = rect_mean(&img, 64, 30..36, 24..40);
        let lit_band = rect_mean(&img, 64, 8..16, 24..40);
        assert!(
            lit_band - shadow_band > 50.0,
            "{scene:?}, cascades={cascades}: Spot shadow did not occlude wall behind pillar (lit={lit_band:.1}, shadow={shadow_band:.1})"
        );
    }

    // 2. Seeded SkipSampling must break occlusion behind pillar.
    let (seeded, _) = render_scene(
        [64, 64],
        Args {
            scene: LocalScene::SpotWall,
            with_sun: false,
        },
        0,
        cfg,
        Some(LocalShadowFault::SkipSampling),
        None,
        false,
    );
    let shadow_band = rect_mean(&seeded, 64, 30..36, 24..40);
    let lit_band = rect_mean(&seeded, 64, 8..16, 24..40);
    assert!(
        (lit_band - shadow_band).abs() < 25.0,
        "SkipSampling seed must eliminate Spot shadow contrast (lit={lit_band:.1}, shadow={shadow_band:.1})"
    );

    // 3. Seeded TileViewportSkipped omits SetViewport/SetScissor on the 128x128 tile inside
    //    512x512 atlas, shifting the pillar shadow completely off the wall!
    let (no_vp, _) = render_scene(
        [64, 64],
        Args {
            scene: LocalScene::SpotWall,
            with_sun: false,
        },
        0,
        cfg,
        None,
        Some(RenderFault::TileViewportSkipped),
        false,
    );
    let shadow_no_vp = rect_mean(&no_vp, 64, 30..36, 24..40);
    let lit_no_vp = rect_mean(&no_vp, 64, 8..16, 24..40);
    assert!(
        lit_no_vp - shadow_no_vp < 20.0,
        "TileViewportSkipped must break tile-aligned shadow projection (lit={lit_no_vp:.1}, shadow={shadow_no_vp:.1})"
    );
}

#[test]
fn lamp_all_six_cube_faces_occlude_without_cross_tile_bleed() {
    let cfg = LocalShadows::new()
        .atlas_size(512)
        .tile_size(128)
        .max_tiles(8);

    // 1. All 6 cube faces (+X, -X, +Y, -Y, +Z, -Z) cast distinct occlusion onto each wall,
    //    sharing one live WgpuDevice + Renderer across all 12 face/shadow configurations!
    let mut face_dev = pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("wgpu");
    let mut face_seq = 0u64;
    let face_tex = Handle::new(10_000, 1);
    submit_sync(
        &mut face_dev,
        &mut face_seq,
        &Frame {
            commands: vec![Command::CreateTexture(
                face_tex,
                TextureDesc {
                    size: Size {
                        width: 64,
                        height: 64,
                    },
                    format: TARGET_FORMAT,
                    usage: TextureUsage::RENDER_ATTACHMENT
                        | TextureUsage::TEXTURE_BINDING
                        | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                    layers: 0,
                },
            )],
            bytes: Vec::new(),
        },
    );
    let mut face_solids = Solids::new();
    face_solids.shape(Shape::cuboid(Vec3::splat(0.5)));
    face_solids.material(Material::new([0.85, 0.85, 0.85]).roughness(0.9));
    face_solids.lamps();
    face_solids.local_shadows(cfg);
    let mut face_renderer = Renderer::for_post(Capabilities::default(), 1, 32);
    face_renderer.add(face_solids);
    face_renderer.add(Post::builtins().lit());
    face_renderer.light(ViewId(0));
    let mut render_face = |face: u8, shadowed: bool| -> (Vec<[u8; 4]>, Frame) {
        let mut sim = Sim::new::<LocalShadowGame>(
            Args {
                scene: LocalScene::LampCubeFace { face, shadowed },
                with_sun: false,
            },
            1,
            Identity::default(),
        )
        .unwrap();
        let mut view = View::new(
            ViewId(0),
            CoreSize {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        face_renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        let frame = face_renderer.frame(&sim, &view, 1.0, PresentTarget::SharedTexture(face_tex));
        submit_sync(&mut face_dev, &mut face_seq, &frame);
        let pixels = readback(&mut face_dev, &mut face_seq, face_tex, [64, 64]);
        (pixels, frame)
    };
    let mut unshadowed_f0 = Vec::new();
    for face in 0u8..6 {
        let (unshadowed, empty_frame) = render_face(face, false);
        // Verify empty-atlas `clear_only` pass executes DepthLoad::Clear with ZERO draw commands
        // even though both wall and blocker are visible casters!
        if face == 0 {
            unshadowed_f0 = unshadowed.clone();
            let mut in_atlas = false;
            let mut atlas_clears = 0usize;
            let mut atlas_draws = 0usize;
            for cmd in &empty_frame.commands {
                match cmd {
                    Command::BeginRenderPass(desc) if desc.colors.is_empty() && desc.pass == 0 => {
                        in_atlas = true;
                        if desc
                            .depth
                            .as_ref()
                            .is_some_and(|d| matches!(d.load, DepthLoad::Clear(_)))
                        {
                            atlas_clears += 1;
                        }
                    }
                    Command::EndRenderPass => in_atlas = false,
                    Command::Draw(..) | Command::DrawIndexed(..) if in_atlas => atlas_draws += 1,
                    _ => {}
                }
            }
            assert_eq!(atlas_clears, 1, "empty atlas must run one clear_only pass");
            assert_eq!(
                atlas_draws, 0,
                "empty atlas clear_only pass must emit zero draw commands"
            );
        }

        let (shadowed, _) = render_face(face, true);
        // Find the darkest occluded shadow drop on the wall and confirm outer wall stays lit.
        let max_drop = (16..48usize)
            .flat_map(|y| (16..48usize).map(move |x| (x, y)))
            .map(|(x, y)| unshadowed[y * 64 + x][0] as f32 - shadowed[y * 64 + x][0] as f32)
            .fold(0.0f32, f32::max);
        let corner_lit = rect_mean(&shadowed, 64, 4..10, 4..10);
        assert!(
            max_drop > 50.0,
            "Lamp cube face {face} failed to occlude wall behind blocker (max_drop={max_drop:.1})"
        );
        assert!(
            corner_lit > 60.0,
            "Lamp cube face {face} darkened unblocked outer wall (corner={corner_lit:.1})"
        );
    }

    // 2. Seeded AtlasClearsEveryTile wipes earlier cube faces (face 0 is wiped by faces 1..5).
    let (wiped, _) = render_scene(
        [64, 64],
        Args {
            scene: LocalScene::LampCubeFace {
                face: 0,
                shadowed: true,
            },
            with_sun: false,
        },
        0,
        cfg,
        None,
        Some(RenderFault::AtlasClearsEveryTile),
        false,
    );
    let wiped_drop = (16..48usize)
        .flat_map(|y| (16..48usize).map(move |x| (x, y)))
        .map(|(x, y)| unshadowed_f0[y * 64 + x][0] as f32 - wiped[y * 64 + x][0] as f32)
        .fold(0.0f32, f32::max);
    assert!(
        wiped_drop < 10.0,
        "AtlasClearsEveryTile must wipe face 0 shadow (drop={wiped_drop:.1})"
    );

    // 3. PCF tile-inset check + seeded SkipInset cross-tile bleed refusal.
    let small_cfg = LocalShadows::new()
        .atlas_size(32)
        .tile_size(16)
        .max_tiles(4);
    let (clean_seam, _) = render_scene(
        [32, 32],
        Args {
            scene: LocalScene::AdjacentTileSeam,
            with_sun: false,
        },
        0,
        small_cfg,
        None,
        None,
        false,
    );
    let (bleed_seam, _) = render_scene(
        [32, 32],
        Args {
            scene: LocalScene::AdjacentTileSeam,
            with_sun: false,
        },
        0,
        small_cfg,
        Some(LocalShadowFault::SkipInset),
        None,
        false,
    );
    let clean_luma = rect_mean(&clean_seam, 32, 12..20, 12..20);
    let bleed_luma = rect_mean(&bleed_seam, 32, 12..20, 12..20);
    assert!(
        clean_luma - bleed_luma > 12.0,
        "PCF inset must block cross-tile bleed from adjacent dark tile 0 (clean={clean_luma:.1}, SkipInset={bleed_luma:.1})"
    );

    // 4. Atomic tile allocation & exhaustion: max_tiles = 7 with 2 Lamps (6 each) + 1 Spot (1)
    //    allocates Lamp 1 (6) + skips Lamp 2 atomically (dropped = 1) + allocates Spot (1) = 7.
    struct SharedSolids(std::rc::Rc<std::cell::RefCell<Solids>>);
    impl exact_game_render_core::Producer for SharedSolids {
        fn register(&mut self, r: &mut exact_game_render_core::Registrar<'_>) {
            self.0.borrow_mut().register(r);
        }
        fn sync(
            &mut self,
            c: &exact_game_render_core::Changes<'_>,
            o: &mut exact_game_render_core::Records<'_>,
        ) {
            self.0.borrow_mut().sync(c, o);
        }
        fn fit(
            &mut self,
            at: &exact_game_render_core::FrameAt,
            out: &mut exact_game_render_core::Fitted<'_>,
        ) {
            self.0.borrow_mut().fit(at, out);
        }
        fn frame(
            &mut self,
            at: &exact_game_render_core::FrameAt,
            out: &mut exact_game_render_core::FrameData<'_>,
        ) {
            self.0.borrow_mut().frame(at, out);
        }
        fn draw(
            &self,
            role: exact_game_render_core::Role,
            pass: &mut exact_game_render_core::Pass<'_>,
        ) {
            self.0.borrow().draw(role, pass);
        }
        fn report(
            &self,
            view: &exact_game_render_core::ViewMath,
            out: &mut exact_game_render_core::Reported<'_>,
        ) {
            self.0.borrow().report(view, out);
        }
        fn forget_view(&mut self, view: ViewId) {
            self.0.borrow_mut().forget_view(view);
        }
    }
    let mut s = Solids::new();
    s.shape(Shape::cuboid(Vec3::splat(0.5)));
    s.material(Material::new([0.8; 3]));
    s.lamps();
    s.local_shadows(
        LocalShadows::new()
            .atlas_size(256)
            .tile_size(64)
            .max_tiles(7),
    );
    let shared = std::rc::Rc::new(std::cell::RefCell::new(s));
    let mut r = Renderer::for_post(Capabilities::default(), 1, 16);
    r.add(SharedSolids(shared.clone()));
    r.add(Post::builtins().lit());
    r.light(ViewId(0));
    let mut sim = Sim::new::<LocalShadowGame>(
        Args {
            scene: LocalScene::Exhaustion,
            with_sun: false,
        },
        1,
        Identity::default(),
    )
    .unwrap();
    let mut v = View::new(
        ViewId(0),
        CoreSize {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    )
    .lit();
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    let _ = r.frame(
        &sim,
        &v,
        1.0,
        PresentTarget::SharedTexture(Handle::new(1, 1)),
    );
    let work = shared.borrow().local_shadow_work();
    assert_eq!(
        work,
        LocalShadowWork {
            tiles_allocated: 7,
            dropped_shadowed_lights: 1,
        }
    );

    // 5. PixelArt + resize recovery + animated/socketed/IBL combination compiles and renders cleanly.
    let (pa_img, _) = render_scene(
        [64, 64],
        Args {
            scene: LocalScene::SpotWall,
            with_sun: true,
        },
        1,
        cfg,
        None,
        None,
        true,
    );
    assert!(
        pa_img.iter().any(|p| p[0] > 40),
        "PixelArt + shadowed Spot must render lit pixels without viewport clobbering"
    );

    // Verify animated + socketed + IBL + local shadows + 3 cascades registers & builds valid WGSL.
    let mut bytes = Vec::with_capacity(4 + 4 + 4 + 4 + 4 + 27 * 4 + 32 * 24 * 4);
    bytes.extend_from_slice(b"EIBL");
    bytes.extend_from_slice(&32u32.to_le_bytes());
    bytes.extend_from_slice(&24u32.to_le_bytes());
    bytes.extend_from_slice(&100.0f32.to_le_bytes());
    bytes.extend_from_slice(&0.0f32.to_le_bytes());
    bytes.resize(bytes.len() + 27 * 4 + 32 * 24 * 4, 128);
    let env = EnvironmentMap::from_bytes(&bytes).unwrap();
    let assets = ModelAssets::new(
        exact_game_asset::Shelf::default(),
        &exact_game_asset::catalogue::write(256, [0; 2], &[], &[]),
    )
    .unwrap();
    let mut combo = Solids::new();
    combo.shape(Shape::cuboid(Vec3::splat(0.5)));
    combo.material(Material::new([0.8; 3]));
    combo.shadows(Shadows::new().cascades(3).size(64));
    combo.effects();
    combo.ibl(env);
    let (mut socketed, _) = combo.socket_models(assets, 1, 4).unwrap();
    socketed.socket_lamps();
    socketed.local_shadows(
        LocalShadows::new()
            .atlas_size(256)
            .tile_size(64)
            .max_tiles(8),
    );
    let mut dev = pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("wgpu");
    let mut seq = 0u64;
    let tex = Handle::new(1, 1);
    submit_sync(
        &mut dev,
        &mut seq,
        &Frame {
            commands: vec![Command::CreateTexture(
                tex,
                TextureDesc {
                    size: Size {
                        width: 32,
                        height: 32,
                    },
                    format: TARGET_FORMAT,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            )],
            bytes: Vec::new(),
        },
    );
    let mut cr = Renderer::for_post(Capabilities::default(), 1, 16);
    cr.add(socketed);
    cr.add(Post::builtins().lit());
    cr.light(ViewId(0));
    let mut csim = Sim::new::<LocalShadowGame>(
        Args {
            scene: LocalScene::SpotWall,
            with_sun: true,
        },
        1,
        Identity::default(),
    )
    .unwrap();
    let mut cv = View::new(
        ViewId(0),
        CoreSize {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    )
    .lit();
    cr.advance(&mut csim, &mut [&mut cv], 1, &Settings::default());
    let f1 = cr.frame(&csim, &cv, 1.0, PresentTarget::SharedTexture(tex));
    submit_sync(&mut dev, &mut seq, &f1);
    // Resize recovery on the combined animated/socketed/IBL/local-shadows renderer!
    let tex2 = Handle::new(2, 1);
    submit_sync(
        &mut dev,
        &mut seq,
        &Frame {
            commands: vec![Command::CreateTexture(
                tex2,
                TextureDesc {
                    size: Size {
                        width: 48,
                        height: 36,
                    },
                    format: TARGET_FORMAT,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
                    samples: SampleCount::One,
                    layers: 0,
                },
            )],
            bytes: Vec::new(),
        },
    );
    cv.resize(
        CoreSize {
            width: 48.0,
            height: 36.0,
        },
        1.0,
    );
    cr.advance(&mut csim, &mut [&mut cv], 1, &Settings::default());
    let f2 = cr.frame(&csim, &cv, 1.0, PresentTarget::SharedTexture(tex2));
    submit_sync(&mut dev, &mut seq, &f2);
}
