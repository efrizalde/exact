# What the beta does not do

This list binds as [`RULES.md`](RULES.md) does. It comes from
[LLP 1207](../llp/1207-refocusing-exact3-around-shipped-apps.rfc.md) (as amended 2026-12-04),
[LLP 1208](../llp/1208-ibex3-and-the-three-language-data-layer.rfc.md), and
[LLP 1209](../llp/1209-substantive-apps-production-program.rfc.md), which say why each line is
here.

The beta is done when a machine without `rustc` installs the versioned `exact` toolchain, builds and
verifies two real apps for the web, iOS and Android, and delivers a signed update and a rollback to
physical devices (LLP 1207 D5). The two apps are the shop benchmark and an authenticated, offline
Notes app with TypeScript logic (on `ibex3`), a declared collection (on Exact's store) and device
packages (D1, D3, D4). Two in-tree games on the same three platforms are held to the same bar, while
continuing game capability work in parallel (D9).

Anything those apps and games do not need is deferred, whether or not it is listed below.

## Adding scope

A change that takes a line off this list, or builds what a line defers, says in its commit message
which of these it is:

- **A trade.** It names the line of work that moves behind it.
- **A waiver.** The owner of the project waives the trade, and the message says so.

Without one of the two, a reviewer refuses the change.

## Platforms

- **watchOS and tvOS app hosts.** They follow the beta. Keep shared code compiling
  where it compiles today. The owner waiver of 2026-12-13 permits only the
  watchOS counter and tvOS scorekeeper to use the shared runtime without a shipping app,
  plus their focused checks. Other work and checks specific to these hosts remain deferred.
  The macOS and Windows waivers below cover staged app-host work.
- **Linux desktop alpha.** An owner waiver on 2026-12-14 admits staged Linux desktop
  work and its focused checks. The first target is Ubuntu x86-64 with `apps/notes`
  ([LLP 1231 §5](../llp/1231-linux-host-on-the-flipper-one-panel.rfc.md)).
  LLP 1231.000 requires authoring and installation away from the build tree. The beta release criteria
  stay unchanged. Full desktop qualification still follows LLP 1209.010 D3.
- **Direct3D 12.** Games reach Metal, Vulkan and the web's command ring first (D9). Last commit
  holding the retired `gpu/d3d12` code: `9b7ab6c51`.
- **Android controls drawn or native beyond the settled set.** Text input, system dialogs, sheets,
  pickers, `WebView`, haptics, predictive back, dynamic colour and scroll physics are native; boxes,
  text, lists and painted visuals are drawn. Each remaining control is decided by measurement on a
  current and an older phone (LLP 1207 section 5, Q2), not before.

## Substrates

- **A second shipping UI engine.** One `Engine` implementation ships. Exact 3 ships `engine/core`
  (LLP 1190) and its coupled `layout/`/`text/` solvers (LLP 1186) as that single engine (LLP 1207
  D2, Q1). `engine/interim`, `engine/calls`, `engine/images` (last commit: `3b1af2b9c~1`),
  copied `runner/` (`exact-runner`, last commit: `2f5908b85~1`, LLP 1230), vendored
  `vendor/taffy/` (last commit: `5c8282d74~1`), legacy `engine/host/` (`f12195262~1`),
  standalone `svg-filter/` (`b29c9c664~1`), standalone `textflow/` (`5421b1b9a~1`), and
  unshipped `scene/focus/` (`6bba7da87~1`) are retired. `kernel/` holds schema, style and
  table data. See `vector/tests/convergence_boundaries.rs` for the boundary checks.
- **A second shipping Web host.** `web/` (`exact-static-web`) is the single shipping Web compiler
  and runtime (`LLP 1241`). Last commit holding the retired copied exact2 web stack (`host/web-js/`,
  `host/web/`, `host/web-capabilities/`, `markdown/editor/`, and exact2-only `tools/browser/`
  scripts): `8f99fc310` (shared `web/serve/`, `web/motion/`, `store/collection-host/typed-slab.js`,
  `modules/web/`, and `tools/browser/` browser/schema/test helpers remain).
- **Further investment in Thin Hermes** (`js/hermes`, `js/hermes-sys`, `tools/hermes-thin`). Retired
  in favor of `ibex3` behind `js/api` (LLP 1207 D3, LLP 1208).
- **The earlier custom JavaScript prototype** (`js/vm`, `js/builtins`, LLP 1189) and W3 interim
  QuickJS-NG runtime (`js/runtime`). Retired in favor of `ibex3` (D3). Last commit holding the
  retired `js/` VM prototype and `js/runtime` code: `7970ef605`.
- **A new unlinked speculative crate** outside the committed shipping paths (`engine/core` +
  `layout/`, `ibex3` + `TypedSlab`, Exact's store, and `game/` + `gpu/`). Last commit holding the
  retired copied `data/` (`exact-data`) composer crate and unused `secrets/broker` feature:
  `72d12feec` (live `data/crypto/`, `data/actor-api/`, `data/seam/`, and `data/storage.d.ts` remain).
- **SQLite in an app.** `store/sqlite` is the yardstick Exact's store is measured against and an arm
  of the power-cut rig. No app links it (D4). Exact's own store at SQLite-comparable binary size
  (~800–880 KB) is accepted without a separate beta size-cut track. Last commit holding the retired
  unlinked `store/raw-sqlite` crate: `72d12feec`.
- **Sync server expansion** (`sync/`), until an in-tree app uses a collection end to end on a phone
  (D4). Last commit holding the retired `sync/` code: `93d82574383cf89da8879e1b4608c3a7ebb53dd3`.
- **Secondary orders and counted prefixes in the collection engine.** `store/collection` holds one
  order per collection and is not a many-index query engine (LLP 1203 D1; D4). Last commit holding
  the retired `store/collection-slice` code: `0338d41869ead72d036025a7b58f351528f6e558`.
- **Rekey on confirmation.** Keys are drawn on the client, so server-assigned rekeying and alias
  maps are not needed (LLP 1203.000; D4). Last commit holding the retired `store/collection-slice`
  code: `0338d41869ead72d036025a7b58f351528f6e558`.
- **The resident bound and its overflowed state.** No beta app consumes a bounded resident
  collection snapshot or its `Overflowed` state (D4). Last commit holding the retired
  `store/collection-slice` code: `0338d41869ead72d036025a7b58f351528f6e558`.
- **Stateful `explore/` JS-heap checkpointing.** `LLP 1192` actor schedules remain on the hostless
  door explorer + `store/faults` (LLP 1208 D3).
- **Certified `.ibx.ts` native C11 leaves and Rust-to-`.ibx.ts` crate migrations.** First-party Rust
  crates stay pure Rust, and any `.ibx.ts` native leaf proposal waits until after Beta and
  `LLP 1208` S2 under a consumer-backed Spec (`LLP 1208.000` D1–D3).
- **Live replacement of app Rust data crates** (`LLP 1029.000`, superseded by `LLP 1229`). Ordinary
  app iteration uses Contract and TypeScript (`ibex3`); optional custom app Rust crates iterate via
  hostless `cargo test` and incremental rebuilds, and in-process native `dylib` patching is not
  built. Whole-instance save-carrying reload for Rust games remains on the game track (`LLP 1183.009`, `LLP 1229`).

## Authoring and verification

- **Verification-only syntax in ordinary app source** (`Id<T, carrier>`, `parseId`, `formatId`;
  LLP 1196). It stays opt-in until real apps show it earns its place (D6).
- **A second primary authoring surface.** Contract is the primary surface (LLP 1207 D6).
- **New proof layers.** Lean proofs of asynchronous behaviour (LLP 1172.024 step 6), the
  multi-executor spine of LLP 1201 over engines that do not ship, and properties that only an
  unlinked substrate reads wait until every seeded real-world defect class fails closed on the
  shipped paths (D7).

## Packages

- **More than the beta's packages.** The beta ships the locked 13 consumer-derived packages
  ([LLP 1209.003](../llp/1209.003-beta-packages-lifecycle-and-external-distribution.rfc.md) D1,
  amending LLP 1207 D5), each qualified on the web, iOS and Android on a device (or an explicit
  schema-declared refusal on the web). Any additional beta package requires a recorded trade or
  waiver. A package directory that is a schema and a reducer double with no native code is not a
  package. Last commit holding the 49 retired schema-only stub package directories: `700ac3ab9`.

## Recorded beta waivers (2026-12-04, amended 2026-12-18)

- **Routed cookie sessions and persisted drafts** (LLP 1172.009 E5, E15).
  Granted on 2026-12-18 under the owner's delegation for this backlog run,
  pending the owner's ratification. Refuse `persist` on routed web pages
  with an account operation until restoration can prove that the draft
  belongs to the confirmed login. A draft can contain a private reply.

- **Mutation failure handlers** (LLP 1217.000 D4, LLP 1172.013 E11), granted 2026-12-18 under the owner's delegation, pending ratification.
  The waiver covers only `on failed(e)` on mutations. Answers keep `then`.
  Cancellation arms and sending the same mutation from its handler remain deferred.

- **Live decimal numbers on the web** (LLP 1172.011 E1 and E10). Granted
  on 2026-12-18 under the owner's delegation for the backlog run, pending
  the owner's ratification. A changing value may use `formatNumber(n, "decimal")`
  in the default `en-US` locale. Explicit fraction digits, other styles and
  other format locales remain deferred for live calls.

- **Manual iOS update checks** (LLP 1207 D8, LLP 1172.014 E8), granted 2026-12-18 under the owner's delegation, pending ratification.
  The food log settings screen can call `deliveryCheck()` when the app
  links signed delivery. It reads the result through `exactDelivery()`.
  The host keeps the installed origin and the next-launch policy.

- **Request counts and header presence in authored tests** (LLP 1172.025.000 §1.1). Granted on
  2026-12-18 under the owner's delegation for the backlog run, pending the
  owner's ratification. A hostless test may count HTTP requests by URL
  prefix and optional method from its first launch and check for a header
  name on the last match. The waiver covers only these assertions in the
  test syntax and driver. Header values remain inaccessible.

- **Fixed card insets in inset-grouped lists** (LLP 1245.000 S3 and LLP 1263.004 D6),
  granted 2026-12-18 under the owner's delegation, pending ratification.
  The two-column meal editor in the interactions guide uses a literal
  `cardInset` to keep rounded cards within the panel’s own margins. Automatic
  insets remain the default.

- **Accessible names in hostless tests** (LLP 1172.025.000 §1.3). Granted on
  2026-12-18 under the owner's delegation for the backlog run, pending the
  owner's ratification. `expect name` may check the accessible name of a
  control by test ID in the hostless scene. The check adds no app code.

- **Stored settings in authored tests** (LLP 1172.025.000 §1.1). Granted on
  2026-12-18 under the owner's delegation for the backlog run, pending the
  owner's ratification. A hostless test may supply a declared root `persist`
  setting before its first launch to reproduce a value the app can no
  longer write. The waiver covers only the test driver and its syntax.

- **Press click counts on web and AppKit** (LLP 1190 C10, LLP 1252 D3).
  Granted on 2026-12-18 under the owner’s delegation for the backlog run,
  pending the owner’s ratification. Expose numeric `MouseEvent.detail` on
  `press`. Refuse reads on UIKit and Android until they can distinguish
  pointer clicks from keyboard and assistive activation.

- **Beta Notes voice notes on the web** (LLP 1209.003 D1, LLP 1172.008.000 §3.5).
  Granted on 2026-12-18 under the owner's delegation for the backlog run,
  pending the owner's ratification. An app-owned web provider may read,
  retry and discard a finished `@exact/media` recording through the
  session's temporary app files. Speech recognition and persistent storage
  remain outside this waiver.

- **App-owned native modules** (owner waiver 2026-12-14, LLP 1172.008.003).
  Shop item lookup may use app-local packages on web, iOS and Android.
  Qualify macOS independently. Keep the thirteen standard packages locked
  and require separate service and view evidence on each app host.

- **Native Windows app host and its checks** ([LLP 1197](../llp/1197-the-windows-host-in-exact3.rfc.md),
  owner waiver 2026-12-14 under LLP 1207 D8). The runner team may build and verify
  Windows in stages beyond the Win32 tally. Start with `apps/hello` and the tally on
  the shared CPU painter. Keep the hardware measurements and W1–W4 qualification
  requirements. The beta platforms and release criteria stay unchanged. Direct3D 12
  remains deferred.

- **Optional layout pan cancellation** (owner waiver, LLP 1215.003 D1). A sheet can restore its
  last settled position when a recognized layout drag is interrupted.

- **Web editor controls** (owner waiver, LLP 1172.011). The web host may draw authored keyboard
  outlines on native checkboxes, ranges and selects, position opt-in tooltips on resize and
  dispatch opt-in shortcuts for collapsed toolbars.
- **Late web game mounts** (owner waiver, LLP 1183.011 B4). A mounted surface may wait for
  its separately built, devices-enabled game. The declared app-local manifest and
  content-addressed publication still govern every file it loads.
- **Sandboxed web previews** (owner waiver, LLP 1241). Editors may embed separately hosted
  preview documents and receive readiness messages from the current document in each frame.

- **Runtime-directed Vulkan creation and borrowed presentation** (owner waiver,
  LLP 1187.003). Each operation is a separate opt-in for the external OpenXR
  host. Exact owns the device and queue, and the host owns the presentation images.

- **UIKit transition choices** (LLP 1207 D8, LLP 1172.012 E1), granted 2026-12-18 under the owner's delegation, pending ratification.
  The food-log voice control fixture selects a duration and easing for each
  property or disables playback with `none`. Active lists share the same
  properties and delays. Adding or removing properties stays deferred.

- **UIKit press haptics and foreground blur** (owner waiver, LLP 1172.012).
  The diary port may request feedback at touch-down and blur the contents of a
  view. Ship press haptics first. Each capability is selected by the app.

- **UIKit length aliases in Forma** (LLP 1190), granted 2026-12-18 under the owner's delegation, pending ratification.
  A length token may name one base length without axes, conditions or a role
  override. The app's definition takes precedence over the host scale.
  Expressions over base lengths remain deferred.

- **Native Contract rotation and layout transitions** (owner waiver 2026-12-13,
  LLP 1172.012 E1 and E4). The diary port uses rotation at eight sites and layout
  transitions at nine. Implement rotation first. Each host admits the declarations
  it presents.

- **Opt-in two-finger input for games in a UIKit world** (owner waiver 2026-12-13,
  LLP 1225.004). A player can steer with one thumb and press or release a game
  action with the other on the same surface. The waiver covers the stock UIKit
  host, the fixed-tick input stream, recording and replay, and cancellation when
  the scene loses focus. Games select this per world. The default is one primary
  pointer. UIKit object identities stay on the device.

- **Declared web SSE and selected Markdown replies** (2026-12-13, LLP 1016.000 and
  LLP 1264.002 D4). The project owner pulled declared streaming HTTP into beta.
  Keep ordinary app output unchanged. General actor streaming, WebSocket, CRDTs
  and rich-text editing keep their prior milestones.


- **Minimal release fault capture and offline sidecar symbolication**
  ([LLP 1209.004](../llp/1209.004-fault-capture-symbolication-and-telemetry.rfc.md) D1): one
  optional `P9` fault-capture link unit plus `exact symbolicate` over build-time release symbol
  archives (0 B when unconfigured).
- **Table-generated beta editor basics**
  ([LLP 1209.009](../llp/1209.009-authoring-ergonomics-and-ide-tooling.rfc.md) D3): compiler-table
  syntax grammar (`P11`/`P15`), `exact fmt`, and save-time `exact check --json` diagnostics. Full
  `exact lsp` remains deferred until after LLP 1207 D6 settles.
- **Reactive documents, server-driven screens, and streamed widgets**
  ([LLP 1210](../llp/1210-server-driven-ui-and-streamed-widgets.research.md),
  [LLP 1210.000](../llp/1210.000-reactive-documents-and-streamed-widgets.rfc.md) D1–D7; owner
  waiver 2026-12-06): staged `P9` opt-in slices (`S0`–`S5`) for `FirstParty` (`X3RS`) server-driven
  screens, `Sandboxed` (`X3WD`) streamed widgets with standalone `WidgetCellGraph` and runtime
  `VectorScene`, heterogeneous chat-list virtualization, and hardened `@exact/webview` artifacts
  (0 B when unconfigured; each slice gated by W1/W2/W10 checks and hardware measurement in a
  shipping consumer before opening the next slice).
- **Android Beta embedded `SurfaceView` Contract-HUD game hosting (`apps/plant-life`), traded
  against retiring `game/native-ui`**
  ([LLP 1221.000](../llp/1221.000-unified-graphics-gpu-and-game-architecture.rfc.md) D2.3, D4.3;
  owner trade/waiver 2026-12-07, amending LLP 1207 D9): retires `game/native-ui` in Wave 0 (deferring
  macOS desktop Contract-HUD live hot reload post-beta alongside the macOS host and unblocking
  `js/ibex` deletion) and admits embedded `SurfaceView` Contract-HUD hosting on Android Beta strictly
  across the compiled `.so` / Kotlin Activity boundary (`libexact_android.so` + `libexact_surface.so`,
  0 B in UI-only apps, designed ahead of `scene/tables/scene.json` freeze with measured
  `surfaceDestroyed` UI-thread teardown pause while keeping Wave 1 standalone Vulkan game readings
  unblocked).
- **Cross-executor GPU compute, read-write storage, mip views, `ReadBuffer`, and baked compute shaders**
  ([LLP 1232.002](../llp/1232.002-cross-executor-compute-storage-mip-views-and-read-buffer.rfc.md)
  D1–D6; owner waiver 2026-12-08): closes the verified `LLP 1232` G4 compute gap across
  `gpu/manifest`, `gpu/bake`, `game/bake`, `gpu/metal`, `gpu/vulkan`, `gpu/ring`, and mobile
  release WGSL scanners with an opt-in baked compute diagnostics/histogram consumer in
  `game/fixtures/plant-life` (`0 B` when unconfigured, `EXACT_GPU_COMPUTE = false` verified `0 B`
  delta on non-compute web deliveries, Direct3D 12 compute kept deferred per §Platforms, and
  unlinked raw-WGSL crates `game/upscale` and `game/clusters` kept frozen until migrated to baked
  shader keys).
- **Build-time typed static data (`data`) and data-driven static route prerendering (`pages=`)**
  ([LLP 1234](../llp/1234-build-time-typed-static-data-in-contract.rfc.md),
  [LLP 1235](../llp/1235-data-driven-static-route-prerendering.rfc.md); owner waiver 2026-12-09):
  adds zero-opcode build-time typed static `.json`/`.md`/`.txt` data bindings in Contract and pure
  compile-time `pages=` static-web prerendering with closed-domain routing parity and `--previous`
  URL continuity (`0 B` Plan/web cost when unused, `apps/hello == 442 B`, bit-identical Plan format
  digests).
- **Metal bounded `DrawIndexedIndirect`, `gpu/painter` Slice 2 (EXGL glyph atlas + GPU Gaussian blur), and Vector Swarm trial game**
  ([LLP 1239](../llp/1239-metal-indexed-indirect-painter-slice2-and-trial-game.rfc.md) D1–D3;
  owner waiver 2026-12-09, amending LLP 1207 D9): adds safe MSL-clamped `DrawIndexedIndirect` in
  `gpu/metal`, opt-in `EXGL` v1–v3 dual-atlas glyph cache and tiled two-pass separable Gaussian blur
  in `gpu/painter` (`<= 12 MiB` real `MetalMemory`, zero WGSL under `--cfg exact_baked_shaders`),
  and the in-tree `apps/vector-swarm` / `game/fixtures/vector-swarm` hardware trial consumer (`0 B`
  in `apps/hello`, `gpu/` leaf boundary preserved).
- **Prebuilt stampable iOS development hosts, portable unsigned stamping, and signed release catalog**
  ([LLP 1242](../llp/1242-prebuilt-stampable-ios-hosts-and-release-catalog.rfc.md) D1–D6, waived
  2026-12-06): target-neutral `ios-dev-host` / `ios-sim-host` parts, clean-Linux/macOS development-flavor
  unsigned stamping (`LocalStampPrebuiltHost`, amending `LLP 1209.002` D1) with an explicit `P9`
  development-preview exception for Ad Hoc / AppDrop tester previews (keeping all `--release` builds on
  per-app Mac catalogue linking), a thin Tier-1 + `URLSession` `dev-device` walking skeleton on
  `engine/core`, and an immutable per-head hash-chained signed release catalog (`trust/catalog.txt`)
  verified in `toolchain/src/catalog.rs`.
- **Session-scoped OS-font `GlyphRasterizer` bridge (`exact-game-os-text`) and WPT CSS Layout `O4` solver expansion**
  ([LLP 1244](../llp/1244-os-glyph-bridge-and-wpt-o4-layout-solvers.rfc.md) D1–D2; owner waiver
  2026-12-09): adds zero-root-dep Apple CoreText/CoreGraphics and Android `TextRunShaper`/`Canvas`
  OS glyph shaping & rasterization (`Alpha8` + premultiplied `Rgba8` color emoji) into
  `gpu/painter` Slice 2 for `apps/vector-swarm` (`0 B` in `apps/hello` and non-text worlds, `P12`
  session-scoped caches), and expands production `layout/{api,block,flex,grid}` solvers with
  vertical writing modes (`vertical-rl`/`vertical-lr`), orthogonal items, native `min-content`/
  `max-content`/`fit-content`/`stretch`, `LastBaseline`, clearing `<br>`, `display: flow-root`,
  multi-occurrence/unknown named grid lines, and abspos self-alignment (`49 -> 345 / 1,056` WPT
  matches, `0` differs against pinned `HeadlessChrome/156.0.8078.4`).
- **Option B `exact2` parity recovery, session `LayoutEnv`/foldable posture, multiline `textarea`, and `apps/duo-lab` / `apps/caltrain` parity**
  ([LLP 1245](../llp/1245-exact2-regression-recovery-and-defect-verification.rfc.md),
  [LLP 1245.000](../llp/1245.000-content-owners-local-safe-areas-and-duo-posture.rfc.md) `S1`–`S4`;
  owner waiver 2026-12-09): promotes `apps/duo-lab` and `apps/caltrain` parity into cutover scope
  through four thin `P9` vertical slices (session-owned `LayoutEnv` + single `ViewportFold` +
  `FoldHost.swift`, multiline `textarea` via shared `TextInputView`, atomic owner clearance +
  unified scroll-inset writer, and HTML menu popovers + opt-in iOS 27.1 `ArrangementHost.swift`),
  leaving desktop scope to §Platforms, `SCHEMA_DIGEST` unchanged, and `apps/hello` at `+0 B`.
- **Contract Slate v1 single-syntax cutover and Plan Format-7 sparse-directory container**
  ([LLP 1248](../llp/1248-contract-slate-and-format7-cutover.rfc.md) D1–D5; owner waiver
  2026-12-10): amends `LLP 1172.013` §6 Q6 and `LLP 1209.009` D2, supersedes `LLP 1223.000`, and
  supersedes the Format-6 bit-identical-digest pin in `LLP 1234`/`1235` while keeping `LLP 1243.002`'s
  framed component ABI and Lean `Binary64`/UTF-16 semantics intact. Migrates Exact 3 pre-1.0 onto
  one authored syntax (Contract Slate v1 inside `contract-syntax` over `grammar_table.rs`) and one
  Plan wire container (Format-7 sparse directory + fail-closed `decode_admitted::<MASK>` + sparse
  `EXCL` reader + host/OTA admission), retiring the legacy lexer, parser, formatter, and Format-6
  wire codec (`P17`, `W5`).
- **Native macOS AppKit host (`host/macos/`)**
  ([LLP 1252](../llp/1252-native-macos-appkit-host.rfc.md) D1–D5; owner waiver 2026-12-10): lifts
  the macOS app-host deferral and the "no check is added that only they read" clause for
  `host/macos/` tests. Builds
  native `aarch64-apple-darwin` AppKit `.app` bundles over `exact-apple-session` and `exact-scene`
  in hardware-measured vertical slices (`1a` -> `1b` -> `1c` -> `2` -> `3`), keeping `apple/swift/`
  ratchets and iOS `apps/hello` bytes at `+0 B` (`P9`).
- **App-owned native views and modules (`LLP 1024`) and Web `<video>` / `<audio>` playback (`LLP 1042`)**
  (owner waiver 2026-12-11): enables app-owned custom hyphenated elements declared in `app.json`
  `"modules"` backed by `modules/web/index.js` on Web and `modules/apple/*.swift` on iOS/Apple
  (`ExactModule` / `ExactNativeInstance` / `NativeViewHost`), plus pay-for-use Web `<video>` /
  `<audio>` playback, media events, local asset hashing, and gallery/route transition pause/cleanup,
  preserving `+0 B` on `apps/hello` (`P9`) and session-scoped isolation (`P12`).
- **Cross-platform background tasks (`@exact/background`, `background_tasks` manifest, and host adapters)**
  ([LLP 1266.003](../llp/1266.003-background-launch-and-ownership.rfc.md) D1–D5; owner waiver
  2026-12-18): extends `@exact/background` beyond the Notes durable outbox wake (`LLP 1209.003` D2)
  with single-source `background_tasks` manifest declarations, opt-in iOS pre-scene
  `BGTaskScheduler` registration and bundled zero-argument handler dispatch, Android `WorkManager`
  scheduling, macOS `NSBackgroundActivityScheduler` coordination, and the Windows/Linux
  `AppBackgroundScheduler` / `DesktopBackgroundHost` state machine, preserving `+0 B` and zero
  background plist keys or symbols on plain apps (`P9`, `P12`).

## Named debt carried past M2

These are known, measured and recorded where they were decided; none is built before the M2
decision record.

- Derives pulled on demand (LLP 1177 section 5).
- The eleven later-phase refusal entries of a seek's document (LLP 1177 section 5).
- Owner pause for child-owned work, and the other contracted differences the explorer records
  (LLP 1177 section 5; `explore-engine/findings.toml`).
- Durable carriers: reload with pending durable work, and restore from a durable checkpoint
  (LLP 1177 section 5).
