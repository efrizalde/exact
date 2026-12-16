# LLP 1227: Mobile OS audio output: real-time `AudioRenderNode`, iOS `AVAudioEngine`/`AVAudioSession`, and Android NDK `AAudio`

**Type:** RFC
**Status:** Implemented, 2026-12-08
**Governs:** `game/host/src/audio.rs`, `game/player/src/output.rs`, `game/hosted/src/lib.rs`, `apple/world/include/exact_world.h`, `apple/world/src/ffi.rs`, `apple/world/swift/WorldAudio.swift`, `apple/world/swift/WorldView.swift`, `apple/tool/src/build/world.rs`, `game/android/surface-ffi/src/aaudio.rs`, `game/host/src/output.rs`, `game/android/src/product.rs`, `android/tool/src/world_table.rs`, `game/fixtures/plant-life/src/contract_hud.rs`
**Systems:** `game/host/`, `game/player/`, `game/hosted/`, `apple/world/`, `apple/tool/`, `game/android/`, `game/android/surface-ffi/`, `android/tool/`, `game/fixtures/plant-life/`
**Related:** LLP 0000, LLP 1172, LLP 1177.010, LLP 1183, LLP 1183.014, LLP 1187.000, LLP 1225, LLP 1225.001, LLP 1225.002, LLP 1225.004, LLP 1226.002
**Scope:** Complete mobile OS audio output (`LLP 1225 F8`) cleanly on top of `LLP 1226.002 D4`'s frame-to-audio `Sound` batch handoff without violating `P9` (0 B for `apps/hello` and silent worlds), `P11` (one `exact-game-audio-player::Player` mixer), `P12` (zero process-global mutable state), or real-time audio-thread rules (zero allocations, zero blocking locks, zero panics on CoreAudio and AAudio callbacks). Wire `apps/plant-life` as the live shipping consumer on both iOS and Android.

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1227/realtime-audio-render-node` | `exact-game-host` defines a zero-dependency `AudioPull` trait and `exact-game-audio-player::AudioRenderNode` implements pre-allocated, non-blocking (`try_lock`), zero-allocation chunked planar and interleaved stereo rendering (`<= 512` frames/chunk) with atomic pause bits (`PAUSE_WORLD`, `PAUSE_HIDDEN`, `PAUSE_INTERRUPTED`, `PAUSE_OS_AUDIO`), dynamic hardware sample-rate reconfiguration synced to frame-thread `Sound::open(rate)`, and W1 refusal of zero/invalid rates and real-time allocations (`D1`, `P9`, `P11`, `P12`, `W1`). | `cargo test --manifest-path game/Cargo.toml -p exact-game-audio-player` | holds |
| `1227/apple-avaudioengine-and-session-bridge` | `apple/world` exposes five independently ref-counted `exact_world_audio_*` C ABI functions (mechanically audited in `exact_world.h` by `apple/tool`), paired with `WorldAudio.swift` (`AVAudioSession` `.ambient` + `AVAudioEngine` + `AVAudioSourceNode` handling interruptions, route/sample-rate changes, media-services reset, and stop-before-release teardown), activating only when a world supplies an `AudioPull` and linking 0 bytes into `apps/hello` (`D2`, `P9`, `P12`, `P13`, `W1`). | `cargo test --manifest-path game/Cargo.toml -p exact-apple-world --test audio_ffi` | holds |
| `1227/android-aaudio-driver-and-controller` | `exact-game-android-surface-ffi` provides an audited NDK `libaaudio.so` low-latency `PCM_FLOAT` stereo `AAudio` stream driver (`minSdk >= 26`, target `33..=35`) while `#![forbid(unsafe_code)]` `game/android::MobileAudioController` manages open, background pause/resume, `AAUDIO_ERROR_DISCONNECTED` safe off-callback reconnect at the new device sample rate, bounded error backoff, and clean shutdown only when a world supplies an `AudioPull` (`D3`, `P9`, `P12`, `P13`, `W1`). | `cargo test --manifest-path game/Cargo.toml -p exact-game-android --test mobile_audio` | holds |
| `1227/plant-life-live-mobile-audio-parity` | `apps/plant-life` attaches `host::sounds()` + `host::with_heard` + `exact-game-sound::Sound` + `AudioRenderNode` on native mobile hosts (`0 B` in Web/WASM delivery), syncing `Sound::open(rate)` to hardware sample rate changes and producing verified finite non-silent stereo PCM on gameplay cues through both Apple `exact_world_audio_*` and Android `MobileAudioController` (`D4`, `P9`, `P11`, `W1`). | `cargo test --manifest-path game/Cargo.toml -p exact-game-plant-life --test mobile_audio` | holds |

## Design

### D1. Zero-dependency `AudioPull` seam (`game/host`) and real-time `AudioRenderNode` (`game/player`)

- Add `game/host/src/audio.rs` (`#![forbid(unsafe_code)]`, 0 new deps) exporting:
  - Pause bit constants `PAUSE_WORLD = 1`, `PAUSE_HIDDEN = 2`, `PAUSE_INTERRUPTED = 4`, `PAUSE_OS_AUDIO = 8`.
  - `AudioPull`: real-time-safe pull interface (`configure(sample_rate_hz)`, `active_sample_rate()`, `set_pause_bit(bit, paused)`, `render_interleaved_realtime(out, sample_rate_hz) -> u32`, `render_planar_realtime(left, right, sample_rate_hz) -> u32`).
  - `MobileAudioStream`: platform-neutral stream control trait (`sample_rate_hz`, `request_start`, `request_pause`, `request_stop`, `is_disconnected`) enabling hostless lifecycle verification of Android's audio controller without Android hardware.
- Add `game/player/src/output.rs` (`#![forbid(unsafe_code)]`) exporting `AudioRenderNode` and `AudioBatchSender`:
  - Uses a pre-allocated fixed-slot circular ring (`MAX_HANDOFF_BATCHES = 32`, each slot pre-sized once off the audio thread) so neither `try_push` (frame thread) nor `render_*_realtime` (OS real-time audio thread) allocates or frees heap memory during steady-state playback.
  - Real-time render uses `try_lock()` on both the ring and player state: if contended during a sub-microsecond push or sample-rate reconfiguration, the callback never blocks or priority-inverts (continuing smoothly from the lead buffer or writing silence during reconfiguration).
  - Chunks arbitrary OS callback frame counts into `<= 512`-frame slices matching `Player::reserve`, writing directly into planar (`AVAudioSourceNode`) or interleaved (`AAudio`) caller buffers.
  - `AudioRenderNode::set_master_volume` accepts 0 through 1000. The node keeps the level across calls to `configure`. Each callback reads one atomic word before the first chunk. It includes whether the setter observed a pause, so even a route that delivered no callbacks while stopped starts at the chosen gain (LLP 1183.000 C4). The real-time tests compare both sample layouts at 48 and 44.1 kHz across interruptions and repeated openings.
  - `configure(sample_rate_hz)` runs off the real-time thread, rejects out-of-range rates (`!(8_000..=192_000)`), clears stale-rate queued batches, rebuilds `Player` from the stored encoded `Audio` bank at `sample_rate_hz`, pre-reserves all buffers, and publishes `active_sample_rate` atomically so frame-thread `Sound` calls `sound.open(sample_rate_hz)` on the next tick.
- Add opt-in `with_audio_output` / `audio_output` on `exact-game-hosted::HostedWorld` (`0 B` of audio crates in `exact-game-hosted`), automatically syncing `PAUSE_HIDDEN` across `Event::Hide`, `Event::Interrupt`, `Event::Lose`, `Event::Show`, and `Event::Resume`.

### D2. Apple iOS `AVAudioEngine` / `AVAudioSession` bridge (`apple/world`, `apple/tool`)

- Add `audio: AudioSlot` to `apple/world::Sides` and forward `HostedWorld::audio_output()` through `RenderedWorld`; toggle `PAUSE_HIDDEN` in `WorldSession::set_visible` and `WorldSession::set_suspended`.
- Export five ref-counted C ABI symbols in `apple/world/include/exact_world.h` and `apple/world/src/ffi.rs` (`exact_world_audio_retain`, `exact_world_audio_configure`, `exact_world_audio_render_planar`, `exact_world_audio_set_interrupted`, `exact_world_audio_release`). Because `ExactWorldAudioHandle` holds its own `Arc<dyn AudioPull>`, audio callbacks stay memory-safe even if `exact_world_close` races teardown.
- Add `apple/world/swift/WorldAudio.swift` owned by `WorldView`, activated strictly when `exact_world_audio_retain(handle) != nil` (silent worlds never touch `AVAudioSession` or allocate `AVAudioEngine`):
  - Configures `AVAudioSession` `.ambient` with `[.mixWithOthers]`, attaches a stereo Float32 `AVAudioSourceNode` calling `exact_world_audio_render_planar` directly on the CoreAudio IO thread, handles `interruptionNotification`, `routeChangeNotification`, and `mediaServicesWereResetNotification`, and stops/detaches/releases deterministically before `exact_world_close`.
- Update `apple/tool/src/build/world.rs` to compile `WorldAudio.swift` and link `-framework AVFoundation` only when `!worlds.is_empty()` (`0 B` in `apps/hello`), and update `world_audit_tests.rs` to verify all 24 mechanically extracted `exact_world.h` exports.

### D3. Android NDK `AAudio` driver and hostless controller (`game/android/surface-ffi`, `game/android`, `android/tool`)

- Add audited `game/android/surface-ffi/src/aaudio.rs` (`#[cfg(target_os = "android")]`, `#[link(name = "aaudio")]`) wrapping NDK `AAudioStreamBuilder` / `AAudioStream` (`OUTPUT`, `PCM_FLOAT`, stereo, `LOW_LATENCY`, `USAGE_GAME`, `CONTENT_TYPE_SONIFICATION`). Data callback invokes `AudioPull::render_interleaved_realtime`; error callback sets an atomic `disconnected` flag and wakes the frame pump (never closing or reopening inside AAudio's error callback). `Drop` closes `AAudioStream` synchronously before reclaiming the callback's `Arc`.
- Android and Linux share `MobileAudioController` in `game/host/src/output.rs`. It opens the stream on demand, pauses and resumes it with the window and closes it on shutdown. The host thread handles disconnects, renegotiates the sample rate and backs off repeated failures. Only the platform adapter depends on the device library (LLP 1231.000 D11).
- Add defaulted `Library::open_audio` to `game/android/src/product.rs`, drive `MobileAudioController` in `product::run` only when `world.audio_output()` is `Some`, and wire `open_aaudio_stream` in `android/tool/src/world_table.rs` and `game/android/surface/src/lib.rs`.

The game workspace inventory names each unsafe item in the AAudio driver by its crate, file, and Rust signature. Each entry accounts for one item.

### D4. Shipping consumer (`apps/plant-life`)

- Wire `host::sounds()` + `host::with_heard` + `exact-game-sound::Sound` + `AudioRenderNode` in `game/fixtures/plant-life/src/contract_hud.rs` on native targets (`#[cfg(not(target_arch = "wasm32"))]`, `0 B` in Web/WASM delivery), syncing `Sound::open(rate)` to `AudioBatchSender::active_sample_rate()` so gameplay cues render live finite stereo PCM through both iOS and Android OS audio bridges.
