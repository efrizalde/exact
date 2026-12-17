//! Tests for extra 3D primitives (cone, ring, torus), opt-in GPU effects
//! (`Solids::effects()`), 3D GPU-evaluated particles (`Particles3D`), and the
//! combined 4x MSAA + SSAO + Bloom + 3D + Particles3D pipeline.
#![cfg(not(target_arch = "wasm32"))]

use crate::device;
use exact_game_3d::{
    effects_list, lamp_list, particles_list, Atmosphere, Emitter3D, Environment, Fill, Lamp,
    Material, ParticleBlend, ParticleShape, Particles3D, Shadows, Shape, Solid, Solids, SpawnShape,
    Sun, SurfaceEffect,
};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_post::{
    ao_list, bloom_list, grade_list, tone_map_list, AmbientOcclusion, Bloom, Grade, Post,
    ToneCurve, ToneMap, ViewPost,
};
use exact_game_render_core::{Place, Renderer, SampleCount, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Frame, Handle, PresentTarget, TextureDesc, TextureUsage,
};

const SIZE: [u32; 2] = [64, 64];

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct FxArgs {
    rainbow: bool,
    particles: bool,
    msaa_and_ao: bool,
}

components! { resources: [FxArgs], }

fn at(x: f32, y: f32, z: f32) -> Place {
    Place(Pose {
        translation: Vec3::new(x, y, z),
        ..Pose::IDENTITY
    })
}

struct Scene;

impl Game for Scene {
    type Args = FxArgs;

    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_render_core::list())
            .list(exact_game_3d::list())
            .list(effects_list())
            .list(lamp_list())
            .list(particles_list())
            .list(exact_game_post::list())
            .list(ao_list())
            .list(bloom_list())
            .list(grade_list())
            .list(tone_map_list())
    }

    fn setup(w: &mut World, args: &FxArgs) {
        w.insert_resource(*args);
    }

    fn tick(_: &mut World, _: &Input, _: &FxArgs) {}

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let args = *out.resource::<FxArgs>(w);
            out.instance("sun")
                .look(Sun::new(Vec3::new(-0.4, -0.8, -0.4), 60_000.0).shadows(true))
                .look(Fill::new(Vec3::new(0.5, -0.5, 0.4), 10_000.0))
                .look(Environment::day())
                .look(Atmosphere {
                    wind: [0.8, 0.6, 0.08, 2.5],
                    dusk_strength: 0.6,
                    linear_fog: [18.0, 48.0, 0.35],
                    rim_strength: 0.25,
                    ..Atmosphere::default()
                });
            out.instance("lamp").look(at(1.2, 1.4, 1.2)).look(Lamp::new(
                [1.0, 0.75, 0.35],
                12_000.0,
                8.0,
            ));

            out.instance("floor")
                .look(Place(Pose::IDENTITY))
                .look(Solid::new(
                    exact_game_3d::ShapeId(0),
                    exact_game_3d::MaterialId(0),
                ));

            out.instance("cone")
                .look(at(-1.1, 0.6, 0.0))
                .look(Solid::new(
                    exact_game_3d::ShapeId(1),
                    exact_game_3d::MaterialId(if args.rainbow { 2 } else { 1 }),
                ));

            out.instance("ring")
                .look(at(0.0, 0.05, 0.0))
                .look(Solid::new(
                    exact_game_3d::ShapeId(2),
                    exact_game_3d::MaterialId(1),
                ));

            out.instance("torus")
                .look(at(1.1, 0.5, 0.0))
                .look(Solid::new(
                    exact_game_3d::ShapeId(3),
                    exact_game_3d::MaterialId(3),
                ));

            if args.particles {
                out.instance("sparkles").look(at(0.0, 1.0, 0.0)).look(
                    Emitter3D::burst(48, 0, 777)
                        .spawn(SpawnShape::Sphere(0.35))
                        .velocity(Vec3::new(0.0, 0.8, 0.0), 0.9)
                        .accel(Vec3::new(0.0, -1.2, 0.0))
                        .colour(
                            [35_000.0, 26_000.0, 4_000.0, 1.0],
                            [18_000.0, 8_000.0, 0.0, 0.0],
                        )
                        .size(0.28, 0.14)
                        .shape(ParticleShape::Sparkle)
                        .blend(ParticleBlend::Additive),
                );
                out.instance("rain").look(at(0.0, 3.0, 0.0)).look(
                    Emitter3D::stream(64, 999)
                        .spawn(SpawnShape::Box(Vec3::new(2.0, 0.5, 2.0)))
                        .velocity(Vec3::new(0.4, -6.0, 0.0), 0.4)
                        .accel(Vec3::ZERO)
                        .life(0.6, 1.0)
                        .colour(
                            [12_000.0, 16_000.0, 22_000.0, 0.8],
                            [12_000.0, 16_000.0, 22_000.0, 0.0],
                        )
                        .size(0.04, 0.04)
                        .stretch(7.0)
                        .shape(ParticleShape::Streak)
                        .blend(ParticleBlend::Alpha),
                );
            }
        });
    }

    fn view(w: &Read, v: &mut ViewTick) {
        let args = *w.resource::<FxArgs>();
        v.camera(Camera::new(
            Pose {
                translation: Vec3::new(0.0, 2.2, 4.4),
                rotation: Quat::from_axis_angle(Vec3::X, -0.42),
                ..Pose::IDENTITY
            },
            Lens::perspective(0.85, 0.1),
        ));
        if args.msaa_and_ao {
            v.post(AmbientOcclusion::medium());
        }
        v.post(Bloom::default());
        v.post(Grade {
            exposure: -13.0,
            ..Grade::default()
        });
        v.post(ToneMap {
            curve: ToneCurve::Filmic,
        });
    }
}

fn render(args: FxArgs, ticks: u64) -> Option<Vec<[u8; 4]>> {
    let mut gpu = device::device()?;
    let mut sim = Sim::new::<Scene>(args, 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: SIZE[0] as f32,
            height: SIZE[1] as f32,
        },
        1.0,
    )
    .lit();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    if args.msaa_and_ao {
        renderer.msaa(SampleCount::Four);
    }
    let mut solids = Solids::new();
    solids.shadows(Shadows::new().cascades(2).size(256).distance(20.0));
    solids.lamps();
    solids.effects();
    solids.shape(Shape::plane(6.0, 6.0));
    solids.shape(Shape::cone(0.55, 0.65, 16));
    solids.shape(Shape::ring(0.35, 0.75, 24));
    solids.shape(Shape::torus(0.55, 0.18, 24, 12));
    solids.material(
        Material::new([0.28, 0.22, 0.16])
            .roughness(0.85)
            .grid(2.0, 0.08, 0.35),
    );
    solids.material(Material::new([0.75, 0.35, 0.2]).clearcoat(0.5).rim(0.3));
    solids.material(
        Material::new([0.9, 0.9, 0.9])
            .sway(0.4)
            .surface_fx(SurfaceEffect::Rainbow),
    );
    solids.material(
        Material::new([0.85, 0.7, 0.2])
            .metallic(0.8)
            .roughness(0.25)
            .surface_fx(SurfaceEffect::Gold),
    );
    renderer.add(solids);
    renderer.add(Particles3D::new());
    renderer.add(
        Post::new()
            .lit()
            .effect::<AmbientOcclusion>()
            .effect::<Bloom>()
            .effect::<Grade>(),
    );
    renderer.light(ViewId(0));
    renderer.advance(&mut sim, &mut [&mut view], ticks, &Settings::default());

    let tex = Handle::new(0, 1);
    let init = Frame {
        commands: vec![Command::CreateTexture(
            tex,
            TextureDesc {
                size: exact_gpu_device::Size {
                    width: SIZE[0],
                    height: SIZE[1],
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
    };
    let target = PresentTarget::SharedTexture(tex);
    let mut frame = renderer.frame(&sim, &view, 0.5, target);
    frame.commands.insert(
        frame.commands.len() - 1,
        Command::ReadTexture {
            texture: tex,
            into: 1,
        },
    );
    let raw = device::draw(&mut gpu, &[init, frame]).pop().unwrap();
    Some(
        raw.chunks_exact(4)
            .map(|p| [p[0], p[1], p[2], p[3]])
            .collect(),
    )
}

#[test]
fn cone_ring_torus_have_unit_normals_and_valid_indices() {
    for shape in [
        Shape::cone(0.5, 1.0, 16),
        Shape::ring(0.25, 0.75, 24),
        Shape::torus(1.0, 0.25, 24, 12),
    ] {
        assert!(!shape.vertices.is_empty());
        assert_eq!(shape.indices.len() % 3, 0);
        for &idx in &shape.indices {
            assert!((idx as usize) < shape.vertices.len());
        }
        for v in &shape.vertices {
            let len = v.normal.length();
            assert!((len - 1.0).abs() < 1e-3, "non-unit normal: {:?}", v.normal);
        }
    }
}

#[test]
fn full_pipeline_msaa_ssao_bloom_effects_and_particles_renders() {
    let Some(base) = render(
        FxArgs {
            rainbow: false,
            particles: false,
            msaa_and_ao: true,
        },
        10,
    ) else {
        return;
    };
    let with_fx = render(
        FxArgs {
            rainbow: true,
            particles: true,
            msaa_and_ao: true,
        },
        15,
    )
    .unwrap();
    let diff = base.iter().zip(&with_fx).filter(|(a, b)| a != b).count();
    assert!(
        diff >= 100,
        "expected rainbow FX and 3D particles to visibly change pixels, diff={diff}"
    );
}

#[test]
fn dither_discard_false_omits_discard_from_opaque_lit_shade_and_renders() {
    let inspect_wgsl = |dither_discard: bool| -> String {
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        let mut solids = Solids::new();
        solids.shadows(Shadows::new().cascades(2).size(256).distance(20.0));
        solids.lamps();
        solids.effects();
        solids.translucency();
        solids.dither_discard(dither_discard);
        solids.shape(Shape::plane(4.0, 4.0));
        solids.shape(Shape::cone(0.55, 0.65, 16));
        solids.shape(Shape::ring(0.35, 0.75, 24));
        solids.shape(Shape::torus(0.55, 0.18, 24, 12));
        solids.material(Material::new([0.4, 0.6, 0.3]).rim(0.3));
        solids.material(Material::new([0.75, 0.35, 0.2]).clearcoat(0.5).rim(0.3));
        solids.material(Material::new([0.9, 0.9, 0.9]).sway(0.4));
        solids.material(Material::new([0.85, 0.7, 0.2]).metallic(0.8));
        renderer.add(solids);
        renderer.add(Particles3D::new());
        renderer.add(Post::new().lit().effect::<Bloom>().effect::<Grade>());
        let mut sim = Sim::new::<Scene>(
            FxArgs {
                rainbow: false,
                particles: false,
                msaa_and_ao: false,
            },
            1,
            Identity::default(),
        )
        .unwrap();
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        )
        .lit();
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        let tex = Handle::new(0, 1);
        let frame = renderer.frame(&sim, &view, 0.0, PresentTarget::SharedTexture(tex));
        frame
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::CreateShaderModule(_, source, _) => {
                    let start = source.offset as usize;
                    let end = start + source.length as usize;
                    std::str::from_utf8(&frame.bytes[start..end])
                        .ok()
                        .map(str::to_owned)
                }
                _ => None,
            })
            .find(|src| src.contains("fn lit_shade("))
            .expect("lit shader created")
    };

    let with_dither = inspect_wgsl(true);
    let without_dither = inspect_wgsl(false);

    fn shade_body(src: &str) -> &str {
        let start = src.find("fn lit_shade(").expect("fn lit_shade");
        let rest = &src[start..];
        let end = rest.find("@fragment").expect("@fragment after lit_shade");
        &rest[..end]
    }
    assert!(
        shade_body(&with_dither).contains("fx_dither_discard("),
        "default effects() should keep fx_dither_discard in lit_shade"
    );
    assert!(
        !shade_body(&without_dither).contains("discard"),
        "dither_discard(false) must omit discard from lit_shade for TBDR HSR/early-Z"
    );
    assert!(
        shade_body(&without_dither).contains("fx_eval_surface(")
            && shade_body(&without_dither).contains("fx_translucency("),
        "dither_discard(false) must retain surface FX and translucency"
    );

    let Some(mut gpu) = device::device() else {
        return;
    };
    let mut sim = Sim::new::<Scene>(
        FxArgs {
            rainbow: true,
            particles: false,
            msaa_and_ao: false,
        },
        1,
        Identity::default(),
    )
    .unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: SIZE[0] as f32,
            height: SIZE[1] as f32,
        },
        1.0,
    )
    .lit();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    let mut solids = Solids::new();
    solids.shadows(Shadows::new().cascades(2).size(256).distance(20.0));
    solids.lamps();
    solids.effects();
    solids.translucency();
    solids.dither_discard(false);
    solids.shape(Shape::plane(6.0, 6.0));
    solids.shape(Shape::cone(0.55, 0.65, 16));
    solids.shape(Shape::ring(0.35, 0.75, 24));
    solids.shape(Shape::torus(0.55, 0.18, 24, 12));
    solids.material(Material::new([0.28, 0.22, 0.16]).roughness(0.85));
    solids.material(Material::new([0.75, 0.35, 0.2]).clearcoat(0.5).rim(0.3));
    solids.material(
        Material::new([0.9, 0.9, 0.9])
            .sway(0.4)
            .surface_fx(SurfaceEffect::Rainbow),
    );
    solids.material(
        Material::new([0.85, 0.7, 0.2])
            .metallic(0.8)
            .roughness(0.25),
    );
    renderer.add(solids);
    renderer.add(Particles3D::new());
    renderer.add(Post::new().lit().effect::<Bloom>().effect::<Grade>());
    renderer.advance(&mut sim, &mut [&mut view], 5, &Settings::default());

    let tex = Handle::new(0, 1);
    let init = Frame {
        commands: vec![Command::CreateTexture(
            tex,
            TextureDesc {
                size: exact_gpu_device::Size {
                    width: SIZE[0],
                    height: SIZE[1],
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
    };
    let mut frame = renderer.frame(&sim, &view, 0.5, PresentTarget::SharedTexture(tex));
    frame.commands.insert(
        frame.commands.len() - 1,
        Command::ReadTexture {
            texture: tex,
            into: 1,
        },
    );
    let raw = device::draw(&mut gpu, &[init, frame]).pop().unwrap();
    assert!(
        raw.chunks_exact(4)
            .any(|px| px[0] > 20 || px[1] > 20 || px[2] > 20),
        "expected visible lit pixels with dither_discard(false)"
    );
}

#[test]
fn procedural_patterns_water_and_clouds_render_distinct_pixels_on_gpu() {
    if device::device().is_none() {
        eprintln!("skipped: no GPU adapter");
        return;
    }
    const S: [u32; 2] = [128, 96];

    #[derive(Clone, Copy, Default, PartialEq, Data)]
    struct PArgs {
        cloud_coverage: f32,
    }
    exact_game_core::components! { resources: [PArgs], }
    struct PScene;
    impl Game for PScene {
        type Args = PArgs;
        fn registration() -> Registration {
            Registration::new()
                .hz(60)
                .list(list())
                .list(exact_game_3d::list())
                .list(effects_list())
                .list(exact_game_post::grade_list())
                .list(exact_game_post::tone_map_list())
                .list(exact_game_render_core::list())
        }
        fn setup(world: &mut World, args: &PArgs) {
            world.insert_resource(*args);
        }
        fn tick(_: &mut World, _: &Input, _: &PArgs) {}
        fn present(read: &Read, out: &mut Present, _: &Settings) {
            out.global(|out| {
                let cov = out.resource::<PArgs>(read).cloud_coverage;
                let mut lighting = exact_game_3d::Lighting::day().shadows(false);
                lighting.atmosphere.clouds[0] = cov;
                lighting.present_with_atmosphere(out);
                out.instance("block")
                    .look(Place(Pose {
                        translation: Vec3::new(0.0, 0.0, 0.0),
                        ..Pose::IDENTITY
                    }))
                    .look(Solid::new(
                        exact_game_3d::ShapeId(0),
                        exact_game_3d::MaterialId(0),
                    ));
            });
        }
        fn view(_: &Read, view: &mut ViewTick) {
            let eye = Vec3::new(0.0, 1.8, 4.8);
            let back = (eye - Vec3::new(0.0, 0.8, 0.0)).normalize_or_zero();
            let right = Vec3::Y.cross(back).normalize_or_zero();
            let up = back.cross(right);
            view.camera(Camera::new(
                Pose {
                    translation: eye,
                    rotation: Quat::from_columns(right, up, back),
                    scale: Vec3::splat(1.0),
                },
                Lens::perspective(0.75, 0.1),
            ));
            view.post(Grade::exposed(exact_game_3d::Lighting::day().exposure));
            view.post(exact_game_post::ToneMap::filmic());
        }
    }

    use exact_game_3d::SurfacePattern::{
        self, Brick, Cobble, Grass, Planks, Shingles, Stone, Stucco, Water,
    };
    let render_case =
        |patterns: &[SurfacePattern], pat_strength: f32, cloud_coverage: f32| -> Vec<u8> {
            let mut gpu = device::device().expect("GPU adapter");
            let mut sim =
                Sim::new::<PScene>(PArgs { cloud_coverage }, 1, Identity::default()).unwrap();
            let mut view = View::new(
                ViewId(0),
                Size {
                    width: S[0] as f32,
                    height: S[1] as f32,
                },
                1.0,
            )
            .lit();
            let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
            let mut solids = Solids::new();
            solids.effects();
            solids.dither_discard(false);
            solids.shape(Shape::beveled_cuboid(Vec3::new(1.6, 0.8, 1.6), 0.12));
            for &pat in patterns {
                solids.material(Material::new([0.70, 0.64, 0.56]).roughness(0.75).pattern(
                    pat,
                    1.0,
                    pat_strength,
                ));
            }
            renderer.add(solids);
            renderer.add(Post::builtins().lit());
            renderer.advance(&mut sim, &mut [&mut view], 2, &Settings::default());
            let tex = Handle::new(0, 1);
            let init = Frame {
                commands: vec![Command::CreateTexture(
                    tex,
                    TextureDesc {
                        size: exact_gpu_device::Size {
                            width: S[0],
                            height: S[1],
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
            };
            let mut frame = renderer.frame(&sim, &view, 0.0, PresentTarget::SharedTexture(tex));
            frame.commands.insert(
                frame.commands.len() - 1,
                Command::ReadTexture {
                    texture: tex,
                    into: 1,
                },
            );
            device::draw(&mut gpu, &[init, frame]).pop().unwrap()
        };

    let diff_count = |a: &[u8], b: &[u8]| -> usize {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(p, q)| {
                p[0].abs_diff(q[0]) > 4 || p[1].abs_diff(q[1]) > 4 || p[2].abs_diff(q[2]) > 4
            })
            .count()
    };

    let flat_clear = render_case(&[SurfacePattern::None], 0.0, 0.0);
    let stone_clear = render_case(&[Stone], 0.9, 0.0);
    let all_planes = render_case(
        &[Stone, Brick, Planks, Shingles, Stucco, Cobble, Grass],
        0.9,
        0.0,
    );
    let water_clouds = render_case(&[Water], 0.9, 0.6);
    let seeded_zero_strength = render_case(&[Stone], 0.0, 0.0);

    assert_eq!(
        diff_count(&stone_clear, &all_planes),
        0,
        "registering unused patterns must preserve the stone image"
    );
    assert_eq!(
        diff_count(&flat_clear, &seeded_zero_strength),
        0,
        "zero-strength pattern must match flat baseline"
    );
    assert!(
        diff_count(&flat_clear, &stone_clear) > 200,
        "SurfacePattern::Stone must visibly modulate surface pixels"
    );
    assert!(
        diff_count(&flat_clear, &water_clouds) > 400,
        "SurfacePattern::Water and sky clouds must visibly modulate rendered pixels"
    );
}

#[test]
fn shader_keeps_only_registered_pattern_families() {
    use exact_game_3d::SurfacePattern::{self, *};
    let assemble = |patterns: &[SurfacePattern], effects: fn(&mut Solids)| {
        let mut solids = Solids::new();
        effects(&mut solids);
        solids.shape(Shape::cuboid(Vec3::splat(1.0)));
        solids.material(Material::new([1.0; 3]));
        for &pattern in patterns {
            solids.material(Material::new([1.0; 3]).pattern(pattern, 1.0, 0.0));
        }
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        renderer.record_selections().unwrap();
        renderer.add(solids);
        let text = renderer.shaders().pop().unwrap().text;
        let key = renderer.selections().pop().unwrap().unwrap();
        (text, key)
    };
    let shader = |patterns: &[SurfacePattern]| assemble(patterns, Solids::<()>::effects);
    assert_eq!(
        shader(&[]),
        assemble(&[], Solids::<()>::effects_without_patterns)
    );
    let configured = |s: &mut Solids| {
        s.translucency();
        s.dither_discard(false);
    };
    let restored = |s: &mut Solids| {
        s.translucency();
        s.effects_without_patterns();
        s.dither_discard(false);
        s.effects();
    };
    assert_eq!(assemble(&[Water], restored), assemble(&[Water], configured));
    let mut seen = Vec::new();
    for mask in 0..8 {
        let mut materials = Vec::new();
        for (bit, pattern) in [(1, Water), (2, Stone), (4, TimberY)] {
            if mask & bit != 0 {
                materials.push(pattern);
            }
        }
        let (text, key) = shader(&materials);
        for (bit, body) in [
            (1, "water_tint"),
            (2, "fn fx_pattern_2d("),
            (4, "fn fx_timber("),
        ] {
            assert_eq!(text.contains(body), mask & bit != 0, "{materials:?} {body}");
        }
        assert!(!seen.contains(&key), "stale shader for {materials:?}");
        materials.reverse();
        assert_eq!(shader(&materials), (text, key.clone()));
        seen.push(key);
    }
    let planes = [Stone, Brick, Planks, Shingles, Stucco, Cobble, Grass];
    for plane in planes {
        let (text, key) = shader(&[Water, plane]);
        for other in planes {
            let branch = format!("if (pat == {}u)", other as u32);
            assert_eq!(
                text.contains(&branch),
                plane == other,
                "{plane:?} selects {other:?}"
            );
        }
        if plane != Stone {
            assert!(!seen.contains(&key), "baked selection reused for {plane:?}");
            seen.push(key);
        }
    }
    let mixed = shader(&[Grass, Water, Brick]);
    assert_eq!(mixed, shader(&[Brick, Water, Grass, Brick]));
    assert!(!seen.contains(&mixed.1));
    assert!(mixed.0.contains("let blade =") && mixed.0.contains("uv.x * 1.45"));
    assert!(!mixed.0.contains("let pebble ="));
    assert_eq!(shader(&[TimberZ]), shader(&[TimberX, TimberY]));
}

#[test]
#[should_panic(expected = "a patterned material needs Solids::effects()")]
fn seeded_pattern_in_an_unpatterned_renderer_is_refused() {
    let mut solids = Solids::new();
    solids.effects_without_patterns();
    solids.shape(Shape::cuboid(Vec3::splat(1.0)));
    solids.material(Material::new([1.0; 3]).pattern(exact_game_3d::SurfacePattern::Water, 1., 1.));
    Renderer::new(Capabilities::default(), 1, 1).add(solids);
}
