//! Integration tests share their scene builders and each owns its renderer.
use socket_scene::animation_scene;
#[path = "animation_scene/reference.rs"]
mod animation_reference;
mod device;
mod grid_scene;
#[cfg(not(target_arch = "wasm32"))]
mod integral;
mod model_scene;
mod room;
#[path = "sampling/mod.rs"]
mod sampling_scene;
#[cfg(not(target_arch = "wasm32"))]
mod scene;
mod socket_scene;
#[cfg(not(target_arch = "wasm32"))]
mod stage;
#[cfg(not(target_arch = "wasm32"))]
#[path = "probe/target.rs"]
mod target;

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[path = "suite/registered.rs"]
mod registered;

/// At the root, so that its own name in the listing registers no file.
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[test]
fn every_test_file_is_registered() {
    registered::check();
}

#[path = "animated.rs"]
mod animated;
#[path = "animation_blends.rs"]
mod animation_blends;
#[path = "animation_pixels.rs"]
mod animation_pixels;
#[path = "animation_states.rs"]
mod animation_states;
#[path = "animation_ticks.rs"]
mod animation_ticks;
#[path = "arch.rs"]
mod arch;
#[path = "arch_heightfield.rs"]
mod arch_heightfield;
#[path = "cascades.rs"]
mod cascades;
#[path = "cinematic_hooks.rs"]
mod cinematic_hooks;
#[path = "cluster_bounds.rs"]
mod cluster_bounds;
#[path = "cluster_measure.rs"]
mod cluster_measure;
#[path = "cluster_pixels.rs"]
mod cluster_pixels;
#[path = "cluster_rank.rs"]
mod cluster_rank;
#[path = "cluster_reference.rs"]
mod cluster_reference;
#[path = "cluster_revision.rs"]
mod cluster_revision;
#[path = "cluster_slack.rs"]
mod cluster_slack;
#[path = "cluster_slices.rs"]
mod cluster_slices;
#[path = "clusters.rs"]
mod clusters;
#[path = "compressed_models.rs"]
mod compressed_models;
#[path = "cover.rs"]
mod cover;
#[path = "culling.rs"]
mod culling;
#[path = "dither_depth.rs"]
mod dither_depth;
#[path = "effects_and_particles.rs"]
mod effects_and_particles;
#[path = "example.rs"]
mod example;
#[path = "flip.rs"]
mod flip;
#[path = "glossy.rs"]
mod glossy;
#[path = "glow.rs"]
mod glow;
#[path = "ibl_and_surface_fx.rs"]
mod ibl_and_surface_fx;
#[path = "light.rs"]
mod light;
#[path = "lobe.rs"]
mod lobe;
#[path = "local_shadows.rs"]
mod local_shadows;
#[path = "material_maps.rs"]
mod material_maps;
#[path = "measure.rs"]
mod measure;
#[path = "metal.rs"]
mod metal;
#[path = "model_cast_shadows.rs"]
mod model_cast_shadows;
#[path = "model_corpus.rs"]
mod model_corpus;
#[path = "model_lifecycle.rs"]
mod model_lifecycle;
#[path = "model_measure.rs"]
mod model_measure;
#[path = "model_setup.rs"]
mod model_setup;
#[path = "overrides.rs"]
mod overrides;
#[path = "palette_timing.rs"]
mod palette_timing;
#[path = "phase.rs"]
mod phase;
#[path = "picture_layers.rs"]
mod picture_layers;
#[path = "pipeline_counts.rs"]
mod pipeline_counts;
#[path = "sampling.rs"]
mod sampling;
#[path = "seams.rs"]
mod seams;
#[path = "shadow.rs"]
mod shadow;
#[path = "shadow_quality.rs"]
mod shadow_quality;
#[path = "shapes.rs"]
mod shapes;
#[path = "socket_blended.rs"]
mod socket_blended;
#[path = "socket_bounds.rs"]
mod socket_bounds;
#[path = "socket_changes.rs"]
mod socket_changes;
#[path = "socket_fallbacks.rs"]
mod socket_fallbacks;
#[path = "socket_mirrors.rs"]
mod socket_mirrors;
#[path = "socket_work.rs"]
mod socket_work;
#[path = "sockets.rs"]
mod sockets;
#[path = "stand_ins.rs"]
mod stand_ins;
#[path = "steady.rs"]
mod steady;
#[path = "wave0_effects_and_particles.rs"]
mod wave0_effects_and_particles;
#[path = "windings.rs"]
mod windings;
