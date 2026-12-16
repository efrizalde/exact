//! A developer-built game with its own Contract controls (LLP 1231.000 D11).
#[cfg(not(target_os = "linux"))]
fn main() {}
#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use exact_linux::{
        desktop::world::{self, Canvas},
        Frame,
    };
    use exact_linux_api::{self as api, World};
    use libloading::Library;
    use std::{ffi::c_void, ptr::NonNull};

    struct Sample {
        kind: World,
        symbol: &'static [u8],
        manifest: &'static str,
        source: &'static str,
    }

    #[cfg(not(any(feature = "swarm-trial", feature = "plant-trial")))]
    const APP: Sample = Sample {
        kind: World::ChronoBounce,
        symbol: b"exact_linux_chronobounce_v1",
        manifest: include_str!("../../../../apps/chronobounce/app.json"),
        source: include_str!("../../../../apps/chronobounce/app.contract"),
    };

    #[cfg(all(feature = "swarm-trial", not(feature = "plant-trial")))]
    const APP: Sample = Sample {
        kind: World::VectorSwarm,
        symbol: b"exact_linux_vector_swarm_v1",
        manifest: include_str!("../../../../apps/vector-swarm/app.json"),
        source: include_str!("../../../../apps/vector-swarm/app.contract"),
    };

    #[cfg(feature = "plant-trial")]
    const APP: Sample = Sample {
        kind: World::PlantLife,
        symbol: b"exact_linux_plant_life_v1",
        manifest: include_str!("../../../../apps/plant-life/app.json"),
        source: include_str!("../../../../apps/plant-life/app.contract"),
    };

    type Handle = *mut c_void;
    #[cfg(feature = "plant-trial")]
    type Open = unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> Handle;
    #[cfg(not(feature = "plant-trial"))]
    type Open = unsafe extern "C" fn(*const u8, usize) -> Handle;
    type Keep = unsafe extern "C" fn(Handle, *const u8, usize) -> u8;
    type Save = unsafe extern "C" fn(Handle, u8) -> bool;
    type Event = unsafe extern "C" fn(Handle, u64, u8, f64, f64) -> bool;
    type Key = unsafe extern "C" fn(Handle, u64, *const u8, usize, bool) -> bool;
    type Post = unsafe extern "C" fn(Handle, u64, *const u8, usize) -> bool;
    type Draw = unsafe extern "C" fn(
        Handle,
        u32,
        u32,
        u64,
        u64,
        *mut *const u8,
        *mut *const u8,
        *mut usize,
    ) -> bool;
    type Close = unsafe extern "C" fn(Handle);

    type Tap = unsafe extern "C" fn(Handle) -> bool;

    struct Feedback {
        id: String,
        tap: Tap,
        bus: Option<gtk4::gio::DBusConnection>,
        last: Option<std::time::Instant>,
    }

    impl Feedback {
        fn request(id: &str) -> gtk4::gio::DBusMessage {
            use gtk4::{gio, glib::variant::ToVariant};
            let service = "org.sigxcpu.Feedback";
            let message = gio::DBusMessage::new_method_call(
                Some(service),
                "/org/sigxcpu/Feedback",
                Some(service),
                "TriggerFeedback",
            );
            let hints = std::collections::BTreeMap::from([("profile", "quiet".to_variant())]);
            message.set_body(&(id, "button-pressed", hints, -1i32).to_variant());
            message.set_flags(
                gio::DBusMessageFlags::NO_REPLY_EXPECTED | gio::DBusMessageFlags::NO_AUTO_START,
            );
            message
        }

        fn play(&mut self, game: Handle) {
            // SAFETY: The worker owns this handle and has copied the frame.
            if !unsafe { (self.tap)(game) }
                || self
                    .last
                    .is_some_and(|last| last.elapsed().as_millis() < 50)
            {
                return;
            }
            if let Some(bus) = &self.bus {
                self.last = Some(std::time::Instant::now());
                let _ = bus.send_message(
                    &Self::request(&self.id),
                    gtk4::gio::DBusSendMessageFlags::NONE,
                );
            }
        }
    }

    #[test]
    fn feedback_requests_one_quiet_tap() {
        let message = Feedback::request("org.exact3.plant-life");
        let body = message.body().unwrap();
        assert_eq!(body.type_().as_str(), "(ssa{sv}i)");
        assert_eq!(body.child_get::<String>(1), "button-pressed");
        let hints = body.child_get::<std::collections::BTreeMap<String, gtk4::glib::Variant>>(2);
        assert_eq!(hints["profile"].str(), Some("quiet"));
        assert_eq!(body.child_get::<i32>(3), -1);
    }

    struct Game {
        descriptor: api::Descriptor,
        _library: Library,
        handle: NonNull<c_void>,
        event: Event,
        key: Key,
        feedback: Option<Feedback>,
        post: Post,
        draw: Draw,
        close: Close,
        save: Save,
        prompt: world::Prompt,
        skipped: Option<std::time::Instant>,
    }

    impl Game {
        fn open(
            prompt: world::Prompt,
            id: String,
            slot: Option<std::path::PathBuf>,
        ) -> Result<Option<Self>, String> {
            let dir = directory()?;
            let bytes = std::fs::read(dir.join("world.vulkan")).map_err(|e| e.to_string())?;
            let path = dir.join("world.so");
            verify(&path, option_env!("EXACT_WORLD_TRIAL_SHA256"))?;
            let reason = |e: libloading::Error| e.to_string();
            // SAFETY: This developer trial is installed beside its own game workspace
            // artifact. No app input selects code. These signatures name the v1 ABI.
            unsafe {
                let lib = Library::new(path).map_err(reason)?;
                let open = *lib.get::<Open>(APP.symbol).map_err(reason)?;
                let key = *lib.get::<Key>(b"exact_linux_key_v1").map_err(reason)?;
                let event = *lib.get::<Event>(b"exact_linux_event_v1").map_err(reason)?;
                let post = *lib.get::<Post>(b"exact_linux_post_v1").map_err(reason)?;
                let draw = *lib.get::<Draw>(b"exact_linux_frame_v1").map_err(reason)?;
                let close = *lib.get::<Close>(b"exact_linux_close_v1").map_err(reason)?;
                let keep = *lib.get::<Keep>(b"exact_linux_keep_v1").map_err(reason)?;
                let save = *lib.get::<Save>(b"exact_linux_save_v1").map_err(reason)?;
                #[cfg(feature = "plant-trial")]
                let art = std::fs::read(dir.join("world.assets")).map_err(|e| e.to_string())?;
                let start = || {
                    #[cfg(feature = "plant-trial")]
                    let raw = open(bytes.as_ptr(), bytes.len(), art.as_ptr(), art.len());
                    #[cfg(not(feature = "plant-trial"))]
                    let raw = open(bytes.as_ptr(), bytes.len());
                    NonNull::new(raw).ok_or("Cannot start this game. Check the Vulkan device, driver and game resources.")
                };
                let feedback = lib.get::<Tap>(b"exact_linux_tap_v1").ok().map(|tap| {
                    use gtk4::gio;
                    Feedback {
                        id,
                        tap: *tap,
                        bus: gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok(),
                        last: None,
                    }
                });
                let mut game = Self {
                    descriptor: APP.kind.descriptor(),
                    feedback,
                    handle: start()?,
                    save,
                    prompt,
                    skipped: None,
                    _library: lib,
                    key,
                    event,
                    post,
                    draw,
                    close,
                };
                if let Some(slot) = slot {
                    use std::os::unix::ffi::OsStrExt;
                    let path = slot.as_os_str().as_bytes();
                    // The trusted desktop selected the directory. Both the path and
                    // bundle stay live until the last synchronous open returns.
                    let attach = |g: &Game| keep(g.handle.as_ptr(), path.as_ptr(), path.len());
                    let mut status = attach(&game);
                    if status == 1 {
                        if !game.prompt.archive()? {
                            return Ok(None);
                        }
                        if !save(game.handle.as_ptr(), 2) {
                            return Err("Could not archive the save. Check the data directory and available space.".into());
                        }
                        let old = std::mem::replace(&mut game.handle, start()?);
                        close(old.as_ptr());
                        status = attach(&game);
                    }
                    if status == 3 {
                        return Err("This game version cannot load the saved progress. The original is unchanged. Open it with a compatible version.".into());
                    }
                    if status != 0 {
                        return Err("Cannot open saved progress. Close any other window for this game and check the data directory.".into());
                    }
                }
                Ok(Some(game))
            }
        }
    }
    impl Drop for Game {
        fn drop(&mut self) {
            // SAFETY: The sole owner retires its session before unloading the artifact.
            unsafe { (self.close)(self.handle.as_ptr()) }
        }
    }

    impl Canvas for Game {
        fn save(&mut self, closing: bool) -> Result<(), String> {
            // The failure dialog itself can cause a focus loss. A player who
            // skipped the save should not get another prompt from that event.
            if !closing && self.skipped.is_some_and(|t| t.elapsed().as_secs() < 15) {
                return Ok(());
            }
            // SAFETY: Only this worker owns the mount. The dialog holds the
            // worker between attempts, leaving the captured bytes unchanged.
            let write = |op| unsafe { (self.save)(self.handle.as_ptr(), op) };
            while !write(0) {
                if self.prompt.discard(closing)? {
                    self.skipped = Some(std::time::Instant::now());
                    if !write(1) {
                        return Err("Could not end the save attempt.".into());
                    }
                    break;
                }
            }
            Ok(())
        }
        fn event(&mut self, at: u64, code: u8, [x, y]: [f64; 2]) -> Result<(), String> {
            // SAFETY: The event has no borrowed data and this worker owns the session.
            unsafe { (self.event)(self.handle.as_ptr(), at, code, x, y) }
                .then_some(())
                .ok_or("world refused a device event".into())
        }

        fn key(&mut self, at: u64, code: &str, down: bool) -> Result<(), String> {
            // SAFETY: The worker owns the session and key until return.
            unsafe { (self.key)(self.handle.as_ptr(), at, code.as_ptr(), code.len(), down) }
                .then_some(())
                .ok_or("world refused a key".into())
        }

        fn post(&mut self, at: u64, text: &str) -> Result<(), String> {
            if !self.descriptor.accepts(text) {
                return Err("command does not match the installed game".into());
            }
            // SAFETY: The input lives until return, and only this thread uses the handle.
            unsafe { (self.post)(self.handle.as_ptr(), at, text.as_ptr(), text.len()) }
                .then_some(())
                .ok_or("world refused a command".into())
        }
        fn draw(
            &mut self,
            (width, height): (u32, u32),
            at: u64,
            period: u64,
        ) -> Result<(Frame, String), String> {
            let mut rgba = std::ptr::null();
            let mut record = std::ptr::null();
            let mut len = 0;
            // SAFETY: A successful draw lends exactly width*height RGBA pixels
            // and len record bytes. Copy both before the next operation.
            let (pixels, json) = unsafe {
                if !(self.draw)(
                    self.handle.as_ptr(),
                    width,
                    height,
                    at,
                    period,
                    &mut rgba,
                    &mut record,
                    &mut len,
                ) {
                    return Err("world frame refused".into());
                }
                (
                    std::slice::from_raw_parts(rgba, width as usize * height as usize * 4),
                    std::slice::from_raw_parts(record, len),
                )
            };
            let pixels = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[r, g, b, _]| u32::from_be_bytes([255, r, g, b]))
                .collect();
            let record = std::str::from_utf8(json)
                .map_err(|e| e.to_string())?
                .to_owned();
            if let Some(feedback) = &mut self.feedback {
                feedback.play(self.handle.as_ptr());
            }
            Ok((
                Frame {
                    width,
                    height,
                    pixels,
                },
                record,
            ))
        }
    }

    fn directory() -> Result<std::path::PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(exe.parent().ok_or("missing game directory")?.to_owned())
    }

    fn verify(file: &std::path::Path, expected: Option<&str>) -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let pin = expected.ok_or("build with the game artifact digest")?;
        let mut input =
            std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut hash = Sha256::new();
        std::io::copy(&mut input, &mut hash).map_err(|e| e.to_string())?;
        if format!("{:x}", hash.finalize()) != pin {
            return Err(format!("{} does not match this runner", file.display()));
        }
        Ok(())
    }

    struct Hud {
        name: String,
        id: String,
        plan: exact_plan::Plan,
        images: api::Images,
        development: bool,
    }

    fn installed() -> Result<Hud, String> {
        let dir = directory()?;
        verify(
            &dir.join("world.so"),
            option_env!("EXACT_WORLD_TRIAL_SHA256"),
        )?;
        verify(&dir.join("world.vulkan"), option_env!("EXACT_LINUX_SHA"))?;
        if APP.kind == World::PlantLife {
            verify(
                &dir.join("world.assets"),
                option_env!("EXACT_LINUX_ASSET_SHA"),
            )?;
        }
        let bytes = std::fs::read(dir.join("app.exact")).map_err(|e| format!("app.exact: {e}"))?;
        let (app, plan) = api::decode(&bytes)?;
        if app.world != Some(APP.kind) {
            return Err("install the matching game provider".into());
        }
        Ok(Hud {
            name: format!("{} · Linux game trial", app.name),
            id: app.id,
            plan,
            images: app.images,
            development: app.dev,
        })
    }

    fn sample() -> Result<Hud, String> {
        let manifest: serde_json::Value =
            serde_json::from_str(APP.manifest).map_err(|e| e.to_string())?;
        if manifest["worlds"] != serde_json::json!({"world":APP.kind.descriptor().world}) {
            return Err(format!("expected world {}", APP.kind.descriptor().world));
        }
        let plan = if let Some(pin) = option_env!("EXACT_WORLD_TRIAL_PLAN_SHA256") {
            use sha2::{Digest, Sha256};
            let path = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .with_file_name("world.plan");
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            if format!("{:x}", Sha256::digest(&bytes)) != pin {
                return Err("Contract plan does not match this runner".into());
            }
            exact_plan::Plan::decode(&bytes).map_err(|e| format!("{e:?}"))?
        } else {
            contract::compile(APP.source).map_err(|e| format!("{e:?}"))?
        };
        let name = manifest["app"]["name"].as_str().ok_or("missing app name")?;
        let id = manifest["app"]["id"]
            .as_str()
            .ok_or("missing app identity")?
            .to_owned();
        let images = api::Images::symbols(&plan)?;
        Ok(Hud {
            name: name.to_owned(),
            id,
            plan,
            images,
            development: false,
        })
    }

    pub fn run() -> Result<(), String> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let provider = cfg!(feature = "world-provider");
        if provider && args.len() == 1 && args[0] == "--protocol" {
            println!("{}", api::Provider::World(APP.kind).protocol());
            return Ok(());
        }
        let Hud {
            name,
            id,
            plan,
            images,
            development,
        } = if provider { installed()? } else { sample()? };
        if provider && args.len() == 1 && args[0] == "--verify" {
            return Ok(());
        }
        let mut dev = false;
        let mut slot = None;
        let mut transport = world::Transport::Memory;
        for arg in args {
            if arg == "--cairo" {
                transport = world::Transport::Cairo;
            } else if arg == "--dev" && development {
                dev = true;
            } else if arg == "--keep" && !development {
                let descriptor = APP.kind.descriptor();
                let path = world::directory(&id, &descriptor.world)?;
                slot = Some(if provider {
                    path.join(format!("format-{}", descriptor.save))
                } else {
                    path
                });
            } else {
                return Err("usage: gtk-world [--cairo] [--keep]".into());
            }
        }
        let title = if slot.is_some() {
            format!("{name} · Saved game")
        } else {
            name.to_owned()
        };
        world::show(
            title,
            plan,
            images,
            dev,
            transport,
            slot.is_some(),
            move |prompt| Game::open(prompt, id, slot),
        )
    }
}
