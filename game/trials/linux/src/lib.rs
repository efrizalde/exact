//! A Vulkan picture and its public record for a single embedded canvas (LLP 1231.000 D11).
#![cfg(all(
    target_os = "linux",
    any(feature = "chrono", feature = "swarm", feature = "plant")
))]
mod ffi;
#[cfg(feature = "plant")]
mod plant;
mod slot;
#[cfg(feature = "plant")]
mod sound;
#[cfg(feature = "system-text")]
mod text;

use exact_game_host::{Frame, FrameClock, HostTime, Input, Refusal, ViewFacts, World};
use exact_game_hosted::HostedWorld;
use exact_gpu_device::{Capabilities, Command, Device, Format, ReplyBody, SubmissionId};
use exact_gpu_vulkan::VulkanDevice;
use std::time::{Duration, Instant};

pub struct Canvas {
    #[cfg(feature = "plant")]
    sound: Option<exact_game_host::MobileAudioController>,
    world: HostedWorld,
    slot: Option<slot::Slot>,
    gpu: VulkanDevice,
    serial: u64,
    epoch: u64,
    size: [u32; 2],
    pub record: String,
    pub rgba: Vec<u8>,
}

fn reason(error: Refusal) -> String {
    error.0
}

fn time(clock: rustix::time::ClockId) -> u64 {
    let t = rustix::time::clock_gettime(clock);
    (t.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(t.tv_nsec as u64)
}

impl Canvas {
    #[cfg(not(feature = "plant"))]
    pub fn open(bundle: &[u8], digest: &str) -> Result<Self, String> {
        #[cfg(not(feature = "swarm"))]
        use chronobounce as game;
        #[cfg(feature = "swarm")]
        use exact_game_vector_swarm as game;
        let caps = Capabilities::BASE_INSTANCE;
        #[cfg(feature = "swarm")]
        let caps = caps | Capabilities::INDIRECT_FIRST_INSTANCE;
        let gpu = VulkanDevice::for_readback(caps)?;
        #[cfg(feature = "swarm")]
        let hosted =
            game::hosted_for_readback(game::Args::default(), Some(bundle), gpu.capabilities());
        #[cfg(not(feature = "swarm"))]
        let hosted = game::hosted_with_bundle_for(
            game::Args::default(),
            Some(bundle),
            gpu.capabilities(),
            false,
        );
        let hosted = hosted
            .map_err(reason)?
            .with_bundle_sha256_hex(digest)
            .map_err(reason)?;
        #[cfg(feature = "swarm")]
        let world = hosted;
        #[cfg(not(feature = "swarm"))]
        let world = hosted.with_frame_overlay(chronobounce::ChronoOverlay::for_readback());
        Self::mount(world, gpu)
    }

    fn mount(mut world: HostedWorld, mut gpu: VulkanDevice) -> Result<Self, String> {
        #[cfg(feature = "system-text")]
        world.set_os_text_bridge(std::sync::Arc::new(text::Text::default()));
        world
            .shaders(Format::Rgba8Unorm, gpu.generation(), &mut |bytes| {
                gpu.register_manifest(bytes)
            })
            .map_err(reason)?;
        Ok(Self {
            world,
            slot: None,
            gpu,
            #[cfg(feature = "plant")]
            sound: None,
            serial: 0,
            epoch: time(rustix::time::ClockId::Realtime)
                .saturating_sub(time(rustix::time::ClockId::Boottime)),
            size: [0, 0],
            record: String::new(),
            rgba: Vec::new(),
        })
    }

    pub fn post(&mut self, at: u64, text: &str) -> Result<(), String> {
        self.world
            .admit(Input::Post {
                at: HostTime(at),
                text,
            })
            .map_err(reason)
    }

    fn key(&mut self, at: u64, code: &str, down: bool) -> Result<(), String> {
        self.world
            .admit(Input::Device {
                at: HostTime(at),
                event: exact_game_session::DeviceEvent::Key(code.into(), down),
            })
            .map_err(reason)
    }

    fn event(&mut self, at: u64, code: u8, point: [f64; 2]) -> Result<(), String> {
        use exact_game_core::PointerPhase;
        use exact_game_host::Event;
        use exact_game_session::{At, DeviceEvent};
        let at = HostTime(at);
        let input = match code {
            1..=4 => Input::Device {
                at,
                event: DeviceEvent::Pointer(At {
                    view: exact_game_hosted::VIEW,
                    at: point,
                    origin: [0.; 2],
                    ratio: 1.,
                    phase: match code {
                        1 => PointerPhase::Down,
                        2 => PointerPhase::Move,
                        3 => PointerPhase::Up,
                        _ => PointerPhase::Cancel,
                    },
                }),
            },
            5 | 6 => Input::Focus {
                at,
                focused: code == 6,
            },
            7 => return self.state(Event::Hide),
            8 => return self.state(Event::Show),
            _ => return Err("unknown world event".into()),
        };
        self.world.admit(input).map_err(reason)
    }

    fn wall(&self) -> exact_game_host::WallTime {
        exact_game_host::WallTime(
            self.epoch
                .saturating_add(time(rustix::time::ClockId::Boottime)),
        )
    }

    fn state(&mut self, event: exact_game_host::Event) -> Result<(), String> {
        #[cfg(feature = "plant")]
        if let Some(output) = &mut self.sound {
            output.set_foreground(matches!(event, exact_game_host::Event::Show));
        }
        self.world.state(event, self.wall()).map_err(reason)
    }

    pub fn draw(&mut self, size: [u32; 2], began: u64, period: u64) -> Result<(), String> {
        if size.contains(&0) || size[0].saturating_mul(size[1]) > 1920 * 1080 {
            return Err("canvas exceeds the readback limit".into());
        }
        #[cfg(feature = "plant")]
        if let Some(output) = &mut self.sound {
            output.poll();
        }
        if size != self.size {
            self.size = self
                .world
                .view(ViewFacts {
                    points: size.map(|n| n as f32),
                    scale: 1.,
                    safe: [0.; 4],
                })
                .map_err(reason)?;
            if self.size != size {
                return Err("unexpected view size".into());
            }
        }
        let mut frame = Frame {
            commands: Vec::new(),
            bytes: Vec::new(),
        };
        let clock = FrameClock {
            began: HostTime(began),
            target: HostTime(began.checked_add(period).ok_or("clock overflow")?),
            period,
        };
        let answer = self
            .world
            .frame(clock, &mut frame)
            .map_err(|e| reason(e.why))?;
        let picture = answer.picture.ok_or("missing world picture")?;
        // A cold driver may compile the garden pipelines synchronously
        // during the first submit. Later frames only wait for completion.
        let seconds = if self.serial == 0 { 30 } else { 5 };
        let deadline = Instant::now() + Duration::from_secs(seconds);
        // The painter marks its batches with a one-pixel read. Other worlds
        // can append the picture read directly to their render commands.
        if frame
            .commands
            .iter()
            .any(|c| matches!(c, Command::ReadTexture { .. }))
        {
            loop {
                self.submit(&frame, deadline)?;
                frame.commands.clear();
                frame.bytes.clear();
                if !self.world.continue_overlay(&mut frame).map_err(reason)? {
                    break;
                }
            }
        }
        const READ: u64 = u64::MAX;
        frame.commands.push(Command::ReadTexture {
            texture: picture,
            into: READ,
        });
        self.rgba = self.submit(&frame, deadline)?;
        if self.rgba.len() != size[0] as usize * size[1] as usize * 4 {
            return Err("unexpected readback size".into());
        }
        let answer = self.world.record(&mut self.record).map_err(reason)?;
        if let Some(e) = answer.refused.into_iter().next() {
            return Err(reason(e));
        }
        Ok(())
    }
    fn submit(&mut self, frame: &Frame, deadline: Instant) -> Result<Vec<u8>, String> {
        let read = frame
            .commands
            .iter()
            .rev()
            .find_map(|c| match c {
                Command::ReadTexture { into, .. } => Some(*into),
                _ => None,
            })
            .ok_or("missing completion marker")?;
        self.serial += 1;
        let id = SubmissionId(self.serial);
        self.gpu.submit(id, frame);

        let mut committed = false;
        let mut pixels = None;
        while !committed || pixels.is_none() {
            let replies = self.gpu.poll();
            for reply in &replies {
                match &reply.body {
                    ReplyBody::Committed if reply.submission == id => committed = true,
                    ReplyBody::Readback { id: tag, bytes, .. }
                        if reply.submission == id && *tag == read =>
                    {
                        pixels = Some(bytes.clone())
                    }
                    ReplyBody::Refused(r) => {
                        return Err(format!("Vulkan refused the frame: {r:?}"))
                    }
                    ReplyBody::Fault { reason, .. } => return Err(reason.to_string()),
                    _ => {}
                }
            }
            self.world.replies(&replies);
            if Instant::now() >= deadline {
                return Err("timed out reading Vulkan frame".into());
            }
            if replies.is_empty() {
                std::thread::sleep(Duration::from_micros(100));
            }
        }
        pixels.ok_or_else(|| "missing pixels".into())
    }
}

#[cfg(all(test, not(feature = "plant")))]
mod tests {
    use super::*;

    // Match each game's shared end-to-end oracle and reject a missing region.
    fn check_regions(rgba: &[u8], width: usize, regions: [(std::ops::Range<usize>, usize); 2]) {
        let visible = |image: &[u8]| {
            regions.iter().all(|(rows, limit)| {
                image[rows.start * width * 4..rows.end * width * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[..3].iter().any(|&b| b > 60))
                    .count()
                    > *limit
            })
        };
        assert!(visible(rgba));
        for (rows, _) in &regions {
            let mut missing = rgba.to_vec();
            missing[rows.start * width * 4..rows.end * width * 4].fill(0);
            assert!(!visible(&missing));
        }
    }

    #[cfg(feature = "swarm")]
    #[test]
    #[ignore = "requires the Vector Swarm bake and a Vulkan device with indirect drawing"]
    fn steer_on_vulkan() {
        use exact_game_vector_swarm::ArenaState;
        let bundle = std::fs::read(std::env::var("EXACT_LINUX_WORLD").unwrap()).unwrap();
        let digest = std::env::var("EXACT_LINUX_SHA").unwrap();
        let mut canvas = Canvas::open(&bundle, &digest).unwrap();
        let period = 16_666_667;
        let target = |c: &Canvas| {
            let arena = c
                .world
                .session()
                .sim()
                .unwrap()
                .world()
                .resource::<ArenaState>();
            [arena.target_x, arena.target_y]
        };
        canvas.draw([320, 480], 0, period).unwrap();
        for (tick, code, point, expected) in [
            (1, 1, [240., 120.], [0.5, -0.5]),
            (2, 2, [40., 300.], [-0.72, 0.25]),
            (3, 3, [80., 360.], [-0.50, 0.5]),
        ] {
            let at = tick * period;
            canvas.event(at - 1, code, point).unwrap();
            canvas.draw([320, 480], at, period).unwrap();
            assert_eq!(target(&canvas), expected);
        }
        canvas.event(period * 3, 5, [0.; 2]).unwrap();
        canvas.event(period * 3, 1, [24., 0.]).unwrap();
        canvas.draw([320, 480], period * 4, period).unwrap();
        assert!(target(&canvas)[0].abs() <= 0.28);
        canvas.event(period * 4, 6, [0.; 2]).unwrap();
        canvas.event(period * 4, 7, [0.; 2]).unwrap();
        canvas.event(period * 104, 8, [0.; 2]).unwrap();
        canvas.draw([640, 480], period * 104, period).unwrap();
        canvas.event(period * 104, 1, [240., 120.]).unwrap();
        canvas.draw([640, 480], period * 105, period).unwrap();
        assert_eq!(target(&canvas), [-0.25, -0.5]);
        assert!(canvas.event(period * 105, 2, [f64::NAN, 0.]).is_err());
        assert!(canvas.event(period * 105, 255, [0.; 2]).is_err());
    }

    #[cfg(feature = "swarm")]
    #[test]
    #[ignore = "requires the Vector Swarm bake and a Vulkan device with indirect drawing"]
    fn swarm_on_vulkan() {
        let bundle = std::fs::read(std::env::var("EXACT_LINUX_WORLD").unwrap()).unwrap();
        let digest = std::env::var("EXACT_LINUX_SHA").unwrap();
        let mut canvas = Canvas::open(&bundle, &digest).unwrap();
        let period = 16_666_667;
        for i in 0..12 {
            if let Some(command) = match i {
                2 => Some("pulse"),
                5 => Some("toggle_blur"),
                7 => Some("spawn"),
                9 => Some("reset"),
                _ => None,
            } {
                canvas.post(i * period, command).unwrap();
            }
            canvas.draw([320, 480], i * period, period).unwrap();
            let hud: serde_json::Value = serde_json::from_str(&canvas.record).unwrap();
            assert_eq!(hud["frames"], i + 1);
            assert_eq!(hud["indirect"], true);
            assert_eq!(hud["painterReady"], true);
            #[cfg(feature = "system-text")]
            assert_eq!(hud["glyphBackend"], "Pango");
            #[cfg(not(feature = "system-text"))]
            assert_eq!(hud["glyphBackend"], "Fallback");
            assert_eq!(hud["mode"], "DrawIndexedIndirect");
            assert_eq!(hud["blur"], !(5..9).contains(&i));
            let spawned = (7..9).contains(&i);
            assert_eq!(hud["wave"], if spawned { 2 } else { 1 });
            let destroyed = if i == 8 { 2 } else { 0 };
            let drones = if spawned { 40 } else { 24 };
            assert_eq!(hud["alive"], drones - destroyed);
            assert_eq!(hud["destroyed"], destroyed);
            assert_eq!(hud["score"], if i == 8 { 600 } else { 0 });
        }
        check_regions(&canvas.rgba, 320, [(16..120, 150), (120..460, 250)]);
    }

    #[cfg(not(feature = "swarm"))]
    #[test]
    #[ignore = "requires the baked Vulkan bundle and a device"]
    fn chronobounce_on_vulkan() {
        let bundle = std::fs::read(std::env::var("EXACT_LINUX_WORLD").unwrap()).unwrap();
        let digest = std::env::var("EXACT_LINUX_SHA").unwrap();
        let mut damaged = bundle.clone();
        damaged[0] ^= 1;
        assert!(Canvas::open(&damaged, &digest).is_err());
        let mut canvas = Canvas::open(&bundle, &digest).unwrap();
        eprintln!("adapter {}", canvas.gpu.name());
        let period = 16_666_667;
        for i in 0..10 {
            let now = i * period;
            match i {
                1 => canvas.post(now, "aim_right").unwrap(),
                2 => canvas.post(now, "fire").unwrap(),
                7 => canvas.post(now, "rewind").unwrap(),
                _ => {}
            }
            canvas.draw([360, 640], now, period).unwrap();
            let hud: serde_json::Value = serde_json::from_str(&canvas.record).unwrap();
            assert_eq!(hud["aimDeg"], if i == 0 { 0 } else { 8 });
            assert_eq!(hud["inFlight"], (2..7).contains(&i));
            assert_eq!(hud["shotsLeft"], if (2..7).contains(&i) { 4 } else { 5 });
            if i >= 7 {
                assert_eq!(hud["score"], 50);
                assert_eq!(hud["shardsCarried"], 1);
            }
        }
        check_regions(&canvas.rgba, 360, [(80..175, 120), (180..560, 400)]);
        // The two rightmost chimes and the orb fall beyond the first upload at this size.
        canvas.draw([530, 784], 10 * period, period).unwrap();
        let cyan = |x: usize, y: usize| {
            let offset = (y * 530 + x) * 4;
            let rgb = &canvas.rgba[offset..offset + 3];
            rgb[0] < 100 && rgb[1] > 160 && rgb[2] > 175
        };
        let count = (230..320)
            .flat_map(|y| (290..420).map(move |x| (x, y)))
            .filter(|&(x, y)| cyan(x, y))
            .count();
        assert!(count > 100, "right chimes have only {count} cyan pixels");
        let Some(count) = std::env::var("EXACT_SAMPLE_FRAMES")
            .ok()
            .map(|s| s.parse::<u64>().unwrap())
        else {
            return;
        };
        let mut step = 11;
        for size in [[360, 640], [540, 480], [1280, 720], [1920, 1080]] {
            let mut samples = Vec::new();
            for _ in 0..count {
                let t = Instant::now();
                canvas.draw(size, step * period, period).unwrap();
                samples.push(t.elapsed().as_micros());
                step += 1;
            }
            samples.sort_unstable();
            let late = samples.iter().filter(|&&t| t > 16_667).count();
            eprintln!(
                "{size:?} {count} frames, median {} us, p95 {} us, late {late}",
                samples[samples.len() / 2],
                samples[samples.len() * 95 / 100]
            );
        }
    }
}
