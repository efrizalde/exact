//! Dual-backend (`WgpuDevice` + `MetalDevice`) integration tests for Slice 2 of `exact-gpu-painter`:
//! 1. EXGL v1-v3 decode + fail-closed malformed rejection (W1).
//! 2. Dual-atlas R8 alpha glyphs + RGBA8 color emoji + underline/line-through decorations,
//!    pixel-identical across Metal and wgpu, plus LRU shelf eviction stress with 2 in-flight slots.
//! 3. Tiled GPU two-pass separable Gaussian blur across multi-tile boundaries (`x = 64`, `y = 64`),
//!    smooth spread, zero seam discontinuity, <= 1 LSB Metal vs wgpu parity, and real `MetalMemory` <= 12 MiB.
//! 4. `encode_step` + `observe_replies` external `Frame` API on `Bgra8Unorm` and `Rgba8Unorm`.

use exact_gpu_device::*;
use exact_gpu_painter::*;
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};
#[cfg(target_os = "macos")]
use {
    exact_gpu_bake::bake_metal,
    exact_gpu_manifest::{BakedMetalVariant, MetalMathMode},
    exact_gpu_metal::MetalDevice,
    std::sync::OnceLock,
};

#[path = "../../measurements/readback.rs"]
mod readback;
use readback::run;

fn empty() -> Frame {
    Frame {
        commands: vec![],
        bytes: vec![],
    }
}

fn canvas_fmt(i: u32, w: u32, h: u32, format: Format) -> Frame {
    let h_tex = Handle::new(i, 1);
    let desc = TextureDesc {
        size: Size {
            width: w,
            height: h,
        },
        layers: 0,
        format,
        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
        samples: SampleCount::One,
    };
    Frame {
        bytes: vec![],
        commands: vec![
            Command::CreateTexture(h_tex, desc),
            Command::CreateTextureView(Handle::new(i, 1), h_tex),
        ],
    }
}

fn read_canvas(i: u32) -> Frame {
    Frame {
        bytes: vec![],
        commands: vec![Command::ReadTexture {
            texture: Handle::new(i, 1),
            into: 1,
        }],
    }
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color { r, g, b, a }
}

fn fill_rect(list: &mut PaintList, x: f32, y: f32, w: f32, h: f32, color: Color) {
    list.0.push(PainterCommand::Fill {
        path: Path::rect(x, y, w, h),
        rule: FillRule::NonZero,
        transform: Transform::identity(),
        color,
        alpha: 1.0,
        op: CompositeOp::SourceOver,
    });
}

fn glyph(gid: u16, x: f32, y: f32, advance: f32, s0: u32, s1: u32) -> ExglGlyph {
    ExglGlyph {
        gid,
        x,
        y,
        advance,
        source_start: s0,
        source_end: s1,
    }
}

#[cfg(target_os = "macos")]
struct BakedShaders {
    painter: BakedMetalVariant,
    glyph: BakedMetalVariant,
    blur: BakedMetalVariant,
    destination: BakedMetalVariant,
}

#[cfg(target_os = "macos")]
fn baked() -> &'static BakedShaders {
    static BAKED: OnceLock<BakedShaders> = OnceLock::new();
    BAKED.get_or_init(|| {
        let t = exact_gpu_metal::target();
        let m = MetalMathMode::Safe;
        BakedShaders {
            painter: bake_metal(PAINTER_WGSL, &[vertex_layout()], t, m).unwrap(),
            glyph: bake_metal(GLYPH_WGSL, &[vertex_layout()], t, m).unwrap(),
            blur: bake_metal(BLUR_WGSL, &[], t, m).unwrap(),
            destination: bake_metal(DESTINATION_WGSL, &[vertex_layout()], t, m).unwrap(),
        }
    })
}

fn keys() -> (ShaderKey, ShaderKey, ShaderKey) {
    #[cfg(target_os = "macos")]
    {
        let b = baked();
        (b.painter.key, b.glyph.key, b.blur.key)
    }
    #[cfg(not(target_os = "macos"))]
    {
        (
            exact_gpu_bake::shader_key(PAINTER_WGSL).unwrap(),
            exact_gpu_bake::shader_key(GLYPH_WGSL).unwrap(),
            exact_gpu_bake::shader_key(BLUR_WGSL).unwrap(),
        )
    }
}

#[cfg(target_os = "macos")]
fn metal_device() -> MetalDevice {
    let b = baked();
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    d.register_shaders(vec![
        b.painter.clone(),
        b.glyph.clone(),
        b.blur.clone(),
        b.destination.clone(),
    ])
    .unwrap();
    d
}

fn wgpu_device() -> WgpuDevice {
    let mut d =
        pollster::block_on(WgpuDevice::new_native_comparison(Capabilities::default())).unwrap();
    let sources = [PAINTER_WGSL, GLYPH_WGSL, BLUR_WGSL]
        .into_iter()
        .map(|wgsl| WgpuShaderSource {
            wgsl: wgsl.into(),
            reflection: exact_gpu_bake::reflect_wgsl(wgsl).unwrap().1,
        })
        .collect();
    d.register_shaders(sources).unwrap();
    d
}

fn make_painter(format: Format) -> Painter {
    let (kp, kg, kb) = keys();
    Painter::new(kp, 32, SubmissionId(100))
        .with_target_format(format)
        .with_glyph_shader(kg)
        .with_blur_shader(kb)
}

/// Deterministic test rasterizer: face 0 = R8 alpha glyphs, face 1 = premultiplied RGBA8 emoji.
struct SyntheticRasterizer;

impl GlyphRasterizer for SyntheticRasterizer {
    fn rasterize(&mut self, face_index: u32, gid: u16, size_bits: u32) -> Option<GlyphBitmap> {
        let size = (f32::from_bits(size_bits).round() as u32).clamp(4, 32);
        if face_index == 1 {
            let mut pixels = vec![0u8; (size * size * 4) as usize];
            for y in 0..size {
                for x in 0..size {
                    let i = ((y * size + x) * 4) as usize;
                    let border = x == 0 || y == 0 || x + 1 == size || y + 1 == size;
                    let c = if border {
                        [255, 200, 0, 255]
                    } else if (x + y + u32::from(gid)) % 3 == 0 {
                        [200, 40, 120, 255]
                    } else {
                        [30, 180, 220, 255]
                    };
                    pixels[i..i + 4].copy_from_slice(&c);
                }
            }
            Some(GlyphBitmap {
                width: size,
                height: size,
                bearing_x: 1,
                bearing_y: size as i16,
                format: GlyphFormat::Rgba8,
                pixels,
            })
        } else {
            let mut pixels = vec![0u8; (size * size) as usize];
            for y in 0..size {
                for x in 0..size {
                    let stem = x == 1 || x == 2 || y == 1 || y + 2 == size;
                    let diag = ((x + u32::from(gid)) % size) == y;
                    pixels[(y * size + x) as usize] = if stem {
                        255
                    } else if diag {
                        160
                    } else {
                        0
                    };
                }
            }
            Some(GlyphBitmap {
                width: size,
                height: size,
                bearing_x: 0,
                bearing_y: size as i16,
                format: GlyphFormat::Alpha8,
                pixels,
            })
        }
    }
}

#[test]
fn exgl_v1_v2_v3_decode_and_malformed_rejection() {
    let doc = ExglDoc {
        version: 3,
        flags: EXGL_FLAG_RTL,
        rtl: true,
        source_text: "Hello!".into(),
        lines: vec![ExglLine {
            origin_x: 4.0,
            origin_y: 8.0,
            baseline: 16.0,
            used: 48.0,
            height: 20.0,
            runs: vec![
                ExglRun {
                    face_index: 0,
                    size_bits: 12.0f32.to_bits(),
                    color_rgba: 0xEE22_44FF,
                    decorations: EXGL_DECO_UNDERLINE,
                    glyphs: vec![
                        glyph(1, 0.0, 0.0, 12.0, 0, 1),
                        glyph(2, 13.0, 0.0, 12.0, 1, 2),
                    ],
                },
                ExglRun {
                    face_index: 1,
                    size_bits: 12.0f32.to_bits(),
                    color_rgba: 0xFFFF_FFFF,
                    decorations: EXGL_DECO_LINE_THROUGH,
                    glyphs: vec![glyph(7, 28.0, 0.0, 14.0, 2, 6)],
                },
            ],
        }],
    };
    let wire = encode_exgl_v3(&doc);
    assert_eq!(decode_exgl(&wire).expect("valid v3 decodes"), doc);
    for len in 0..wire.len() {
        assert!(decode_exgl(&wire[..len]).is_err(), "cut at {len} accepted");
    }
    let mut with_tail = wire.clone();
    with_tail.push(0xAB);
    assert!(decode_exgl(&with_tail).is_err());

    // NaN font size rejected (header 12 + text_len 4 + text 6 + line 24 + face_index 4 = 50).
    let mut bad_size = wire;
    bad_size[50..54].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
    assert!(decode_exgl(&bad_size).is_err());

    // EXGL v1 minimal payload.
    let mut v1 = Vec::new();
    v1.extend_from_slice(&EXGL_MAGIC);
    v1.extend_from_slice(&1u16.to_le_bytes());
    v1.extend_from_slice(&0u16.to_le_bytes());
    v1.extend_from_slice(&1u32.to_le_bytes());
    for f in [1.0f32, 2.0, 12.0, 20.0, 16.0] {
        v1.extend_from_slice(&f.to_le_bytes());
    }
    v1.extend_from_slice(&1u32.to_le_bytes());
    v1.extend_from_slice(&0u32.to_le_bytes());
    v1.extend_from_slice(&12.0f32.to_bits().to_le_bytes());
    v1.extend_from_slice(&1u32.to_le_bytes());
    v1.extend_from_slice(&9u16.to_le_bytes());
    v1.extend_from_slice(&3.0f32.to_le_bytes());
    v1.extend_from_slice(&0.0f32.to_le_bytes());
    let d1 = decode_exgl(&v1).expect("valid v1 decodes");
    assert_eq!((d1.version, d1.lines[0].runs[0].glyphs[0].gid), (1, 9));
}

fn glyph_scene() -> PaintList {
    let doc = ExglDoc {
        version: 3,
        flags: 0,
        rtl: false,
        source_text: "AB*C".into(),
        lines: vec![ExglLine {
            origin_x: 6.0,
            origin_y: 8.0,
            baseline: 20.0,
            used: 80.0,
            height: 24.0,
            runs: vec![
                ExglRun {
                    face_index: 0,
                    size_bits: 14.0f32.to_bits(),
                    color_rgba: 0xD020_30FF,
                    decorations: EXGL_DECO_UNDERLINE,
                    glyphs: vec![
                        glyph(1, 0.0, 0.0, 16.0, 0, 1),
                        glyph(2, 16.0, 0.0, 16.0, 1, 2),
                    ],
                },
                ExglRun {
                    face_index: 1,
                    size_bits: 14.0f32.to_bits(),
                    color_rgba: 0xFFFF_FFFF,
                    decorations: EXGL_DECO_LINE_THROUGH,
                    glyphs: vec![glyph(5, 36.0, 0.0, 16.0, 2, 3)],
                },
                ExglRun {
                    face_index: 0,
                    size_bits: 14.0f32.to_bits(),
                    color_rgba: 0,
                    decorations: 0,
                    glyphs: vec![glyph(3, 56.0, 0.0, 16.0, 3, 4)],
                },
            ],
        }],
    };
    let decoded = decode_exgl(&encode_exgl_v3(&doc)).unwrap();
    let mut list = PaintList::default();
    fill_rect(&mut list, 0., 0., 96., 48., rgba(20, 24, 32, 255));
    list.glyph_doc([0.0, 0.0], decoded, rgba(40, 220, 120, 255));
    list
}

#[test]
fn overlay_replay_matches_the_full_frame_and_refuses_unsupported_commands() {
    let mut list = glyph_scene();
    list.blur_rect(4, 6, 160, 80, 5.0, Some(rgba(12, 20, 46, 150)));
    list.0.push(PainterCommand::Stroke {
        path: Path::round_rect(4., 6., 160., 80., [10.; 4]),
        style: StrokeStyle::default(),
        transform: Transform::identity(),
        color: rgba(65, 225, 255, 220),
        alpha: 1.0,
        op: CompositeOp::SourceOver,
    });
    let painter = || {
        Painter::new(ShaderKey([1; 32]), 32, SubmissionId(100))
            .with_glyph_shader(ShaderKey([2; 32]))
            .with_blur_shader(ShaderKey([3; 32]))
    };
    let canvas = Handle::new(1, 1);
    let view = Handle::new(1, 1);
    let encode = |list: &PaintList, overlay: bool| {
        let prepare = if overlay {
            Replay::new_overlay
        } else {
            Replay::new_with_rasterizer
        };
        let mut replay = prepare(canvas, view, 180, 96, list, &mut SyntheticRasterizer);
        let mut frame = empty();
        let result = painter().encode_step(1, &mut replay, &mut frame);
        (result, frame)
    };
    let expected = encode(&list, false);
    assert_eq!(
        expected.0,
        Ok((Progress::Submitted, Some(SubmissionId(100))))
    );
    assert_eq!(encode(&list, true), expected);
    let begin = |r: &mut OverlayReadback, list: &PaintList| {
        r.begin(canvas, view, [180, 96], list, &mut SyntheticRasterizer)
    };
    let mut readback = OverlayReadback::default();
    let mut cached = |list: &PaintList| {
        begin(&mut readback, list).unwrap();
        let mut painter = painter();
        let mut frame = empty();
        assert!(readback.step(&mut painter, 1, &mut frame).unwrap());
        assert!(begin(&mut readback, list).is_err());
        let mut next = empty();
        assert!(readback.step(&mut painter, 1, &mut next).is_err());
        painter
            .observe_embedded_replies(&[Reply {
                submission: SubmissionId(100),
                generation: 1,
                body: ReplyBody::Readback {
                    id: 100,
                    width: 1,
                    height: 1,
                    format: Format::Rgba8Unorm,
                    bytes: vec![0; 4],
                },
            }])
            .unwrap();
        assert!(!readback.step(&mut painter, 1, &mut next).unwrap());
        assert_eq!(next, empty());
        frame
    };
    assert_eq!(cached(&list), expected.1);
    let mut recolored = list.clone();
    if let Some(PainterCommand::Stroke { color, .. }) = recolored.0.last_mut() {
        *color = rgba(255, 110, 190, 200);
    }
    let changed = encode(&recolored, false);
    assert_ne!(expected, changed);
    assert_eq!(cached(&recolored), changed.1);

    let refuses = |list: &PaintList| {
        let (result, frame) = encode(list, true);
        assert!(result.unwrap_err().contains("new_with_rasterizer"));
        let mut readback = OverlayReadback::default();
        begin(&mut readback, list).unwrap();
        let mut out = empty();
        assert!(readback.step(&mut painter(), 1, &mut out).is_err());
        assert_eq!(out, empty());
        assert!(frame.commands.is_empty() && frame.bytes.is_empty());
    };
    for i in [0, list.0.len() - 1] {
        let mut seeded = list.clone();
        match &mut seeded.0[i] {
            PainterCommand::Fill { op, .. } | PainterCommand::Stroke { op, .. } => {
                *op = CompositeOp::Copy;
            }
            _ => panic!("expected a fill or stroke"),
        }
        refuses(&seeded);
    }
    list.clip(
        Path::rect(0.5, 0.5, 48., 48.),
        FillRule::NonZero,
        Transform::identity(),
    );
    refuses(&list);
}

fn render_glyph_scene_on(d: &mut impl Device, format: Format) -> Vec<u8> {
    let list = glyph_scene();
    run(d, SubmissionId(1), &canvas_fmt(1, 96, 48, format));
    let mut painter = make_painter(format);
    let mut rast = SyntheticRasterizer;
    painter
        .replay_with_rasterizer(
            d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            96,
            48,
            &list,
            &mut rast,
        )
        .unwrap();
    let pixels = run(d, SubmissionId(2), &read_canvas(1));
    painter.trim(d).unwrap();
    pixels
}

#[test]
fn dual_atlas_glyphs_and_decorations_match_across_wgpu_and_metal() {
    let wgpu_px = render_glyph_scene_on(&mut wgpu_device(), Format::Bgra8Unorm);
    let px = |buf: &[u8], x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 96 + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };
    assert_eq!(
        px(&wgpu_px, 7, 15),
        [0x30, 0x20, 0xD0, 0xFF],
        "alpha glyph 1"
    );
    assert_eq!(
        px(&wgpu_px, 43, 14),
        [0, 200, 255, 255],
        "RGBA8 emoji border"
    );
    assert_eq!(
        px(&wgpu_px, 63, 15),
        [120, 220, 40, 255],
        "default_color fallback"
    );
    assert_eq!(
        px(&wgpu_px, 10, 30),
        [0x30, 0x20, 0xD0, 0xFF],
        "underline rect"
    );
    assert_eq!(
        px(&wgpu_px, 44, 24),
        [255, 255, 255, 255],
        "line-through rect"
    );

    #[cfg(target_os = "macos")]
    assert_eq!(
        render_glyph_scene_on(&mut metal_device(), Format::Bgra8Unorm),
        wgpu_px,
        "Metal and wgpu must render dual-atlas glyphs + decorations pixel-identically"
    );
}

#[test]
fn lru_shelf_eviction_stress_with_two_in_flight_slots_preserves_every_pixel() {
    let make_list = |gid_base: u16, count: u16| -> PaintList {
        let glyphs = (0..count)
            .map(|i| {
                glyph(
                    gid_base + i,
                    f32::from(i % 6) * 18.0,
                    f32::from(i / 6) * 18.0,
                    16.0,
                    0,
                    0,
                )
            })
            .collect();
        let doc = ExglDoc {
            version: 3,
            flags: 0,
            rtl: false,
            source_text: String::new(),
            lines: vec![ExglLine {
                origin_x: 2.0,
                origin_y: 2.0,
                baseline: 16.0,
                used: 108.0,
                height: 80.0,
                runs: vec![ExglRun {
                    face_index: 0,
                    size_bits: 14.0f32.to_bits(),
                    color_rgba: 0xF0A0_50FF,
                    decorations: 0,
                    glyphs,
                }],
            }],
        };
        let mut list = PaintList::default();
        list.glyph_doc([0.0, 0.0], doc, rgba(255, 255, 255, 255));
        list
    };
    let (list_a, list_b) = (make_list(1, 18), make_list(100, 18));

    let render_ref = |list: &PaintList| -> Vec<u8> {
        let mut d = wgpu_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, 128, 80, Format::Bgra8Unorm),
        );
        let mut p = make_painter(Format::Bgra8Unorm);
        let mut rast = SyntheticRasterizer;
        p.replay_with_rasterizer(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            128,
            80,
            list,
            &mut rast,
        )
        .unwrap();
        let px = run(&mut d, SubmissionId(2), &read_canvas(1));
        p.trim(&mut d).unwrap();
        px
    };
    let (expected_a, expected_b) = (render_ref(&list_a), render_ref(&list_b));

    // Tiny 48x48 atlas (only 4 glyphs fit simultaneously!) across 2 concurrent replays.
    fn run_eviction_pair(
        d: &mut impl Device,
        list_a: &PaintList,
        list_b: &PaintList,
    ) -> (Vec<u8>, Vec<u8>) {
        run(
            d,
            SubmissionId(1),
            &canvas_fmt(1, 128, 80, Format::Bgra8Unorm),
        );
        run(
            d,
            SubmissionId(2),
            &canvas_fmt(2, 128, 80, Format::Bgra8Unorm),
        );
        let mut painter = make_painter(Format::Bgra8Unorm).with_glyph_atlas_dim(48);
        let mut rast = SyntheticRasterizer;
        let mut ra = Replay::new_with_rasterizer(
            Handle::new(1, 1),
            Handle::new(1, 1),
            128,
            80,
            list_a,
            &mut rast,
        );
        let mut rb = Replay::new_with_rasterizer(
            Handle::new(2, 1),
            Handle::new(2, 1),
            128,
            80,
            list_b,
            &mut rast,
        );
        let (mut done_a, mut done_b) = (false, false);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !done_a || !done_b {
            if !done_a {
                done_a = painter.step(d, &mut ra).unwrap() == Progress::Complete;
            }
            if !done_b {
                done_b = painter.step(d, &mut rb).unwrap() == Progress::Complete;
            }
            assert!(
                done_a && done_b || std::time::Instant::now() < deadline,
                "eviction stress failed to complete"
            );
            std::thread::yield_now();
        }
        let px_a = run(d, SubmissionId(3), &read_canvas(1));
        let px_b = run(d, SubmissionId(4), &read_canvas(2));
        painter.trim(d).unwrap();
        (px_a, px_b)
    }

    let (got_a, got_b) = run_eviction_pair(&mut wgpu_device(), &list_a, &list_b);
    assert_eq!((got_a, got_b), (expected_a.clone(), expected_b.clone()));

    #[cfg(target_os = "macos")]
    {
        let mut d = metal_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, 128, 80, Format::Bgra8Unorm),
        );
        run(
            &mut d,
            SubmissionId(2),
            &canvas_fmt(2, 128, 80, Format::Bgra8Unorm),
        );
        let mut painter = make_painter(Format::Bgra8Unorm).with_glyph_atlas_dim(48);
        let mut rast = SyntheticRasterizer;
        let mut ra = Replay::new_with_rasterizer(
            Handle::new(1, 1),
            Handle::new(1, 1),
            128,
            80,
            &list_a,
            &mut rast,
        );
        let mut rb = Replay::new_with_rasterizer(
            Handle::new(2, 1),
            Handle::new(2, 1),
            128,
            80,
            &list_b,
            &mut rast,
        );
        #[cfg(debug_assertions)]
        d.hold_completion_at(Some(0));
        assert_eq!(painter.step(&mut d, &mut ra).unwrap(), Progress::Submitted);
        let mut saw_pending = false;
        for _ in 0..3 {
            if painter.step(&mut d, &mut rb).unwrap() == Progress::Pending {
                saw_pending = true;
            }
        }
        assert!(
            saw_pending,
            "held completion must trigger in-flight eviction backpressure"
        );
        #[cfg(debug_assertions)]
        d.hold_completion_at(None);
        let (mut done_a, mut done_b) = (false, false);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !done_a || !done_b {
            if !done_a {
                done_a = painter.step(&mut d, &mut ra).unwrap() == Progress::Complete;
            }
            if !done_b {
                done_b = painter.step(&mut d, &mut rb).unwrap() == Progress::Complete;
            }
            assert!(
                done_a && done_b || std::time::Instant::now() < deadline,
                "Metal eviction stress failed to complete"
            );
            std::thread::yield_now();
        }
        let got_a_m = run(&mut d, SubmissionId(3), &read_canvas(1));
        let got_b_m = run(&mut d, SubmissionId(4), &read_canvas(2));
        painter.trim(&mut d).unwrap();
        assert_eq!((got_a_m, got_b_m), (expected_a, expected_b));
    }
}

fn blur_scene(tint: Option<Color>) -> PaintList {
    let mut list = PaintList::default();
    fill_rect(&mut list, 0., 0., 160., 160., rgba(16, 24, 40, 255));
    // Sharp bars straddling x = 64 and y = 64 tile edges (sigma = 11 -> radius = 32 -> 64x64 tiles).
    fill_rect(&mut list, 56., 16., 16., 128., rgba(250, 80, 30, 255));
    fill_rect(&mut list, 16., 56., 128., 16., rgba(40, 230, 140, 255));
    list.blur_rect(0, 0, 160, 160, 11.0, tint);
    list
}

fn cpu_reference_blur(src: &[u8], w: usize, h: usize, sigma: f32) -> Vec<u8> {
    let (radius, weights) = gaussian_weights(sigma);
    let r = radius as i32;
    let mut tmp = vec![[0.0f32; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for k in -r..=r {
                let sx = (x as i32 + k).clamp(0, w as i32 - 1) as usize;
                let wk = weights[k.unsigned_abs() as usize];
                let i = (y * w + sx) * 4;
                for c in 0..4 {
                    acc[c] += (f32::from(src[i + c]) / 255.0) * wk;
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for k in -r..=r {
                let sy = (y as i32 + k).clamp(0, h as i32 - 1) as usize;
                let wk = weights[k.unsigned_abs() as usize];
                let p = tmp[sy * w + x];
                for c in 0..4 {
                    acc[c] += p[c] * wk;
                }
            }
            let i = (y * w + x) * 4;
            for c in 0..4 {
                out[i + c] = (acc[c].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    out
}

#[test]
fn gpu_separable_blur_is_seamless_across_tile_boundaries_and_matches_metal_wgpu() {
    let list = blur_scene(None);
    let mut pre_list = blur_scene(None);
    pre_list.0.pop();
    let unblurred = {
        let mut d = wgpu_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, 160, 160, Format::Bgra8Unorm),
        );
        let mut p = make_painter(Format::Bgra8Unorm);
        p.replay(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            160,
            160,
            &pre_list,
        )
        .unwrap();
        run(&mut d, SubmissionId(2), &read_canvas(1))
    };
    let expected = cpu_reference_blur(&unblurred, 160, 160, 11.0);

    let wgpu_out = {
        let mut d = wgpu_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, 160, 160, Format::Bgra8Unorm),
        );
        let mut p = make_painter(Format::Bgra8Unorm);
        p.replay(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            160,
            160,
            &list,
        )
        .unwrap();
        let px = run(&mut d, SubmissionId(2), &read_canvas(1));
        p.trim(&mut d).unwrap();
        px
    };

    let (mut max_all, mut max_seam) = (0u8, 0u8);
    for y in 0..160usize {
        for x in 0..160usize {
            let i = (y * 160 + x) * 4;
            for c in 0..4 {
                let err = wgpu_out[i + c].abs_diff(expected[i + c]);
                max_all = max_all.max(err);
                if (62..=66).contains(&x) || (62..=66).contains(&y) {
                    max_seam = max_seam.max(err);
                }
            }
        }
    }
    assert!(
        max_all <= 2 && max_seam <= 2,
        "max_all={max_all} max_seam={max_seam}"
    );

    let px = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * 160 + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };
    assert!(px(&wgpu_out, 64, 30)[2] > px(&wgpu_out, 78, 30)[2]);
    assert!(px(&wgpu_out, 78, 30)[2] > px(&wgpu_out, 150, 30)[2]);
    for k in 20..140 {
        for c in 0..4 {
            assert!(px(&wgpu_out, 63, k)[c].abs_diff(px(&wgpu_out, 64, k)[c]) <= 6);
            assert!(px(&wgpu_out, k, 63)[c].abs_diff(px(&wgpu_out, k, 64)[c]) <= 6);
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut d = metal_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, 160, 160, Format::Bgra8Unorm),
        );
        let mut p = make_painter(Format::Bgra8Unorm);
        p.replay(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            160,
            160,
            &list,
        )
        .unwrap();
        let metal_out = run(&mut d, SubmissionId(2), &read_canvas(1));
        p.trim(&mut d).unwrap();
        let max_diff = metal_out
            .iter()
            .zip(&wgpu_out)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 1,
            "Metal vs wgpu blur parity: max_diff={max_diff}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn real_metal_memory_with_glyphs_blur_and_two_active_slots_stays_within_12_mib() {
    let mut d = metal_device();
    run(
        &mut d,
        SubmissionId(1),
        &canvas_fmt(1, 128, 128, Format::Bgra8Unorm),
    );
    run(
        &mut d,
        SubmissionId(2),
        &canvas_fmt(2, 128, 128, Format::Bgra8Unorm),
    );
    let _ = run(&mut d, SubmissionId(3), &read_canvas(2));
    let base_mem = d.memory();

    let mut list = glyph_scene();
    list.0.push(PainterCommand::Draw {
        path: std::sync::Arc::new(Path::rect(4., 4., 32., 32.)),
        rule: FillRule::NonZero,
        ink: Ink::Solid([0.4, 0.5, 0.6, 0.8]),
        op: CompositeOp::Multiply,
    });
    list.blur_rect(0, 0, 96, 48, 6.0, Some(rgba(255, 255, 255, 40)));

    let mut painter = make_painter(Format::Bgra8Unorm).with_destination(baked().destination.key);
    let mut rast = SyntheticRasterizer;
    painter
        .replay_with_rasterizer(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            128,
            128,
            &list,
            &mut rast,
        )
        .unwrap();

    #[cfg(debug_assertions)]
    d.hold_completion_at(Some(0));
    let mut r1 = Replay::new_with_rasterizer(
        Handle::new(1, 1),
        Handle::new(1, 1),
        128,
        128,
        &list,
        &mut rast,
    );
    let mut r2 = Replay::new_with_rasterizer(
        Handle::new(2, 1),
        Handle::new(2, 1),
        128,
        128,
        &list,
        &mut rast,
    );
    assert_eq!(painter.step(&mut d, &mut r1).unwrap(), Progress::Submitted);
    assert_eq!(painter.step(&mut d, &mut r2).unwrap(), Progress::Submitted);
    assert_eq!(painter.step(&mut d, &mut r1).unwrap(), Progress::Pending);

    #[cfg(debug_assertions)]
    {
        let mem = d.memory();
        let textures = mem.textures.saturating_sub(base_mem.textures);
        let buffers = mem.buffers.saturating_sub(base_mem.buffers);
        let painter_total = textures + buffers + mem.in_flight + mem.belt_idle;
        eprintln!(
            "MetalMemory (core+scratch+glyph+blur + 2 active slots): textures={} KiB, buffers={} KiB, in_flight={} KiB, belt_idle={} KiB, painter_total={} KiB (cap={} KiB), device_total={} KiB",
            textures / 1024,
            buffers / 1024,
            mem.in_flight / 1024,
            mem.belt_idle / 1024,
            painter_total / 1024,
            PAINTER_MEMORY_CAP_BYTES / 1024,
            mem.device / 1024,
        );
        assert!(painter_total <= PAINTER_MEMORY_CAP_BYTES);
        assert!(painter.charged_bytes() <= PAINTER_MEMORY_CAP_BYTES);
        d.hold_completion_at(None);
    }

    while painter.step(&mut d, &mut r1).unwrap() != Progress::Complete {
        std::thread::yield_now();
    }
    while painter.step(&mut d, &mut r2).unwrap() != Progress::Complete {
        std::thread::yield_now();
    }
    painter.trim(&mut d).unwrap();
    assert_eq!(painter.charged_bytes(), 0);
}

fn drive_external_frame_api(d: &mut impl Device, format: Format) -> Vec<u8> {
    let mut list = glyph_scene();
    list.blur_rect(0, 0, 96, 48, 3.0, Some(rgba(20, 40, 80, 64)));
    run(d, SubmissionId(1), &canvas_fmt(1, 96, 48, format));
    let mut painter = make_painter(format);
    let mut rast = SyntheticRasterizer;
    let mut replay = Replay::new_with_rasterizer(
        Handle::new(1, 1),
        Handle::new(1, 1),
        96,
        48,
        &list,
        &mut rast,
    );
    loop {
        painter.observe_replies(d.poll()).unwrap();
        let mut out = empty();
        match painter
            .encode_step(d.generation(), &mut replay, &mut out)
            .unwrap()
        {
            (Progress::Submitted, Some(id)) => {
                assert!(!out.commands.is_empty());
                d.submit(id, &out);
            }
            (Progress::Pending, None) => {
                assert!(out.commands.is_empty());
                std::thread::yield_now();
            }
            (Progress::Complete, None) => break,
            other => panic!("unexpected encode_step outcome: {other:?}"),
        }
    }
    let pixels = run(d, SubmissionId(2), &read_canvas(1));
    loop {
        painter.observe_replies(d.poll()).unwrap();
        let mut out = empty();
        match painter.encode_trim_step(&mut out).unwrap() {
            (Progress::Submitted, Some(id)) => d.submit(id, &out),
            (Progress::Pending, None) => std::thread::yield_now(),
            (Progress::Complete, None) => break,
            other => panic!("unexpected encode_trim_step outcome: {other:?}"),
        }
    }
    assert_eq!(painter.charged_bytes(), 0);
    pixels
}

fn bgra_to_rgba(mut bytes: Vec<u8>) -> Vec<u8> {
    for px in bytes.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    bytes
}

#[test]
fn encode_step_and_observe_replies_work_on_bgra8_and_rgba8_across_backends() {
    let wgpu_bgra = bgra_to_rgba(drive_external_frame_api(
        &mut wgpu_device(),
        Format::Bgra8Unorm,
    ));
    let wgpu_rgba = drive_external_frame_api(&mut wgpu_device(), Format::Rgba8Unorm);
    let max_diff = wgpu_bgra
        .iter()
        .zip(&wgpu_rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 1,
        "wgpu Bgra8Unorm vs Rgba8Unorm: max_diff={max_diff}"
    );

    #[cfg(target_os = "macos")]
    {
        let metal_bgra = bgra_to_rgba(drive_external_frame_api(
            &mut metal_device(),
            Format::Bgra8Unorm,
        ));
        let metal_rgba = drive_external_frame_api(&mut metal_device(), Format::Rgba8Unorm);
        let diff_m = metal_bgra
            .iter()
            .zip(&metal_rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        let diff_cross = metal_rgba
            .iter()
            .zip(&wgpu_rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(
            diff_m <= 1 && diff_cross <= 1,
            "diff_m={diff_m} diff_cross={diff_cross}"
        );
    }
}

/// GPU end-to-end: rendering 1,024 copies of one 32x32 alpha glyph through
/// a real `WgpuDevice` emits exactly 1 draw submission and 1 texture write (and 0 texture
/// writes on a warm replay).
#[test]
fn repeated_glyph_run_emits_single_submission_and_single_atlas_upload_on_gpu() {
    struct BlockRasterizer;
    impl GlyphRasterizer for BlockRasterizer {
        fn rasterize(&mut self, _face: u32, _gid: u16, _size_bits: u32) -> Option<GlyphBitmap> {
            Some(GlyphBitmap {
                width: 32,
                height: 32,
                bearing_x: 0,
                bearing_y: 32,
                format: GlyphFormat::Alpha8,
                pixels: vec![255u8; 32 * 32],
            })
        }
    }
    struct CountingDevice<D> {
        inner: D,
        draw_submissions: usize,
        glyph_tex_writes: usize,
    }
    impl<D: Device> Device for CountingDevice<D> {
        fn capabilities(&self) -> Capabilities {
            self.inner.capabilities()
        }
        fn generation(&self) -> u32 {
            self.inner.generation()
        }
        fn compiles_source(&self) -> bool {
            self.inner.compiles_source()
        }
        fn submit(&mut self, id: SubmissionId, frame: &Frame) {
            let has_pass = frame
                .commands
                .iter()
                .any(|c| matches!(c, Command::BeginRenderPass(_)));
            if has_pass {
                self.draw_submissions += 1;
            }
            self.glyph_tex_writes += frame
                .commands
                .iter()
                .filter(|c| matches!(c, Command::WriteTexture(..)))
                .count();
            self.inner.submit(id, frame);
        }
        fn poll(&mut self) -> Vec<Reply> {
            self.inner.poll()
        }
    }

    let glyphs = (0..1024)
        .map(|i| glyph(1, (i % 32) as f32 * 2.0, (i / 32) as f32 * 2.0, 2.0, 0, 0))
        .collect();
    let doc = ExglDoc {
        version: 3,
        flags: 0,
        rtl: false,
        source_text: String::new(),
        lines: vec![ExglLine {
            origin_x: 0.0,
            origin_y: 0.0,
            baseline: 32.0,
            used: 96.0,
            height: 96.0,
            runs: vec![ExglRun {
                face_index: 0,
                size_bits: 32.0f32.to_bits(),
                color_rgba: 0xD020_30FF,
                decorations: 0,
                glyphs,
            }],
        }],
    };
    let mut list = PaintList::default();
    list.glyph_doc([0.0, 0.0], doc, rgba(255, 255, 255, 255));

    let mut d = CountingDevice {
        inner: wgpu_device(),
        draw_submissions: 0,
        glyph_tex_writes: 0,
    };
    run(
        &mut d,
        SubmissionId(1),
        &canvas_fmt(1, 128, 128, Format::Bgra8Unorm),
    );
    let mut painter = make_painter(Format::Bgra8Unorm);
    let mut rast = BlockRasterizer;
    painter
        .replay_with_rasterizer(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            128,
            128,
            &list,
            &mut rast,
        )
        .unwrap();
    assert_eq!(
        d.draw_submissions, 1,
        "1,024 repeated glyphs must render in 1 submission"
    );
    assert_eq!(
        d.glyph_tex_writes, 1,
        "1,024 repeated glyphs must write the glyph atlas exactly once"
    );

    // Warm replay: 1 draw submission, 0 texture writes.
    d.draw_submissions = 0;
    d.glyph_tex_writes = 0;
    painter
        .replay_with_rasterizer(
            &mut d,
            Handle::new(1, 1),
            Handle::new(1, 1),
            128,
            128,
            &list,
            &mut rast,
        )
        .unwrap();
    assert_eq!(d.draw_submissions, 1);
    assert_eq!(d.glyph_tex_writes, 0);
    painter.trim(&mut d).unwrap();
}

/// Nonrectangular (rounded-rect) clip masks must clip both alpha/color glyphs
/// and `BlurRect` — leaving pixels outside untouched, pixels inside rendered, and
/// partially covered rounded-corner edge pixels blended proportionally to clip coverage.
#[test]
fn nonrectangular_mask_clip_applies_to_glyphs_and_blur_rect() {
    let px = |buf: &[u8], w: usize, x: usize, y: usize| -> [u8; 4] {
        let i = (y * w + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };

    // 1. Alpha + color glyphs under a rounded-rect clip (matching the reported repro).
    {
        let bg = rgba(20, 24, 32, 255); // BGRA: [32, 24, 20, 255]
        let bg_bgra = [32u8, 24, 20, 255];

        // Build a glyph scene covering both outside and inside/edge of the rounded-rect clip.
        let mut base = glyph_scene();
        // Add a rounded rect clip at (72, 32) size 12x12 radius 4 before the glyphs (exact repro),
        // plus verify a second clip straddling both an alpha glyph and an RGBA8 color glyph.
        let clip_repro = Path::round_rect(72.0, 32.0, 12.0, 12.0, [4.0; 4]);
        let glyph_cmd = base.0.pop().unwrap();
        let mut repro_list = PaintList::default();
        fill_rect(&mut repro_list, 0., 0., 96., 48., bg);
        repro_list.clip(clip_repro, FillRule::NonZero, Transform::identity());
        repro_list.0.push(glyph_cmd.clone());

        let mut d = wgpu_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, 96, 48, Format::Bgra8Unorm),
        );
        let mut painter = make_painter(Format::Bgra8Unorm);
        let mut rast = SyntheticRasterizer;
        painter
            .replay_with_rasterizer(
                &mut d,
                Handle::new(1, 1),
                Handle::new(1, 1),
                96,
                48,
                &repro_list,
                &mut rast,
            )
            .unwrap();
        let repro_px = run(&mut d, SubmissionId(2), &read_canvas(1));
        assert_eq!(
            px(&repro_px, 96, 7, 15),
            bg_bgra,
            "glyph outside rounded-rect clip must not escape"
        );
        assert_eq!(
            px(&repro_px, 96, 43, 14),
            bg_bgra,
            "color emoji outside rounded-rect clip must not escape"
        );

        // Now place a rounded-rect clip straddling both a solid alpha glyph (red) and a color emoji.
        struct SolidGlyphRasterizer;
        impl GlyphRasterizer for SolidGlyphRasterizer {
            fn rasterize(&mut self, face: u32, _gid: u16, _size_bits: u32) -> Option<GlyphBitmap> {
                if face == 1 {
                    let mut pixels = vec![0u8; 32 * 32 * 4];
                    for c in pixels.chunks_exact_mut(4) {
                        c.copy_from_slice(&[20, 200, 240, 255]);
                    }
                    Some(GlyphBitmap {
                        width: 32,
                        height: 32,
                        bearing_x: 0,
                        bearing_y: 32,
                        format: GlyphFormat::Rgba8,
                        pixels,
                    })
                } else {
                    Some(GlyphBitmap {
                        width: 32,
                        height: 32,
                        bearing_x: 0,
                        bearing_y: 32,
                        format: GlyphFormat::Alpha8,
                        pixels: vec![255u8; 32 * 32],
                    })
                }
            }
        }
        let doc = ExglDoc {
            version: 3,
            flags: 0,
            rtl: false,
            source_text: String::new(),
            lines: vec![ExglLine {
                origin_x: 8.0,
                origin_y: 8.0,
                baseline: 32.0,
                used: 80.0,
                height: 32.0,
                runs: vec![
                    ExglRun {
                        face_index: 0,
                        size_bits: 32.0f32.to_bits(),
                        color_rgba: 0xD020_30FF, // R=208, G=32, B=48 -> BGRA [48, 32, 208, 255]
                        decorations: 0,
                        glyphs: vec![glyph(1, 0.0, 0.0, 32.0, 0, 0)],
                    },
                    ExglRun {
                        face_index: 1,
                        size_bits: 32.0f32.to_bits(),
                        color_rgba: 0xFFFF_FFFF, // RGBA [20, 200, 240, 255] -> BGRA [240, 200, 20, 255]
                        decorations: 0,
                        glyphs: vec![glyph(2, 40.0, 0.0, 32.0, 0, 0)],
                    },
                ],
            }],
        };
        let alpha_clip = Path::round_rect(12.0, 12.0, 24.0, 24.0, [8.0; 4]);
        let color_clip = Path::round_rect(52.0, 12.0, 24.0, 24.0, [8.0; 4]);
        let alpha_mask = rasterize(
            &alpha_clip,
            FillRule::NonZero,
            Transform::identity(),
            96,
            48,
        );
        let color_mask = rasterize(
            &color_clip,
            FillRule::NonZero,
            Transform::identity(),
            96,
            48,
        );

        let mut list = PaintList::default();
        fill_rect(&mut list, 0., 0., 96., 48., bg);
        list.save();
        list.clip(alpha_clip, FillRule::NonZero, Transform::identity());
        list.glyph_doc([0.0, 0.0], doc.clone(), rgba(255, 255, 255, 255));
        list.restore();
        list.save();
        list.clip(color_clip, FillRule::NonZero, Transform::identity());
        list.glyph_doc([0.0, 0.0], doc, rgba(255, 255, 255, 255));
        list.restore();

        let mut solid_rast = SolidGlyphRasterizer;
        run(
            &mut d,
            SubmissionId(3),
            &canvas_fmt(2, 96, 48, Format::Bgra8Unorm),
        );
        painter
            .replay_with_rasterizer(
                &mut d,
                Handle::new(2, 1),
                Handle::new(2, 1),
                96,
                48,
                &list,
                &mut solid_rast,
            )
            .unwrap();
        let out = run(&mut d, SubmissionId(4), &read_canvas(2));

        // Alpha glyph: outside = bg, interior = glyph color, rounded corner = partial blend.
        assert_eq!(
            px(&out, 96, 12, 12),
            bg_bgra,
            "outside rounded corner of alpha clip"
        );
        assert_eq!(
            px(&out, 96, 24, 24),
            [48, 32, 208, 255],
            "interior of alpha clip"
        );
        let alpha_edge = (12..20)
            .flat_map(|y| (12..20).map(move |x| (x, y)))
            .find(|&(x, y)| {
                let c = alpha_mask.coverage(x, y);
                (40..=215).contains(&c)
            })
            .expect("rounded corner has fractional coverage pixel");
        let cov_a = f32::from(alpha_mask.coverage(alpha_edge.0, alpha_edge.1)) / 255.0;
        let expected_r_a = (208.0 * cov_a + 20.0 * (1.0 - cov_a)).round() as u8;
        let got_a = px(&out, 96, alpha_edge.0 as usize, alpha_edge.1 as usize);
        assert!(
            got_a[2].abs_diff(expected_r_a) <= 2,
            "alpha glyph edge at {alpha_edge:?}: got={got_a:?} expected_r={expected_r_a} cov={cov_a}"
        );

        // Color emoji: outside = bg, interior = emoji color, rounded corner = partial blend.
        assert_eq!(
            px(&out, 96, 52, 12),
            bg_bgra,
            "outside rounded corner of color clip"
        );
        assert_eq!(
            px(&out, 96, 64, 24),
            [240, 200, 20, 255],
            "interior of color clip"
        );
        let color_edge = (12..20)
            .flat_map(|y| (52..60).map(move |x| (x, y)))
            .find(|&(x, y)| {
                let c = color_mask.coverage(x, y);
                (40..=215).contains(&c)
            })
            .expect("color clip corner has fractional coverage pixel");
        let cov_c = f32::from(color_mask.coverage(color_edge.0, color_edge.1)) / 255.0;
        let expected_b_c = (240.0 * cov_c + 32.0 * (1.0 - cov_c)).round() as u8;
        let got_c = px(&out, 96, color_edge.0 as usize, color_edge.1 as usize);
        assert!(
            got_c[0].abs_diff(expected_b_c) <= 2,
            "color glyph edge at {color_edge:?}: got={got_c:?} expected_b={expected_b_c} cov={cov_c}"
        );

        painter.trim(&mut d).unwrap();
    }

    // 2. BlurRect under a rounded-rect mask clip (spanning multiple tiles as well).
    {
        let (w, h) = (160usize, 160usize);
        let mut pre = PaintList::default();
        fill_rect(&mut pre, 0., 0., 160., 160., rgba(16, 24, 40, 255));
        // Bright vertical + horizontal bars across the rounded clip boundary & tile seams.
        fill_rect(&mut pre, 48., 16., 24., 128., rgba(240, 60, 20, 255));
        fill_rect(&mut pre, 16., 48., 128., 24., rgba(30, 220, 130, 255));

        let clip_path = Path::round_rect(28.0, 28.0, 104.0, 104.0, [24.0; 4]);
        let clip_mask = rasterize(
            &clip_path,
            FillRule::NonZero,
            Transform::identity(),
            w as u32,
            h as u32,
        );

        let mut d = wgpu_device();
        run(
            &mut d,
            SubmissionId(1),
            &canvas_fmt(1, w as u32, h as u32, Format::Bgra8Unorm),
        );
        run(
            &mut d,
            SubmissionId(2),
            &canvas_fmt(2, w as u32, h as u32, Format::Bgra8Unorm),
        );
        let mut painter = make_painter(Format::Bgra8Unorm);

        // Render unblurred reference on canvas 1.
        painter
            .replay(
                &mut d,
                Handle::new(1, 1),
                Handle::new(1, 1),
                w as u32,
                h as u32,
                &pre,
            )
            .unwrap();
        let unblurred = run(&mut d, SubmissionId(3), &read_canvas(1));
        let full_blurred = cpu_reference_blur(&unblurred, w, h, 8.0);

        // Render clipped BlurRect on canvas 2.
        let mut clipped_list = pre;
        clipped_list.clip(clip_path, FillRule::NonZero, Transform::identity());
        clipped_list.blur_rect(0, 0, w as u32, h as u32, 8.0, None);
        painter
            .replay(
                &mut d,
                Handle::new(2, 1),
                Handle::new(2, 1),
                w as u32,
                h as u32,
                &clipped_list,
            )
            .unwrap();
        let got = run(&mut d, SubmissionId(4), &read_canvas(2));
        painter.trim(&mut d).unwrap();

        let mut outside_checked = 0usize;
        let mut inside_checked = 0usize;
        let mut edge_checked = 0usize;
        for y in 0..h {
            for x in 0..w {
                let cov = clip_mask.coverage(x as u32, y as u32);
                let g = px(&got, w, x, y);
                let u = px(&unblurred, w, x, y);
                let b = px(&full_blurred, w, x, y);
                if cov == 0 {
                    assert_eq!(
                        g, u,
                        "BlurRect escaped outside rounded-rect clip at ({x},{y})"
                    );
                    outside_checked += 1;
                } else if cov == 255 {
                    for c in 0..4 {
                        assert!(
                            g[c].abs_diff(b[c]) <= 2,
                            "BlurRect interior mismatch at ({x},{y}) ch={c}: got={g:?} exp={b:?}"
                        );
                    }
                    inside_checked += 1;
                } else {
                    let t = f32::from(cov) / 255.0;
                    for c in 0..4 {
                        let exp = (f32::from(u[c]) * (1.0 - t) + f32::from(b[c]) * t).round() as u8;
                        assert!(
                            g[c].abs_diff(exp) <= 3,
                            "BlurRect edge mismatch at ({x},{y}) cov={cov} ch={c}: got={g:?} exp_ch={exp} orig={u:?} blur={b:?}"
                        );
                    }
                    // Verify edge pixel near the bright bar actually differs from both pure unblurred
                    // and pure blurred when they are well separated.
                    if u[2].abs_diff(b[2]) >= 30 && (60..=195).contains(&cov) {
                        edge_checked += 1;
                    }
                }
            }
        }
        assert!(outside_checked > 5000);
        assert!(inside_checked > 5000);
        assert!(
            edge_checked > 0,
            "must check partially covered rounded-rect edge pixels with visible blur contrast"
        );
    }
}
