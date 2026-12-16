//! Opt-in Android standalone Vulkan game host over `exact-game-mount`
//! (LLP 1183.026, LLP 1183.014 N1, N3–N10, N14; E3, S1).
//!
//! Non-Android games link zero bytes of `exact-game-android`.
//! Inherits `Handle`, `WindowId`, 1 s bounded `WindowWait`, `Notices`,
//! `Lifecycle`, and `FrameHost` directly from `exact-game-mount`. On Android
//! the shell's product (`product`) runs a library's games; the library that
//! registers it, `libexact_surface.so` (`game/android/surface`), holds the
//! native calls, so this crate holds no unsafe code.
#![forbid(unsafe_code)]

mod facts;
mod host;
mod hosted;
mod input;
mod keys;
mod pressure;
#[cfg(target_os = "android")]
mod product;
mod pump;
#[cfg(debug_assertions)]
mod readings;
mod save;
#[cfg(any(target_os = "android", target_os = "linux"))]
mod vulkan;

#[cfg(target_os = "android")]
pub use exact_android_shell::android;
pub use exact_android_shell::boundary::Surface as SurfaceStage;
pub use exact_game_host::{MobileAudioController, INITIAL_AUDIO_BACKOFF, MAX_AUDIO_BACKOFF};
pub use facts::facts_from_holder_pixels;
#[cfg(any(target_os = "android", target_os = "linux"))]
pub use host::PlatformClocks;
pub use host::{AndroidClocks, AndroidFrameHost, AndroidSurfaceOps, ANDROID_FORMAT, OUTPUTS};
pub use hosted::{
    chosen, host_facts, posted, FrameReading, Hosted, HostedWithAssets, Readings, Registered,
};
pub use input::{
    AndroidEvent, AndroidInputAdapter, AndroidKeyAction, AndroidMotionAction, AndroidMotionSample,
    AndroidTouchBatch,
};
pub use keys::{android_keycode_to_physical, KEY_TABLE};
pub use pressure::{map_memory_trim, map_thermal_status, PressureTracker};
#[cfg(target_os = "android")]
pub use product::{Hosted as HostedProduct, Library};
pub use pump::{FirstPicture, Lease, Pictured, Pictures, Pump, Pumped};
#[cfg(debug_assertions)]
pub use readings::{DevelopmentReadings, Report as ReadingsReport, KEPT, MAX_HASHES, NAMED};
pub use save::{AtomicSaveWriter, Mounted, SaveSeq};
#[cfg(target_os = "android")]
pub use vulkan::WindowOf;
#[cfg(any(target_os = "android", target_os = "linux"))]
pub use vulkan::{
    detach_surface, select_capabilities, DetachDevice, Owner, VulkanSurface, CAPABILITIES,
    OPTIONAL_CAPABILITIES, SURFACE,
};
