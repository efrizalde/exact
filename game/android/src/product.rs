//! The shell's product over a library's games (LLP 1183.014 N1, N5, N11): it
//! chooses a registered game, opens its saves and the Vulkan executor, and on
//! the shell's frame thread carries each batch to the mount and turns it. The
//! library that registers it (`libexact_surface.so`) supplies the two native
//! calls it needs; this crate holds no unsafe code.

use crate::host::{AndroidFrameHost, PlatformClocks};
use crate::hosted::{chosen, Registered};
use crate::keys::android_keycode_to_physical;
use crate::pump::{Lease, Pump};
#[cfg(debug_assertions)]
use crate::readings::DevelopmentReadings;
use crate::save::AtomicSaveWriter;
use crate::vulkan::{select_capabilities, Owner, VulkanSurface, CAPABILITIES};
use crate::MobileAudioController;
use exact_android_shell::android::{Boot, NativeWindow, Product};
use exact_android_shell::{FrameHandle, OsTextCallbacks};
use exact_game_host::{AudioPull, MobileAudioStream, OsTextBridge, Refusal};
use exact_game_hosted::DeviceEvent;
use exact_game_mount::{channel, FrameExecutor, Launch, Mount};
use exact_gpu_vulkan::{AndroidWindow, SurfacePlatform, VulkanAdapter, VulkanFrameExecutor};
use std::ffi::CString;
use std::io::Read;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};

/// What a library registers: its games, the first when the intent names none,
/// and its native calls.
pub trait Library {
    const GAMES: &'static [Registered];
    /// The view's window as the executor takes it: one more owned reference.
    fn window(owner: &Owner) -> AndroidWindow;
    /// The platform's API level, which chooses the memory trim mapping (N8).
    fn api_level() -> u32;
    /// Opens the platform low-latency audio output stream (`AAudio`, LLP 1227 D3).
    /// Returns `Ok(None)` when the host supplies no OS audio driver.
    fn open_audio(
        _pull: Arc<dyn AudioPull>,
        _wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn MobileAudioStream>>, Refusal> {
        Ok(None)
    }
}

struct ShellOsTextBridge(OsTextCallbacks);

impl OsTextBridge for ShellOsTextBridge {
    fn backend_name(&self) -> &'static str {
        "AndroidCanvas"
    }

    fn shape_line(&self, text: &str, size_px: f32, bold: bool) -> Option<Vec<u8>> {
        (self.0.shape_line)(text, size_px, bold)
    }

    fn rasterize_glyph(&self, face_index: u32, gid: u16, size_px: f32) -> Option<Vec<u8>> {
        (self.0.rasterize_glyph)(face_index, gid, size_px)
    }
}

/// The shell's product over a library's games.
pub struct Hosted<L>(PhantomData<L>);

impl<L: Library> Product for Hosted<L> {
    fn run(boot: Boot, frame: &mut FrameHandle<NativeWindow>) -> Result<(), String> {
        run::<L>(boot, frame).map_err(|Refusal(why)| why)
    }

    fn claims_key(code: i32) -> bool {
        android_keycode_to_physical(code).is_some()
    }
}

/// The game's baked shader bundle, an asset of the package (N11).
fn bundle(boot: &Boot, game: &str) -> Result<Vec<u8>, Refusal> {
    let name = format!("{game}.shaders");
    let path = CString::new(name.clone()).unwrap();
    let mut asset = boot.assets().open(&path).ok_or_else(|| {
        Refusal(format!(
            "the package has no asset {name}; fix: package the game's Vulkan bundle"
        ))
    })?;
    let mut bytes = Vec::new();
    asset
        .read_to_end(&mut bytes)
        .map_err(|e| Refusal(format!("read the asset {name} failed: {e}")))?;
    Ok(bytes)
}

/// The game's optional baked multi-family asset bundle (`<game>.assets`, LLP 1226.001 D3).
fn asset_bundle(boot: &Boot, game: &str) -> Result<Option<Vec<u8>>, Refusal> {
    let name = format!("{game}.assets");
    let path = CString::new(name.clone()).unwrap();
    let Some(mut asset) = boot.assets().open(&path) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    asset
        .read_to_end(&mut bytes)
        .map_err(|e| Refusal(format!("read the asset {name} failed: {e}")))?;
    Ok(Some(bytes))
}

fn run<L: Library>(boot: Boot, frame: &mut FrameHandle<NativeWindow>) -> Result<(), Refusal> {
    let game = chosen(L::GAMES, boot.game.as_deref())?;
    let bundle = bundle(&boot, game.name)?;
    let assets = if game.hosted_with_assets.is_some() {
        asset_bundle(&boot, game.name)?
    } else {
        None
    };
    let (saves, mounted) = AtomicSaveWriter::open_mount(&boot.files_dir, game.name)?;
    let supported = VulkanAdapter::select(CAPABILITIES, Some(SurfacePlatform::Android))
        .map(|a| a.supported_capabilities())
        .unwrap_or(CAPABILITIES);
    let optional = select_capabilities(supported);
    let ((executor, device), granted_caps) =
        exact_game_host::negotiate_capabilities(CAPABILITIES, optional, |caps| {
            let mut executor = VulkanFrameExecutor::android(caps, false);
            let device = executor.recover(None, 1)?;
            Ok((executor, device))
        })
        .map_err(Refusal)?;
    let (mut handle, notices) = channel::<DeviceEvent, Lease<Owner>>();
    let mut pump = Pump::new(L::api_level());
    if mounted.kept.is_some() {
        pump = pump.restoring();
    }
    let wake = pump.shell_wake(notices.wake());
    frame.register_wake(wake.clone());
    boot.posts.set_wake(wake.clone());
    let audio_wake = wake;
    // Edges and inputs before the first window wait in the pump for the mount.
    let (window, facts, at) = loop {
        pump.clear_wake();
        let mut batch = frame.drain();
        let opening = pump.opening(&mut batch)?;
        let pumped = pump.take(batch)?;
        pumped.refuse_overflow()?;
        if let Some(opening) = opening {
            break opening;
        }
        if pumped.ended {
            return Ok(());
        }
        pump.park();
    };
    let host = AndroidFrameHost::new(
        executor,
        VulkanSurface::new(L::window),
        PlatformClocks,
        boot.clock,
        saves,
        mounted.mount_id,
    );
    // A development build reads each frame and the ticks the launch asked
    // for, and writes what it read when the loop returns (N14).
    let install_haptics =
        |world: &mut exact_game_hosted::HostedWorld,
         inbox: Option<exact_android_shell::HapticInbox>| {
            if let Some(inbox) = inbox {
                world.set_haptic_sink(move |cues| {
                    let mapped: Vec<exact_android_shell::HapticCue> = cues
                        .iter()
                        .map(|c| exact_android_shell::HapticCue {
                            kind: c.kind,
                            intensity: c.intensity,
                            sharpness: c.sharpness,
                        })
                        .collect();
                    inbox.push_batch(&mapped);
                });
            }
        };
    let haptics_inbox = boot.haptics.clone();
    let os_text_bridge: Option<Arc<dyn OsTextBridge>> = boot
        .os_text
        .clone()
        .map(|cb| Arc::new(ShellOsTextBridge(cb)) as Arc<dyn OsTextBridge>);
    let audio_slot: Arc<Mutex<Option<Arc<dyn AudioPull>>>> = Arc::default();
    let capture_audio = Arc::clone(&audio_slot);
    #[cfg(debug_assertions)]
    let readings = DevelopmentReadings::requested(&boot.files_dir, game.name)?;
    #[cfg(debug_assertions)]
    let make = {
        let dev_prepare = readings.prepare();
        game.make_with_assets(
            Some(&bundle),
            assets.as_deref(),
            granted_caps,
            Some(readings.frames()),
            move |world| {
                dev_prepare(world);
                install_haptics(world, haptics_inbox);
                if let Some(bridge) = os_text_bridge {
                    world.set_os_text_bridge(bridge);
                }
                if let Some(pull) = world.audio_output() {
                    *capture_audio.lock().unwrap_or_else(|e| e.into_inner()) = Some(pull);
                }
            },
        )
    };
    #[cfg(not(debug_assertions))]
    let make = game.make_with_assets(
        Some(&bundle),
        assets.as_deref(),
        granted_caps,
        None,
        move |world| {
            install_haptics(world, haptics_inbox);
            if let Some(bridge) = os_text_bridge {
                world.set_os_text_bridge(bridge);
            }
            if let Some(pull) = world.audio_output() {
                *capture_audio.lock().unwrap_or_else(|e| e.into_inner()) = Some(pull);
            }
        },
    );
    let launch = Launch {
        make,
        args: "{}",
        at,
        kept: mounted.kept.as_deref(),
        window,
        facts,
    };
    let Some(mut mount) = Mount::open(host, device, notices, launch)? else {
        return Ok(());
    };
    // P9: silent worlds leave `audio_slot` as `None` and never open AAudio.
    let mut audio = audio_slot
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .map(|pull| {
            let wake = Arc::clone(&audio_wake);
            MobileAudioController::new(pull, move |p| L::open_audio(p, Arc::clone(&wake)))
        });
    let report = boot.report.clone();
    let ran = pump.drive_with_surface_and_audio(
        &mut mount,
        frame,
        &mut handle,
        |_| report(Ok(())),
        &boot.posts,
        boot.record.as_deref(),
        audio.as_mut(),
    );
    #[cfg(debug_assertions)]
    let ran = ran.and(readings.write(&boot.files_dir, game.name));
    ran
}
