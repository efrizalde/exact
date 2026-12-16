//! Vector Swarm: in-tree neon vector arena trial game exercising Metal/Vulkan
//! compute-culled `Command::DrawIndexedIndirect` and `exact-gpu-painter` Slice 2
//! (EXGL v3 dual-atlas glyph cache + GPU two-pass separable Gaussian blur) inside
//! a single native frame loop (LLP 1239).
#![forbid(unsafe_code)]

pub mod overlay;
pub mod sim;

#[cfg(not(target_arch = "wasm32"))]
pub use overlay::{
    blur_selection, cull_selection, glyph_selection, mesh_selection, painter_selection,
    OverlayShaderKeys,
};
pub use overlay::{
    drone_vertex_layout, painter_layout, OverlayTelemetry, SwarmOverlay, DRONE_INDEX_COUNT,
};
#[cfg(not(exact_baked_shaders))]
pub use overlay::{CULL_SWARM_WGSL, SWARM_MESH_WGSL};
pub use sim::{
    alive_drone_count, parse_post, producers, snapshot_drones, ArenaState, Args, Drone,
    VectorSwarm, ARENA_RADIUS, HZ, IDENTITY, MAX_DRONES, SAY_TOPIC, SEED,
};

#[cfg(not(target_arch = "wasm32"))]
use exact_game_core::data;
use exact_game_core::Sim;
#[cfg(not(target_arch = "wasm32"))]
use exact_game_host::Refusal;
#[cfg(not(target_arch = "wasm32"))]
use exact_game_hosted::HostedWorld;
#[cfg(not(target_arch = "wasm32"))]
use exact_game_session::{Origin as SessionOrigin, Renderer, Session};
#[cfg(not(target_arch = "wasm32"))]
use exact_gpu_device::Capabilities;
#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
#[cfg(not(target_arch = "wasm32"))]
use std::rc::Rc;

/// Format the plain-value Contract HUD JSON record read by `exactSurface("world")`.
pub fn hud_json(sim: &Sim, tel: OverlayTelemetry) -> String {
    let arena = *sim.world().resource::<ArenaState>();
    let alive = alive_drone_count(sim);
    let mode = if tel.indirect_active {
        "DrawIndexedIndirect"
    } else {
        "DrawIndexed"
    };
    format!(
        r#"{{"wave":{},"score":{},"combo":{},"destroyed":{},"alive":{},"blur":{},"indirect":{},"painterReady":{},"painterKib":{},"frames":{},"mode":"{}","glyphBackend":"{}"}}"#,
        arena.wave,
        arena.score,
        arena.combo,
        arena.destroyed,
        alive,
        arena.blur_enabled,
        tel.indirect_active,
        tel.painter_ready,
        tel.painter_charged_kib,
        tel.frames_encoded,
        mode,
        tel.glyph_backend,
    )
}

/// Construct a hosted Vector Swarm world with explicit negotiated capabilities and
/// optional eager pipeline materialization for offline shader baking.
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_with_bundle_for(
    args: Args,
    bundle: Option<&[u8]>,
    capabilities: Capabilities,
    eager_pipelines: bool,
) -> Result<HostedWorld, Refusal> {
    make_hosted(args, bundle, capabilities, eager_pipelines, false)
}

/// Keep the overlay and its coverage while the host completes all submissions.
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_for_readback(
    args: Args,
    bundle: Option<&[u8]>,
    capabilities: Capabilities,
) -> Result<HostedWorld, Refusal> {
    make_hosted(args, bundle, capabilities, false, true)
}

#[cfg(not(target_arch = "wasm32"))]
fn make_hosted(
    args: Args,
    bundle: Option<&[u8]>,
    capabilities: Capabilities,
    eager_pipelines: bool,
    readback: bool,
) -> Result<HostedWorld, Refusal> {
    let mut session = Session::new(0, 0);
    if bundle.is_some() {
        session.record_shader_selections().map_err(Refusal)?;
    }
    session
        .make_with(
            || {
                Ok(SessionOrigin::of::<VectorSwarm>(
                    IDENTITY,
                    data::encode(&args),
                    SEED,
                    producers,
                ))
            },
            move |generation, lifetime| {
                let mut renderer = Renderer::new(capabilities, generation, lifetime);
                if eager_pipelines {
                    renderer.materialize_pipelines();
                }
                renderer
            },
        )
        .map_err(|why| Refusal(why.to_string()))?;

    let telemetry = Rc::new(Cell::new(OverlayTelemetry {
        indirect_active: capabilities.contains(Capabilities::INDIRECT_FIRST_INSTANCE),
        ..OverlayTelemetry::default()
    }));
    let tel_for_record = Rc::clone(&telemetry);
    let mut last_record = String::new();
    let mut overlay = SwarmOverlay::new(capabilities, telemetry);
    if readback {
        overlay.readback = Some(Box::default());
    }

    Ok(HostedWorld::new(session, bundle.map(<[u8]>::to_vec))?
        .with_posts(parse_post)
        .with_frame_overlay(overlay)
        .with_record(move |sim| {
            let next = hud_json(sim, tel_for_record.get());
            if next != last_record {
                last_record = next.clone();
                Some(next)
            } else {
                None
            }
        }))
}

/// Platform-neutral Android/host world entry point (`exact-android-world-table`).
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_world(_args: &str, bundle: Option<&[u8]>) -> Result<HostedWorld, Refusal> {
    hosted_with_bundle_for(Args::default(), bundle, Capabilities::BASE_INSTANCE, false)
}

/// Capability-aware Android/host world entry point receiving live negotiated
/// Vulkan/Metal `Capabilities` (including `INDIRECT_FIRST_INSTANCE` when supported).
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_world_with_assets(
    _args: &str,
    bundle: Option<&[u8]>,
    _assets: Option<&[u8]>,
    capabilities: Capabilities,
) -> Result<HostedWorld, Refusal> {
    hosted_with_bundle_for(Args::default(), bundle, capabilities, false)
}

/// Apple generated world-table entry point (`exact-apple-world`).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn apple_world(
    _args: &str,
    kept: Option<&[u8]>,
    at: exact_game_host::WallTime,
    sides: exact_apple_world::Sides,
) -> Result<exact_game_host::Made<exact_apple_world::AppleDeviceEvent>, Refusal> {
    let hosted = hosted_with_bundle_for(Args::default(), sides.shaders, sides.capabilities, false)?;
    exact_apple_world::RenderedWorld::from_hosted(hosted, sides, kept, at)
}
