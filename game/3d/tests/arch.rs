//! Geometry, determinism, fail-closed refusal, and live GPU pixel tests for
//! opt-in organic 3D `Shape` builders (`Shape::boulder`, `Shape::canopy`,
//! `Shape::ribbon`; `LLP 1232.007` D3).
#![cfg(not(target_arch = "wasm32"))]

use crate::device;
use exact_game_3d::{Material, MaterialId, Shape, ShapeId, Solid, Solids, Sun};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{
    Camera, Game, Identity, Input, Lens, Present, Read, Registration, Settings, Sim,
    Size as CoreSize, View, ViewId, ViewTick, World,
};
use exact_game_post::{Grade, Post, ToneCurve, ToneMap, ViewPost};
use exact_game_render_core::{Place, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Command, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount, Size, SubmissionId,
    Texture, TextureDesc, TextureUsage,
};
use std::time::{Duration, Instant};

fn signed_volume(shape: &Shape) -> f32 {
    let mut sum = 0.0f32;
    for tri in shape.indices.chunks_exact(3) {
        let a = shape.vertices[tri[0] as usize].position;
        let b = shape.vertices[tri[1] as usize].position;
        let c = shape.vertices[tri[2] as usize].position;
        sum += a.dot(b.cross(c));
    }
    sum / 6.0
}

fn assert_valid_geometry(name: &str, shape: &Shape) {
    assert!(!shape.vertices.is_empty(), "{name}: no vertices");
    assert!(
        !shape.indices.is_empty() && shape.indices.len().is_multiple_of(3),
        "{name}: invalid index count {}",
        shape.indices.len()
    );
    for (i, v) in shape.vertices.iter().enumerate() {
        assert!(
            v.position.x.is_finite() && v.position.y.is_finite() && v.position.z.is_finite(),
            "{name}: vertex {i} has non-finite position {:?}",
            v.position
        );
        assert!(
            v.normal.x.is_finite() && v.normal.y.is_finite() && v.normal.z.is_finite(),
            "{name}: vertex {i} has non-finite normal {:?}",
            v.normal
        );
        let len = v.normal.length();
        assert!(
            (0.998..=1.002).contains(&len),
            "{name}: vertex {i} normal length {len} outside 0.998..=1.002"
        );
    }
    for (t, tri) in shape.indices.chunks_exact(3).enumerate() {
        let a = shape.vertices[tri[0] as usize];
        let b = shape.vertices[tri[1] as usize];
        let c = shape.vertices[tri[2] as usize];
        let face = (b.position - a.position).cross(c.position - a.position);
        let n_avg = a.normal + b.normal + c.normal;
        assert!(
            face.length() > 1e-7 && face.dot(n_avg) > 0.0,
            "{name}: triangle {t} ({tri:?}) has degenerate or inverted winding ({face:?} vs {n_avg:?})"
        );
    }
    let mut solids = Solids::new();
    solids.shape(shape.clone());
}

fn assert_closed_manifold(name: &str, shape: &Shape) {
    let key = |i: u32| {
        let p = shape.vertices[i as usize].position;
        [p.x, p.y, p.z].map(|f| (f + 0.0).to_bits())
    };
    let mut edges = Vec::with_capacity(shape.indices.len());
    for tri in shape.indices.chunks_exact(3) {
        edges.extend([
            (key(tri[0]), key(tri[1])),
            (key(tri[1]), key(tri[2])),
            (key(tri[2]), key(tri[0])),
        ]);
    }
    let mut sorted = edges.clone();
    sorted.sort();
    let count = |edge: &(_, _)| {
        let start = sorted.partition_point(|e| e < edge);
        sorted[start..].iter().take_while(|e| *e == edge).count()
    };
    for (from, to) in &edges {
        let (ahead, back) = (count(&(*from, *to)), count(&(*to, *from)));
        assert_eq!(
            (ahead, back),
            (1, 1),
            "{name}: edge {from:?}->{to:?} counts ({ahead}, {back})"
        );
    }
}

fn refusal(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let err = std::panic::catch_unwind(f).expect_err("expected panic refusal");
    match err.downcast::<String>() {
        Ok(msg) => *msg,
        Err(err) => err
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .unwrap_or_else(|| "panic".to_owned()),
    }
}

#[test]
fn boulder_is_closed_bounded_outward_and_deterministic() {
    for detail in 1..=3 {
        let radius = 1.75;
        let a = Shape::boulder(radius, detail, 42);
        let b = Shape::boulder(radius, detail, 42);
        let other = Shape::boulder(radius, detail, 99);
        assert_eq!(a, b, "boulder detail {detail} must be deterministic");
        assert_ne!(
            a.vertices, other.vertices,
            "different seeds must vary rock shape"
        );
        let scale = 4_usize.pow(detail);
        assert_eq!(a.vertices.len(), 10 * scale + 2);
        assert_eq!(a.indices.len(), 60 * scale);
        assert_valid_geometry("boulder", &a);
        assert_closed_manifold("boulder", &a);
        assert!(signed_volume(&a) > 0.1, "boulder must have positive volume");
        for v in &a.vertices {
            let r = v.position.length();
            assert!(
                r >= radius * 0.72 - 1e-4 && r <= radius * 1.28 + 1e-4,
                "boulder vertex radius {r} outside [0.72, 1.28] * {radius}"
            );
        }
    }
}

#[test]
fn canopy_has_upward_biased_normals_interior_ao_and_determinism() {
    for lobes in [3, 5, 8] {
        let a = Shape::canopy(2.0, 2.5, lobes, 7);
        let b = Shape::canopy(2.0, 2.5, lobes, 7);
        assert_eq!(a, b, "canopy lobes={lobes} must be deterministic");
        assert_valid_geometry("canopy", &a);
        assert!(signed_volume(&a) > 0.5, "canopy must have positive volume");
        let avg_ny: f32 =
            a.vertices.iter().map(|v| v.normal.y).sum::<f32>() / a.vertices.len() as f32;
        assert!(
            avg_ny > 0.15,
            "canopy normals should be upward-biased, mean normal.y = {avg_ny}"
        );
        let min_r = a.vertices.iter().map(|v| v.colour[0]).min().unwrap();
        let max_r = a.vertices.iter().map(|v| v.colour[0]).max().unwrap();
        assert!(
            min_r < 185 && max_r > 235,
            "canopy must bake interior-to-crown AO (min={min_r}, max={max_r})"
        );
    }
}

#[test]
fn ribbon_handles_horizontal_vertical_and_sharp_bevel_corners() {
    // 1. Curved horizontal ribbon with gentle mitered bends.
    let path = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(3.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 2.0),
        Vec3::new(5.0, 0.0, 6.0),
    ];
    let r1 = Shape::ribbon(&path, 0.5, 0.12);
    let r2 = Shape::ribbon(&path, 0.5, 0.12);
    assert_eq!(r1, r2, "ribbon must be deterministic");
    assert_valid_geometry("ribbon_horizontal", &r1);
    assert!(signed_volume(&r1) > 0.01);

    // 2. Purely vertical ribbon exercises the (1, 0, 0) up-fallback frame cleanly.
    let vertical = Shape::ribbon(
        &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 4.0, 0.0)],
        0.4,
        0.1,
    );
    assert_valid_geometry("ribbon_vertical", &vertical);
    assert!(signed_volume(&vertical) > 0.01);

    // 3. Path transitioning horizontal -> vertical -> horizontal without frame degeneracy.
    let climb = Shape::ribbon(
        &[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(0.0, 2.0, -2.0),
            Vec3::new(2.0, 2.0, -2.0),
        ],
        0.35,
        0.08,
    );
    assert_valid_geometry("ribbon_climb", &climb);

    // 4. Sharp 155-degree bend triggers the 2.0 * half_width miter-bevel cap.
    let joint = Vec3::new(5.0, 0.0, 0.0);
    let sharp_path = [
        Vec3::new(0.0, 0.0, 0.0),
        joint,
        Vec3::new(0.47, 0.0, 2.11), // dot(D0, D1) ~= -0.906 < -0.5 -> uncapped miter ~= 4.6 * hw!
    ];
    let hw = 0.6;
    let thick = 0.1;
    let sharp = Shape::ribbon(&sharp_path, hw, thick);
    assert_valid_geometry("ribbon_sharp_bevel", &sharp);
    // Every vertex around the sharp joint must stay within the 2.0 * half_width bevel cap.
    let near_joint: Vec<&exact_game_3d::Vertex> = sharp
        .vertices
        .iter()
        .filter(|v| (v.position - joint).length() < 3.5)
        .collect();
    assert!(
        !near_joint.is_empty(),
        "expected bevel vertices near the sharp joint"
    );
    let max_lateral = near_joint
        .iter()
        .map(|v| {
            let d = v.position - joint;
            Vec3::new(d.x, 0.0, d.z).length()
        })
        .fold(0.0f32, f32::max);
    assert!(
        max_lateral <= 2.0 * hw + 1e-4,
        "sharp bend miter escaped 2.0 * half_width cap: got {max_lateral} > {}",
        2.0 * hw
    );
}

#[test]
fn seeded_invalid_organic_shape_inputs_fail_closed() {
    // Boulder refusals
    for bad_r in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e4 + 1.0] {
        let msg = refusal(move || drop(Shape::boulder(bad_r, 1, 0)));
        assert!(msg.contains("boulder"), "{bad_r}: {msg}");
    }
    for bad_detail in [0, 4] {
        let msg = refusal(move || drop(Shape::boulder(1.0, bad_detail, 0)));
        assert!(msg.contains("detail"), "{bad_detail}: {msg}");
    }

    // Canopy refusals
    for (r, h) in [
        (0.0, 1.0),
        (1.0, -0.5),
        (f32::NAN, 1.0),
        (1.0, f32::INFINITY),
        (2e4, 1.0),
        (1.0, 2e4),
    ] {
        let msg = refusal(move || drop(Shape::canopy(r, h, 4, 1)));
        assert!(msg.contains("canopy"), "({r},{h}): {msg}");
    }
    for bad_lobes in [0, 2, 9] {
        let msg = refusal(move || drop(Shape::canopy(1.0, 1.0, bad_lobes, 1)));
        assert!(msg.contains("lobes"), "{bad_lobes}: {msg}");
    }

    // Ribbon refusals: <2 points, bad dimensions, nonfinite point, duplicate points, reversals.
    let msg = refusal(|| drop(Shape::ribbon(&[], 0.5, 0.1)));
    assert!(msg.contains("at least two"), "{msg}");
    let msg = refusal(|| drop(Shape::ribbon(&[Vec3::ZERO], 0.5, 0.1)));
    assert!(msg.contains("at least two"), "{msg}");
    for (hw, t) in [
        (0.0, 0.1),
        (0.5, 0.0),
        (-0.5, 0.1),
        (f32::NAN, 0.1),
        (1e4 + 1.0, 0.1),
        (0.5, 1e4 + 1.0),
    ] {
        let msg = refusal(move || drop(Shape::ribbon(&[Vec3::ZERO, Vec3::X], hw, t)));
        assert!(msg.contains("ribbon"), "({hw},{t}): {msg}");
    }
    let msg = refusal(|| {
        drop(Shape::ribbon(
            &[Vec3::ZERO, Vec3::new(f32::NAN, 0.0, 0.0)],
            0.5,
            0.1,
        ))
    });
    assert!(msg.contains("finite"), "{msg}");
    let msg = refusal(|| {
        drop(Shape::ribbon(
            &[Vec3::ZERO, Vec3::new(5e-5, 0.0, 0.0)],
            0.5,
            0.1,
        ))
    });
    assert!(msg.contains("duplicate"), "{msg}");
    let msg = refusal(|| {
        drop(Shape::ribbon(
            &[Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO],
            0.5,
            0.1,
        ))
    });
    assert!(msg.contains("reverses"), "{msg}");
}

struct OrganicShowcase;

impl Game for OrganicShowcase {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_3d::list())
            .list(exact_game_post::list())
            .list(exact_game_post::grade_list())
            .list(exact_game_post::tone_map_list())
            .list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("sun")
                .look(Sun::new(Vec3::new(-0.4, -0.85, -0.35), 4.0).shadows(false));
            out.instance("boulder")
                .look(Place(Pose {
                    translation: Vec3::new(-2.0, 0.0, -5.0),
                    ..Pose::IDENTITY
                }))
                .look(Solid::new(ShapeId(0), MaterialId(0)));
            out.instance("canopy")
                .look(Place(Pose {
                    translation: Vec3::new(0.0, -0.8, -5.0),
                    ..Pose::IDENTITY
                }))
                .look(Solid::new(ShapeId(1), MaterialId(1)));
            out.instance("ribbon")
                .look(Place(Pose {
                    translation: Vec3::new(2.0, 0.0, -5.0),
                    ..Pose::IDENTITY
                }))
                .look(Solid::new(ShapeId(2), MaterialId(2)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::perspective(0.9, 0.1)));
        v.post(Grade {
            exposure: 0.0,
            ..Grade::default()
        });
        v.post(ToneMap {
            curve: ToneCurve::Filmic,
        });
    }
}

fn submit_and_read(
    dev: &mut dyn Device,
    seq: &mut u64,
    mut frame: Frame,
    tex: Handle<Texture>,
    size: [u32; 2],
) -> Vec<[u8; 4]> {
    frame.commands.push(Command::ReadTexture {
        texture: tex,
        into: 0x9901,
    });
    *seq += 1;
    dev.submit(SubmissionId(*seq), &frame);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        for r in dev.poll() {
            match r.body {
                ReplyBody::Readback {
                    id: 0x9901, bytes, ..
                } => {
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
                ReplyBody::Refused(err) => panic!("refused: {err:?}"),
                ReplyBody::Fault { reason, .. } => panic!("fault: {reason}"),
                _ => {}
            }
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for organic shapes GPU readback"
        );
        std::thread::yield_now();
    }
}

#[test]
fn boulder_canopy_and_ribbon_render_distinct_lit_pixels_on_gpu() {
    let Some(mut dev) = device::device() else {
        return;
    };
    let mut seq = 0u64;
    let size = [96u32, 64u32];
    let target = Handle::new(0, 1);
    let create = Frame {
        commands: vec![Command::CreateTexture(
            target,
            TextureDesc {
                size: Size {
                    width: size[0],
                    height: size[1],
                },
                format: TARGET_FORMAT,
                usage: TextureUsage::RENDER_ATTACHMENT
                    | TextureUsage::COPY_SRC
                    | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        )],
        bytes: Vec::new(),
    };
    seq += 1;
    dev.submit(SubmissionId(seq), &create);
    while dev.pending() {
        let _ = dev.poll();
        std::thread::yield_now();
    }

    let mut r = Renderer::new(Default::default(), 1, 1);
    let mut solids = Solids::new();
    solids.shape(Shape::boulder(0.9, 2, 13));
    solids.shape(Shape::canopy(0.95, 1.4, 5, 27));
    solids.shape(Shape::ribbon(
        &[
            Vec3::new(-0.3, -0.8, 0.0),
            Vec3::new(0.2, 0.0, 0.0),
            Vec3::new(-0.2, 0.8, 0.0),
        ],
        0.35,
        0.12,
    ));
    solids.material(Material::new([0.85, 0.22, 0.18]).roughness(0.7));
    solids.material(Material::new([0.20, 0.82, 0.24]).roughness(0.75));
    solids.material(Material::new([0.18, 0.32, 0.90]).roughness(0.4));
    r.add(solids);
    r.add(Post::builtins().lit());
    r.light(ViewId(0));

    let mut sim = Sim::new::<OrganicShowcase>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        CoreSize {
            width: size[0] as f32,
            height: size[1] as f32,
        },
        1.0,
    )
    .lit();
    r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let frame = r.frame(&sim, &view, 1.0, PresentTarget::SharedTexture(target));
    let px = submit_and_read(&mut dev, &mut seq, frame, target, size);

    let red_lit = px
        .iter()
        .filter(|p| p[0] > 40 && i32::from(p[0]) > i32::from(p[1]) + 20)
        .count();
    let green_lit = px
        .iter()
        .filter(|p| p[1] > 40 && i32::from(p[1]) > i32::from(p[0]) + 20)
        .count();
    let blue_lit = px
        .iter()
        .filter(|p| p[2] > 40 && i32::from(p[2]) > i32::from(p[0]) + 20)
        .count();
    assert!(
        red_lit >= 10 && green_lit >= 10 && blue_lit >= 10,
        "expected lit pixels from boulder ({red_lit}), canopy ({green_lit}), and ribbon ({blue_lit})"
    );
}
