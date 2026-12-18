# Apple presenter

The optional notes fixture carrier loads GET replies from `fixtures.toml` without
any URL in Swift. Scripted checks supply replies individually to control their order.

The build selects the Core product and its optional links from the compiled
plan (`apple/tool/src/build.rs` and `selection.rs`). The generated `Links.swift`
registry and C declarations carry that choice into the host. Check the selected
product to see which capabilities an app ships.

`SessionState<E>` wraps its engine in `SessionLoader<E>` and opens the initial
URL when supplied (`apple/src/lib.rs`). The development driver supplies fixture
replies through the same loader (`apple/src/drive.rs`). Swift posts a press
with the snapshot revision and node generation. The engine resolves the target.

The held snapshot is `exact_scene::Snapshot`, owned by Swift through an opaque
handle. Its consumer validates a complete revision before any platform object
changes. Generated readers enumerate the changes. Node records set frames and
tiers; side rows update text/font/name, including a button whose content changed.
Removed views/layers leave the object map. Snapshot accessors supply parent,
name, role, reading order and inertness; Swift does not duplicate those rules.
An unfocusable box without paint makes no view. An authored accessible box synthesizes a
`UIAccessibilityElement` when a client asks. UIKit retains its navigation bar
accessibility. A scroll node makes a `UIScrollView`; its content extent is
recomputed through every node in its content space, stopping before a nested scroller's content. The platform owns live scroll offsets: in an app with a list, each
scroll view's newest offset is posted as a scroll observation at most once a frame, before
the run loop sleeps (`Reports.swift`), and the engine's list decides its window and edges
from it. In an app with a timer, the session clock is the device's monotonic clock and one
`DispatchSourceTimer` is armed for the engine's next deadline, or none (`Wake.swift`); its
leeway is the timers' declared tolerance or a tenth of the wait. The development host keeps
a seek clock that only `clock` moves, and carries the wake unarmed.

An acknowledgment runs in a before-waiting observer, after layout, once no
layer under a navigation bar differs from its presentation (`barsMoving()`):
UIKit's bar chrome can still move after a pop's `didShow`, and the answer is
the settled window. `barsMoving()` skips entire refresh-control subtrees (when
pull-to-refresh is linked) and live session-owned views hosted in the bar, even
during finite fades; for other layers, standing infinite animations suppress
only that layer's comparison while descendants are still checked.
The next revision is taken only after that acknowledgement. Entries supply the
navigation controllers in visit order. Covered controllers remain alive and
have input/accessibility disabled. The bar's completed pop posts Back from
`didShow`, grouped by the same outlet rule as presentation. Entry content uses its outlet's visible safe
area. UIKit's pushed controllers extend beneath the bar by default; the applier
places content in their safe area and resizes the engine to that content rectangle.

## Styles and handles shared with web

In a standalone iOS app, `overflow-wrap="anywhere"` selects Tier 2 for text
measurement and drawing. A single `corner-shape="squircle"` or
`corner-shape="-exact-continuous"` uses UIKit’s continuous corner curve with
the authored radius. Use `round` for circular arcs. The continuous curve
approximates a CSS squircle.

Use numeric `scale` for a uniform transform around the center. The compositor
applies translation independently. A literal transition can name `scale`,
`opacity`, `translate` or `height`. Give the properties the same duration
and easing. Use `linear`, `ease`, `ease-in`, `ease-out` or `ease-in-out` without
a delay. Initial presentation and Reduce Motion apply the target immediately.
For example, `transition="scale 150ms ease, opacity 150ms ease"` fades and
scales a card. Height animates the layer while layout uses the new height.

On a handle, `touch-action` controls which pans the enclosing scroll view
can take. Choose `auto`, `none`, `pan-x` or `pan-y`. For a sheet, put
`heightDragFor="sheet" heightrelease=release` inside an ancestor with
`id="sheet" height=sheetPx box-sizing="border-box"`. An upward drag grows it.
The action receives the height and its velocity in points per second. Set
`sheetPx` to the chosen height in that action. To start a downward resize from
a list, put the handle on the list or around it. Each vertical list under the
touch keeps upward pans. A downward pan resizes the sheet once all enclosing
lists inside the handle start at their adjusted top. Cancelling restores the
starting height. For a sheet with fixed snap points, `detents(..., scroll=handoff)`
can transfer the same contact between the list and the sheet.

For a photo, place the moving box inside a clipping box. Give the moving
box a literal id and put a handle with `transformDragFor` naming that id
inside it. Bind both actions on the handle. `transformgeometry` receives
clip width, clip height, photo width and photo height on mount and resize.
`transformrelease` receives x, y, scale and the three corresponding velocities.
The handle looks up its own ancestors, so another visit with the same id
cannot receive the drag. For release alone, use `gesture="photo-transform()"`
on the moving element. A two-finger twist can also rotate the photo.
To return it upright after release, set `rotate=0` on that element.
The release action receives no angle. Resetting only scale and translation
leaves an unbound angle in place.

Declare `type Page = { platform: string }` and
`resource page = exactPage() as shape Page` to read `page.platform`.
iOS returns `"ios"`, macOS returns `"macos"`, Android returns `"android"`
and the browser returns `"web"`. The web declaration currently supports
this field alone on an unconditional resource.

## Core Haptics patterns on iOS

Bind a cue to an [Apple Haptic and Audio Pattern (AHAP)](https://developer.apple.com/documentation/corehaptics/representing-haptic-patterns-in-ahap-files)
to control its timing, intensity, sharpness and audio. For example, copy
[harvest.ahap](../apps/plant-life/haptics/harvest.ahap) to `haptics/harvest.ahap` beside your
`app.contract` and add this binding to `app.json`.

```json
{
  "app": { "name": "Harvest", "id": "org.exact.harvest" },
  "apple": {
    "haptics": { "success": "haptics/harvest.ahap" }
  }
}
```

Call the cue in a Contract action. The two pulses play once the action commits, even if
the action leaves the screen unchanged.

```contract
component App:
  action play:
    haptic("success")
  view:
    button "Play harvest" press=play
```

The keys are `selection`, `impact-light`, `impact-medium`, `impact-heavy`, `impact-soft`,
`impact-rigid`, `success`, `warning` and `error`. The alias `impact` means `impact-medium`.
Bind either spelling once. The same bindings apply to gesture and game cues. See the
[rigid snap](../apps/apple-gestures/haptics/snap.ahap) and Plant Life’s
[continuous pulse with an intensity curve](../apps/plant-life/haptics/plant.ahap).
A bound pattern supplies its own intensity and sharpness. If UIKit plays the impact
instead, it uses the game’s intensity.

Use AHAP version 1. Events may overlap. Each `HapticContinuous` event lasts more than zero
and at most 30 seconds. Combine it with `HapticTransient`, `AudioContinuous` or `AudioCustom`
events. Set envelopes in `EventParameters`, schedule changes with `Parameter` and interpolate
between time-ordered points with `ParameterCurve`. Curve times are relative to the curve start.
Core Haptics applies device defaults and clamps values at playback.

Keep patterns and custom audio under `haptics/` without symlinks. An `AudioCustom` event’s
`EventWaveformPath` starts at the bundle root, for example `haptics/audio/chime.caf`.
Only the bound files and their referenced waveforms enter the app. Run `exact check ios`
from the app directory to check the bindings, pattern structure and paths. Test decoding,
timing and feel on a supported iPhone.

Bindings require a per-app native build whose embedded plan has a haptic action, gesture
or game world. A compatible delivered plan can reuse those bindings. If the embedded app
has no cue source, omit the bindings. An update that adds a haptic action uses UIKit
when the installed host accepts the plan. A statically linked Core build may need a new
binary if the action uses code the embedded plan did not link.

From the repository root, build Plant Life with
`cargo run -p exact-apple-tool -- build device core --app plant-life`. Use `simulator` in
place of `device` to inspect the bundle on a Mac. Simulator has no haptic hardware.
The shared Simulator host supports haptic actions. Gestures and drag to reorder require
a standalone build such as `cargo run -p exact-apple-tool -- build simulator core --app apple-gestures`.
Unbound cues, unsupported hardware and playback failures use the corresponding UIKit
feedback generator, which can be silent. The host stops patterns when the scene deactivates.
Apple’s [file playback guide](https://developer.apple.com/documentation/corehaptics/playing-a-custom-haptic-pattern-from-a-file)
includes more examples.

## Two-finger game input

To steer with one thumb and jump with the other in the same UIKit view, list the world
surface in `app.json`. For a surface named `arena`, set
`"apple": { "twoFingerWorlds": ["arena"] }`. Each entry must also appear in `worlds`.

In the game tick, iterate over `input.player(player).contacts()` to read
`(ContactSlot, &Pointer)` pairs. Choose a control by position on `Down` and keep that
assignment until the same slot reports `Up` or `Cancel`. Focus loss cancels each held
slot. Other surfaces keep their primary pointer, available through `pointers()`.

The publisher includes the contact codec in the selected world archive. To read
these fixed-tick recordings in a hostless build, pass
`RUSTFLAGS=--cfg=exact_game_two_contacts` to Cargo.

## Build and checks

```sh
cargo run -p exact-apple-tool -- prebuild simulator
cargo run -p exact-apple-tool -- build simulator development
cargo run -p exact-apple-tool -- prebuild device
cargo run -p exact-apple-tool -- build device
cargo test -p exact-apple-session -p exact-apple-tool
cargo test -p exact-apple-tool --test simulator -- --ignored notes
cargo test -p exact-apple-tool --test simulator -- --ignored walking_skeleton
cargo test -p exact-apple-tool --test ratchets -- --ignored
```

`cargo run -p exact-apple-tool -- build device core` builds Hello on the incremental core
(LLP 1190 C8) as a second product beside the default one, which stays on the current
engine: the session archive by the catalogue's recipe with `--cfg exact_core_product` and
the links generated for the plan, in the product's own directory, and no link registry.
`core-seed` is that build with the current engine in the core's place, the pair the core's
bytes and launch are read against. Hello selects the base session archive for this release build.
Product sessions omit development inspection even when a test dependency enables
the development feature.

```sh
cargo test -p exact-apple-tool --test product_paths hello_on_the_core -- --ignored
cargo test -p exact-apple-tool --test simulator core_hello:: -- --ignored
env RUSTFLAGS='--cfg exact_core_product' \
  EXACT_CORE_LINKS="$PWD/target/skelios/device-hello-core-release/core-links.rs" \
  cargo test -p exact-apple-session --test core_product --target-dir target/core-product
```

The first is one test: it builds each of the two for a device once and reads that build's
stripped bytes and the forbidden-object gate over the link map that build wrote. The gate
charges a forbidden crate with the bytes of the symbols it defines and of other crates'
symbols instantiated over its functions or closures; bytes of symbols that only name its
types are listed and not charged. The second launches both in a simulator and compares
the first frame, a text size change and ten cold launches. The third compares the plain and
styled Apple sessions on the Mac with the links a core build wrote. `core` and
`core-seed` each refuse `reference`, which builds an app with no engine.

To run the session checks with dynamic links, use the following command from
the repository root. It also checks the opening revisions of Hello, Notes and
both tab apps, and the initial Notes request.

```sh
RUSTFLAGS='--cfg exact_core_product --cfg exact_core_dynamic' \
  cargo test --locked -p exact-apple-session --features ibex-carrier --test core_product
```

The notes test builds its plan from `apps/notes/app.contract`, selects steps
from `slice.toml` and embeds their JSON and fixture bodies in a development
bundle. A press first hit-tests the visible text centre from the window and requires the
installed control to win, then delivers its action. After every step, frames in
window coordinates match the scene plus the platform content rectangle. A separate
window mounts an independently applied fixture snapshot afresh after both platform trees settle and compares actual UIKit sibling
order, frames, classes, text, enabled/accessibility properties, scroller extents
and live offsets, unmapped window views, synthesized accessibility elements, font name/size/weight, resolved text and background colours, opacity, hidden state, clipping and settled content pixels. Standard-range eight-bit UIKit rasters allow two channel levels
of edge noise; authored appearance properties still compare exactly.
The navigation bar and its descendants are excluded from hierarchy and content
pixels because UIKit owns their private structure. The window accessibility walk
includes the bar's public elements; every pushed entry needs accessible, hittable
Back, and drives press the control hit at that element's centre. For each outlet,
UIKit's public API supplies the ordered entry IDs, top entry, top item's title,
back-item presence and hidesBackButton on both mounts. Stack order and top also
match the scene; a back item exists exactly when the stack is deeper than one.

Development counters record views created, removed, re-parented, framed, input gates
revisited and content updates for each revision. Their upper bounds come from the
revision's changed records, their affected subtrees and sibling lists. A text-only
label change updates that label once and performs none of the other work. Movement
frames its subtree. Entry inertness changes revisit only changed input gates and refresh their projected names.
The counter and simulator accessibility initialization are checked absent from release.
Engine refusals and presenter failures are independent fields, checked on every step.
A corrupted-base revision uses ordinary application and recovery; success removes
the failure overlay.

Accessibility starts at the window and walks UIKit's public UIAccessibility
container enumeration, respecting hidden ancestors and accessibility elements.
This uses the public client projection in process, as distinct from directly
reading the session's getter; the hidden-ancestor mutation must fail it. Native
chrome awaits `navigation_chrome_is_read_by_an_assistive_client`: an outside
process must read a UI test's accessibility snapshot before navigation is done
(LLP 1115). The drive presses Back through the bar's public accessibility projection and point hit test. Compare the selected text
and URLs with the hostless engine in `apple/tool/tests/navigation_phase.rs`.
The suite creates a device named `exact3-applier-<pid>` and deletes it on exit.
It never operates on an existing simulator.

Selected steps, numbered from one in the slice:

- 1–8: cold open, list reply, row press, bar Back/cancellation, late reply,
  another row press, detail reply, duplicate reply.
- 16: bar Back to the list after detail content was presented.
- 18: an unknown URL presents the declared not-found route.

A final quiet step follows the URL open and must have no apply error.

Steps 9–15 and 17 depend on native text entry and its saved title. Steps 19–24
also run after that mutation in the complete slice: selecting the detail open
alone changes its forced-request expectation, so it is not weakened here.
Steps 25–30 need development source/provenance editing and the complete prior
sequence. Steps 31–39 exercise text input, withheld presentation and its shown
generation; their native input portion waits for pass 2. The API's generation
and acknowledgement behavior also remains covered by host tests.

The notes acceptance keeps mutations for accepted wrong bases, omitted refusal,
omitted acknowledgement, Back before completion, missing input generation,
touch-taking labels, content under the bar, hidden accessibility ancestry,
a missing back item, a wrong title, reversed stack order and an extra controller
after a pop.
The successful `wrong-base` run uses the ordinary refusal/recovery path.

`cargo test -p exact-apple-tool --test simulator -- --ignored applier_fixtures`
runs the named boundary cases and actual renderer, input and Back mutations.
Both outlet pop mutations reach their completion assertions. Each submitted name
must produce exactly one result. Every awaited refusal identifies its case, step,
observation, diagnostic and clearing piece; another refusal never qualifies with it.

`cargo test -p exact-apple-tool --test simulator -- --ignored applier_schema_comparison`
runs every schema operation, a fixed pair/triple sample (seed `0x1177010`) and the
named cases. Each applicable sequence also runs after a native scroll to a nonzero
offset. The product has a 600-second limit. Exhaustive record destructuring rejects
an unoperated new field at compilation; the field audit prints operations and
measured revision counts. The blocking hostless product compares all single
operations and ordered pairs with the actual Apple C reader, including absent
rows, parents, children, names, fonts, order and entries. A wrong-base mutation
must fail that same comparison.

Each fixture applies its incoming revisions independently before the applier runs.
The scene reader supplies the accessible sequence and joined names, node facts,
side rows and point-hit answers. Non-navigation surfaces sample centres, interior
corners, overlap edges and both sides of clip boundaries. The native bar boundary
anchors entry geometry; Back is read and pressed through the public accessibility
surface. Entry point-coordinate queries still need an explicit scene surface
contract. Press receipts carry node, revision and generation; disabled, covered
and removed controls must produce none. Real engine fixtures withhold an
acknowledgement across one or two updates, then check Accepted and Dropped input
verdicts against the still-shown revision. Scroll ownership compares with the
pre-revision offset and its new legal range, never a fresh mount's initial zero.
Every simulator check creates and deletes its own device.

The Notes control and wrong-base recovery have no listed observations in
`awaited.toml`. The native bar boundary uses the bar's bottom, including
its top inset, so repeated layout preserves the engine's content viewport.

The scene's `hit` reader bounds descendant hits by the published `ClipRect`.
`scene_clip_rows_bound_descendant_hits` checks that boundary without a listed
refusal in `awaited.toml`. Native field editing,
the button face and navigation accessibility read outside the process remain named,
deferred work. `paint-row-requires-uikit-view` holds the generated UIKit view tier for a
Paint row through a whole snapshot, a Paint-only removal and a Paint-only upsert.

The URL-confirmation cases reboot that device. Simulator boot completion can
precede the boot curtain's disappearance; saved boot-screen images established
that launch race. Those cases run after the app's screenshot checks. Static app
captures also wait up to 30 seconds for two identical consecutive external images, because the system's launch
animation can continue beyond the app's own display callbacks. The unchanged
pixel check still refuses an incorrect settled image.

See `pieces.toml` for Apple source ceilings and `apple/ratchets.toml` for
the measured product limits.
Release builds retain unwind information and omit unused Swift reflection metadata
and the function-start debug index. Development builds retain those indices.
A route-free plan omits the navigation source, entry-work scopes and common hooks at build time.
The build derives this selection from the same engine admission as the link selection.
Authored appearance is selected from the plan bindings and kernel style table.
Heading projection is selected for a role binding or the router's not-found page.
`applier-measurements.toml` records the common instrument: selection counts 58 and 156
choose A. Its applier is retained in `swift/`; there is one production implementation.
Hello omits its source; native paths and layers project backgrounds, borders,
radii, clips and paint ranks without allocating full-size paint bitmaps.
The release device build strips the executable, leaves it unsigned and retains the
`LC_UUID` that dyld requires at launch. `apple/ledger.toml` sets independent ceilings
for each executable (16 KiB), bundle (4 KiB) and component (4 KiB, or 1 KiB for
components under 16 KiB). The Swift ceiling includes Swift from linked archives.
A smaller executable or bundle prints a lower ceiling when it fits the previous
boundary. Link maps check that release products omit unused roots and that
products which select a feature keep its required symbols.

```sh
cargo test -p exact-apple-tool --test ratchets current_device_products_stay_within_their_ceilings -- --ignored
```

## Boundary calls

`Session.h` declares ownership and operations, not a second record vocabulary.
The arguments for press and acknowledgement are the generated `Target` and
`Acknowledgement`. Other additions are calls because a record cannot perform
an operation, lend a computed result or transfer an object's lifetime:

| Calls | Why a record alone is insufficient |
|---|---|
| `exact_session_press`, `back`, `run`, `acknowledge`, `refuse` | Queue an event, run a posted turn, acknowledge a presentation or request a whole revision. |
| `exact_snapshot_create`, `free`, `apply` | Own the scene consumer and invoke its atomic validation. |
| `exact_snapshot_header`, `node`, `font`, `row`, `entries` | Borrow generated records from that consumer. |
| `exact_snapshot_parent`, `text`, `name`, `role`, `inert`, `order`, `all`, `place`, `children` | Invoke the scene's existing accessors; a carried copy would duplicate a derived fact. |
| `exact_snapshot_observe` | Development-only read: write scene facts and sampled hits into caller-owned bytes; it adds no retained state. |
| `exact_snapshot_error` | Borrow a refusal with its fix. |
| `exact_links_create`, generated `exact_links_*` | Own the engine's link selection and transfer it to session construction. |
| `exact_session_development_sites` | Install the compiler-generated development table for the delivered plan. |
| `exact_session_fixtures` | Install the separately reached in-process carrier from its bundled table. |
| `exact_session_drive`, `url` | Development driver: deliver fixture bytes through loader exchange tokens and read the engine's URL/test IDs/turn record. |
| `exact_revision_wrong_base`, `exact_snapshot_seed_base` | Development mutation: corrupt the base and demonstrate acceptance refuses a consumer that overlooks it. |

The parent result is `Int64`; its no-parent sentinel is `-1`, outside every wire
node ID. Zero and `UInt32.max` remain node IDs. Reading order for
text queries includes covered entries, while the accessibility order excludes them.
`exact_session_error` consumes a reported refusal and lends its bytes until the
next output, so a later quiet take cannot report it as a failed apply.

## Interface gaps and later passes

- Development bundles carry `SourceMap::development_table` beside the delivered
  plan. Launch installs it through `exact_session_development_sites`; the native check
  requires the exact public source path and byte range, without opening source files.
  Release bundles omit the table and its installation symbol.
- `Engine::refuse` now resumes a refused change with a whole snapshot; route-free
  opening and reopening `/` use the engine directly.
- Plans with declared HTTP sources select `transport/Carrier.swift` and its Rust
  boundary from their own archives. The core session names neither. URLSession receives engine-released
  work, cancels retired tasks and posts replies to the existing loader door on
  the engine queue. Its delegate admits at most 1,048,576 body bytes before each
  append, the session loader's bound. `body-ceiling` names an excess. Redirects
  are refused as `redirect-admission` until the engine can admit each hop
  (LLP 1172.000 E18). The transport keeps no application state.
  `cargo test -p exact-apple-tool --test carrier -- --ignored` compares it with
  scripted engine deliveries, records server requests and aborts, refuses six
  mutations and checks the unused transport costs hello zero device bytes.
  The byte check holds totals and every ledger group equal with both transport
  archives absent and present but unused for hello,
  and notes with the transport absent and selected, in the same working tree.
  `cargo test -p exact-apple-tool --test simulator notes_transport -- --ignored`
  drives eleven notes checkpoints and wrong-base recovery through loopback on
  its own simulator. Retired and duplicate arrivals are ignored by the carrier,
  so those checkpoints record `Ignored` without invoking the engine.
  Persistent cache, background transfer, upload progress, authentication
  challenges and clock/wake integration remain separate work.
- Pass 2 needs a native field adapter for value/selection, composition began,
  changed/completed/cancelled observations coalesced per platform turn, through
  the API's posted `Event::Observed` record and value arena.
  The Back gesture needs begin/cancel/complete observations, a disabled-input
  interval and the same completed `didShow` authority used by the bar.
  The interface supplies navigation completion/cancellation observations; the
  host must preserve each outlet's identity when reporting them.
- Sheets and scrolling beyond a native container need their platform adapters;
  unsupported presentations are refused before platform objects change.

`applier_rulings` includes generated overlap, wrapper depth, removal order and first-revision
paint dimensions. Four outlet shapes check both point presses and composite pixels. Three
curved-border shapes carry Chrome probes from `tests/paint-web.html`. Eight noninput-box
shapes preserve child traversal. Eight fill shapes compare first-revision and delayed paint
at moved frames, with plain and rounded backgrounds; no first-revision defect reproduces.
The opaque noninput boxes cover the underlying control's centre: their point presses must
refuse without a receipt; transparent boxes still allow the press. A seeded accepted press
must fail the same fixture check.
`applier_fix_seeds` restores each of the four fixed defects and sets first-revision paint
frames to zero. Every mutation must fail its corresponding comparison.

## Launch

`launchProxy` reads kernel process start to the target time of the first
post-commit display-link callback. It estimates a display opportunity; an
outside observation is needed to establish presentation. Simulator checks
report ten interleaved hello/reference pairs with medians, max-minus-min
spreads and paired differences. A device comparison must use the same boundary
for every app; a commit time, a predicted vsync and an observed presentation
are different boundaries.

The host's mark is `presentTargetUnix`: the `targetTimestamp` of the first
display-link callback after the first content commit, carried to the wall clock.
`processStartUnix` is the kernel's start of the process (`swift/Clock.c`) and
`launchProxyMs` the difference. They are compiled under `OBSERVATION`
(`swift/Observation.swift`), which the build defines for simulator products and for the
observed pair below; a notes development build compiles that file without the definition,
for its geometry helper. An app observed so and launched with `--tree <name>` writes the
three to `Documents/<name>` no sooner than its third display-link callback. The build
refuses any other device executable that holds the observer's log subsystem.

The tool builds device products (`prebuild device`, then `build device` with
`development`, `reference`, `core` or `core-seed`) and reads their bytes. They are
unsigned, and the tool signs and installs nothing on a phone. A phone reading of the core
product beside its seed is two commands with an attended step between them:

```sh
cargo run --quiet -p exact-apple-tool -- stage device core <directory>
cargo run --quiet -p exact-apple-tool -- launch device core <core-identifier> <core-seed-identifier>
```

The first links `core` and `core-seed` again for a device with the mark's report compiled in
(`swift/LaunchMark.swift`), as `org.exact.skeleton.hello-core-observed.release` and
`org.exact.skeleton.hello-core-seed-observed.release`, and puts the two unsigned bundles
in an empty or new directory outside every application bundle, as `core.app` and
`core-seed.app`. It creates each, refuses an entry already there by that name, and prints the
two names and their identifiers and never the directory. The shipping pair links none of it,
and the build refuses the report in any other executable, a simulator's included. A
person then signs and installs both bundles by the attended step, outside this tree; a
bundle keeps its product's name (`ExactObserved`) under whatever identifier it is signed.

The second launches them on the phone `EXACT_PHONE` names by its identifier, each with
`xcrun devicectl device process launch --terminate-existing --console`, whose documented
console waits until the app exits. Launched with `--launch-mark <launch>`, an observed app
arms its mark only after Hello's first revision is applied and not refused, with a label of
text in the window whose frame has an area and lies inside the window. It prints the mark as
one line at the first display-link callback after that content commit and ends itself, and a
launch that presented nothing ends with an error and no mark. The tool signals nothing
unless a launch outlasts its wait of 60 s; then it ends the local command. It reads both
streams of the console to their end, and takes exactly one mark that ends with its newline.
A launch that ends without a mark, with an error, or not at all is refused and is no sample.

A reading is one discarded pair of launches and ten retained ones (`tool/src/launch.rs`,
which the simulator's reading shares). The order alternates. Each launch's name holds a
number made fresh for the reading, and a mark that does not echo that name is refused; so
is a process that began before the last launch's mark, as warm, and a launch whose product
is the other one. The command prints the rounds, medians, max-minus-min spreads, paired
differences and the judgement, with the host's load average, which it reads first and does
not judge: a reading is meaningful on a quiet machine. It exits 1 if the core launches later
by more than the pairs scatter. A refusal names the command by its template and never by the
arguments it was given, and nothing printed holds the phone's identifier or its name.

On a wired iPhone SE (`iPhone12,8`), iOS 27.2.1, the first phone sitting ran the full
22-launch schedule (one discarded pair and ten alternating process-cold pairs) on the
observed pair (`core.app` 862,376 B, `core-seed.app` 4,060,440 B): every attached console
delivered its whole newline-terminated mark and exited cleanly with zero errors. The core
read 128.277 ms median (spread 21.315 ms) against 132.893 ms (spread 20.439 ms) on the
current-engine seed, a paired difference (core minus core-seed) of -3.176 ms median
(spread 37.316 ms; host load average 13.66 10.62 12.63), passing within scatter. Both
observed bundles were uninstalled afterward.

The physical readings below were taken with collectors and instrumented builds that this
tree does not hold. Their draw-grid prediction is the first display-grid instant strictly
after the first content draw, from the display link's timestamp and measured interval; no
host in this tree reports it. A trace must still establish whether a predicted frame
presented. Xcode's App Launch initial-frame phase is separate evidence: its installed
model ends that phase at the initial Core Animation commit.

On an iPhone Duo (iPhone19,4), iOS 27.1, one sitting retained fifteen
process-cold launches of each specimen in exact3, exact2, reference order.
Each specimen's first launch after install was discarded; every launch
followed ten seconds of rest. All reports in this acquisition agree: Low Power
Mode off, thermal nominal, battery full and level 100% throughout. Reports
from exact3 and reference bracket each retained exact2 launch. There are no
locked launches, missing-document retries or thermal discards in that block.

The attempted single App Launch recording covers those launches and reaches
its 18-minute time limit. Its host process does not finalize within the
twenty-minute bound after acquisition; termination returns exit 1. Export of
the saved bundle fails with `Document Missing Template Error`. Consequently
this block has predictions, no usable current App Launch witnesses or phases.

The authorized fallback without a recorder is attempted once. Its first five
observation reports have thermal state 2 and its sixth state 1; all report
Low Power Mode off and battery full at 100%. Each launch is discarded; the first five refusals rest sixty seconds.
The sixth ends the session, with zero fallback launches retained. No short
witness block is started after this condition stop. Nothing on the phone is
changed. All specimens are uninstalled and the dedicated prefix inventory
is empty. This pass retains fifteen per specimen but does not complete the
fallback or obtain a new phase comparison.

| Current fifteen-launch draw-grid prediction or pair | N | Median ms | Minimum ms | Spread ms |
| --- | --- | --- | --- | --- |
| exact2 hello | 15 | 88.800 | 80.600 | 40.100 |
| exact3 hello | 15 | 113.533 | 99.132 | 22.313 |
| UIKit reference | 15 | 106.958 | 97.152 | 95.422 |
| exact3 − exact2 | 15 | 22.909 | -10.606 | 45.055 |
| exact3 − reference | 15 | 7.709 | -79.041 | 97.408 |

The App Launch values below are the earlier three-launch block, retained
as historical evidence, not witnesses of the fifteen launches above. Its
interval is PID-resolved kernel first-thread creation to Initial Frame
Rendering end, with exec independently confirmed. The installed lifecycle
model ends that phase at the initial Core Animation commit.

| Prior App Launch reading or pair | N | Median ms | Minimum ms | Spread ms |
| --- | --- | --- | --- | --- |
| exact2 hello | 3 | 92.449 | 77.700 | 33.908 |
| exact3 hello | 3 | 106.159 | 100.650 | 5.592 |
| UIKit reference | 3 | 105.864 | 104.705 | 8.157 |
| exact3 − exact2 | 3 | 8.201 | -5.449 | 33.991 |
| exact3 − reference | 3 | 0.295 | -12.212 | 13.749 |

The phase table is likewise from the earlier block (three per specimen).
Repeated rows are summed within each process; spread is maximum minus minimum.
The creation interval and gaps are derived; other labels are exported rows.
A dash means no exported row, not zero cost. There is no separate dynamic
loading row, and medians of phases need not sum to the median total.

| Prior App Launch phase (N=3 per specimen) | exact2 median / spread ms | exact3 median / spread ms | UIKit median / spread ms |
| --- | --- | --- | --- |
| Process creation to first lifecycle row | 0.937 / 13.063 | 0.742 / 0.222 | 0.689 / 9.660 |
| Initializing - System Interface Initialization | 11.836 / 3.626 | 9.037 / 3.456 | 8.407 / 3.233 |
| Initializing - Static Runtime Initialization | 3.846 / 1.671 | 3.946 / 0.535 | 3.984 / 0.566 |
| Launching - UIKit Initialization | 15.845 / 2.690 | 71.120 / 2.389 | 76.439 / 1.586 |
| Launching - UIKit Scene Creation | 8.057 / 1.404 | 7.291 / 0.308 | 7.472 / 0.778 |
| Launching - didFinishLaunchingWithOptions() | 6.723 / 10.903 | — (no row) | — (no row) |
| Launching - sceneWillConnectTo() | 5.523 / 1.257 | 3.345 / 0.445 | 3.225 / 0.149 |
| Launching - sceneWillEnterForeground() | 0.001 / 0.001 | — (no row) | — (no row) |
| Launching - Initial Frame Rendering | 20.974 / 9.952 | 6.314 / 4.447 | 4.601 / 0.336 |
| Gaps between exported launch rows | 7.738 / 4.497 | 0.487 / 0.612 | 0.215 / 0.257 |

Exact2 remains faster than the reference in the fifteen-launch prediction
block: 88.800 versus 106.958 ms. Inspection of all three bundles finds scene
manifests in all three and no launch storyboard in any. Exact3 and reference
have identical plists: named scene configuration, explicit scene delegate,
empty `UILaunchScreen`, minimum iOS 16, hidden status bar and controller-based
status-bar appearance disabled. Exact2 uses a minimal scene manifest, an
unnamed configuration supplied by its delegate, a named launch-screen color,
minimum iOS 17 and neither status-bar override. There is no reference-only
scene manifest or storyboard. The inspection does not establish a time cost
for these differences; no specimen configuration is changed.

Before drawing, exact2 records constructor facts and starts declared preloads,
creates its session and host hooks in `didFinishLaunching`, creates its window
and view during scene connection, then boots the baked plan and applies its
first tree at layout. Exact3 creates the window, reads `hello.plan`, boots
and lays out its Rust session and applies its snapshot. The reference follows
the same window path and creates and sizes one UIKit label. Exact2 implements
`didFinishLaunching` and `sceneWillEnterForeground`; the other two do not,
so absent trace rows do not imply zero work. The earlier three witnesses put
UIKit initialization at 15.845 / 71.120 / 76.439 ms for exact2 / exact3 /
reference and initial frame rendering at 20.974 / 6.314 / 4.601 ms. These older
rows locate a difference but cannot attribute the fifteen-launch result.

Exact2's constructor suppresses its metrics when `ActivePrewarm=1`; every
retained log is unsuppressed, so prewarming does not explain its advantage.
All thirty retained exact3 and reference documents report the same variable
absent after the first frame; those later samples do not establish its
constructor-time value. The remaining UIKit initialization difference and
the reference's slow launches remain unexplained by this inspection.

The earlier nine draw-grid predictions agree with their witnesses within
one sampled display interval (16.668 ms), largest absolute gap 10.948 ms.
There is no witness-agreement result for the new fifteen-launch block. The
original later callback targets remain unqualified.

| Signed installed payload | Executable bytes | Bundle bytes |
| --- | --- | --- |
| exact2 hello | 17,796,608 | 17,862,145 |
| exact3 hello | 3,864,816 | 3,890,636 |
| UIKit reference | 154,064 | 179,240 |

These are logical sizes of signed payloads accepted by installation,
measured before transfer and confirmed by installed-app inventory, not device
filesystem readback or physical allocation. Exact2 source is
`297d181c32a3020c93136d333e4f4c2b5d1f54e7`; exact3 observation source is
`0bc56d9`. Its observation-only prewarm field preserves ordinary size bytes.

This reading establishes fifteen valid draw-grid predictions per specimen
in one nominal sitting, including paired differences and the slow reference
launches. It supplies no new App Launch lifecycle timing or observed displayed
frame. The earlier trace ends at an initial content commit; neither it nor
the prediction establishes physical presentation, L2 content timing, causal
configuration cost, oldest-device performance or field performance.

### Configuration experiment, partial

The fifteen-launch reading above is unchanged. A subsequent sitting starts only
after discarded reference observations, two minutes apart, report thermal
state 1 then nominal. Low Power Mode is off and the battery full at 100%.
Control A and full-configuration B have distinct dedicated bundle identifiers.
Both use the reference's screen and observation sources. B substitutes the
minimum iOS 17 target and plist value, named launch-screen colour and asset,
minimal scene manifest with an unnamed delegate-supplied configuration, absent
status-bar overrides, and a delegate implementing `didFinishLaunching`.

The first acquisition retains two nominal interleaved launches per specimen,
with each first launch discarded and ten seconds of rest before every launch.
Its three-minute App Launch recording exceeds a four-minute finalization
bound; termination leaves a bundle that fails export with
`Document Missing Template Error`. These two-launch predictions have no phases.
One retry uses an 85-second recording and a ten-minute finalization bound.
Three thermal-state-1 setup launches are discarded with sixty-second rests;
the next setup round is nominal and discarded. Its first recorded round stops
before exact3 because a specimen PID was not recorded as started by the
adapter. The adapter refuses to terminate it. No further acquisition follows.
All specimens are uninstalled and the dedicated prefix inventory is empty.

The short retry recording finalizes and exports. A, exact2 and B supply one
partial-round witness each; A and B agree on conditions around exact2. Exact3
has no current witness. Five retained witnesses per variant were required;
this experiment is incomplete. Values below are the single observed values,
also their N=1 medians; no spread is established. Total is PID-resolved first
thread creation to initial content commit, with exec independently checked.

| Partial App Launch phase, ms | A (N=1) | B (N=1) | exact2 (N=1) | exact3 (N=0) |
| --- | ---: | ---: | ---: | ---: |
| Process creation to first lifecycle row | 0.668 | 0.556 | 0.914 | — |
| Initializing - System Interface Initialization | 7.499 | 6.675 | 10.978 | — |
| Initializing - Static Runtime Initialization | 4.477 | 4.129 | 4.293 | — |
| Launching - UIKit Initialization | 71.730 | 74.121 | 15.410 | — |
| Launching - UIKit Scene Creation | 6.865 | 6.357 | 7.406 | — |
| Launching - didFinishLaunchingWithOptions() | — | 0.000 | 6.834 | — |
| Launching - sceneWillConnectTo() | 3.150 | 3.223 | 5.469 | — |
| Launching - sceneWillEnterForeground() | — | — | 0.001 | — |
| Launching - Initial Frame Rendering | 4.199 | 4.142 | 19.877 | — |
| Gaps between exported launch rows | 0.190 | 0.198 | 6.936 | — |
| Total | 98.778 | 99.402 | 78.117 | — |

The cause is not established by the required experiment. In this partial
witness B remains 58.711 ms above exact2 in UIKit initialization, so all five
configuration groups together do not remove that launch's gap. Main-thread
samples resolve through the thread table and are restricted to each PID's
UIKit interval. A has six consecutive 10 ms samples under the accessibility
settings loader from 13.289 to 63.289 ms; B likewise from 15.900 to 65.900 ms.
Both enter dyld beneath `GuidedAccessManager`'s client-bundle loading. Exact2
has one brief sampled accessibility-loader stack and no sampled dyld bundle
loading in its 15.410 ms UIKit interval. It still performs accessibility work;
absence of a sample does not prove absence of a call. Exact2's executable
directly links SafariServices and A/B do not. Eager loading of that dependency
closure is a candidate explanation, rather than the constructor or declared
preloads being established as the cause. The profile's configured period is
10 ms despite a requested 1 ms; sample weights are not measured durations.
No single-difference bisection, link counterfactual or exact3 before/after
reading is completed. Exact3's regular and observation configuration is unchanged.

### Direct-link experiment

With nominal thermal reports, Low Power Mode off and battery full at 100%,
three retained rounds per variant use one 85-second App Launch recording each,
exported before the next round. Launch order is A, exact2, variant; first
launches after installation are discarded and every launch rests ten seconds.
C force-links all 22 direct dependencies present in exact2 and absent in A,
verified with `otool -L`. Halving to D (11), E (5) and F (2) preserves the saving:
SafariServices and ImageIO together remove the UIKit-initialization gap. Their
individual necessity is unresolved. `-needed_framework` retains each load
command; they use 96 and 80 header bytes, with zero added file bytes in the
154,048-byte signed reference executable. Exact3 is unchanged; the proposed
links fit its current header padding, but its resulting size and launch remain
unmeasured. These attached development traces cannot establish whether the
accessibility bundle loads without developer tools: a detached Home Screen
launch with persisted loaded-image observations, then retrieval, would test
that. All rounds are nominal, all exports succeed, and every prefix inventory
is empty after uninstall. Below, each cell lists the three retained launches
in order; total ends at initial content commit, not physical presentation.

| Session (added links) | Bundle | UIKit initialization, ms | Total, ms |
| --- | --- | --- | --- |
| C (22) | A | 73.129, 74.691, 77.631 | 101.115, 108.796, 115.061 |
| C (22) | exact2 | 25.514, 14.559, 14.296 | 113.719, 88.346, 88.826 |
| C (22) | C | 19.345, 16.972, 17.068 | 54.459, 58.438, 60.588 |
| D (11) | A | 73.928, 73.960, 78.255 | 103.150, 110.645, 115.144 |
| D (11) | exact2 | 15.082, 16.409, 14.720 | 77.023, 105.335, 87.754 |
| D (11) | D | 17.662, 17.245, 16.498 | 51.430, 62.560, 61.168 |
| E (5) | A | 70.019, 73.988, 77.036 | 97.720, 112.189, 113.925 |
| E (5) | exact2 | 18.261, 18.624, 15.135 | 82.343, 109.896, 89.968 |
| E (5) | E | 20.981, 16.606, 17.227 | 55.283, 59.967, 61.045 |
| F (2) | A | 74.064, 75.556, 75.835 | 101.457, 112.467, 112.842 |
| F (2) | exact2 | 15.806, 18.353, 15.204 | 79.239, 108.103, 92.294 |
| F (2) | F | 19.405, 18.248, 19.727 | 54.040, 59.880, 53.351 |

### Individual links

Three retained A/F/G/H rounds, first launches discarded, ten-second rests and
one exported 85-second recording per round isolate the links at nominal thermal
state, Low Power Mode off and full battery at 100%. SafariServices alone (G)
matches the pair (F); ImageIO alone (H) does not. SafariServices is sufficient
and necessary among these two candidates, with zero added signed reference file
bytes. System load commands and the pass 6 dyld stacks do not isolate a smaller
sufficient library in SafariServices' dependency closure.

| Bundle | N | UIKit by launch, ms | Total by launch, ms | Median UIKit / total, ms |
| --- | ---: | --- | --- | --- |
| A | 3 | 72.315, 71.797, 120.985 | 99.117, 110.955, 153.899 | 72.315 / 110.955 |
| F | 3 | 19.190, 17.758, 20.141 | 53.170, 62.790, 65.731 | 19.190 / 62.790 |
| G | 3 | 19.227, 17.273, 18.385 | 52.855, 61.656, 63.087 | 18.385 / 61.656 |
| H | 3 | 74.957, 71.094, 77.408 | 114.317, 99.303, 113.899 | 74.957 / 113.899 |

### Hello with the sufficient link

X and Y use identical hello sources; Y adds only a force-retained SafariServices
load command, verified with otool -L. Three retained X/Y/A rounds use the same
conditions, first-launch discard, ten-second rests and exported short
recordings. Signed executables without the temporary stamp are 3,864,816 /
3,864,816 bytes; delta +0. The table lists stamped test products. The file clock
reads up to 17.345 ms later than App Launch across nine witnessed launches,
exceeding the 10 ms agreement limit; the external lifecycle witness is
authoritative.

| Bundle | N | UIKit by launch, ms | Total by launch, ms | Median UIKit / total, ms | Signed executable bytes |
| --- | ---: | --- | --- | --- | ---: |
| X | 3 | 71.569, 77.116, 77.704 | 101.900, 120.510, 115.456 | 77.116 / 115.456 | 3,865,296 |
| Y | 3 | 18.982, 17.973, 18.407 | 57.723, 73.589, 67.538 | 18.407 / 67.538 | 3,865,296 |
| A | 3 | 73.213, 75.673, 90.774 | 102.185, 116.007, 122.048 | 75.673 / 116.007 | 154,544 |

### Launches without recording

Ten retained A/F/X/Y rounds use identical stamped products, ten-second rests and
first-launch discards, with no lane-started recorder or debugger. Conditions
stay nominal, Low Power Mode off and battery full. Paired medians are F - A
-44.203 ms and Y - X -43.894 ms (N=10). A devicectl launch is still not a Home
Screen tap. These later after-commit marks establish no presentation time or
benefit across nearly every app. One partial attempt refused an unowned process
and cleaned up; the full retry supplies these readings. All specimens are
uninstalled, the inventory is empty, and build.rs and device.rs are unchanged.

| Bundle | N | After-commit marks in round order, ms | Median, ms | Minimum, ms | Spread, ms |
| --- | ---: | --- | ---: | ---: | ---: |
| A | 10 | 101.622, 103.920, 107.090, 99.922, 100.740, 112.912, 98.295, 100.652, 97.799, 99.724 | 100.696 | 97.799 | 15.113 |
| F | 10 | 57.333, 59.176, 60.471, 55.763, 58.582, 65.455, 54.998, 56.405, 64.709, 55.869 | 57.958 | 54.998 | 10.457 |
| X | 10 | 104.382, 102.530, 151.637, 100.401, 116.323, 101.645, 97.092, 100.719, 101.877, 103.869 | 102.203 | 97.092 | 54.545 |
| Y | 10 | 58.610, 65.159, 54.942, 59.798, 67.541, 58.550, 58.307, 54.883, 57.184, 61.656 | 58.580 | 54.883 | 12.658 |


### Why linking SafariServices helps

On an iPhone Duo (iPhone19,4), iOS 27.1, UIKit’s AccessibilitySettingsLoader
and Guided Access client-bundle loads activate 437 delayed images; Foundation
then resolves their framework paths and discovers classes. Early direct
`dlopen` also saves time, while early `NSBundle` loading restores the cost.
Five fresh Home Screen launches per app save 37.130 ms paired (A/G medians
94.857/57.417 ms), beside 39.700 ms in the earlier development controls
and 45.419 ms in five new pairs taken after retrieval.
Both paths have the same main/commit image counts: A 650/1,093, G 1,251/1,257,
with both accessibility bundles loaded at commit. One resumed prewarmed
process per app is excluded. The link costs zero executable file bytes,
about 2–3 ms before main and no measured added physical footprint in the
controls; three hello pairs save 40.251 ms. MessageUI is the smallest of eight
tested roots within a 10 ms tolerance of SafariServices, without proving a
minimum. The iOS build now retains SafariServices by default, provisionally
qualified by this OS and policy reading. The client load is conditional on
Guided Access policy and bundle identity. Other OS versions, a policy-disabled
phone and the smallest sufficient link remain unmeasured.
[LLP 1177.013](../llp/1177.013-why-linking-safariservices-shortens-uikits-start.research.md)
records the caller chain, Home Screen and control totals, memory and limits.

After its existing framework arguments, `xcrun swiftc` receives
`-Xlinker -needed_framework -Xlinker SafariServices`. The linker retains the
load command without a symbol reference. No app source changes. Other Apple
platforms receive no change because the reading is an iPhone's; this tool
currently builds only iOS device and simulator products.

An app opts out in `app.json` with `"apple": {"launchLink": false}`. Missing
`apple` or `launchLink` means true. The build reads the manifest beside the
Contract source through `Manifest::read`, including its resolved-manifest
precedence; the resident source copy carries the same field. The Apple schema
is `apple/app.schema.json`. A non-boolean refuses before SDK work with
`apple.launchLink must be true or false; use false to opt out`.
An app may opt out because it links nothing of the browser's and wants its
executable to say so, because of a platform policy, or because an OS changed.

`cargo test -p exact-apple-tool --test carrier launch_link_products -- --ignored --nocapture`
is part of the existing hourly carrier unit. Without a phone it links release
hello and notes for device and simulator, reads load commands with
`xcrun otool -L`, checks the default and explicit true, and checks the opt-out.
It requires `LC_UUID` (`xcrun otool -l`) in all four, since dyld refuses to
launch an executable without it.
All four products add exactly 96 load-command bytes and zero executable file
bytes: alignment absorbs the command. Device hello remains 4,201,072 bytes;
notes 4,587,800; simulator hello 4,197,472; notes 4,600,640. Opted-out products
were byte-identical to the pre-change products on the same toolchain. The
device ledger and total ceilings remain unchanged for that reason.
The check retains omitted-default, ignored-opt-out, UUID-free and one-byte-growth
mutations, all refused through the same executable observations. Manifest
validation and the existing one-byte device ceiling seeds block in the host suite.

The paired phone reading is recorded in `apple/launch-link.toml`, alongside
this launch registry. On iPhone Duo (iPhone19,4), iOS 27.1, five fresh alternating
Home Screen pairs read unlinked/linked median in-process totals of
94.857/57.417 ms, with 37.130 ms median paired saving. Images at main → first
commit are 650 → 1,093 unlinked and 1,251 → 1,257 linked. Reading 9 records
ten tool launches each of exact3 hello with the default link and opted out,
exact2 hello, and the UIKit reference with and without the link. On their shared
display-grid estimator, exact3 hello is 24.739 ms ahead of exact2 paired; the
opt-out is 37.445 ms behind the default. These are observation links; exact2
is re-signed, not rebuilt, and neither the estimator nor the commit witness
proves physical presentation. The unmodified release lacked `LC_UUID` and
dyld refused it. With `-no_uuid` removed at `da21f726`, unmodified hello and
notes releases each launch three times out of three and remain running for
five seconds; this confirmation supplies no timing. On every new OS version
or device, re-read otherwise identical linked/unlinked products under
the same conditions, retaining pre-main time, both accessibility bundle flags,
main/commit images and physical footprint. Withdraw the default if the median
paired saving is under 15 ms, linked first-commit images grow more than 5% over
1,257 without a recorded reason, or the byte or memory cost changes. A smaller
UIKit phase alone never qualifies it. The tree has no device-reading expiry or
awaited-reading form; this rule also sits beside the linker argument.

## Session-held iOS host

The resident command registers `ios` beside `web`, using the app its session was
started with. `exact_session_ios::Ios::launch(session, app, root)` accepts an app
directory inside or outside the repository. The resident build uses the shared
source builder and derives its bundle identifier as
`org.exact.skeleton.<app.id>.development.<session>` from the resolved manifest.
Different manifest ids remain separate installs even with the same session suffix.
The source snapshot may omit `app.forma`; its host refuses a token edit with
`set-token <name>: app.forma` and the fix to add that file beside `app.contract`.
The session's earlier token check still returns a generic missing-file error
before reaching this host refusal; its named add-file fix remains to be added.
The listener owns request delivery through the session's records. It reads UIKit's text tree, delivers
inputs through the controls and navigation controller, and reports the engine's
revision numbers. A separate witness file counts control callbacks, editing
changes and completed native pops; the conformance check reads it independently
of the socket answers. The engine first opens when its first Open record arrives.

The routed external fixture shows “Outside resident” without a design file, and
notes shows “Groceries” and “Ideas” after the session supplies its declared reply.
Hello opens through the resident iOS host without navigation sources.
`session/tests/handles_ios.rs` checks blocking and handle-based opens of hello
and notes, including warm launch stages and simulator lease contention.

The resident Caltrain checks exercise the board through its app-source
carrier. See `session/ios/src/caltrain_tests.rs` for the home screen and
the carrier startup count for Hello.

`cargo test -p exact-session-ios --lib resident_apps_and_three_launcher_seeds -- --ignored --nocapture`
checks all three sources through the host's records and reads UIKit's text.
The companion `resident_routed_fixture_and_three_launcher_seeds` checks the
external fixture and notes through their routed hosts;
its launchers substitute notes, require a design file, or reuse one manifest id.
Release hello and notes bundles are byte-identical before and after this change:
4,201,072/4,202,826 and 4,587,800/4,593,641 executable/bundle bytes respectively.

`cargo test -p exact-session-ios --test cli -- --ignored --test-threads=1`
runs the shared notes command walk and an occupied-socket launch refusal on
created-and-deleted simulators. The operation table has no `close` verb yet.
The check records that refusal and verifies `exact_session::close` removes the
device, lease and socket. A failing check also closes the session it started.

Two runs through the built command on notes measured the first `exact open ios /`:

| Cache | Build | Device creation and boot | Install | Launch and connect | First Open |
|---|---:|---:|---:|---:|---:|
| Empty Rust and Swift caches | 80.156 s | 13.694 s | 1.289 s | 0.782 s | 95.954 s |
| Warm caches | 3.894 s | 13.655 s | 1.344 s | 0.671 s | 19.585 s |

Each run creates its own device and deletes it at close. Cargo already reuses
its archive by inputs; Swift still compiles on every launch. Reusing that build
requires a key covering the SDK, plan, selected archives and Swift sources.
Keeping a device between sessions requires an explicit lease holder and expiry.
Neither cache nor device pooling is added here. The host-only build reading adds
154,784 development executable bytes and 155,952 development bundle bytes, with
unchanged device release totals and no new release code group.

## Token edits on the resident host

`session/ios/src/edit.rs` prepares a token edit against the active bundle.
When the live host applies the publication, the session records the revision,
input and journal position so it can restore the edit during replay. Otherwise
the session builds a replacement product and replays the journal. The answer
distinguishes `Kept` from `Replayed`.

`Style` reads a UILabel, UITextField or UIButton label's resolved UIColor in
that object's current traits and normalises it to `#rrggbbaa`. A separate read
of the object at answer time refuses a scene-derived answer when UIKit differs.
The listener and colour reader are selected only by the resident development
link; release has no new code or bytes.

`cargo test -p exact-session-ios --lib token_product_round_trip_and_three_seeds -- --ignored`
checks the live Notes edit against an independent rebuild, including UIKit
colours, state retention and refusals. The CLI readback is in
`session/ios/tests/cli.rs` (`notes_cli_token_colour`).

The launch-link pass removes duplicate source resolution and records the validated
manifest choice and retained linker argument within a 4,092-line Apple ceiling
(previously 4,071). The byte-building carrier checks hold a file lock so hourly
checks cannot overwrite one another’s products.
