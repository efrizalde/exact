# A game in a canvas

LLP 1183 D9 to D13 and LLP 1183.000 F3, F5, F8 govern this host.
Acceptance: `bun game/web/check.mjs`. Each name in `tests/browser.mjs` is a
retained mutation, run with `--seed NAME`; that command must fail its behaviour.
[The build](build.mjs) checks separate source ceilings for Rust, shipped
JavaScript and the build script. A failure reports the count and limit in
lines for each. Standalone games and tests under `game/web/examples/` have their own source and do not count toward these shared limits.

The delivery build compiles the wasm with the pinned nightly named once in
`build.mjs` (`NIGHTLY`; a test holds the Miri unit and the root web build to it):
`-Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size` and
`-Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none`, into
`game/target/web-<toolchain>`. `--toolchain <name>` or `EXACT_GAME_WEB_TOOLCHAIN`
(the flag wins) names another nightly, built the same way, or `stable`: the pin in
`rust-toolchain.toml`, with no rebuilt library, into `game/web/target`. Development
builds, tests and native builds use stable. On a nightly a panic is a trap: the
page reports `E0003` once and the loop stops. A refusal a capability raises keeps
its sentence there: the capability writes its receipt before the trap.

A page build requires at least 15 GiB free on each volume that holds
Cargo targets, intermediate files, content bake outputs or the delivery
directory (`GAME_WEB_DIST` when set). For a new directory the build checks
the nearest existing parent. A low-space error names the destination,
the path checked and the available GiB. Free space on that volume before
retrying. Removing build files on another disk cannot help.

Delivery builds run the pinned optimizer, the release's own `wasm-opt` 133, from
`.cache/exact3/binaryen/version_133` under the home directory (or the directory
`EXACT3_BINARYEN` names):
`bun game/scripts/optimizer.mjs --install` fetches the release's archive, holds it
to its SHA-256 and unpacks it there. A build reads each file the optimizer runs
from, holds it to its hash before anything is compiled, and records the version in
`bytes.json`; a binary on `PATH` is never used. Link refusals and tier checks read the
compiler's named module before optimization. The byte ledger counts the optimized
module; its surviving names cannot identify all merged or inlined origins.
Names are then removed from the shipped module. The helper refuses a changed
export name or kind. Architecture and layered-frame checks run both modules;
`bun game/scripts/digests.mjs` also compares nine pins with the native suites.
The same path optimizes the game's module, its mixer and its check modules.
Development builds keep the compiler's bytes.

The build compares the sidecar names found in `fixture.wasm` with the page's
`namesHeld` for the selected toolchain. It lists every addition and removal,
then shows the byte offset and nearby text for the first new match. For example,
`Gate` matches both the label `Gate open` and the Rust path `game::Gate`.
Check the label in the first case. For a custom look, `Registrar::look`
keeps the Rust path. Give it a public name with `r.named_look::<Gate>("door")`.
Use `data::shown` for diagnostic names that belong in the sidecar. A substring
still counts, and a stale entry in `namesHeld` also fails the build.

When a Wasm module exceeds several function size limits, the build reports
them together. Under each total it lists up to three of the largest matching
function bodies in bytes. A generic sort's name can include the game function
that supplied its key. For small bounded lists, consider ordered insertion
or reusing a sorted index. Check the order of equal keys before changing it.

For float formatting, check `format!`, assertions and panic messages that
print floats. If the build finds a float `clamp` symbol or Rust's panic text
`min > max, or either was NaN`, check `.clamp(min, max)` with runtime bounds.
Neither clue identifies the caller. Even valid inputs can link code that
formats both bounds on failure. For example,
this version checks the bounds without printing them. It returns `x`
unchanged for NaN and for values in range, including signed zero.

```rust
fn limit(x: f32, min: f32, max: f32) -> f32 {
    assert!(min <= max, "invalid bounds");
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}
```

`--check` holds the total under brotli to `bytes-recorded.json`, one row a toolchain
kind: more than 512 over it fails (remove the bytes or add a grow entry; the 512
are for where the tree is checked out, which moves the bytes by about a hundred), more than 1,024 under
it fails with the number to write, and once a row's total is at or under 163,840
the ceiling itself holds. Brotli, because its bytes are the same on every Bun;
gzip's depend on the zlib a Bun is built with, so gzip is printed and not held.

<details>
<summary>Source allowances for the web build and runtime</summary>

These are contributions to the line limits in `build.mjs`. The build column
includes the comments counted when each allowance was set. The host and
worker also have a combined limit, checked again in [the embed tests](tests/embed.test.mjs).
The combined limit starts at 488 lines. It includes another 2 for suspension
and gesture retries, 5 for device bindings, 17 for startup and frame pacing,
2 for input timestamps, 2 for GPU features, 1 for gamepad polling, 2 for
pointer capture, 3 for text, 19 for render scale, 8 for optional pipeline
hints, 12 for retiring a worker with pending requests, 7 for typed input
refusals and 14 for capacity signals. The combined limit is 582 lines.
The build and embed tests read both the combined and shipped script
limits from `runtimeCeilings`.

| What the lines cover | Rust | Shipped JS | Build script |
|---|---:|---:|---:|
| Optional lazy pipeline hints after the first committed picture | 15 | 8 | 6 |
| Typed bridge input, callbacks, withdrawals, acknowledgements, bounded sends and held actions | 120 | 86 | 11 |
| Page record stored with its save | | 1 | |
| Tier allowance and asset maker named on failure | | | 1 + 1 |
| Close, stop, loss, suspension and refusals | | 6 | |
| Cancel outstanding requests and ignore replies during shutdown | | 12 | 5 |
| Refused save kept for reset and stored without overwriting an earlier one | | 1 + 28 | |
| Numeric tier allowances and Bun pin | | | 8 |
| Shared Bun version check and tier limit including record slack | | | −1 |
| Elapsed time while attended and save metadata | | 27 | |
| Wake retained through recovery and owed absences applied on the next usable turn | | 14 + 9 | |
| Away topic shape check and named Wasm for symbol checks | | | 1 + 1 |
| Output directory protection, canonical paths and Git checks | | | 10 |
| Atomic publication of the first file and tracking of writes | | | 4 |
| Development command checks, erased declarations and shared artifact scanner | | | 16 + 3 |
| Missing asset detection, maker invocation and bake errors | | | 14 |
| Markers for every part of a store fallback refusal | | | 3 |
| Standalone game paths and proof-only exports using 15 spare Rust lines (LLP 1183.009 O1, O4) | 14 | | 2 + 1 |
| Game bindings, page input and export checks | 118 | 49 | 3 |
| Held actions, rebinding errors, pointer buttons, key releases and key target | 13 | 24 | 1 |
| Removing device code entirely on pages without bindings | | 2 | 1 |
| Pointer capture and release, relative travel, wheel steps and device resume | 76 | 68 | |
| Scaled bindings, wheel exports, capture cleanup and notifications | 20 | 20 | 2 |
| Reapplying physical controls and tracking the released mouse outside the canvas | | 30 | |
| Choosing and checking `mixer_plain` when no sound uses `Heard::set` | | | 3 |
| Eager compilation, adapter reuse, frame draining, pacing and worker shutdown | | 17 | 2 |
| Event timestamps, clock origins and live input clamping (LLP 1221.000 D3.2) | 122 | 3 | 2 |
| One contact on a keyboard page and mouse-only capture requests | | 6 | 1 |
| Optional gamepad polling (LLP 1226.002 D4) and the development bridge that saves before reload (LLP 1229) | 272 | 72 | 2 |
| WebGPU feature negotiation, Wasm capabilities and removal of unused `EXACT_GPU_TIMESTAMPS` code (LLP 1232.001 D3, D4) | 9 | 2 | 39 |
| Detecting `EXACT_GPU_COMPUTE` and checking byte equality on pages without compute (LLP 1232.002 D5) | | | 28 |
| Disabling timestamps in the development ring through `game.timestamps` or `--no-timestamps` | | | 7 |
| OffscreenCanvas 2D text bridge, staged and custom compute exports and checks that unused code costs zero bytes | 31 | 256 | 7 |
| Page pixel ratio and render scale controls | | 19 | 2 |
| Named messages, cancellation and live scale on the embed handle | | 12 | |
| Typed input refusals and one capacity signal when reservations are released (LLP 1183.011 B9) | | 7 + 14 | |
| Requeuing unprocessed session events on a recoverable refusal | 10 | | 1 |
| Generating and validating the shared native page and bridge schema (LLP 1183.011 B8) | 30 + 37 | | 6 |
| Unlocked wheel input and the shared source filter | 13 | 4 | 5 |
| Virtual touch controls, preserving queued releases and queuing input callbacks (LLP 1183.008 F5) | 17 + 3 − 5 | 73 | 4 |
| One checked description for assets and looks with separate standalone Cargo manifests | | | 3 |
| Publishing the current bake and reporting asset bytes separately | | | 14 |
| Holding the content lock through publication, including checker output and constants | | | 5 |
| Checking the bake list and asset bytes against disk | | | 10 |
| Checking the content exports called at startup | | | 10 |
| Running native and Wasm Cargo from the checked standalone directory | | | 2 |
| Requiring an asset directory for a pictured page and for development look exports | | | 3 + 2 |
| Checking startup for the page and its alternate Wasm module | | | 5 |
| Sharing the checker and Cargo runner in `game/dev/content.mjs` | | | −36 |

</details>

Rest costs zero callbacks, submissions and polls at 64 and 512 retained bodies.
Live catch-up is capped at four ticks per callback; suspension discards time.
Stopping at rest marks the clock idle. The first wake callback resets its origin
and remainder, running zero ticks; active callbacks keep their elapsed time.
Recovery waits for a wanted frame: a visible live page, or an explicit held draw.
Suspension defers recovery and submission; an owed frame is paid once on resume.
Five losses without a presentation fail the page once, including on a resume or
request. Only a presented frame resets the count; idle held losses cost nothing.
The recovery model checks every event continuation through length seven and
fixed-seed sequences of two hundred events against the worker and its assets.

The ABI uses an opaque session pointer and one session-owned input allocation.
`session_new(generation, identity)` allocates it; `allocate(session, length)`
reserves input. `make` reads canonical arguments followed by eight seed bytes.
`input` reads exactly one canonical core `InputEvent`. `attach` and `resize`
take view id, integer pixel width and height, and pixels per point.
The page validates and rounds the dimensions before either side changes. `detach`
releases the view. `advance` takes a tick count. `frame(view, phase)` encodes
one frame; `output`, `output_len`, `output_arena_len`, `output_staged` describe
its memory. The binding calls this ABI and consumes or owns the frame before
`draw(submission, view, phase)` returns; it exposes no encoder token. `report`, `hash`,
`save` and `load` read or replace state. `rebuild` installs a new GPU generation.
Status zero means success; a refusal is nonzero and names its fix in `message`.
A delivery's refusal is a code; the worker fetches `refusals.json` at the first
refusal that needs it, once, and shows the code with "the refusal table could not
be fetched" when it cannot. The first delivery does not count or request it.
After a panic, `panicked` remains set and the session cannot resume.
The instance admits only one session, including after freeing it. Its panic hook
writes the message and location into a fixed 1024-byte UTF-8 buffer, read through
`panic_message` and `panic_len`; the worker reports it once after a trap.
Every pointer belongs to one wasm instance and is invalid after `session_free`.

The game supplies producers through `WebGame` and invokes
`exact_game_web::export!(GameType)`. The renderer and host are not generic.
The fixture wraps drift to add held movement and a saved pointer receipt;
its native hash pin is specific to this script.

Run `bun game/web/build.mjs --game drift --serve` and open the printed loopback URL. A page is described beside its game (`page.mjs`, read by `pages.mjs`).
The normal page runs live; `?held` exposes explicit control through `window.game`.
`advance(n)`, `draw(phase)`, `save()`, `load(bytes)` and `clock('live'|'held')`
return promises. `?rest` starts still bodies. `?allow-fallback` explicitly allows
a fallback adapter. Without WebGPU, the page displays the refusal and remains usable.
The page build runs the game's native `schema` example to generate its input schema.
Page and worker envelopes are constructed from `messages.json` through the
generated `protocol.mjs`; unknown fields and invalid types are refused.
`next_tick` reads the core's admission index: the number of completed ticks,
before the next tick increments it. The host keeps no duplicate tick counter.

Set `frameRate: true` in `page.mjs` to measure how often the canvas worker
submits a picture. A delivery leaves out the listener and its messages by
default. Development pages always offer the listener.

With an `<output id="rate">` beside the canvas, display the rate like this.

```js
const counter = document.querySelector('#rate')
await game.onFrame(({ frames, fps }) => {
  counter.textContent = `${fps.toFixed(1)} fps over ${frames} intervals`
})
```

The first `Presentation` reply starts the clock. Each subsequent picture
adds one interval. After at least 500 ms the worker sends `{ frames, fps }`
and uses the last picture to start the next sample. `frames` counts intervals
and `fps` divides that count by elapsed seconds. A commit without a picture
doesn't count. This measures submissions independently of display scanout
and the page's animation callbacks. The listener never starts a draw.
Changing the clock, suspending, losing the device or replacing the listener
starts a fresh sample. Call `await game.onFrame(null)` to stop measuring.

Development pages also include each interval in milliseconds in `intervals`.
`gpuFrames` counts the pictures whose pass timings arrived before the sample
closed. Among these pictures, `gpuMs` is the mean sum of pass times and
`passes` gives each pass ID's contribution in milliseconds per picture.
Without usable timestamps, `gpuMs` is null and `passes` is empty. No readback
delays a report. Run `bun test game/web/tests/frames.test.mjs` to check this path.

`bun game/web/tests/seeds.mjs` runs the retained browser mutations.
`--record` on the acceptance command records bytes and timings in
`measurements.json`. `seeds.json` records which mutations were refused by their
own acceptance assertion. Counters, mutation hooks and the timing loop exist only
in the build's `check/` copy. Production does not import that copy.

The ring instantiates a compiled module and calls its own session constructor;
foreign pointers and caller-written export objects are refused. It captures the
exports it calls. An immediate frame reads in place. Staged uploads own one
arena copy; a queued encoder frame owns one full command-and-arena copy before
returning, with no second copy if it later stages. Loss invalidates fixture
tokens and refuses staged and queued work. Resizing retains the view's camera
and overlay, retiring only the target.

The clock check injects timestamps into the worker's live loop: 240 callbacks
at 120 Hz with input span two seconds at 60 ticks a second. A separate browser
without an automation focus override checks a real hidden interval and the first
resumed callback. A three-second live stall checks the four-tick cap. First-frame
timing ends at worker readiness after submission; presentation and input-to-frame
latency are not measured.

The loss check compares the first explicit fractional-phase picture and subsequent
encoded-frame digests against an uninterrupted run. Handle generations are
normalized for the digests; the first recovered frame includes resource creation.
The picture mutation runs inside the binding before its synchronous consume.

The browser check logs each step, its wait and elapsed milliseconds to stderr.
Launch, debugger connection, page creation, navigation and page scripts each have
15 seconds; an acceptance group has 60 seconds; close and cleanup each have
5 seconds; a build command has 120 seconds. A missed deadline fails the run and
blocks further test work. Cleanup still runs, terminating only owned children.
The final stdout line reports the verdict, cleanup and total elapsed milliseconds.

The check owns Chromium through Bun and connects Playwright over a native
WebSocket transport. Browser process exit, debugger disconnect and profile removal
are separate bounded steps. Each group ends before the next browser starts.
The visibility check uses its own browser without automation focus emulation.
Each invocation serves a private build directory on an assigned loopback port, so
concurrent development and delivery builds cannot replace a page's files.
`GAME_WEB_DIST` selects the build output directory; its default is `game/web/dist`.

`bun game/web/tests/deadlines.test.mjs` runs four retained nonsettling steps through
`check.mjs`: launch, page navigation, acceptance and close. Each has a one-second
seeded deadline; the close seed withholds completion after the child has exited.
The parent gives each invocation 15 seconds and verifies its
nonzero exit, named refusal, dead browser PID, closed port and removed directory.

## Sharing the keyboard with a page

Pass the element around the canvas and its controls as `keyTarget` on a
bridge or device page. A movement key stays down across a click on a HUD
button. Focusing a text field, an editable region or a select releases
the game's keys. A button held through `game.press` keeps its action down.

Put a modal dialog outside that element. When `showModal()` moves focus
into the dialog, the game releases its inputs and keys in the dialog
stay there. With `document.body` as the target, those keys would still
reach the game.

To reserve a browser shortcut, stop its keydown on the way to the game.
For example, this leaves Alt+Left available for browser history even
when the game binds ArrowLeft. Let keyup through so a key pressed
before Alt can still end its action.

```js
const keyTarget = document.querySelector('#game-keys');
keyTarget.addEventListener('keydown', event => {
  if (event.altKey && event.code === 'ArrowLeft') event.stopPropagation();
}, { capture: true });
const game = await open(canvas, { keyTarget });
```

## Simultaneous touch controls

On a `devices: true` page, add `exact_game_web::export_virtual_controls!();` beside
`export_devices!(bindings(), motion)` or `export_devices!(bindings(), pointer)`.
Bind `PointerMotion` to your look axis. Set `touch-action: none` on the canvas so
the browser leaves drags to the game. Pass a synchronous `touch` function to
`open`. This example keeps Grey Box's stick on the left, turns in the middle
and puts two buttons on the right.

```js
const game = await open(canvas, {
  touch({ startX, startY, width, height, dx, dy }) {
    if (startX < width * 0.4) return null
    if (startX < width * 0.8) return { motion: [dx, dy] }
    return { actions: [startY < height / 2 ? 'jump' : 'act'] }
  },
})
```

The page calls `touch` on down and move with the pointer `id`, canvas-local
`x` and `y`, the start point, canvas size and displacement since the previous
sample, all in CSS pixels. A null result on down leaves that finger to the
game's single pointer. Every other finger owns its controls until up, cancel
or lost capture. Return its complete list of held actions on each sample.
For a directional pad, choose names from the signs of `x - startX` and
`y - startY`. A bridge page declares those names in its `actions` schema.
An action stays down while another finger, a page button or a bound device
holds it.

`motion` adds rightward and downward travel to the same tick sum as captured
mouse motion. It needs no mouse grant. The binding applies its scale and
reverses Y once. Ending a finger keeps its submitted displacement. Losing
focus, suspending or replacing the world forgets all fingers and pending
motion. A fresh down starts a new contact.

## Include files in a custom page

The build writes the game's HTML as `index.html` at the root of the output directory (`web/dist` by default). It doesn't follow links or imports. List each extra file in `page.mjs`, including files that a script or stylesheet loads. For example, add these fields to the page description.

```js
html: 'web/index.html',
files: ['web/theme.css', 'web/app.mjs', 'web/extra.js'],
```

Paths in `files` start beside `page.mjs`. The build copies each file to the same relative path under the output directory and counts its bytes toward the release budget. In this example, `index.html` links to `./web/theme.css` and loads `./web/app.mjs`, which imports `./extra.js`. Check the file list in `bytes.json` and open the page with only the output directory served.

## Check a release in Chromium

Native rendering can accept WGSL that Dawn rejects in a browser. For example, WGSL requires parentheses when mixing `&&` and `||`. Write `(a && b) || c` if the conjunction should run first.

From the game's directory, choose a release check for your machine.

```sh
./game ship --webgpu hardware   # Require a hardware adapter
./game ship --webgpu software   # Use SwiftShader, including on CPU-only CI
```

Both modes need full Chromium. Use the browser the engine's Playwright version pins or set `CHROME` to its executable. A missing browser or unavailable adapter fails the requested check. Plain `./game ship` runs without a browser and reports that WebGPU was unchecked.

Software mode runs both WebGPU and the canvas through SwiftShader. Leave Chromium's GPU process enabled. A launcher that adds `--disable-gpu` can lose the device on presentation.

The check runs after each release build, before its first byte record and before the next build can replace the files. It opens the production host, worker and Wasm on a bare canvas with the defaults in `page.mjs`, holds the clock and requests a draw. The build report includes `webgpu.adapter` and `webgpu.digest`. A refusal stops shipment and names the profile. For a shader error, read Dawn's line, column and excerpt from the assembled WGSL.

`webgpu.digest` is the SHA-256 hash of the GPU commands and data recorded for that draw. Two games can draw different pictures with the same digest if they uploaded different textures at startup and reuse them in the same commands. Check the game's own HTML and visible pixels separately, including later scenes and pipelines created on demand. Software rendering checks the submission without proving hardware support or performance.

To check existing records separately on hardware, run the following from a standalone game. This rebuilds both pinned releases in a temporary directory. Add `--toolchain nightly` or `--toolchain stable` to select one.

```sh
game_dir="$PWD"
(
  cd engine &&
  bun install --frozen-lockfile &&
  bun game/scripts/optimizer.mjs --install &&
  bun game/web/check.mjs --game "$game_dir"
)
```

## Preparing lazy pipelines

A game can ask the web worker to prepare one likely next producer. Put
the following beside `exact_game_web::export!` in the Wasm module.

```rust
exact_game_web::export_pipeline_warmup!("weather", "cloud_vs");
```

The first argument is the name passed to `Registrar::name`. The second is
the vertex entry to try first. The renderer describes any remaining lazy
default pipelines of that producer in registration order. Missing producers
give no work. Alternate pass variants still compile on demand.

Once the first playing frame commits, the worker reads the hints once for
that device generation. It starts at most two speculative compilations at a
time. Holding the device pauses new requests. A real draw takes precedence
and may wait for an unfinished compilation. A rejected prediction leaves
the draw to try again under its own error scopes. Only a submitted frame
can publish a pipeline. Device loss drops the predictions.

Choose a producer likely to draw soon. Unused predictions still cost GPU
memory and compiler work. Omit the export to leave the worker and ring
warmup code out of the page.

## Sound

A game that makes sound invokes `exact_game_web_sound::export!` beside `export!`.
The build is one path for every game (`--game drift`, `lantern-field`, `sounding`),
and checks each where its wasm is packaged: a game whose sidecar names the audio
list (`exact_game_audio::list()`) and whose wasm exports no `sound_new` is refused,
naming the line to add. The page's and the worker's sound glue is written under
`SOUND`, which the build sets for a game that sounds; a silent game's bundles must
equal those of its sources with each gate deleted and the sound files absent
(`withoutSound`), and its wasm must link no delivery queue, so its rows in
`bytes-recorded.json` do not move. A message a capability owns says so in
`messages.json` (`"@capability": "sound"`): a page carries it only with that
capability, and the check runs it on that capability's page. A game that
sounds fetches, beside its page, `sound.mjs` (the page's part), `sound-worker.mjs`
(the worker's), `worklet.mjs` (the audio thread's, a bundle of its own) and
`mixer.wasm` (the mixer module, `game/audio/web`, built with the delivery's
toolchain and flags); they count in its first delivery, under its own rows
(`sounding-nightly`, `sounding-stable`). A test's rollback (`sound_hold`,
`sound_rewind`, `sound_confirm`, and the `rollback` message) is a check build's
alone (`sounding/examples/rollback.rs`); the build refuses a delivery that holds it.

The session is the host and delivers after each advance, load and confirmation,
to the readers made of it (`Session::reader`), a plain function that making a
reader installs, so a session no reader is made for delivers nothing and links none
of it. A reader is its session's: another session's `take` refuses it (`E0117`).
Each delivery is kept until every reader has read it (`Session::take`), at most
`KEPT` (64) behind; a reader past that reads, in one read, how many deliveries it
lost and everything kept. A reader reads entries in order, each tagged with its
history (the world made is history 0, each load begins the next), and one
`Replaced` entry for every load, a load that delivers nothing included. Sound is
one reader: it takes its plays by key, drops and counts the plays of a replaced
history, and begins its stream again at a new history or a loss.
Its ledger and the player's (`exact_game_audio::Ledger`) hold the least 4,096 cue
keys of one history and count the rest, so two of one history agree whatever order
they saw it in; each cue once is claimed for the keys they hold. The worker posts
each batch (`wire::encode`, a tick's commands) to the worklet through a
`MessagePort`, transferred, in order, each once. The page's `sound.mjs` is the one
owner of the `AudioContext`: it runs only after the first `pointerdown` or
`keydown`, while the page shows and the session is not suspended, and is closed
with the game; a context the browser closes is opened again with the same sounds,
and once gestured each opening begins the stream's history whether or not the page
shows. Each opening's `baseLatency` and `outputLatency` are kept in `openings`.
Before the gesture a cue is delivered and dropped, and counted. A world's pause
silences the output and resumes each sound from where it was. A refusal on the
audio thread is the audio crate's (`game/audio/src/refusal.rs`): its arguments are
of fixed size (a sound or a bus is its id), and the player writes its code and
arguments through the shared encoder into a receipt reserved at start, which the
worklet copies into a buffer it reserved and transfers. The page reads the
sentence from the sidecar, once a page session, and names each id from the
sounding game's `refusals.json` (`sounding/examples/sounds.rs`).

On a page with sound, `await game.volume('master', 350)` sets this session to
35% output gain. Use an integer from 0 (mute) to 1000 (the default). You can
set it before the first gesture, while held or while suspended. A live change
ramps over five milliseconds, including sounds already playing. A suspended
output resumes at the chosen level from its first sample. Muting a running
game lets its voices advance. Suspending it stops playback.

The level survives a new audio device. With a page store it also survives
reloads, and a failed settings write leaves the previous level in effect.
Other bus names remain settings for the game. The player applies master
volume after computing the mix digest, outside the world's tick, hash and save.
For the same control on a native host, call `World::volume` with
`exact_game_audio::BusId::MASTER.0`, or use `AudioRenderNode::set_master_volume`
on a mobile output. Leave game cues and loop gains unchanged.

The audio thread's clock is the player's (`game/audio/web/src/lib.rs`): two ticks
behind the newest tick it holds, measured as the smallest delay that covers the
worker's jitter (one tick of lead) wherever in the worker's period the audio
thread decides. A tick stretches or shrinks by a millisecond while the lead is
within four ticks of the delay; past that it holds a whole tick, or renders the
excess unheard at most eight ticks a render quantum, keeping its progress, fading
the last millisecond heard and the first after. It never waits for a tick: one
rendered before it arrives is starved, and its batch is late. The held clock
renders only the ticks a test or an agent advances. Starts past the mixer's 256
voices are counted as dropped, by key.

`bun game/web/check.mjs` builds the sounding page on each delivery toolchain and
runs `tests/heard.mjs` on it: under the held clock (an `OfflineAudioContext`, the
same processor and module as the live path) the buffer the worklet wrote, every
frame of both channels with its padding of silence, hashes to the digest pinned in
`sounding/tests/heard.txt`, which the native test derives from `Mixer::render`
(`pin.txt`); live output captured through a `MediaStreamAudioDestinationNode` has
no gap or step over 0.25 through a worker stall; each cue starts once by key
through a rollback and a load; a 200 ms stall, on an offline context rendered a
frame at a time while the worker's clock is stepped as the live one would be, makes
late batches and resynchronizes within 32 frames; nothing renders before a
gesture, while hidden or paused; the session's suspension and closing reach the
context, and an opening while hidden plays when the page shows; a silent game
fetches no sound; the sound message survives the delivery's bundles; a refusal of
bytes, of a render and of a command reaches the page once, named, while the game
ticks and draws. The audio thread allocates nothing in a steady ten seconds, nor
on the live clock through shifts, a skip and a refusal of bytes, of a render and
of a command: `sounding/tests/alloc.rs` counts it natively, with a counting
allocator, since the mixer module holds no unsafe code. Each `sound-*` seed in
`tests/heard.mjs` is a failure one of them, or the build, refuses; `tests/seeds.mjs`
holds every declared seed with the failure it must produce. Which of the two mixer
modules a page loads (`game/audio/web`) is `tests/banks.mjs`'s: it builds the
sounding page with its sounds registered and decoded from bytes that set a filter
or a distance model, and runs each with no browser to its pinned digest.

## The page schema

For a page without a bridge, call `exact_game_web::schema::print::<TheGame>(SEED)`
in `examples/schema.rs`. If the game calls `exact_game_web::export_bridge!()`,
use the same declarations the game uses to publish its HUD. For example, a game
with `pub const HUD: Publication<[u32; 8]> = Publication::named("route");`
and a list of actions can write its entire schema with this example.

```rust
use my_game::{TheGame, ACTIONS, HUD, SEED};

fn main() {
    exact_game_web::schema::Bridge::new(&ACTIONS)
        .publication(HUD)
        .print::<TheGame>(SEED);
}
```

`ACTIONS` lists the names the page can press and release. Pass `&[]` for none.
Keyboard bindings belong in `page.mjs`. For each message the page sends, add
`.message_in(TOPIC)` before `.print`. For events it receives, add
`.message_out(TOPIC)` and export `exact_game_web::export_messages!()` in the game.
Declare each topic with `Publication::<Payload>::named("topic")`.
The [counter example](../fixtures/bridge/examples/schema.rs) uses both directions.

The generator derives the packet layout and nested limits from the Rust types.
`Vec` defaults to 256 items and `String` to 4,096 UTF-8 bytes. `Seq` and `Str`
keep their declared capacities. Use an enum for the three states of
`Option<Option<T>>`. A variant's `name` key identifies the variant, so give its
fields other names. Names must be unique within each table. Names sent to the
page must fit in a refusal packet (65,506 UTF-8 bytes) and have no leading
byte order mark.
Use `.render::<TheGame>(SEED)` to handle a refusal before printing.

## Animate with a still camera

Suppose the waves on a lake freeze when you release an arrow key. Once the
camera stops moving, the live clock can rest if nothing else needs a frame.
Changing a saved counter or publishing its value each tick does not request
the next frame.

In your custom producer, call `r.deadline()` in `register` alongside the existing
look and pipeline declarations. If every view shows the lake, update a
`moving` flag in `sync` and add this method to the same `Producer` implementation.

```rust
fn until(&self, _: ViewId) -> Option<Tick> {
    self.moving.then_some(Tick(u64::MAX))
}
```

`Tick` and `ViewId` come from `exact_game_core`. A permanent deadline keeps the
unpaused game drawing even when the picture is unchanged. Return `None` for
views without motion. For a finite effect, return its last tick instead.

To check the animation, leave the camera still in live mode and compare the
waves in two frames without sending input or calling `advance`. The
[session test](../session/tests/publications.rs) checks that the counter keeps
publishing with a deadline and that the clock can rest without one.
