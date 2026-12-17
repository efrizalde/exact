//! Multi-pass depth-aware post effects (`LLP 1232.003`): half-res bilateral GTAO,
//! denoised `ContactShadows`, perspective + full-frustum orthographic silhouette
//! preservation, `single` fallback depth binding, odd dimensions, and combined chains.
#![cfg(not(target_arch = "wasm32"))]

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, Meshes, Model, ModelId, Part, Vertex};
#[cfg(debug_assertions)]
use exact_game_post::PostSeed;
use exact_game_post::{
    ao_list, bloom_list, contact_shadows_list, AmbientOcclusion, Bloom, ContactShadows, Post,
    ViewPost,
};
use exact_game_render_core::{Place, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount,
    Size as GpuSize, SubmissionId, Texture, TextureDesc, TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
enum Scene {
    /// Perspective bright foreground pillar overlapping a deeply occluded background recess.
    #[default]
    SilhouettePersp,
    /// Orthographic bright foreground pillar at forward distance -900 (z=+900)
    /// overlapping an occluded background wall/recess at forward distance -800 (z=+800).
    SilhouetteOrthoNeg900,
    /// Concave corner + open flat surface for flat-surface variance vs crevice checks.
    VarianceCorner,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
enum EffectMode {
    #[default]
    AoOff,
    AoOn,
    CsOff,
    CsOn,
    Combined,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Args {
    scene: Scene,
    mode: EffectMode,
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
        [4, 5, 6, 7],
        [1, 0, 3, 2],
        [5, 1, 2, 6],
        [0, 4, 7, 3],
        [7, 6, 2, 3],
        [0, 1, 5, 4],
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

struct MultiPassGame;

impl Game for MultiPassGame {
    type Args = Args;

    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_mesh::list())
            .list(exact_game_post::list())
            .list(ao_list())
            .list(contact_shadows_list())
            .list(bloom_list())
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
            let put =
                |out: &mut GlobalOut<'_>, name: &str, pos: Vec3, scale: Vec3, tint: [u8; 4]| {
                    out.instance(name)
                        .look(Place(Pose {
                            translation: pos,
                            scale,
                            ..Pose::IDENTITY
                        }))
                        .look(Mesh {
                            model: ModelId(0),
                            tint,
                        });
                };
            match args.scene {
                Scene::SilhouettePersp | Scene::SilhouetteOrthoNeg900 => {
                    // For SilhouetteOrthoNeg900, camera is at origin looking along -Z so:
                    // - z = +900 sits at forward distance -900 (d_ndc = 0.95)
                    // - z = +800 sits at forward distance -800 (d_ndc = 0.90)
                    let (wall_z, pillar_z) = match args.scene {
                        Scene::SilhouettePersp => (-1.5_f32, 0.6_f32),
                        Scene::SilhouetteOrthoNeg900 => (800.0_f32, 900.0_f32),
                        Scene::VarianceCorner => unreachable!(),
                    };
                    put(
                        out,
                        "bg-wall",
                        Vec3::new(0.0, 0.0, wall_z - 0.05),
                        Vec3::new(8.0, 8.0, 0.1),
                        [210, 210, 210, 255],
                    );
                    put(
                        out,
                        "bg-rib-right",
                        Vec3::new(0.36, 0.0, wall_z + 0.18),
                        Vec3::new(0.14, 6.0, 0.36),
                        [210, 210, 210, 255],
                    );
                    put(
                        out,
                        "bg-rib-left",
                        Vec3::new(-0.36, 0.0, wall_z + 0.18),
                        Vec3::new(0.14, 6.0, 0.36),
                        [210, 210, 210, 255],
                    );
                    put(
                        out,
                        "bg-rib-top",
                        Vec3::new(0.0, 0.36, wall_z + 0.18),
                        Vec3::new(6.0, 0.14, 0.36),
                        [210, 210, 210, 255],
                    );
                    put(
                        out,
                        "bg-rib-bottom",
                        Vec3::new(0.0, -0.36, wall_z + 0.18),
                        Vec3::new(6.0, 0.14, 0.36),
                        [210, 210, 210, 255],
                    );
                    put(
                        out,
                        "fg-pillar",
                        Vec3::new(0.0, 0.0, pillar_z),
                        Vec3::new(0.18, 6.0, 0.12),
                        [240, 240, 240, 255],
                    );
                }
                Scene::VarianceCorner => {
                    put(
                        out,
                        "floor",
                        Vec3::new(0.0, -0.05, 1.5),
                        Vec3::new(6.0, 0.1, 3.0),
                        [200, 200, 200, 255],
                    );
                    put(
                        out,
                        "wall",
                        Vec3::new(0.0, 1.5, -0.05),
                        Vec3::new(6.0, 3.0, 0.1),
                        [200, 200, 200, 255],
                    );
                }
            }
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let args = *w.resource::<Args>();
        let cam = match args.scene {
            Scene::SilhouettePersp => Camera::new(
                look_at(Vec3::new(0.0, 0.0, 3.0), Vec3::new(0.0, 0.0, -1.5)),
                Lens::perspective(0.75, 0.1),
            ),
            Scene::SilhouetteOrthoNeg900 => Camera::new(Pose::IDENTITY, Lens::orthographic(2.4)),
            Scene::VarianceCorner => Camera::new(
                look_at(Vec3::new(0.0, 1.8, 2.4), Vec3::new(0.0, 0.3, 0.0)),
                Lens::perspective(0.75, 0.1),
            ),
        };
        v.camera(cam);
        match args.mode {
            EffectMode::AoOff => v.post(AmbientOcclusion {
                intensity: 0.0,
                ..AmbientOcclusion::high()
            }),
            EffectMode::AoOn => v.post(AmbientOcclusion {
                intensity: 1.4,
                radius: 0.85,
                bias: 0.05,
                samples: 12,
            }),
            EffectMode::CsOff => v.post(
                ContactShadows::sun([-0.68, -0.15, -0.72])
                    .strength(0.0)
                    .max_distance(1.2)
                    .thickness(0.45)
                    .fade(2000.0, 2500.0),
            ),
            EffectMode::CsOn => v.post(
                ContactShadows::sun([-0.68, -0.15, -0.72])
                    .strength(0.9)
                    .max_distance(1.2)
                    .thickness(0.45)
                    .fade(2000.0, 2500.0),
            ),
            EffectMode::Combined => {
                v.post(AmbientOcclusion::medium());
                v.post(
                    ContactShadows::sun([-0.68, -0.15, -0.72])
                        .strength(0.6)
                        .max_distance(0.8)
                        .thickness(0.25)
                        .fade(2000.0, 2500.0),
                );
                v.post(Bloom::default());
            }
        }
    }
}

#[cfg(debug_assertions)]
fn mutate_shader(mut frame: Frame, pairs: &[(&str, &str)]) -> Frame {
    for &(from, to) in pairs {
        let mut changed_any = false;
        for command in &mut frame.commands {
            let Command::CreateShaderModule(_, range, _) = command else {
                continue;
            };
            let at = range.offset as usize;
            let shader = std::str::from_utf8(&frame.bytes[at..at + range.length as usize]).unwrap();
            if !shader.contains(from) {
                continue;
            }
            let replaced = shader.replace(from, to);
            range.offset = frame.bytes.len() as u32;
            range.length = replaced.len() as u32;
            frame.bytes.extend_from_slice(replaced.as_bytes());
            changed_any = true;
        }
        assert!(
            changed_any,
            "seed must mutate post shader containing `{from}`"
        );
    }
    frame
}

fn try_submit(dev: &mut WgpuDevice, seq: &mut u64, frame: &Frame) -> Result<(), String> {
    *seq += 1;
    let id = SubmissionId(*seq);
    dev.submit(id, frame);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut committed = false;
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Committed if r.submission == id => committed = true,
                ReplyBody::DeviceLost { generation } => {
                    return Err(format!("device lost gen {generation}"));
                }
                ReplyBody::Refused(err) => return Err(format!("refused: {err:?}")),
                ReplyBody::Fault { reason, .. } => return Err(format!("fault: {reason}")),
                _ => {}
            }
        }
        if committed && !dev.pending() {
            return Ok(());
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
) -> Result<Vec<[u8; 4]>, String> {
    *seq += 1;
    let id = SubmissionId(*seq);
    let tag = 0x7100 + *seq;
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
                    return Ok(out);
                }
                ReplyBody::Refused(err) => return Err(format!("readback refused: {err:?}")),
                ReplyBody::Fault { reason, .. } => return Err(format!("readback fault: {reason}")),
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "timed out reading back image");
        std::thread::yield_now();
    }
}

fn full_post() -> Post {
    Post::builtins()
        .effect::<AmbientOcclusion>()
        .effect::<ContactShadows>()
        .effect::<Bloom>()
        .lit()
}

/// Reusable live GPU harness sharing one `WgpuDevice` and one `Renderer` across renders.
struct Harness {
    dev: WgpuDevice,
    seq: u64,
    next_tex: u32,
    renderer: Renderer,
    mutate: Vec<(&'static str, &'static str)>,
}

impl Harness {
    fn new(post: Post, mutate: &[(&'static str, &'static str)]) -> Self {
        let dev = pollster::block_on(WgpuDevice::new(Capabilities::default())).expect("wgpu");
        let mut meshes = Meshes::new().linear();
        meshes.model(box_model([255, 255, 255, 255]));
        let mut renderer = Renderer::for_post(Capabilities::default(), 1, 24);
        renderer.add(meshes);
        renderer.add(post);
        renderer.light(ViewId(0));
        Self {
            dev,
            seq: 0,
            next_tex: 10_000,
            renderer,
            mutate: mutate.to_vec(),
        }
    }

    fn make_target(&mut self, size: [u32; 2]) -> Result<Handle<Texture>, String> {
        self.next_tex += 1;
        let tex = Handle::new(self.next_tex, 1);
        try_submit(
            &mut self.dev,
            &mut self.seq,
            &Frame {
                commands: vec![Command::CreateTexture(
                    tex,
                    TextureDesc {
                        size: GpuSize {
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
        )?;
        Ok(tex)
    }

    fn render(&mut self, size: [u32; 2], args: Args) -> Result<Vec<[u8; 4]>, String> {
        let tex = self.make_target(size)?;
        let mut sim = Sim::new::<MultiPassGame>(args, 1, Identity::default()).unwrap();
        let mut view = View::new(
            ViewId(0),
            Size {
                width: size[0] as f32,
                height: size[1] as f32,
            },
            1.0,
        )
        .lit();
        self.renderer
            .advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        #[allow(unused_mut)]
        let mut frame = self
            .renderer
            .frame(&sim, &view, 1.0, PresentTarget::SharedTexture(tex));
        #[cfg(debug_assertions)]
        if !self.mutate.is_empty() {
            // Mutate only on the first frame that emits CreateShaderModule.
            let pairs = std::mem::take(&mut self.mutate);
            frame = mutate_shader(frame, &pairs);
        }
        try_submit(&mut self.dev, &mut self.seq, &frame)?;
        readback(&mut self.dev, &mut self.seq, tex, size)
    }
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
fn multipass_depth_bilateral_silhouettes_fallbacks_and_variance() {
    let size = [64, 64];
    let mut gpu = Harness::new(full_post(), &[]);
    #[cfg(debug_assertions)]
    let mut general = Harness::new(
        full_post(),
        &[(
            "let fwd = normalize(ao_project(mid, m[3]) - ao_project(near, m[3]));",
            "let fwd = normalize(ao_world(m, vec2f(0.5), 0.5) - ao_world(m, vec2f(0.5), 1.0));",
        )],
    );
    #[cfg(debug_assertions)]
    let mut seeded_const_weight = Harness::new(
        full_post(),
        &[("return exp(-abs(z_s - z_0) / sigma);", "return 1.0;")],
    );

    // 1. Perspective + Orthographic (-900 / -800) silhouette checks and seeded constant-1 bleed.
    for scene in [Scene::SilhouettePersp, Scene::SilhouetteOrthoNeg900] {
        let ao_off = gpu
            .render(
                size,
                Args {
                    scene,
                    mode: EffectMode::AoOff,
                },
            )
            .unwrap();
        let args = Args {
            scene,
            mode: EffectMode::AoOn,
        };
        let ao_on = gpu.render(size, args).unwrap();
        let pillar_cols: Vec<usize> = (26..38)
            .filter(|&x| ao_off[32 * 64 + x][0] > ao_off[32 * 64 + 40][0] + 5)
            .collect();
        assert!(
            pillar_cols.len() >= 4,
            "{scene:?}: foreground pillar must be visible against back wall (found cols={pillar_cols:?})"
        );
        let p_lo = *pillar_cols.first().unwrap();
        let p_hi = *pillar_cols.last().unwrap() + 1;
        let bg_off = rect_mean(&ao_off, 64, p_hi + 1..p_hi + 5, 26..38);
        let bg_on = rect_mean(&ao_on, 64, p_hi + 1..p_hi + 5, 26..38);
        let fg_off = rect_mean(&ao_off, 64, p_lo..p_hi, 26..38);
        let fg_on = rect_mean(&ao_on, 64, p_lo..p_hi, 26..38);
        assert!(
            bg_off - bg_on > 14.0,
            "{scene:?} AO: background recess did not darken (off={bg_off:.1}, on={bg_on:.1})"
        );
        assert!(
            fg_off - fg_on < 5.0,
            "{scene:?} AO: occlusion bled onto foreground pillar (off={fg_off:.1}, on={fg_on:.1})"
        );

        #[cfg(debug_assertions)]
        {
            let reference = general.render(size, args).unwrap();
            assert!(
                ao_on
                    .iter()
                    .flatten()
                    .zip(reference.iter().flatten())
                    .all(|(a, b)| a.abs_diff(*b) <= 1),
                "{scene:?} AO: camera direction differs from general unprojection"
            );
            let ao_seeded = seeded_const_weight.render(size, args).unwrap();
            let fg_seeded = rect_mean(&ao_seeded, 64, p_lo..p_hi, 26..38);
            assert!(
                fg_off - fg_seeded > 8.0,
                "{scene:?} AO seeded constant-1 weight must bleed onto foreground pillar (off={fg_off:.1}, seeded={fg_seeded:.1})"
            );
        }

        let cs_off = gpu
            .render(
                size,
                Args {
                    scene,
                    mode: EffectMode::CsOff,
                },
            )
            .unwrap();
        let cs_on = gpu
            .render(
                size,
                Args {
                    scene,
                    mode: EffectMode::CsOn,
                },
            )
            .unwrap();
        let bg_cs_off = rect_mean(&cs_off, 64, p_hi + 1..p_hi + 5, 26..38);
        let bg_cs_on = rect_mean(&cs_on, 64, p_hi + 1..p_hi + 5, 26..38);
        let fg_cs_off = rect_mean(&cs_off, 64, p_hi - 2..p_hi, 26..38);
        let fg_cs_on = rect_mean(&cs_on, 64, p_hi - 2..p_hi, 26..38);
        assert!(
            bg_cs_off - bg_cs_on > 16.0,
            "{scene:?} CS: background shadow beside pillar did not darken (off={bg_cs_off:.1}, on={bg_cs_on:.1})"
        );
        assert!(
            fg_cs_off - fg_cs_on < 2.0,
            "{scene:?} CS: background shadow bled onto foreground pillar edge (off={fg_cs_off:.1}, on={fg_cs_on:.1})"
        );

        #[cfg(debug_assertions)]
        {
            let cs_seeded = seeded_const_weight
                .render(
                    size,
                    Args {
                        scene,
                        mode: EffectMode::CsOn,
                    },
                )
                .unwrap();
            let fg_cs_seeded = rect_mean(&cs_seeded, 64, p_hi - 2..p_hi, 26..38);
            assert!(
                fg_cs_off - fg_cs_seeded > 8.0,
                "{scene:?} CS seeded constant-1 weight must bleed onto foreground pillar edge (off={fg_cs_off:.1}, seeded={fg_cs_seeded:.1})"
            );
        }
    }

    // 2. Flat-surface variance vs crevice bounds on the concave corner scene.
    let off = gpu
        .render(
            size,
            Args {
                scene: Scene::VarianceCorner,
                mode: EffectMode::AoOff,
            },
        )
        .unwrap();
    let bilateral = gpu
        .render(
            size,
            Args {
                scene: Scene::VarianceCorner,
                mode: EffectMode::AoOn,
            },
        )
        .unwrap();
    let crease_drop = (16..48usize)
        .map(|y| {
            rect_mean(&off, 64, 24..40, y..y + 2) - rect_mean(&bilateral, 64, 24..40, y..y + 2)
        })
        .fold(0.0f32, f32::max);
    assert!(
        crease_drop > 18.0,
        "half-res bilateral GTAO failed to darken 90-degree crease (drop={crease_drop:.1})"
    );
    let roughness = |img: &[[u8; 4]]| -> f32 {
        let mut sum = 0.0f32;
        let mut n = 0usize;
        for y in 20..44usize {
            for x in 18..46usize {
                let c = img[y * 64 + x][0] as f32;
                let r = img[y * 64 + x + 1][0] as f32;
                let d = img[(y + 1) * 64 + x][0] as f32;
                sum += (c - r).powi(2) + (c - d).powi(2);
                n += 2;
            }
        }
        sum / n as f32
    };
    let smooth_var = roughness(&bilateral);
    #[cfg(debug_assertions)]
    {
        let mut unblurred_gpu = Harness::new(
            full_post(),
            &[
                (
                    "let kw = select(select(0.12, 0.21, a == 1), 0.34, a == 0);",
                    "let kw = select(0.0, 1.0, a == 0);",
                ),
                (
                    "let ao_final = select(1.0, ao_sum / w_sum, w_sum > 1e-4);",
                    "let ao_final = textureLoad(post_extra_0, clamp(vec2i(floor(hf + 0.5)), vec2i(0), h_limit), 0).r;",
                ),
            ],
        );
        let unblurred = unblurred_gpu
            .render(
                size,
                Args {
                    scene: Scene::VarianceCorner,
                    mode: EffectMode::AoOn,
                },
            )
            .unwrap();
        let raw_var = roughness(&unblurred);
        assert!(
            smooth_var < raw_var,
            "bilateral GTAO must reduce spatial variance compared to unblurred trace (bilateral={smooth_var:.2}, raw={raw_var:.2})"
        );
    }
    assert!(smooth_var.is_finite());

    // 3. 1x1, 1x5, odd 63x47, resize recovery (64x64 -> 1x1 -> 63x47), and combined AO+CS+Bloom.
    for dims in [[1, 1], [1, 5], [63, 47], [64, 64], [1, 1], [63, 47]] {
        for mode in [EffectMode::AoOn, EffectMode::CsOn, EffectMode::Combined] {
            let pixels = gpu
                .render(
                    dims,
                    Args {
                        scene: Scene::SilhouetteOrthoNeg900,
                        mode,
                    },
                )
                .unwrap_or_else(|e| panic!("size {dims:?} mode {mode:?} failed: {e}"));
            assert_eq!(pixels.len(), (dims[0] * dims[1]) as usize);
            assert!(
                pixels.iter().all(|p| p[3] == 255),
                "size {dims:?} mode {mode:?} produced invalid alpha"
            );
        }
    }

    // 4. Seeded SingleFallbackDropsDepth must fail on 1x1 fallback for both AO and CS.
    #[cfg(debug_assertions)]
    for mode in [EffectMode::AoOn, EffectMode::CsOn] {
        let mut seeded = Harness::new(
            Post::builtins()
                .effect::<AmbientOcclusion>()
                .effect::<ContactShadows>()
                .lit()
                .seeded(PostSeed::SingleFallbackDropsDepth),
            &[],
        );
        let result = seeded.render(
            [1, 1],
            Args {
                scene: Scene::SilhouettePersp,
                mode,
            },
        );
        assert!(
            result.is_err(),
            "SingleFallbackDropsDepth must be refused on 1x1 fallback for {mode:?}"
        );
    }

    // 5. Shader selection keys distinguish colour-only multi-pass (Bloom) from depth multi-pass (AO).
    let selection_key = |with_ao: bool| {
        let mut r = Renderer::new(Capabilities::default(), 1, 1);
        r.record_selections().unwrap();
        if with_ao {
            r.add(
                Post::builtins()
                    .effect::<AmbientOcclusion>()
                    .effect::<Bloom>()
                    .lit(),
            );
        } else {
            r.add(Post::builtins().effect::<Bloom>().lit());
        }
        r.selections().to_vec()
    };
    assert_ne!(
        selection_key(false),
        selection_key(true),
        "depth-reading multi-pass effect must produce a distinct shader selection key"
    );
}
