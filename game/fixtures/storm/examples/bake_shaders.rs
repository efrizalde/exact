//! Bakes and validates the Approaching Storm shader bundle for Metal (macOS) or
//! Vulkan + `spirv-val` (Linux) through `exact-game-bake` (LLP 1228.004 D2).
#![forbid(unsafe_code)]

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    eprintln!("bake_shaders is only supported on macOS (Metal) and Linux (Vulkan)");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    use exact_game_bake::{write_bundle, ShaderCapture, TargetKind};
    use exact_game_core::{Settings, Sim, Size, View, ViewId};
    use exact_game_render_core::Renderer;
    use exact_game_storm::{producers, ApproachingStorm, StormArgs, IDENTITY};
    use exact_gpu_device::{Handle, PresentTarget, SurfaceId};

    #[cfg(target_os = "macos")]
    let bake_target = TargetKind::MetalMacOs;
    #[cfg(target_os = "linux")]
    let bake_target = TargetKind::Vulkan;
    let mut capture = ShaderCapture::default();

    let mut sim = Sim::new::<ApproachingStorm>(StormArgs, 1228, IDENTITY).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 1280.0,
            height: 720.0,
        },
        1.0,
    )
    .lit();
    let mut renderer = Renderer::for_post(bake_target.capabilities(), 1, 1);
    renderer
        .record_selections()
        .expect("shader selection recording");
    producers(&mut renderer);
    renderer.advance(&mut sim, &mut [&mut view], 2, &Settings::default());
    let frame = renderer.frame(
        &sim,
        &view,
        1.0,
        PresentTarget::Surface {
            surface: SurfaceId(0),
            texture: Handle::new(0, 1),
        },
    );

    capture.scan_frame("storm", &frame).expect("capture storm");
    let report = capture
        .bake("storm", &renderer, bake_target)
        .expect("bake storm");
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/storm.shaders");
    write_bundle(&out, &report).expect("write storm.shaders");
    println!(
        "baked {} shader modules ({} pipeline layouts) -> {} ({} bytes)",
        report.shader_count,
        report.layout_count,
        out.display(),
        report.bundle.len()
    );
}
