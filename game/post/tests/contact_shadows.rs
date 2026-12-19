//! Live GPU verification for `ContactShadows` (`LLP 1232.000 D5`) and
//! Horizon-Based GTAO `AmbientOcclusion` over both perspective and orthographic lenses.
#![cfg(not(target_arch = "wasm32"))]

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, Vertex};
use exact_game_post::{
    ao_list, contact_shadows_list, AmbientOcclusion, ContactShadows, Post, ViewPost,
};
use exact_game_render_core::{Place, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount,
    Size as GpuSize, SubmissionId, Texture, TextureDesc, TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;
use std::time::{Duration, Instant};

const SIDE: u32 = 96;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
enum TestScene {
    /// Flat floor with a thin curb standing on it; sun angled from +X, +Y.
    #[default]
    CurbPerspective,
    /// Same curb scene viewed under an orthographic camera.
    CurbOrtho,
    /// Back wall with a distant foreground blocker 2.2 m in front of it (anti-halo thickness test).
    ForegroundHalo,
    /// Vertical wall facing away from the sun (dark-side normal gate test).
    DarkSideWall,
    /// Concave 90-degree corner + open flat plane (Horizon GTAO test).
    GtaoCorner,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Args {
    scene: TestScene,
    strength: f32,
    thickness: f32,
    max_distance: f32,
    use_ao: bool,
}

components! { resources: [Args], }

fn box_model(colour: [u8; 4]) -> Model {
    let corners = [
        [-0.5, -0.5, -0.5],
        [0.5, -0.5, -0.5],
        [0.5, 0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let faces = [
        [4, 5, 6, 7], // +Z
        [1, 0, 3, 2], // -Z
        [5, 1, 2, 6], // +X
        [0, 4, 7, 3], // -X
        [7, 6, 2, 3], // +Y
        [0, 1, 5, 4], // -Y
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for face in faces {
        let base = vertices.len() as u32;
        for &c in &face {
            let [x, y, z] = corners[c];
            vertices.push(Vertex {
                position: Vec3::new(x, y, z),
                colour,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Model {
        vertices,
        indices,
        parts: vec![Part {
            indices: 0..36,
            pose: Pose::IDENTITY,
            tint: [255; 4],
        }],
    }
}

fn look_at(eye: Vec3, target: Vec3) -> Pose {
    let back = (eye - target).normalize_or_zero();
    let right = Vec3::Y.cross(back).normalize_or_zero();
    let up = back.cross(right);
    Pose {
        translation: eye,
        rotation: Quat::from_columns(right, up, back),
        scale: Vec3::ONE,
    }
}

struct PostTestGame;

impl Game for PostTestGame {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_mesh::list())
            .list(exact_game_post::list())
            .list(ao_list())
            .list(contact_shadows_list())
            .list(exact_game_render_core::list())
            .list(list())
    }

    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(*args);
    }

    fn tick(_: &mut World, _: &Input, _: &Args) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let args = *w.resource::<Args>();
        p.global(|out| {
            let put = |out: &mut GlobalOut<'_>, name: &str, pos: Vec3, scale: Vec3| {
                out.instance(name)
                    .look(Place(Pose {
                        translation: pos,
                        scale,
                        ..Pose::IDENTITY
                    }))
                    .look(Mesh {
                        model: ModelId(0),
                        tint: [255; 4],
                    });
            };
            match args.scene {
                TestScene::CurbPerspective | TestScene::CurbOrtho => {
                    // Wide horizontal floor at y = 0.
                    put(
                        out,
                        "floor",
                        Vec3::new(0.0, -0.05, 0.0),
                        Vec3::new(8.0, 0.1, 8.0),
                    );
                    // Thin vertical curb along Z at x = +0.15, rising 0.28 m above floor.
                    put(
                        out,
                        "curb",
                        Vec3::new(0.15, 0.14, 0.0),
                        Vec3::new(0.08, 0.28, 3.0),
                    );
                }
                TestScene::ForegroundHalo => {
                    // Large back wall at z = -3.0 facing +Z toward the camera.
                    put(
                        out,
                        "wall",
                        Vec3::new(0.0, 0.0, -3.0),
                        Vec3::new(8.0, 8.0, 0.1),
                    );
                    // Narrow vertical post 0.70 m in front of the wall (z = -2.30) at x = +0.18.
                    put(
                        out,
                        "front-post",
                        Vec3::new(0.18, 0.0, -2.30),
                        Vec3::new(0.16, 4.0, 0.12),
                    );
                }
                TestScene::DarkSideWall => {
                    // Large back wall facing +Z while sun shines from -Z (+Z light travel direction).
                    put(
                        out,
                        "wall",
                        Vec3::new(0.0, 0.0, -2.0),
                        Vec3::new(8.0, 8.0, 0.1),
                    );
                    // Small shelf right in front of the wall.
                    put(
                        out,
                        "shelf",
                        Vec3::new(0.15, 0.0, -1.85),
                        Vec3::new(0.08, 3.0, 0.2),
                    );
                }
                TestScene::GtaoCorner => {
                    // Horizontal floor at y = 0 and vertical back wall at z = 0 forming a 90 deg crease.
                    put(
                        out,
                        "floor",
                        Vec3::new(0.0, -0.05, 1.5),
                        Vec3::new(6.0, 0.1, 3.0),
                    );
                    put(
                        out,
                        "wall",
                        Vec3::new(0.0, 1.5, -0.05),
                        Vec3::new(6.0, 3.0, 0.1),
                    );
                }
            }
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let args = *w.resource::<Args>();
        let cam = match args.scene {
            TestScene::CurbPerspective => Camera::new(
                look_at(Vec3::new(0.0, 2.2, 2.0), Vec3::new(0.0, 0.0, 0.0)),
                Lens::perspective(0.65, 0.1),
            ),
            TestScene::CurbOrtho => Camera::new(
                look_at(Vec3::new(0.0, 2.2, 2.0), Vec3::new(0.0, 0.0, 0.0)),
                Lens::orthographic(2.0),
            ),
            TestScene::ForegroundHalo | TestScene::DarkSideWall => Camera::new(
                look_at(Vec3::new(0.0, 0.0, 1.5), Vec3::new(0.0, 0.0, -2.0)),
                Lens::perspective(0.7, 0.1),
            ),
            TestScene::GtaoCorner => Camera::new(
                look_at(Vec3::new(0.0, 1.8, 2.4), Vec3::new(0.0, 0.3, 0.0)),
                Lens::perspective(0.75, 0.1),
            ),
        };
        v.camera(cam);
        if args.use_ao {
            v.post(AmbientOcclusion {
                intensity: args.strength,
                ..AmbientOcclusion::high()
            });
        } else {
            // Light travels from (+X, +Y) toward (-X, -Y) except DarkSideWall where light travels +Z (from behind wall).
            let sun_dir = match args.scene {
                TestScene::CurbPerspective | TestScene::CurbOrtho => [-0.82, -0.57, 0.0],
                TestScene::ForegroundHalo => [-0.85, -0.15, -0.50],
                TestScene::DarkSideWall => [-0.30, 0.0, 0.95],
                TestScene::GtaoCorner => [-0.4, -0.8, -0.4],
            };
            v.post(
                ContactShadows::sun(sun_dir)
                    .strength(args.strength)
                    .thickness(args.thickness)
                    .max_distance(args.max_distance),
            );
        }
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

struct PostHarness {
    dev: WgpuDevice,
    seq: u64,
    tex: Handle<Texture>,
    renderer: Renderer,
}

impl PostHarness {
    fn new() -> Self {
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
                        size: GpuSize {
                            width: SIDE,
                            height: SIDE,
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
        let mut meshes = Meshes::new().linear();
        meshes.model(box_model([190, 190, 190, 255]));
        let mut renderer = Renderer::for_post(Capabilities::default(), 1, 20);
        renderer.add(meshes);
        renderer.add(
            Post::builtins()
                .effect::<AmbientOcclusion>()
                .effect::<ContactShadows>()
                .lit(),
        );
        renderer.light(ViewId(0));
        Self {
            dev,
            seq,
            tex,
            renderer,
        }
    }

    fn render(&mut self, args: Args) -> Vec<[u8; 4]> {
        let mut sim = Sim::new::<PostTestGame>(args, 1, Identity::default()).unwrap();
        let mut view = View::new(
            ViewId(0),
            Size {
                width: SIDE as f32,
                height: SIDE as f32,
            },
            1.0,
        )
        .lit();
        let settings = Settings::default();
        self.renderer
            .advance(&mut sim, &mut [&mut view], 1, &settings);
        let f = self
            .renderer
            .frame(&sim, &view, 1.0, PresentTarget::SharedTexture(self.tex));
        submit_sync(&mut self.dev, &mut self.seq, &f);

        self.seq += 1;
        let id = SubmissionId(self.seq);
        let tag = 0x6200 + self.seq;
        self.dev.submit(
            id,
            &Frame {
                commands: vec![Command::ReadTexture {
                    texture: self.tex,
                    into: tag,
                }],
                bytes: Vec::new(),
            },
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            for r in self.dev.poll() {
                if let ReplyBody::Readback { id: got, bytes, .. } = r.body {
                    if got == tag {
                        let stride = bytes.len() / SIDE as usize;
                        let mut out = Vec::with_capacity((SIDE * SIDE) as usize);
                        for y in 0..SIDE as usize {
                            for x in 0..SIDE as usize {
                                let o = y * stride + x * 4;
                                out.push([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
                            }
                        }
                        return out;
                    }
                }
            }
            assert!(Instant::now() < deadline, "timed out reading back image");
            std::thread::yield_now();
        }
    }
}

fn mean_luma(img: &[[u8; 4]], xs: std::ops::Range<usize>, ys: std::ops::Range<usize>) -> f32 {
    let mut sum = 0.0f32;
    let mut n = 0usize;
    for y in ys {
        for x in xs.clone() {
            sum += img[y * SIDE as usize + x][0] as f32;
            n += 1;
        }
    }
    sum / n.max(1) as f32
}

#[test]
fn contact_shadows_and_horizon_gtao_verify_perspective_ortho_thickness_normal_gate_and_crease() {
    let mut gpu = PostHarness::new();

    // 1. Perspective + Orthographic curb grounding and zero-strength identity.
    for scene in [TestScene::CurbPerspective, TestScene::CurbOrtho] {
        let off = gpu.render(Args {
            scene,
            strength: 0.0,
            thickness: 0.08,
            max_distance: 0.45,
            use_ao: false,
        });
        let on = gpu.render(Args {
            scene,
            strength: 0.75,
            thickness: 0.08,
            max_distance: 0.45,
            use_ao: false,
        });
        let shadow_off = mean_luma(&off, 38..48, 42..54);
        let shadow_on = mean_luma(&on, 38..48, 42..54);
        let open_off = mean_luma(&off, 4..18, 42..54);
        let open_on = mean_luma(&on, 4..18, 42..54);

        assert!(
            shadow_off - shadow_on > 18.0,
            "{scene:?}: contact shadow did not darken curb shadow zone (off={shadow_off:.1}, on={shadow_on:.1})"
        );
        assert!(
            (open_off - open_on).abs() < 2.0,
            "{scene:?}: contact shadow self-shadowed open floor (off={open_off:.1}, on={open_on:.1})"
        );
    }

    // 2. Thickness slab bound prevents foreground halos; seeded unbounded thickness fails.
    let off = gpu.render(Args {
        scene: TestScene::ForegroundHalo,
        strength: 0.0,
        thickness: 0.08,
        max_distance: 0.9,
        use_ao: false,
    });
    let bounded = gpu.render(Args {
        scene: TestScene::ForegroundHalo,
        strength: 0.8,
        thickness: 0.08,
        max_distance: 0.9,
        use_ao: false,
    });
    let unbounded = gpu.render(Args {
        scene: TestScene::ForegroundHalo,
        strength: 0.8,
        thickness: 1.0,
        max_distance: 1.4,
        use_ao: false,
    });
    let mut max_drop_bounded = 0.0f32;
    let mut max_drop_unbounded = 0.0f32;
    for y in 28..68usize {
        for x in 18..50usize {
            let i = y * SIDE as usize + x;
            max_drop_bounded = max_drop_bounded.max(off[i][0] as f32 - bounded[i][0] as f32);
            max_drop_unbounded = max_drop_unbounded.max(off[i][0] as f32 - unbounded[i][0] as f32);
        }
    }
    assert!(
        max_drop_bounded < 2.0,
        "thickness bound leaked foreground halo onto back wall: drop={max_drop_bounded:.1}"
    );
    assert!(
        max_drop_unbounded > 20.0,
        "seeded unbounded thickness should cast a false halo to validate the check (drop={max_drop_unbounded:.1})"
    );

    // 3. Dark-side normal gate prevents self-shadowing on back-facing surfaces.
    let dark_off = gpu.render(Args {
        scene: TestScene::DarkSideWall,
        strength: 0.0,
        thickness: 0.20,
        max_distance: 0.8,
        use_ao: false,
    });
    let dark_on = gpu.render(Args {
        scene: TestScene::DarkSideWall,
        strength: 0.85,
        thickness: 0.20,
        max_distance: 0.8,
        use_ao: false,
    });
    assert_eq!(
        dark_off, dark_on,
        "dark-side normal gate must prevent contact darkening on surfaces facing away from the sun"
    );

    // 4. Horizon GTAO darkens concave 90-degree crease without darkening open flat wall.
    let ao_off = gpu.render(Args {
        scene: TestScene::GtaoCorner,
        strength: 0.0,
        thickness: 0.0,
        max_distance: 0.0,
        use_ao: true,
    });
    let ao_on = gpu.render(Args {
        scene: TestScene::GtaoCorner,
        strength: 1.1,
        thickness: 0.0,
        max_distance: 0.0,
        use_ao: true,
    });
    let open_off = mean_luma(&ao_off, 36..60, 8..16);
    let open_on = mean_luma(&ao_on, 36..60, 8..16);
    let crease_drop = (24..72usize)
        .map(|y| mean_luma(&ao_off, 36..60, y..y + 2) - mean_luma(&ao_on, 36..60, y..y + 2))
        .fold(0.0f32, f32::max);
    assert!(
        crease_drop > 20.0,
        "Horizon GTAO failed to darken 90-degree concave crease (drop={crease_drop:.1})"
    );
    assert!(
        (open_off - open_on).abs() < 4.0,
        "Horizon GTAO self-occluded open flat wall (off={open_off:.1}, on={open_on:.1})"
    );
}

#[test]
fn contact_shadow_fragments_stay_within_four_calls() {
    // These helpers return values. Naga resolves their calls before the driver sees them.
    fn depth(module: &naga::Module, f: &naga::Function) -> usize {
        1 + f
            .expressions
            .iter()
            .filter_map(|(_, expr)| match expr {
                naga::Expression::CallResult(callee) => {
                    Some(depth(module, &module.functions[*callee]))
                }
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    let mut renderer = Renderer::for_post(Capabilities::default(), 1, 20);
    renderer.add(Post::builtins().effect::<ContactShadows>().lit());
    let shaders = renderer.shaders();
    let source = &shaders
        .iter()
        .find(|s| s.text.contains("fn cs_trace("))
        .unwrap()
        .text;
    let levels = |text: &str| {
        let module = naga::front::wgsl::parse_str(text).unwrap();
        ["cs_trace", "cs_composite", "cs_single"].map(|name| {
            let entry = module.entry_points.iter().find(|e| e.name == name).unwrap();
            depth(&module, &entry.function)
        })
    };
    let actual = levels(source);
    assert!(
        actual.iter().all(|n| *n <= 4),
        "contact shadow depths {actual:?}"
    );

    let mut seeded = source.replace("cs_cam(m)", "extra_camera(m)");
    seeded.push_str("\nfn extra_camera(m: mat4x4f) -> CsCam { return cs_cam(m); }");
    assert!(levels(&seeded)[0] > 4);
}
