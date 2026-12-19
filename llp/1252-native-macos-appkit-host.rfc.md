# LLP 1252: Native macOS AppKit host (`host/macos/`) — Performance-First Architecture and Staged Slices

**Type:** RFC
**Status:** Implemented (Slices 1a, 1b, 1c, 2, 3 hardware-verified on macOS), 2026-12-10
**Scope:** Bring native macOS AppKit `.app` builds (`aarch64-apple-darwin`) into Exact 3 under an explicit owner waiver of `rules/DEFERRED.md` §Platforms (lifting both the macOS app-host deferral and its "no check is added that only they read" clause for `host/macos/`), structured as a standalone workspace piece `host/macos/` (`exact-macos`) that reuses Exact 3's Darwin Rust runtime (`exact-apple-session`, `exact-apple-inputs`, `exact-apple-transport`, `exact-apple-shown`, `exact-core-engine`, `exact-scene`, `exact-text-coretext`, `LLP 1251.000` `Revision::replaces` row pairing) and UIKit-free Darwin Swift (`Scene.swift`, `ExglWire.swift`, `Clock.c`, `Carrier.swift`) via one shared Apple Core-product archive selector (`P11`), leaving iOS `apple/swift/` ratchets and `apps/hello` bytes at `+0 B` (`P9`). Fixes the live macOS `Table::GlyphLines` discriminant mismatch in `scene/tables/scene.json` + `scene/build.rs`, unifies colour-role emission behind an explicit product cfg (`exact_no_scene_colours`) + build-host `literal_colours` flag instead of `target_os == "ios"`, removes the `exact_core_product` `false` stub on `exact_session_scroll_quiet`, and enforces four structural AppKit performance invariants from day one across hardware-measured vertical slices (`1a` -> `1b` -> `1c` -> `2` -> `3`). Implementer: `apple` lane; shipping consumers: `apps/hello`, `apps/apple-appearance`, `apps/apple-text`, `apps/tier2-text`, `apps/notes`, `apps/shop`, and `apps/notes/fixtures/local` on macOS.
**Systems:** `host/macos/`, `scene/`, `engine/core-engine/`, `engine/core-link/`, `engine/core-plan/`, `apple/`, `cli/`, `toolchain/`
**Governs:** `host/macos/`, `scene/build.rs`, `engine/core-engine/build.rs`, `engine/core-engine/src/border.rs`, `engine/core-engine/src/publication.rs`, `engine/core-link/src/paint_values.rs`, `engine/core-link/src/style.rs`, `engine/core-plan/src/lib.rs`, `apple/inputs/entries.rs`, `apple/inputs/captured.rs`, `apple/tool/src/build/core_product.rs`, `cli/src/ops/release.rs`
**Related:** LLP 0000, LLP 1053.000, LLP 1059, LLP 1115, LLP 1115.002, LLP 1158.003, LLP 1172 (P1–P3, P9–P19), LLP 1172.002, LLP 1172.008.000, LLP 1172.017, LLP 1172.023.000, LLP 1177.010 (W1–W10), LLP 1185.003, LLP 1186.003, LLP 1190, LLP 1207 (D8, D9), LLP 1209.010 (D3), LLP 1212, LLP 1212.003, LLP 1236.000, LLP 1240.002, LLP 1240.003, LLP 1240.005, LLP 1242, LLP 1251.000

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1252/ios-zero-cost-isolation` | `host/macos/` lives outside `apple/swift/` and outside `apple/`, leaving iOS `apple/ratchets.toml` (`applier_lines = 8500`, `swift_lines = 13500`), `apple/tests/source_contract.rs` preprocessor/seed ceilings (`568`/`53`/`240`), iOS `apps/hello` bytes (`apple/ledger.toml`), and Android `hello` at `+0 B`, with zero iOS resident cache-key invalidation on any subsequent edit under `host/macos/` (after the one-time key roll from joining root `Cargo.toml` and updating `scene/build.rs`) (D1). | `cargo test -p exact-apple-session --test source_contract` | holds |
| `1252/ios-colours` | Both static UIKit tiers bake semantic colour pairs, preserve transparent ink and leave Hello’s links byte-identical (D2). | `cargo test -p exact-apple-tool --lib core_product::tests::ios_` | holds |
| `1252/scene-abi-and-colour-alignment` | All non-`sparse_extension` tables (including `GlyphLines`) precede `sparse_extension` tables in `scene/tables/scene.json` (enforced by a `scene/build.rs` build assertion so Rust, Swift `Scene*.swift`, and Kotlin `SceneGenerated.kt` share identical `Table` and `Array` discriminants across every catalogue on `aarch64-apple-darwin` and Android), `Scene.swift` compiles cleanly under AppKit (`#if canImport(UIKit) ... #elseif canImport(AppKit) import AppKit ... #endif`), and literal-colour macOS products suppress `ColourRoles` consistently across both build-host emission (`literal_colours: bool` threaded through `exact_core_link::emit_for` and `tree_gaps`, failing closed on unlowered colour roles while leaving Hello’s iOS links byte-identical) and target compilation (`--cfg exact_no_scene_colours`) (D2). | `cargo test -p exact-macos --test hostless scene_swift_table_and_array_ids_match_rust_and_compile_under_appkit_with_w1_seed` | holds |
| `1252/single-archive-shared-selector` | One shared Apple Core-product selector (reused by both `apple/tool` and `host/macos/`, `P11`) resolves `(target_triple, sdk, piece, catalogue, cfgs, scene_headers, links_bridge)` and links strictly **one** primary staticlib archive (`session`, `shown`, `inputs`, or `transport` — never two copies of `exact-apple-session`), wiring captured `exact_clock_shown_scroll_quiet` (`apple/inputs/captured.rs`) directly to `CoreEngine::scroll_quiet_interval` under `exact_core_product` (D1, D2). | `cargo test -p exact-macos --test hostless single_archive_recipe_selector_matches_plan_capabilities_and_no_std_hello` | holds |
| `1252/app-modules` | AppKit admits declared launch parts and app-owned native views with local Swift sources (D1). | `cargo test -p exact-macos --test app_modules` | holds |
| `1252/bundle-resources` | Bundle resources stay inside the app and cannot replace host files (D1). | `cargo test -p exact-macos --lib resources::tests` | holds |
| `1252/module-lifetime` | AppKit respects first-frame selection and scene clips, recovers a refused update, retires views on scroll and unwinds launch parts in reverse order (D1). | `cargo test -p exact-macos --test appkit_hardware dev_host_keeps_build_products -- --ignored` | holds |
| `1252/macos-sdk` | The CLI recognizes a versioned Xcode installation and its developer directory (D1). | `cargo test -p exact-cli --lib macos_sdk_accepts_a_versioned_xcode_bundle` | holds |
| `1252/package-target` | The builder and checker use the macOS package target (D2). | `cargo test -p exact-cli --test table macos_checks_keyboard_overlay_support_for_the_window_host` | holds |
| `1252/check-scroll` | The checker accepts AppKit scroll padding and margins (D2). | `cargo test -p exact-cli --test table macos_check_recognizes_native_scroll_padding_and_margins` | holds |
| `1252/scale-origin` | D3 places a view around its literal pivot. Select playback separately from immediate transforms. | `cargo test -p exact-macos --test select mac_scale_pivot` | holds |
| `1252/opacity-keyframes` | D3 keeps a fade continuous through a safe-area change, turns a keyframe rotation about the view centre, plays a keyframe translation from the static translation and removes the interactive view before its exit finishes. | `cargo test -p exact-macos --test appkit_hardware mail::collection_sides -- --ignored --test-threads=1` | holds |
| `1252/layout-motion` | D3 moves retained cards with a native spring. Reversing during scale preserves their presented edges. Safe-area changes place the grid immediately. | `cargo test -p exact-macos --test appkit_hardware mail::collection_sides -- --ignored --test-threads=1` | holds |
| `1252/transition` | D3 keeps the scaled corner fixed on presented frames, reverses from the displayed pose, runs independent translation, opacity and background color clocks, and stops at the model values on `none`. | `cargo test -p exact-macos --test appkit_hardware mail::collection_sides -- --ignored --test-threads=1` | holds |
| `1252/collection-sides` | A change to the safe sides of a covering window changes column count while preserving the vertical reading position, zero horizontal travel and the cover’s drawing and hit area (D3). | `cargo test -p exact-macos --test appkit_hardware mail::collection_sides -- --ignored --test-threads=1` | holds |
| `1252/navigation-scroll` | A named primary scroll view keeps its first row and indicator clear of window chrome once. Its resting position reports zero (D3). | `cargo test -p exact-macos --test navigation_insets appkit_navigation_scroll_keeps_native_range_and_indicator_clearance` | holds |
| `1252/sheet-scroll-clearance` | A nested sheet keeps the same visible row and clears its indicator once as its top inset grows from zero. Both session owners preserve the scene revision (D3). | `cargo test -p exact-macos --test appkit_hardware mail::list_navigation_on_ -- --ignored --test-threads=1` | holds |
| `1252/sheet-pointer` | D3 keeps primary pointer events and pan in the receiving AppKit pane and invalidates a covered row before release. | `cargo test -p exact-macos --test appkit_hardware mail::list_navigation_on_ -- --ignored --test-threads=1` | holds |
| `1252/header-search` | D3 keeps a visible sidebar’s native search field as the detail toolbar changes. | `cargo test -p exact-macos --test appkit_hardware mail::header_search_on_ -- --ignored --test-threads=1` | holds |
| `1252/header-back` | D3 displays each header once, restores inline actions and preserves Back validation and reading position. | `cargo test -p exact-macos --test appkit_hardware mail::list_navigation_on_ -- --ignored --test-threads=1` | holds |
| `1252/fullscreen-dialog` | D3 restores focus after a native dialog releases its presenting window in a build without route sheets. | `cargo test -p exact-macos --test appkit_hardware mail::fullscreen_dialog_on_main -- --ignored --exact` | holds |
| `1252/appkit-safe-area` | A cover window reports the content view’s safe area when the toolbar changes at fixed size (D3). | `cargo test -p exact-macos --test appkit_hardware appkit_reports_title_and_toolbar_bands_at_fixed_size` | holds |
| `1252/appkit-work-laws-and-input-safety` | The AppKit presenter enforces four structural performance and input invariants: (1) lazy `nextKeyView` rebuild hooked at AppKit's native traversal entry points (`NSWindow.selectKeyView(following:/preceding:)` / `selectNextKeyView` / `selectPreviousKeyView` with `autorecalculatesKeyViewLoop = false` and explicit `initialFirstResponder`, O(N) top-down inert propagation, zero rebuilds on non-Tab key turns); (2) zero per-node `NSTrackingArea`s and zero per-node `resetCursorRects()` overrides (one viewport-level tracking area with `.cursorUpdate` + published-snapshot hit-testing refreshed on mouse move, revision apply, and scroll rest); (3) synchronous owed-`focusout` flush at the single session input funnel before any subsequent key/pointer/IME/paste/shortcut input, plus AppKit field-editor (`currentEditor() as? NSTextView`) `hasMarkedText()` composition & selection fencing; and (4) layer-backed views (`wantsUpdateLayer = true`, zero `draw(_:)` bitmaps on uniform painted boxes) paired with `Revision::replaces` subtree recycling on both scroll and full-dataset swaps, verified by counted work laws at 8× size ratio (`W10`) and W1 seeded negative controls (D3). | `cargo test -p exact-macos --test hostless seeded_macos_swift_source_contract_enforces_perf_and_ownership_laws` | holds |
| `1252/slice1a-real-macos-bundle-and-floor` | `exact build macos` (preserving `--plan` side-effect-free classification and `operations.toml` output schema) produces an atomic, ad-hoc-signed `aarch64-apple-darwin` `.app` bundle for `apps/hello` (including `no_std` release link proof) and interactive Slice 1a apps (`apps/apple-appearance`, `apps/apple-text`), verified outside the process on macOS (`P16`), with packaged zip size, cold/warm launch (`exact_process_start` to first frame), and memory at rest recorded alongside a minimal AppKit floor binary (`host/macos/bench/floor.swift`, `LLP 1158.003`) before Slice 1b opens (D4, D5). | `cargo test -p exact-macos --test hostless seeded_manifest_and_plist_validation_refuses_bad_bounds_and_escapes_xml` | holds |
| `1252/mac-store-library` | The store may use a local Cargo library. Changing its code replaces the reply in a rebuilt window. | `cargo test -p exact-macos --test appkit_hardware mail::mac_store_relinks_its_cargo_library -- --ignored` | holds |
| `1252/mac-app-calls` | Each window owns one worker for TypeScript or a native store. Plans with neither require no application worker. | `cargo test -p exact-macos --test ibex` | holds |
| `1252/mac-worker-replies` | Only the window's engine owner can deliver a reply to Core. Bad bytecode signals launch failure. | `cargo test -p exact-apple-session --features ibex-carrier --test ibex_carrier mac_worker_wakes_the_owner_and_delivers_a_typed_reply` | holds |
| `1252/mac-list-worker` | Eligible release lists route input, publication and HTTP, Ibex3 or native store replies through one engine worker by default (§8). | `cargo test -p exact-macos --test worker` | holds |
| `1252/mac-row-images` | Repeated list labels can share pixels while each view retains its own accessibility and selection state (§9). | `cargo test -p exact-macos --test appkit_hardware mail::ibex_mail_on_appkit -- --ignored` | holds |
| `1252/worker-scroll-turn` | A worker window posts the latest scroll position once before the next batch of input sources even when the run loop skips sleep (§10). | `cargo test -p exact-macos --test navigation_insets appkit_navigation_scroll_keeps_native_range_and_indicator_clearance` | holds |
| `1252/mac-list-refill` | A vertical worker list reports early to avoid repeated jumps, even inside a widened quiet interval, unless that interval covers the rest of the list in the direction of travel (§10). | `cargo test -p exact-macos --test appkit_hardware mail::ibex_mail_on_appkit -- --ignored` | holds |
| `1252/mac-scroll-order` | Only disjoint static rows can defer sorting during live worker scrolling. Settlement and accessibility queries restore document order (§11). | `cargo test -p exact-macos --test appkit_hardware mail::ibex_mail_on_appkit -- --ignored` | holds |

## Summary

Exact 3's Rust crates under `apple/` (all 16 root-workspace crates plus `apple/world` in `game/`), `text/coretext`, `scene/codegen_exgl.rs` (`ExglWire.swift`), `apple/swift/Clock.c`, and `apple/transport/Carrier.swift` already compile on `aarch64-apple-darwin`. `cli/tables/operations.toml:40,2169`, `cli/src/ops/release.rs:455`, and `toolchain/api/src/release_matrix.rs:144-150` already declare `"macos"` / `ReleasePlatform::Macos` (`HostBuildMode::LocalXcode`), and `apps/{hello,notes,notebook,apple-list,apple-text}/app.json` already define `host.macos.{minimumOS, window}`.

Bringing up a fast, native macOS AppKit host requires solving three concrete prerequisite seams before widening features:
1. **Fix two live Darwin ABI bugs in `scene/` and `engine/`:** On `target_os = "macos"`, `scene_colours()` (`scene/build.rs:754`) currently emits `ColourRoles` + 3 SDUI `sparse_extension` tables *before* `GlyphLines` in Rust (`scene/tables/scene.json:2836-2906`) while stripping them from `Scene.swift`, shifting `Table::GlyphLines` by `+4` between Rust and Swift and silently corrupting `exact_snapshot_row`/`exact_snapshot_side_text`; meanwhile `engine/core-engine/src/{border.rs,publication.rs}` and `engine/core-link/src/{style.rs,paint_values.rs}` emit `ColourRoles` whenever `not(target_os = "ios")`, which Swift has no reader for.
2. **Share one Apple Core-product archive selector (`P11`) and unmask `scroll_quiet`:** `exact-apple-session`, `exact-apple-shown`, `exact-apple-inputs`, and `exact-apple-transport` are mutually exclusive single-archive `staticlib` pieces (`apple/tool/src/build/swift_link.rs:370-397`), and `apple/inputs/{entries,captured}.rs` currently hardcode `scroll_quiet -> false` under `exact_core_product` even though `CoreEngine::scroll_quiet_interval` (`engine/core-engine/src/input.rs:984`) is implemented.
3. **Eliminate exact2's four measured AppKit host bottlenecks by construction (`D3`) and ship thin, hardware-measured vertical slices (`1a` -> `1b` -> `1c` -> `2` -> `3`, `W4`):** Slice 1a proves the builder, ABI lock, `no_std` `apps/hello`, interactive buttons/paint/layout, external `NSAccessibility`, and AppKit floor metrics on macOS hardware before Slice 1b adds virtualized list scrolling + `RowRecycle` + fields/IME + Tier-2 `EXGL` and Slice 1c adds HTTP transport + images + vectors (`apps/notes`, `apps/shop`).

## 1. Scope, Governance, and `rules/DEFERRED.md` Waiver

- **Waiver (`rules/DEFERRED.md` §Platforms, `LLP 1207` D8):** The project owner waived the macOS app-host deferral on 2026-12-10, explicitly lifting both (a) building the native macOS AppKit host and (b) the *"no check is added that only they read"* clause for `host/macos/` tests (`Windows`, `Linux` desktop, `watchOS`, and `tvOS` app hosts remain deferred). The waiver will be recorded in `rules/DEFERRED.md` and every `host/macos/` commit message.
- **Fresh-piece brief (`LLP 1177.010` W1–W4):**
  - **Workspace & owner:** Join `host/macos` (`exact-macos`) to root `Cargo.toml` `[workspace] members` (never `exclude`), add `[[owner]] path = "host/macos" owner = "apple"` to `owners.toml`, and add `[[piece]]` in `pieces.toml` in the same commit that introduces `host/macos/`:
    - `interface = "host/macos/src/lib.rs"` (`W3`, fixed first with host-neutral `MacosAppConfig`, `MacosBuildOptions`, `MacosProduct`, `build_app`),
    - `check = "cargo test -p exact-macos"`,
    - `seeded = "cargo test -p exact-macos seeded_"`,
    - Initial Slice 1a `ceiling = 3500` (tracked `.rs` + `.swift` non-test source lines under `host/macos/`, grown explicitly via `grow` pairs per slice `W2`).
  - **Gate vs. hardware units (`loop/tables/units/`):**
    - `macos-host.toml` blocks on named tests for selection, scene and wire formats, Swift source contracts, packaging and Fieldbook. Share the compiled plan and bytecode within the test binary. Each test owns its app state and store. The revision check formats changed Swift lines on macOS.
    - `macos-host-full.toml` runs the full default suite hourly on macOS. It formats all host and benchmark sources and runs the native probes with their own Swift bindings. A new window probe enters this suite by default. Keep its selection and refusal cases in the gate (LLP 1172.025 B1).
    - Hourly/manual hardware qualification unit `loop/tables/units/macos-host-appkit.toml` (`gate = false`, `platform = "macos"`) compiling, signing, launching, and verifying real `.app` bundles outside the process (`P16`).
  - **`Governs:` rule (`llp/AGENTS.md:15`):** `host/macos/` will be appended to `**Governs:**` in the same commit that adds tracked files under `host/macos/` (and this RFC gets its row in `llp/0000-exact3.explainer.md` immediately).
- **Distribution & `P18` note:** Slice 1 (`exact build macos`) uses `HostBuildMode::LocalXcode` (`toolchain/api/src/release_matrix.rs:144-150`) to compile per-plan `exact-apple-session` staticlibs via local Rust/Xcode for in-tree development and hardware measurement. Author-machine checkout-free distribution (`P18`, no `rustc` required on author machines) enters via prebuilt stampable macOS host packs (`macos-dev-host` on `exact_core_dynamic`, mirroring `LLP 1242` D2) in Slice 2 / `exact dev macos` and prebuilt macOS release catalogues in Slice 3 (`LLP 1209.010` D3).

## 2. Decisions (D1–D6)

### D1. Crate Boundary (`host/macos/`) & Shared Single-Archive Selector (`P9`, `P11`)

1. **Standalone `host/macos/` outside `apple/swift/`:**
   - Share one list of required Swift files across release builds, development
     builds and signed window exercises. A window exercise substitutes its
     entry and, when needed, its input source in that list.
   - Keeps `apple/swift/` completely untouched (`apple/ratchets.toml` `applier_lines = 8500` / `swift_lines = 13500`, `apple/tests/source_contract.rs` `<= 568` `#if`s, `<= 53` flags, `240` `seed_patches.json` anchors, and iOS `apps/hello` `apple/ledger.toml` all remain at `+0 B`).
   - Adding `"host/macos"` to root `Cargo.toml` and updating `scene/build.rs` triggers a one-time iOS resident cache-key roll (because `apple/tool/src/build/prebuilt.rs:465-468,639` hashes root `Cargo.toml`, `Cargo.lock`, and dependency roots); every subsequent edit inside `host/macos/` leaves the iOS resident and prebuilt catalogue keys completely untouched.
2. **One shared Core-product archive selector (`P11`):**
   - The scene generator supplies native property names, style groups and typography fields with the native headers. The Apple build tool uses these lists and the generated kernel identifiers and layout mask to select links independently for each plan.
   - Expose the pure plan-to-archive selection logic from `apple/tool/src/build/{core_product,scene_headers,swift_hooks}.rs` (or a small shared crate/module `exact-apple-tool::core_recipe` used by both `apple/tool` and `host/macos/`, avoiding any second copy of catalogue/cfg/header/piece mapping):
     - Given `(plan, target_triple, development, options)`, returns:
       - **One** primary archive piece (`session`, `shown`, `inputs`, or `transport` — **strictly one `.a` per binary**, because `transport`, `shown`, and `inputs` each embed `exact-apple-session` and linking two causes duplicate `_exact_snapshot_*`/runtime symbols),
       - The exact `cargo rustc --release --lib --target <triple> --crate-type staticlib` flag tuple (`--cfg exact_core_product`, `EXACT_CORE_LINKS`, `--cfg exact_no_scene_colours`, plus plan-selected `exact_typography`, `exact_native`, `exact_scene_admission`, `exact_canvas_images`, `exact_vectors`, `exact_tier2_text` + `--features tier2-text`),
       - The matching generated `(Scene.h, Scene.swift)` pair (`scene_headers(...)`) and `ExglWire.swift` when `tier2_text`,
       - The matching C-ABI prefix (`exact_session_` for plain `session`/`transport`, `exact_clock_shown_` for `shown`/`inputs`) and generated `Links.swift` / `Bridge.h` shims so plain `press(session, target)` vs captured `press(session, target, authority, &queued)` never mismatch at link or call time.
   - **Minimal `hello` `no_std` proof:** When `!development && !images && !tier2 && !gestures && catalogue == "rust" && piece == "session"`, pass `--cfg exact_core_no_std` + `profile.release.panic="abort"` with deployment target `MACOSX_DEPLOYMENT_TARGET=14.0` (`arm64-apple-macos14.0` in `swiftc`) and link against `Links.swift`'s plain `exact_session_create` constructor (since `exact_core_no_std` omits `text.rs`/`window.rs`/`drive.rs`, `apple/src/lib.rs:27-50`).
   - **Style column:** Keep `Column::Web` (`apple/src/core_product.rs:37`) in Slice 1a for layout parity with existing Core link tests; evaluate `StyleColumn::Mac` explicitly in Slice 1b/2 when native Mac form controls enter.
3. **Unmask captured `scroll_quiet` under `exact_core_product`:**
   - Remove the `#[cfg(exact_core_product)] { false }` stub in `apple/inputs/captured.rs:525-529` (which exports `exact_clock_shown_scroll_quiet` on the `inputs` archive selected for scrolling/list apps, matching iOS `swift_link.rs:381-391`) and `apple/inputs/entries.rs:59-63`, forwarding directly to `e.engine.scroll_quiet_interval(node)` (`engine/core-engine/src/input.rs:984-999`). Quiet-band queries on macOS are strictly routed through captured `inputs` recipes (never expected on plain `session`/`transport` archives).
4. **Shared UIKit-free Darwin Swift:**
   - Reuse compilation of unchanged Swift host inputs across per-app builds and relink each generation with its selected archives (LLP 1258.002 D2, D3).
   - Both Mac builders use the shared Apple build tool to compile `Clock.c`. Keep `-O2` for macOS and `-Oz` for iOS. Only the link step consumes `Clock.o`.
   - Reuse verbatim (declared in `loop/tables/units/macos-host.toml` `paths`): generated `Scene.h`, `Scene.swift`, `ExglWire.swift`, `apple/include/Session.h`, `apple/include/Clock.h`, `apple/swift/Clock.c`, and (in Slice 1c) `apple/transport/Carrier.h` + `apple/transport/Carrier.swift`.
   - Do **not** compile `SceneAccessibility.swift` (which hardcodes `import UIKit`, `scene/build.rs:406`) into `host/macos/`.
   - Do **not** string-slice `apple/image-pipeline/{ImageDecodeScheduler,ImageDiskCache}.swift`; in Slice 1c, extract their pure CoreGraphics/ImageIO core cleanly so both iOS and macOS share one tested implementation without breaking `apple/tests/source_contract.rs`.

#### App-owned Swift code and resources

The macOS CLI checks the SDK in `DEVELOPER_DIR`, then the selected developer directory
when no override is set. An explicit selection takes precedence over the default Xcode bundle.
A plan without navigation chrome has no dependency on the covered-header scene table.
Both Apple hosts share the Origin session bindings and select the clock and
identifier entries only when needed. Origin windows omit the text-scale entry
that requires a Core or worker session.
While AppKit installs a toolbar, its content layout rectangle bounds pointer hits.

The [native view recipe](../contract/reference/docs/recipes/native-views.md) describes the
manifest and Swift entry points. A plan with a custom element selects the Apple module
host and an AppKit adapter. Each session owns its module. A factory marked `firstFrame`
can create its view during the first apply. Other factories wait until the first scene
has been acknowledged. The container follows the scene's padding-edge clip. Visible
overflow never expands its hit area (LLP 1172.008 E4).

Before attaching a new native container, place it once using the snapped scene
frame and fit its child to the logical bounds. A child can choose its initial
viewport as it enters the window. Its size must be independent of whether
the parent has already entered that window. An intrinsic measurement can
still arrive later. A zero scale retains the hidden placement rule.
The module fixture checks the first window size of fixed panels, including
a 120 by 60 point child displayed at half scale.

A virtualized row can reuse a native leaf's container (LLP 1251.000).
Before adoption, tear down the outgoing module and invalidate its
callbacks. Create a new instance even when both rows have the same tag
and props. The container can stay attached when its parent, frame and
bounds still match and the new node has no transform. Otherwise detach
the empty container so placement establishes the new viewport before
the child enters the window. The module fixture checks teardown before
rebinding, stale events and the first size a child observes. The mail
fixture checks the container and adjacent text pair independently.

The host checks the mounted instance and node generation again when it delivers a
queued event. A removal invalidates the instance before calling its destructor.
If `setProps` throws, AppKit refuses the revision. Queued callbacks from that revision
expire before a whole scene can restore the views. An instance created during
a refused update may be destroyed before it enters a window. The restored
instance must still observe its logical size on attachment.

Before a probe advances or captures its final scene, wait for queued native
view callbacks as well as the local worker. Count deferred mounts, size
reports and input deliveries per session until each main queue turn returns.
An acknowledged event can enqueue another delivery. Keep both turns covered
by the same five second limit. The module fixture checks the label sent by
a factory and refuses events from removed views without adding a delay.

Launch parts belong to the application delegate. Start them once on the main actor
after installing the SIGTERM handler and before building menus or reading the plan.
This lets helpers run while the host prepares the window. If a part throws or the host
cannot read the bundled plan, stop the started parts in reverse order and fail startup.
Normal termination releases session views before launch parts.
A window can close while a scene is being applied. Keep its session until the next main
queue turn or drain it at termination before releasing the shared application handle.

Any of these inputs selects an app-specific development build. The builder stages
declared resources under `Contents/Resources` before signing. It compares source identities
at admission and copy time, rejects links and special files, and reserves host paths
and case-equivalent destinations. A failed build leaves the last published bundle intact.

Both macOS builders keep an ordinary `plan.bin` in raw `EXPL` form unless
LZFSE saves at least 32 KiB including the 16-byte header. This reserves two
arm64 pages for the decoder and signed metadata. In a signed release of
`apps/hello`, compressing 257 bytes to 201 added 20,400 executable bytes.
In paired signed builds, keeping the raw plan and omitting the decoder
left Hello unchanged at 1,254,105 bytes. Reusable development hosts and
apps accepting signed updates always include the reader because the next
plan can differ.

The header is `EXACTZ1\0` followed by the original byte count as an unsigned
little-endian 64-bit integer. Reject empty output, lengths above 512 MiB,
a size mismatch or a missing `EXPL` prefix. Larger plans stay raw. Delivery
hashes the stored bytes. The plan digest identifies the original bytes.
For a framed resource, both builders sign that digest with the app in
`Info.plist` as `ExactPlanSHA256`.

Keep one expanded file in the app's cache directory. Verify its length and
digest before use. On a miss, verify the decoded bytes and atomically replace
the file so running apps retain their existing mappings. If the cache is
unavailable, keep the read-only memory mapping. The primary window releases
the last delivery reply at first pixel. A framed update borrows its expanded
bytes only for the duration of the native call.

### D2. `scene/` ABI Fix, Explicit `exact_scene_colours` Control, and Host Admission (`P11`, `P13`, `P15`)

Use the `macos` package target for both checking and building ordinary apps and local collections. For ordinary apps, `exact check macos` uses the AppKit admission rules for the plan, including scroll padding and scroll margins. The package declaration decides whether a keyboard overlay operation is available. A native text field needs no overlay package.

For each reachable node, check every possible explicit role against the AppKit scene table or the role supplied by its native control (LLP 1258.003 D4). A literal text field type must name a keyboard in the scene table or request a password field. Live field hints follow LLP 1246.000 D1. Checking and building report the same source locations and repairs before creating a bundle.

1. **Make `Table` enum numbering catalogue-invariant across Rust, Swift, AND Kotlin (`scene/tables/scene.json` + `scene/build.rs`):**
   - Currently `scene/tables/scene.json:2836-2906` puts four `sparse_extension: true` tables (`ColourRoles`, `RowTemplate`, `RuntimeVector`, `VectorHitTarget`) **before** `GlyphLines` (non-sparse). On `target_os = "macos"`, `generate()` (`scene/build.rs:757-766`) writes `Scene*.swift` without sparse extensions (`SceneTable.glyphlines = 14` in base Tier-2) and overwrites `scene*.rs` with sparse extensions (`Table::GlyphLines = 18`), causing `exact_snapshot_row` and `exact_snapshot_side_text` to confuse `GlyphLines` with `ColourRoles`!
   - **Fix:** Move `GlyphLines` strictly before `ColourRoles` in `scene/tables/scene.json` so every non-`sparse_extension` table precedes every `sparse_extension` table in the single source of truth (`P15`), AND enforce an explicit assertion in `scene/build.rs` that no non-`sparse_extension` table ever follows a `sparse_extension` table. Because `codegen_kotlin::generate`, `generate_catalogue`, and `revision_arrays` all read the same ordered `table["tables"]`, Rust `Table`, Swift `SceneTable`, and Kotlin `SceneTable` (plus `ANDROID_CATALOGUE_FINGERPRINT`) stay 100% aligned across every catalogue and platform, while iOS discriminants remain completely unchanged!
   - Add a hostless ABI parity test verifying that every `SceneTable` and `SceneArray` constant in generated `Scene*.swift` (including Tier-2) matches `exact_scene::Table` and `exact_scene::Array`, plus a live `exact_snapshot_side_text` / `exact_snapshot_row` round-trip test for `GlyphLines` (with a W1 seeded discriminant shift that fails), and verify `scene/tests/kotlin_layout.rs` stays green.
2. **Unify `ColourRoles` suppression cleanly across build-host emission AND target compilation:**
   - **Target-compiled crates (`scene/`, `engine/core-engine/`, `engine/core-plan/`, `engine/core-link/` `dynamic()`):**
     - In `scene/build.rs:754-756`, let `scene_colours()` return `env::var("CARGO_CFG_TARGET_OS") != "ios" && env::var_os("CARGO_CFG_EXACT_NO_SCENE_COLOURS").is_none()`.
     - Migrate `engine/core-engine/src/border.rs` (`lines 87,120,128,148-178,358-368`) and `engine/core-engine/src/publication.rs` (`lines 1459-1489`) from `#[cfg(not(target_os = "ios"))]` to `#[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]`.
     - Add `cfg(exact_no_scene_colours)` to `[lints.rust] unexpected_cfgs` (`check-cfg`) in `scene/build.rs`, `scene/Cargo.toml`, `scene/images/Cargo.toml`, `engine/core-engine/Cargo.toml`, `engine/core-plan/Cargo.toml`, and `engine/core-link/Cargo.toml`.
   - **Host-compiled per-app link emission (`exact_core_link::emit_native` / `emit_for`):**
     - Because `emit_native` runs on the macOS/Linux build host (not under the target's `build.rustflags`), thread an explicit `literal_colours: bool` parameter through `emit_native_with_colours` -> `emit_for` -> `Links::admit` (`tree_gaps` `role_paint = !literal_colours`), `style::parse`, and `paint_values::parse` (including vector `ColorValue::Role` at `paint_values.rs:63`).
     - Keep `emit_native(...)` for archives that can read scene colour roles. Hello's iOS links stay byte-identical (P9).
     - iOS admission and Core product generation share `ios_links`. Both iOS tiers and literal-colour Mac products select `literal_colours = true`. The target archive omits the role table through `target_os = "ios"` or `exact_no_scene_colours`. Resolve roles to light and dark values at build time under LLP 1258.003 D3. Refuse an unresolved role before packaging (P13). UIKit chooses the appearance at display time. Explicit transparent ink stays transparent.
     - An open border colour binding can supply a literal colour at runtime. On Apple products without scene colour roles, an empty string supplies a transparent border. Empty text and background colours clear the declaration. A closed border colour choice that depends on the current text colour still requires the appropriate host support.
3. **AppKit `textDecoration` and `textAlignment` in `scene/build.rs:815,828,920`:**
   - Emit:
     ```swift
     #if canImport(UIKit)
     import UIKit
     #elseif canImport(AppKit)
     import AppKit
     #endif
     ```
     at the top of `Scene*.swift` (only when `textDecoration` / `textAlignment` are present, or unconditionally with `SceneRole.traits` staying `#if canImport(UIKit)`), and guard `textDecoration` and `textAlignment` with `#if canImport(UIKit) || canImport(AppKit)`.
4. **Decided host admission for Slice 1 (`Host::Uikit`, NOT `Host::Appkit` yet):**
   - **Decision:** Slice 1 keeps `Host::Uikit` for `presentable()`, `Scene.swift` tiers, and `scene/src/row_pairs.rs` (`Host::Uikit`). Adding `Host::Appkit` to `scene/tables/scene.json` requires authoring `"appkit"` tier/presentation/raise/role columns across 26 kinds, 80 roles, and 12 raising tables, and changing `apple/src/snapshot.rs` by `target_os` would break host-side UIKit refusal tests on macOS.
   - Instead, Slice 1 maps `Host::Uikit` tiers directly onto layer-backed AppKit `NSView`s with `wantsUpdateLayer = true` (zero `draw(_:)` backing bitmaps on uniform painted boxes, `D3.4`) and measures real view/layer counts and latency on macOS hardware first. If hardware measurement in Slice 1b shows AppKit `NSView` count in list rows is still a bottleneck after invariants 1–3 and `RowRecycle`, Slice 2 adds `"appkit"` properly to `scene/tables/scene.json` (with `Paint -> Layer`, generated AppKit tiers + `NSAccessibility` table + product-selected `Host::Appkit` in `row_pairs.rs` and `snapshot.rs`).

### D3. Performance-First AppKit Architecture & AppKit-Correct Mechanics

AppKit hides a view for `display: none`, zero scale, an inactive route or a closed dialog before attaching outer shadows. A hidden view has no outer shadow carriers. These siblings could draw independently and trigger a needless ordering pass on first mount. A layout-only box with children gets a view while hidden so its mounted descendants stay inside it.

An entry change reconfigures each root whose visibility changed even if its node stayed the same. The session restores only views it hid, once all three display, scale and route conditions allow it. Retirement drops that record before reuse. The dialog host controls when a closed dialog opens.

Every structural bottleneck observed in exact2's AppKit host is prevented by design while respecting AppKit's actual view, layer, responder, scrolling, and accessibility contracts:

**Geometry observers.** A compiled `resize` or `intersect` handler selects the scene fields,
native input and AppKit observer together (LLP 1047.001). After acknowledgement, sample
only mounted listener sites. Deliver the displayed content size. Compare the live size
immediately before and after each callback to suppress only that callback's own resize.
Report the initial intersection and crossings of the nearest scroll clip or viewport,
including edge contact. Resolve all percentage margins against the unexpanded root
width, following [Intersection Observer](https://www.w3.org/TR/intersection-observer/#intersectionobserver-root-intersection-rectangle).
A window resize or page zoom can cross a target without a scene change. Sample the
logical viewport when the frame or bounds size changes. A target with
`display: none` is outside even when it has no view of its own and its parent is visible.
An accessibility exclusion leaves visual intersection unchanged. A clip move visits
only its registered targets, even inside a quiet scroll interval. Reuse and detach
invalidate the old mount. Each session owns its readings and pending delivery. Origin
and captured inputs check the displayed revision and generation against the live site.
Report earlier worker input errors separately. Resample after worker backpressure
even if another input failed. Report a failed callback once for that reading and
continue with later listeners. Coalesce pending resizes. After sixteen readings, resume
at the first unposted listener on the next main queue turn. Revisit a moving clip after
the batch finishes. If the worker cannot accept a reading, retry after 8 ms or as soon
as the next revision is acknowledged. Before capturing a window with mounted listeners,
wait for both the main queue deliveries and the worker replies.
`cargo test -p exact-macos --test geometry_observers` checks selection and native delivery.
`cargo test -p exact-macos --test appkit_hardware geometry:: -- --ignored` checks a
release window and a virtualized list on the worker.

1. **Lazy `nextKeyView` Tab-loop rebuild (hooked at AppKit's actual traversal entry points):**
   - Set `window.autorecalculatesKeyViewLoop = false` and set `window.initialFirstResponder = sessionView` at attach time so AppKit never builds an implicit loop on first key.
   - Invalidate the cached order when controls move, appear, disappear or change focus eligibility. Compare focus and editing flags and crossings between empty and positive sizes on changed nodes. When an ancestor gains or loses `inert`, refresh its descendants even through layout-only groups. The scene publishes the flag on the ancestor and each native control holds its own enabled state. Text, colour and highlight edits alone keep the cached order.
   - When a video's playback controls become disabled or disappear while they hold focus, restore the document as first responder. `mail::video::video_controls_on_appkit` checks both transitions.
   - `list_fields_on_appkit` and `list_fields_on_main` check the links in both directions and the editor AppKit selects. Each eligibility change defers a single rebuild until traversal. An ordinary letter key leaves the order intact.
   - Keep ordinary buttons subject to AppKit's Keyboard Navigation setting. Explicit nonnegative ranks participate even when it is off. A custom pressable with its own key handler or an explicit rank can take focus on a click. If it or an ancestor sets `retainFocus=true`, leave focus where it was. Resolve this through the current scene so a group needs no view and a binding can change between clicks.
   - A focused box handles Tab and Shift-Tab before a key listener, including when explicit focus placed it at a negative rank. Leave modified shortcuts and ordinary keys to the responder chain. Hit test a focusable box after its children and before allowing a window drag. The mail key exercises check both directions through a custom listener, explicit focus at a skipped box, Control-Tab delivery and click eligibility.
   - A button click leaves the first responder and its selection in place, including on a toolbar that sets `retainFocus`. Like a native button, a scene button declines key status on mouse-down. It still accepts explicit focus and keyboard traversal. An app action can request a different focus.
   - Space presses the focused control. Return and keypad Enter activate a link. For a button or pressable, read the nearest ancestor's `-exact-return-presses` from the displayed scene, including groups with no native view. Under `descendants`, activate it as for Space. Under `none` or with no declaration, leave Return to the responder chain. A modified key remains available to the shortcut or key handler. Link the ancestor lookup only for plans that use the property.
   - Select the native `KeyboardHints` rank reader when the plan uses `tabindex`. Keep negative ranks out of the key-view loop without changing explicit focus, click handling or accessibility order. Visit positive ranks first, in ascending order with ties in reading order. Follow with zero and implicit stops in reading order. Sort only the positive ranks. Adding, changing or removing a rank invalidates the loop for its next traversal. From a focused negative rank, resume at the next eligible stop in reading order in the requested direction. Leave native validation to AppKit.
   - When the window or its content view holds focus, offer Tab and Shift-Tab to the app once, before AppKit routes the event to a toolbar with Keyboard Navigation on. A handled key leaves the loop untouched. Otherwise start Tab at the first eligible control and Shift-Tab at the last. Follow the declared key-view links between scene buttons, including inside sheets. A segmented control takes the row’s place. Route Tab and Shift-Tab from that control through the owning window’s forward and backward traversal commands. Leave editor traversal to AppKit. The navigation exercises check both origins with key events and window commands. The mail key exercises check that a list can handle Tab without rebuilding the loop.
   - After Tab or Shift-Tab changes focus, reveal the mounted control in its own window or sheet. Ask AppKit to scroll each enclosing document from the inside out. Convert the control’s bounds again after each move. AppKit accounts for the clip insets, so extend the rectangle only by the safe area the document supplies (LLP 1263.000 D5.1). Before moving any document, check every enclosing scene scroll view. During live scrolling, transfer focus and keep all scroll positions unchanged.
   - In the navigation exercise, put Pause halfway behind the toolbar. Shift-Tab from Edit must bring Pause to the safe edge within half a point with automatic insets and with document padding. A live scroll keeps its position. Tab back to the visible Edit button must leave the clip still. Moving back to the draft must expose the multiline editor at the same safe edge. In the sheet, start a live scroll in the horizontal strip and then in its enclosing vertical list. In both cases Shift-Tab from the root must focus Done without moving either list. After the gesture ends, repeat Shift-Tab and require Done to be visible in both lists.
   - The navigation exercises change ranks on the same controls and restore natural order. A click on a focused Back control with `tabindex=-1` removes it while the mounted inbox retains the same list, row and native offset. The field exercises skip a negative rank with Tab and Shift-Tab and focus the same editor explicitly.
   - Keep the platform focus ring unless the control declares `outline="none"` or `outline-style="none"`. Apply `suppressFocusRing` to the wrapper and its native focus target, including the document view of a text area. Restore the normal ring when a recycled view loses the flag. Tab traversal and focus events are independent of this visual choice.
   - Rebuild the closed `nextKeyView` cycle only for sequential focus traversal. Prepare it when an editor receives `insertTab:` or `insertBacktab:` because AppKit checks the next valid view before calling the window. The window also prepares the cycle for `selectKeyView(following:)`, `selectKeyView(preceding:)`, `selectNextKeyView(_:)` and `selectPreviousKeyView(_:)`, covering Full Keyboard Access and VoiceOver traversal. Fieldbook checks the first Tab from title to tags. The mail composer checks both directions between To and Cc.
   - Walk the snapshot's modal-aware reading order (`exact_snapshot_order`, `scene/src/read.rs:316` — which already handles open modal sheets escaping inert ancestors!) once top-down, carrying `inert`/`hidden` in O(N) with zero ancestor re-walks.
   - **Work law (`W10`):** Non-Tab key turns (`j`, `k`, `x`, `F13`, typing) execute **`0`** key-view-loop visits (`keyLoopRebuilds == 0`), verified by a counted test at 100 and 1,000 rows.

2. **Zero per-node `NSTrackingArea`s and zero per-node `resetCursorRects()` overrides:**
   - No child `NSView` in `host/macos/swift/` ever overrides `resetCursorRects()` or calls `addTrackingArea(_:)`.
   - `SessionView` installs **exactly one** viewport-level `NSTrackingArea` with `[.mouseMoved, .mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect]`, and implements `cursorUpdate(with:)` so AppKit and native text fields never silently clobber cursors after menus/drags.
   - Move that tracking area from the document to the foreground route
     sheet and back as presentations change. Cancel a pending drag or
     hover when the window changes. Use the current pane for hit tests,
     cursor updates, client coordinates and the display link. Keep offsets
     relative to the original target.
   - Pointer hover (`SceneNativeEvent.hoverenter`/`hoverleave`) and `NSCursor` (`.arrow`, `.pointingHand`, `.iBeam`) resolve from one hit-test against the published `Snapshot` (accumulating scroll offsets, ancestor clips, and paint order — exposing a clean FFI helper over `Snapshot::hit` / hover-target query in `apple/src/snapshot.rs` so geometry hit-testing stays single-source in Rust, `P11`!).
   - Re-evaluate the resting pointer target after (a) mouse move (throttled to display refresh), (b) revision apply under a stationary pointer, and (c) scroll end / 100 ms scroll rest.
   - **Work law (`W10`):** Total live `NSTrackingArea`s owned by the session in its active pane stays constant (`1`) as mounted rows grow 8× (`100 -> 800` / `1,000` rows), verified by a runtime counter + W1 seed.

3. **Single-owner session serialization, synchronous `focusout` enqueue, and field-editor IME fencing:**
   - **One owner thread (main thread in Slice 1, matching iOS `SessionView`):** All `exact_session_*`, `exact_carrier_*`, `exact_session_font_ref`, scroll reports, and input posts run strictly on the main actor / main `DispatchQueue` (with `URLCarrier`'s `wire` queue performing network I/O asynchronously and posting completions back onto the main queue — never concurrently touching the session handle, `P2`/`P12`).
   - **Launch keys.** When a window becomes key or a focusable subtree changes, let the session view take keys if the window is still its own first responder. Preserve any live responder, including a field that received autofocus. A plain field earlier in document order must not capture list keys. A worker window can take keyboard focus before it has a scene. Hold its keystrokes through the first scene and deliver them to the resulting responder (LLP 1258.001 D2.1).
   - **Field blur ordering:** Record the field and generation when AppKit ends editing. Enqueue its blur before the next focus, key, shortcut, press or text input, or on the next main loop turn if idle. Drop the pending blur when the field retires. A window losing key status preserves logical focus. No input waits for an engine round trip (P2, LLP 1253.000 D3).
   - **Field borders.** For a field with `appearance="none"`, use the same widths, colors and corner radii as a box. A uniform border stays on the backing layer. Keep separate edges in place while their paint, scale and bounds are unchanged. Remove them and any corner mask when restoring the native bezel. The field exercises sample a half-point underline on a password field at 2× before and after resize, a one-point underline on a text area and the distinct bottom color and corner mask of a recipient field across editing and reuse.
   - **Field fonts.** The field exercises check the subject font before and after focus and the fonts of message, password and address fields. In light and dark appearances, the right-aligned subject’s placeholder must draw the same pixels as text with the same font and translucent color (LLP 1253.000 D3).
   - **Field materials.** Mount the native effect immediately behind the field in the same parent. A child would cover the cell or move with the text. Use the placed field’s frame, transform, stacking order and appearance. Leave hits, selection and scrolling with AppKit. In both field window tests, check the 12-point radius, remove and restore the material, and change the filter’s appearance while editing. Closing the filter must detach its effect. Link this path only for apps using both fields and materials (LLP 1053.000).
   - **Growing editors.** A controlled textarea can use the accepted value to size its frame in the edit revision (LLP 1245.001). Its native document keeps the caret visible at the height limit. A width change reflows the same value without another input event.
   - **Field alignment.** Check alignment through a preview, a change in recipient padding and the handoff of a password editor. Keep the draft, selection and marked range on a style change. The next draft can reuse the recipient field with natural alignment.
   - **Field values.** The field exercises check the bytes submitted and restored for canonically equivalent Unicode text in a subject, note, password and recipient list (LLP 1253.000 D3 and D4).
   - **AppKit field-editor IME fencing:** Because an active `NSTextField` delegates typing to `window.fieldEditor(true, for: field)` (`field.currentEditor() as? NSTextView`), Slice 1b's `SceneField` checks `editor.hasMarkedText()` on `currentEditor()`, holds programmatic `stringValue` writes in `pendingValue` while composing (and preserves `editor.selectedRange` across echoing revisions), and calls `editor.inputContext?.discardMarkedText()` before `editor.unmarkText()` when committing composition on chords or blur.
   - A press on an eligible app command first finishes marked text in the active scene field. Let the input method release its candidate, then confirm the range only if it is still marked. Let AppKit publish the live input before posting the command. A synchronous edit may remove or disable the target, so validate the original generation again. Consume a shortcut whose target disappeared during the edit. Unhandled chords and editor operations stay with AppKit.
   - Foreground windows start from AppKit's launch notification and use its event loop. With `--exact-background`, start once and drive timers, main queue work and control requests with the main run loop. A launch notification may never arrive without an active console login. Ignore a late notification.
   - Keep a background window deferred and offscreen. Lay out its content at the requested size. Ordering it behind other windows can constrain it to the screen and wait for the desktop's text services. `cached_window_menus_follow_the_current_plan` checks the initial content size. `nested_buttons_survive_row_background_changes` checks a scripted resize, hit testing and a median below five seconds for five launches through report delivery and exit.
   - Declare temporary offscreen window fixtures background-only in their own bundle. Otherwise the first field editor can wait for the login session's text service even for a deferred window. Keep native responders, editors and key events in these exercises. Leave the shipped bundle, visible fixtures and reusable live fixtures unchanged. The packaged probe still runs the shipped executable.
   - A scripted probe waits for the engine to finish publishing, the window to apply the revision and the local app to answer before reading its next target or the final scene. Recheck on the main queue so those replies can run. Refuse the probe if local work stays pending for five seconds at one step. Keep the repeats in a single `bench-press` burst together. Scripts still specify waits for timers and remote work. Both mailbox exercises switch inboxes, move the selection, reveal controls and change a slider in the packaged app without inserting waits.
   - A native view can schedule a callback beyond the last local turn. In `--exact-script`, `wait-for:<testId>:<milliseconds>` checks the same mounted target as `press` before yielding and on main run-loop turns. Require a nonempty identifier and an integer from 1 to 5000 ms. Invalid steps and expired waits enter `script.missed`. Only expirations add `script.timeouts` entries with `test_id` and elapsed `waited_ms`. Continue the script in either case. Plans without identifiers need only the deadline. `seeded_probe_waits_only_for_the_named_mount` checks a queued mount, an already mounted target and a timeout in a packaged app.
   - A probe requires `--exact-probe <report.json>`. An optional `--exact-snapshot-png <image.png>` uses a distinct path. Check the paths before running the script. Replace the PNG atomically, then replace the report atomically so readers can use the new report as the completion signal. A capture or write failure leaves the previous report intact. Print a diagnostic and keep interactive sessions open. With `--exact-exit-after-probe`, remove the control socket and exit with status 1. Metal pixel availability remains a separate field under LLP 1258.000 D3. `seeded_probe_failures_do_not_claim_a_capture` checks invalid destinations and a successful capture.
   - A packaged probe can pass `--exact-settings-dir <dir>` with `--exact-probe`. Only plans with persisted root slots link the store. Validate the directory before the engine opens and install the session's store with the same app identity, encoding and per-value limit as preferences (LLP 1172.009 E12). An empty directory starts fresh. Reusing it restores the last saved values. Report a directory or save failure before publishing the report, without falling back to preferences. Omitting the flag keeps the app's preferences. `--exact-origin-dir <dir>` selects the collection store independently.
   - **Standard menu commands** use the root's optional `-exact-menu-remove` and `-exact-menu-keys` settings while an Exact window is key (LLP 1253.001 D1). Both are literals in the app bundle.
   - **Keyboard & shortcuts:** In Slice 1a/1b, standard `App` (`⌘Q`), `Edit` (`⌘A/X/C/V/Z`), and `Window` (`⌘W/M`) commands use AppKit's native responder-chain `NSMenuItemValidation` (automatically reflecting active text selection and key-window state without needing a revision). Authored Contract shortcuts + custom top-level menus enter in Slice 2 alongside a typed `scene.json` projection (no dead shortcut code in Slice 1, `P9`), answered in O(1) from a root `[KeyChord: [UInt32]]` map inside `SessionView.performKeyEquivalent(with:)` before AppKit walks the view tree.

4. **Layer-backed bitmap-free AppKit views + `Revision::replaces` recycling + responsive scrolling safety:**
   - **AppKit-safe layer model (Slice 1):** Every materialized node is a flipped (`isFlipped = true`), layer-backed `NSView` (`wantsLayer = true`, `layerContentsRedrawPolicy = .onSetNeedsDisplay`). Non-custom uniform boxes (`Paint` with uniform background/border/continuous corner radius/opacity) override `wantsUpdateLayer -> true` and configure `layer.backgroundColor`, `layer.borderWidth`, `layer.borderColor`, `layer.cornerRadius`, `layer.cornerCurve = .continuous`, and `layer.maskedCorners` inside `CATransaction.setDisableActions(true)` without implementing `draw(_:)` (avoiding `CGContext` backing bitmaps on ordinary boxes while keeping native `NSView` subviews, z-ordering, hit-testing, and `NSAccessibility` 100% AppKit-compliant!). Per-side borders / uneven radii use `CAShapeLayer` or a dedicated `draw(_:)` subclass.
   - Labels, images, videos and fields share the box renderer's border geometry. Keep uniform paint on the backing layer. Draw separate edges above the content, including after an image moves between its own view and a backdrop. A painted label can reuse its glyph bitmap across an edge or background change. Adding or removing the paint can change glyph placement and still requires a fresh draw. Clear previous edges and masks on reuse. The list video exercise checks the bottom two device pixels at 2× on a playing and paused clip, a symbol and a label. It checks an unmarked row after scrolling and the first visible clip after remount.
   - A box or text view with a background transition reads the destination in `updateLayer()` after AppKit coalesces pending display work. Use the backing layer or its separate fill, including the shape layer for per-corner radii. Keep the initial paint immediate and reverse from the displayed color. Reuse clears the previous generation’s timing and fill history.
   - **Dynamic macOS environment updates:** Handle `viewDidChangeBackingProperties()` (updating `contentsScale` on every view/shape/text layer across Retina/non-Retina displays) and `viewDidChangeEffectiveAppearance()` (re-resolving `CGColor` light/dark pairs and accent colours on Dark Mode switches without an engine turn!).
   - **`RowRecycle` (`Revision::replaces`, `LLP 1251.000`):** On incremental non-whole revisions with `replaces` under a retained list parent (excluding `Kind::Field` rows per `scene/tables/scene.json`), detach, reset (`control`, `image`, `scroll`, `text`, `hover`, `accessibility`), and adopt existing `NSView` subtrees directly so steady-state warmed row replacements create `0` new `NSView`s (`created == 0` for compatible warmed rows on both scroll and full-dataset swap).
     Match each entering child to the first compatible departing sibling
     after the previous match. Compare kind, tier and the press, scroll,
     hover and multiline flags. Exclude fields and node numbers still held
     at the same generation. For matching layouts advance together. At the
     first mismatch index the remaining positions by shape and consume
     them in sibling order. Each position is visited a bounded number of
     times even when every entering child has a different shape.
     Restore opacity and visibility only when they differ from their defaults.
     Clear an assigned appearance and identifier once. Form controls and
     other views without their own reset use the shared path. Boxes, text
     and images remember identifier assignments, including direct writes.
     Compare the assigned bytes without querying AppKit on every update.
   - **Reuse within a revision.** Prefer a compatible retiring view under
     the same parent. Pop each candidate in place so a run of siblings
     takes one pass. Only a leaf may move to a different parent. A view
     already claimed through either lookup cannot be claimed again.
     The AppKit wire and reuse test claims one of 32 siblings through
     the other parent and takes the other 31 in order.
   - **First mount.** Assemble new subtrees from the leaves up in sibling
     order. On a whole revision into an empty host this already gives the
     final paint order unless a nonzero z rank, an outer shadow or a
     material can interleave views. In those cases run the usual ordering
     pass. Only newly allocated views can rely on AppKit defaults.
     The cold mount window compares pixels and accessibility with a full
     refresh and checks focus after moving a field and opening a modal.
     With 664 list rows in `ColdMount.contract` (2,016 views), the median
     time from the first apply through layout, display and Core Animation
     flush fell from 63.0 to 55.6 ms across 24 alternating pairs of fresh
     offscreen release processes. The median paired reduction in retired
     instructions was 13.6%.
   - **Detached leaves.** After matching rows, keep up to 128 plain boxes,
     128 static labels and 128 glyph views per session. Reuse only detached
     leaves whose drawing, input and accessibility state the host can reset.
     Keep editors, controls, pinned headers and externally hosted dialogs
     out of the pool. Disable both reuse paths while VoiceOver or Switch
     Control is active. Session teardown releases all three stacks.
     The AppKit window test `retired_scene_leaves_reuse_only_clean_views`
     compares fresh and reused pixels, hit tests and accessibility, counts
     allocations across 32-row openings and 40-row scrolls, and tracks
     1,000 retired boxes through teardown with weak references.
   - **Accessibility updates.** A new box reports an enabled group with
     no label, subrole or identifier. Store the role, subrole, label and
     enabled state on the box. Scene updates write these fields without
     calling accessibility setters so AppKit need not allocate attribute
     storage. Accessibility getters and explicit setter calls use the same
     fields. Track the identifier on the box and call its AppKit setter
     once whenever the identifier’s UTF-8 bytes change.
     An empty identifier needs no initial write on a box, text or image view.
     Use the subrole to distinguish landmarks that share the group role.
     Only a named region gets the region landmark subrole. Role selection
     reads the accessible name only for a region. For other roles, a
     second lookup can walk a button’s caption subtree again. Read a
     link’s name once and use its text when the name is empty.
     When recycling, restore the group role and clear the subrole,
     label and identifier. Restore the enabled state and reset hidden state.
     A default row needs no accessibility setter calls on mount or reuse.
     Preserve the exact UTF-8 bytes of box and image labels. Two
     canonically equivalent spellings can have different glyphs.
     The scroll window counts getter and setter calls, checks each landmark
     subrole and compares label and identifier bytes across updates. It
     checks that recycling clears explicit assignments too. The image test
     changes the spelling of a symbol label and checks it after reuse.
     Every button remembers native selection assignments and clears
     selection on reuse. Draw the bezel and restore focus when a strip
     wraps using that selection. In plans with choices, remember native
     value assignments too, including values of a different type. Clear
     the value before assigning the next role. An unchecked radio button
     and an unselected option both report false. A plain button has no
     value. AppKit presents a listbox as an accessible list even when
     it has no label or paint. Keep its view so the options have a
     common parent. Each pressable option retains its own name, press
     and selection state as a filter changes. The native field windows
     check a listbox that mounts while typing. The tab and caption
     windows check both radio states, direct selection and reuse as a
     plain button. Painting and applying an unchanged choice read and
     write neither native property.
     For a single-choice strip keep the group identifier on the control
     and its cell. Give each native segment its button’s identifier. AppKit
     can retain identifiers by position when the buttons change. Replace
     or clear them by index. Skip the native child query when the sequence
     is unchanged. Let AppKit enumerate the control’s children. Overriding
     that lookup prevents identifiers from sticking to individual segments.
     Stop traversal at a hidden cell so hiding a group from accessibility
     keeps the same control, focus and selection. Check assignment and
     removal in Product Tabs, selection in Fieldbook and hiding and showing
     the focused Period strip in the keyboard window.
     Native buttons follow LLP 1258.003 D1 for the accessible name.
   - **Inherited accessibility.** A change to `aria-hidden` updates the
     mounted descendants of that node, even through layout-only parents.
     Recheck a retained subtree when it moves between parents. The snapshot
     tracks hidden roots so a scene without any can skip the ancestor walk.
     Leave drawing, enabled state and keyboard input alone. Update the
     AppKit element that represents each control, including its cell when
     present. A hidden slider or text area also hides its native children.
     A list or scroll area takes its accessible name from its own label.
     Without one, skip name lookup so scrolling never reads every row to
     construct a name. Hide the area, its document and both scrollbars
     from accessibility together. Keep drawing and scrolling while
     `aria-hidden` applies. Clear the label, identifier and hidden state
     when recycling. The direct and worker keyboard windows inspect the
     AppKit tree before hiding the list, after scrolling it while hidden
     and after restoring it. Only the current rows return, in order.
   - A rounded scroll area clips at its padding edge. Store the radius
     and four border widths with its mask. The scene can configure the
     mask while the frame is still empty. Fit the path to the placed
     bounds during layout and update its scale on window and display
     changes. A change of radius or border also changes the path. Reuse
     it when the content moves inside an unchanged viewport. Use that
     path for pointer hits and remove the mask when the style disappears
     or the view is recycled. The navigation window checks three sizes,
     corner hits and reuse. Both `scroll_actions` windows inspect the
     rounded strip before and after scrolling.
   - **Responsive scrolling + `scroll_quiet` safety (Slice 1b):** `SceneScrollView: NSScrollView` sets `isCompatibleWithResponsiveScrolling = true` and **never** reads `exact_snapshot_*` FFI from any `draw(_:)` or `prepareContent(in:)` background tile call (every text/shape view snapshots immutable Swift/CoreText data on the main thread during `apply`). Wheel routing latches on the first movement with a per-event fallback for phase-less mice; scroll reports coalesce at the run-loop boundary in §10, cache `(revision, bounds, lo, hi)` from `exact_session_scroll_quiet` (unmasked by D1.3!), clamp rubber-band overscroll offsets, and flush final settled offsets on `NSScrollView.didEndLiveScrollNotification` and scrollbar knob-drag end. A mounted list reports its first nonempty viewport and subsequent viewport size changes even at offset zero, so the initial item count cannot leave a tall window partly empty.
   - **AppKit defaults (`plist.rs` & `App.swift`):** Default `window.isRestorable = false` unless restoration is requested, and support `NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac` (setting explicit `NSTextContentType` when authored; treated as a hypothesis to verify on hardware during Slice 1b focus benchmarks).

#### Session time

When a window reads `exactTime()`, sample the wall clock when it opens and
again on system wake, clock correction and time zone change. Commit the Unix
epoch at session zero, offset and zone together on the session owner. Keep
the elapsed clock and pending deadlines intact (LLP 1172.005 E13). A window
that only reads the zone needs the notifications without a timer.

#### Linear backgrounds

For a selectable paragraph (LLP 1263.001 D2), one read-only `NSTextView` draws the text and handles pointer selection, accessibility and Copy. Suppress the static glyph image and duplicate accessibility element. Remove the reader on reuse. Make the paragraph read-only from creation and give it no text input context. Turning off editing on a new view can wait for keyboard services on the main thread. Set its enabled text checking types to zero before installing the first string. Checking static text starts spelling services on the main thread and can delay the next document. Install populated TextKit 2 storage for the first string. Editing empty storage and setting a redundant range can start keyboard input discovery on the main thread. Keep subsequent updates in place and leave editable fields under their own checking policy. Test the initial storage, checking mask, range retention on repaint and clearing on replacement on both delivery paths.

Paint a linear background (LLP 1263.001 D2) on the box's native fill during `updateLayer`. Use the box's effective appearance and corner geometry. Resize in the existing display pass. Clear the layer on reuse or removal. Sample a rendered box at three heights on both delivery paths.

#### Scale, rotation and translation

Core resolves the pivot against the layout box and includes the correction
in the scene translation. AppKit places the view in its parent using the
scaled frame and keeps the original layout size in its bounds. The same
coordinate conversion then applies to descendants, drawing and hit testing.
Changing the safe area can resize the card. Apply its new transform in the
same placement pass without measuring the contents again. In a split
outlet the scene already includes the column origin (LLP 1212.003 D1).
Apply the transform once during ordinary placement. Route visibility
only hides or reveals the placed view. Read the
logical width from the bounds so repeated updates never accumulate
a previous offset.

A rotation around the z axis turns the view around its layout centre. A computed angle can select from a closed set of planar rotations. Every branch must be planar, including branches the initial state skips. A state value may select a branch but cannot supply an arbitrary angle. AppKit rotates around the frame origin, so placement adds the difference between the original and rotated half-size. Split columns and transitions use the same offset. The transformed view supplies native hit testing.

A negative uniform scale turns both axes by half a turn. Hide a zero-scale
subtree to keep it out of hit testing. Consult the previous scene when
restoring visibility. A transform removal restores ordinary placement.
A literal pivot cannot share the translation channel with another transform
or a gesture.

#### Search in a native header

When a header has a search field, use the field’s own scene identity and generation for the toolbar editor (LLP 1263.002 D1). A field alone warrants a toolbar. A split window can retain the search from the leading column while Back and other actions follow the detail. Keep the item in place across button changes so AppKit keeps its field editor. In a sheet use only the sheet’s own search. Keep results where the app declared them.

The scene accepts the field through its own header cover. Keep that exception local to the installed item. A disabled field, inert ancestor, blocking modal or detached editor cannot use it. Reuse the single-line field’s composition and draft handling. A covered input has no second editor in the document.

#### Back in a native header

When one presented stack can go back, its visible header may name the
Back control in the route’s `Chrome` row (LLP 1172.023.000 R10).
Mark Back and leading actions as navigational so AppKit can put them before the title. Validate Back against that row. A disabled control, an
inert header or an open dialog blocks the command. A state change alone
keeps the same item and scroll position, even when another toolbar
action appears. Check the state again on input so the keyboard and the
button agree. During text composition the first invocation confirms
the marked text and stays on the page. That edit can disable Back.
Refuse another invocation until that field’s edit settles, even if
focus moves in the meantime.

The control’s identifier invokes native Back. The router still dispatches
the action. When the scene covers a header for the native toolbar, hide
the header view as a unit. AppKit can draw a button bezel outside a
zero-size frame. The original controls must neither paint nor receive
input in the document or a sheet. A coverage change refreshes inherited
input and accessibility for that subtree. When the header returns to
the page, restore its controls subject to the usual visibility rules.
When several outlets could go back, leave target selection to the router.

Derive page visibility and the toolbar together when the route entries
change. Show the top page of each split column until a full-screen
route covers the document. A push inside a modal hides the preceding page of that stack
and leaves its views mounted. While a modal is open, only the foreground
modal stack supplies route actions. Follow the scene’s input boundary
even if the stack underneath has more pages. A push inside that stack
gets native Back with the same validation as a page in the window.
At the modal root keep the authored actions and leave dismissal to the
router. On return, restore the previous page and its toolbar together.

#### Route content measurements

A sheet has one presentation. Each page that occupies it reports
the settled content view’s bounds and safe area under its own mounted
identity (LLP 1263.000 D3). Refresh the revealed page after a push or
pop. Exclude space already occupied by native rows from the measured
view. Leave automatic scroll adjustment with the scroll view.

Keep the last admitted report per mount. When the worker queue fills,
retain a weak reference to the reporting pane or an explicit clear.
On a worker drain, even without a scene, read the current geometry of
the same mounted pane. Returning to the admitted value cancels the
pending change. A push cancels the covered page’s measurement and
preserves an outstanding clear. Drop retired generations. The engine checks
generation again on delivery (LLP 1250.001 D2).

Before the first accepted measurement, place the page at the sheet
content origin. The scene can still contain a document offset. Once
measured, use the scene’s local origin, including the edges reserved
inside the pane. Include this origin when snapping descendants to
pixels and stop there. When attaching or detaching changes the alignment, snap the
mounted descendants again, even without a new measurement. A move by
whole pixels carries them together. Keep a weak reference to the pane
by node and generation. A push shares the pane and hides the previous
page. A nested sheet has its own pane. Only the matching pane and
generation can release a live page.
Detach before ending the sheet if the page survives. Clearing a
measurement alone leaves the page in place.

A change of the document’s viewport fit can leave every sheet’s native
geometry unchanged. Schedule the usual coalesced measurement for the
current page of each attached sheet when the fit changes. In
`mail::list_navigation_on_main` and `mail::list_navigation_on_appkit`,
switch from cover to automatic fit and back. A 312-point pane with
35 points above the safe rectangle places its page at 35 with height 277
under automatic fit. Check a nested sheet against its own safe rectangle
while the parent retains a different top inset. Cover restores both full
rectangles without replacing either window. Inside the 412-point nested
sheet with 17 and 13 points of side clearance, keep the vertical reader
at 160 with zero horizontal travel in both modes. Check the scroll
indicators, the button’s accessibility frame and its native hit target.

When only the pane changes size, AppKit can constrain the clip before
it receives the new insets. For a primary scroll view that supplies
clearance through padding, sample its position and attached edges
before placing the pane, just as for a document resize. Leave live
scrolling and automatic inset adjustment to AppKit.

Repeat the nested fit change with only 31 points of top clearance and
nine at the bottom. The document stays the same size. A reader at
1000 stays there throughout. A reader at the end follows it from
1004 to 1035 and back. The temporary limit of 995 on return must
not turn the first reader into one following the end.

In the same nested sheet, take the top inset above and below the
96-point padding minimum while resizing the window. Check the resting
clip, a reader at 160, another four points before the end and one at the
end. Keep the first at rest. Move the two interior readers by the change
in padding. Only the last follows the new end. The indicator clears the
full local inset. Hide and restore the document toolbar with the sheet
still open. The sheet’s `env(safe-area-inset-top)` must follow the
document window while the local inset and reader stay fixed.

#### Presentation and return

After scene acknowledgement, reconcile the selected modal groups with
the attached sheets. The root visit identifies the window. The page's
generation identifies its mounted view. A changed page generation requires
a fresh attachment and measurement in the same window, even when the
entry table stays unchanged. An incremental revision must remove the
previous generation before replacing it. Check those removals against
the retained route roots. An ordinary layout update with no removals
or entry changes needs no further scan of the changed nodes.

Keep a common prefix, dismiss obsolete windows deepest first and
consult the latest selection when each dismissal completes. A nested sheet can open on a live parent
immediately. A replacement at the same level waits for the old sheet
to finish. Tear down retired sessions without waiting for callbacks.

On macOS a full-screen route fills its presenting window’s content.
It leaves the user's window mode unchanged. A sheet starts a new
window. A full-screen route opened there keeps the same sheet, with
its current size and local safe area. The document remains visible
behind it. Dismissing the sheet to cover the document would interrupt
the presentation and discard the user's sizing. A subsequent sheet
attaches to the current window.

Hide the previous pages in that window even if the new page is
transparent. In the document this includes all split columns. Each
full-screen group starts a fresh history. The toolbar shows Back for
a push within that group. The group root has its own actions.
On return, measure the revealed page in the current pane. Restore
the previous focus only if the page and target are still mounted,
eligible and in the foreground window, and focus is free.

Fit the initial page to the presenting content. Let a resizable presenter
on a screen open resizable sheets. Without a screen AppKit can constrain
a resizable sheet to one pixel. After opening, measure the native content
view after layout. Coalesce intermediate safe-area changes. A measurement
cannot resize the window that supplied it.

Keep the document toolbar in the document. Read the heading, actions and
Back for each sheet from its visible page. Only the foreground window
can dispatch its toolbar actions. Route cancellation through Back. A
nested dialog belongs to its presenting window. In background mode,
position its overlay in the same content view. Wait for its native
dismissal before closing or replacing the presenter, even if the same
revision removed both from the scene. On return, restore the
previous responder only if its window is exposed and still owns it.

When a live inspector changes windows, keep its active editor with the
page under LLP 1263.001 D1. An ordinary sheet keeps its return target.

A sheet has its own responder chain. Let the focused control handle
the key first. Pass remaining keys from the foreground sheet to the
session's key dispatcher. Ignore keys from a covered or closing sheet.
A focused editor can handle Escape to blur. An unhandled Escape
cancels the topmost dialog or, if none is open, invokes Back.

Keep a sheet's Tab cycle inside its pane. Use the same rank and
reading order rules as the document. When the sheet window holds
focus, give its page one chance to handle Tab. Otherwise start at
the first control or the last for Shift-Tab. Rebuild the cycle only
when traversal needs it, including after a change to the ranks.

The direct and worker `mail::list_navigation` exercises open Compose
through a route, push an address picker and open a nested confirmation.
Check actual AppKit windows, independent sizes and insets, toolbar
buttons, enabled and disabled Back, focus on return and reopening.
Type immediately after requesting editor focus, then issue a page
command immediately after Escape blurs the editor. In the worker
exercise, resign the sheet with a character waiting and check that
it never reaches the draft. Press Space on the focused button and send
J with and without a focused control. Check which page receives each J
before and after Escape closes the nested sheet. Check that a handled
Tab leaves focus in place. On the Recent page, exercise both directions
and wraparound before and after reordering the same controls. Start
from the window and from a button with a negative rank.

Follow the original tracking area into the nested sheet and back to
the document. On the resized address sheet, check the hover handler,
resize cursor, pointer down and up, target offsets and client position.
Moving off the target sends one leave.
Switch the picker between all and recent addresses on the same visit.
The page and actions change while the sheet retains its window and
responds to local inset and size changes. Exercise a generation-only
removal separately at the host boundary.

Open a sheet over a full-screen document page. Also open a full-screen
page inside a resized sheet, resize it again, push, present a nested
sheet and return step by step. Check window identity, content visibility,
toolbars, local insets, Back and the invoking control’s focus. Close
the full-screen page from a native dialog. Restore focus when
dismissal finishes even when no further scene arrives. Exercise the same
return without any sheet routes in `mail::fullscreen_dialog_on_main`.
A queued dismissal callback must leave focus alone after retirement.

An AppKit dialog sheet uses the first height in `navigationDetent`.
Limit it to the smaller of the presenting view’s height and the window’s
content layout height so a covering view leaves room for the title bar.
`large` fills that space, `medium` takes half and percentages use the same
limit. Clamp point heights and `fit-content` to that limit too. Until the
content has a height, use 240 points for `fit-content`. Validate
`navigationGrabber` with the same rules as UIKit. AppKit draws no grabber.

Keep the sheet open when a button edits its content. Present a child
sheet or alert on the front sheet and dismiss children first. In
`mail::fullscreen_dialog_on_main`, change the parent’s height with a
half-height child open. Both windows must resize in place. In a background
preview the child takes half the parent card’s height while both
backdrops cover the document.

A route sheet follows its presenter's explicit window appearance for
the life of the presentation. When the presenter clears the override,
clear it on the sheet so AppKit can follow the application. A nested
sheet follows its own presenter. Release the observation on dismissal.

Before taking the next scripted step or reporting a sheet, wait for
presentation, deferred measurements and the resulting local work.
A new sheet may still have the document's allocation on its first
turn. Capture the front route sheet at its own size and appearance.
As nested sheets close, return to the presenting sheet and finally to
the document. Capture only the content view. Exclude the system
window frame and toolbar.

These offscreen checks do not establish frontmost VoiceOver behavior.

#### Opacity and transform keyframes

Select the shared Apple track builder only for a plan that uses keyframes.
AppKit accepts opacity, translation and planar rotation tracks. Check every
choice of each entry and exit animation. Report the authored binding if
any choice uses an unsupported track.

Placement applies the static transform. Play the difference between each
keyframe and that transform. Rotate about the layer centre. On entry and
exit, only the last animation on each channel plays. Removing it restores
the earlier track at its current time. Keep infinite animations attached
when AppKit reorders a layer.

Keep the clock with the mounted layer and generation across a move,
a change of exit instructions or a new safe area. Removing the declaration clears
the track. Reduce Motion skips playback and retains a requested final fill.

On removal, discard input and accessibility with the native view. For a
visible exit, capture the layer once at up to 2048 pixels per side. Match
the layer’s effective vertical orientation, including flips inherited
from its ancestors. Place the image at its presented pose and start from the displayed opacity.
Keep it in the same parent so clipping and scrolling still apply. Skip
recycled views and descendants whose parent also leaves. Core Animation
removes the image on completion. No display callback drives the fade.

#### Transition playback

Use the same Core Animation timing functions as UIKit (LLP 1172.012 E1).
Each instance selects one fixed transition list or `none`. Admit positive
scale, opacity and two-dimensional translation for playback. Reject lists
with unsupported properties or timing functions. Scale changes through
zero or inversion take effect immediately.

Capture the previous values only for affected views. After placement, add
the scale correction to the new layer position and let authored translation
use its own timing. A change to the column or safe area alone starts no
animation. When the box changes size, settle its scale and pivot correction
together while opacity and translation continue. Start a reversal at the
presentation layer. Cancel playback on
`none`, reduced motion or identity change. A recycled view inherits no
animation. The release host has no per-frame callback for this work.

A mounted view can independently select `-exact-layout-transition`.
Animate its local position and bounds between completed placements (LLP
1172.012 E4). Insertions and changes of parent start at the new frame.
Capture the retained views that placement moves, including a card whose
layout-only parent moved. Compute percentage translation against the
starting size during box playback. The box clock already accounts for
the size change. Use the new box for input throughout playback. When a moving card scales
about its centre, remove the live scale correction from its displayed
displacement before reversing the two clocks. Switching the layout timing
to `none` settles the box without stopping property transitions.

A direct window compares the content view’s size, safe area and backing
scale across placements. Both modes settle a change of pixel grid on
the placement that uses it. The worker marks the frame produced by a geometry
change. Reading an older frame cannot consume a newer resize. Clear the
mark if no frame is due and none awaits acknowledgement. A host change
places the affected cards immediately. A retained card whose ancestor moves keeps
its local coordinates. The host reads no intermediate frame to lay out
the next one.

The background window test gives the AppKit layer tree a Core Animation
renderer backed by an offscreen Metal texture. It samples the presented
geometry while the model already holds its destination.

#### Nested wheel gestures

Hold a zero-delta start until the first movement reveals its direction.
Use the dominant axis and the available range to choose the inner scroll
view or its enclosing scroll view. A view that first sees a movement
without a start makes the same decision. Forward a held start before the
movement. Discard it if the gesture ends without moving.

Keep the choice through direction changes and release. After release only
momentum can use that choice. A new drag chooses again in the current
hierarchy even if the view missed its start and the previous drag had
no momentum.

A strip can move between lists while scrolling. Keep a weak reference to
its original enclosing view and check its window and incarnation before
forwarding. A recycled list must never inherit the gesture. A mouse wheel
event without phases chooses independently and leaves the gesture intact.

The AppKit navigation scroll test sends wheel events through nested views
and records them at the native boundary. This avoids starting a tracking
loop that would wait for physical input on a Mac with a graphical login.

#### Pointer input on boxes and buttons

Start a window hit at the top of the AppKit view hierarchy in window coordinates. A toolbar can take the point before the next scene moves the underlying control. Use a hit for hover, cursor, context menus, pointer capture or text drops only when it belongs to the active viewport. An uncovered control can accept input inside additional safe-area padding. A safe-area rectangle cannot decide which view owns the point.

When the window loses key status, end the drag and the hover independently. Send one leave to the live hover owner and clear the local cursor without setting the cursor in another window. Ignore late motion and cursor updates while inactive. The pointer exercises check the leave count and the next entry after reactivation.

The document and its route sheets share one primary pointer capture. Only the foreground input window can begin one. Its viewport is the session view in a document and the flipped content pane in a route sheet. Accept only hits inside that viewport. Leave unclaimed events and separate native dialog windows to AppKit.

Use the same viewport for local and text drops. A sheet registers the document’s accepted types on its own pane. Check the destination window before using a drag location. For a text drop, ask the field’s window to install the editor and check the hit again after reading the pasteboard and after changing focus. A covered window cannot supply a point for the front pane.

Link mouse delivery when a press action can accept an argument after
its bound values. Follow action properties through component uses and
count the arguments bound at each use. Only the selected mouse binding
names the native activation event. A plain button can therefore compile
without the native event type. On release, send the viewport
position in points, the Shift, Control, Option and Command bits and
the release event’s `clickCount` on the shown activation. An Origin
session posts the activation directly because it already carries the
displayed target. Space and the accessibility press action supply zero
for `MouseEvent.detail`. Ordinary buttons, dialog controls and presses
after pointer capture use the same release sample. A cancelled drag
never creates a press. A worker preserves the activation for module
calls made by the handler. The pointer exercises cover direct and
worker delivery, including a following press without a mouse.

Text with its own press handler carries the same press and focus flags
as a view with a press handler. AppKit uses those flags to give the
label its own hit target and accessibility action. Plain labels remain
passive. The engine check `pressable_text_keeps_its_action_when_the_label_changes`
activates the same text twice and checks the label beside it.

A primary mouse press captures the nearest enabled listener under the pointer. A nested button owns its press. Keep the original view, node and generation through layout changes. Measure offsets from the target and client coordinates from the viewport, both from the top left in points. Safe-area padding stays in both coordinate spaces. Schedule motion on that viewport's display. Ignore releases and key loss from other windows. Discard capture when a publication hides, replaces or makes the owner inert, even if it becomes visible again before release. Cancel on presentation or dismissal of the top dialog too. Both can occur between publications. Keep the contact cancellable through the last movement, pan release and pointer up. Stop the sequence if a callback transfers input. Keep the captured cursor while dragging. From the start of release, let the view under the pointer choose the cursor, including during a synchronous update from the release handler. A literal `cursor="col-resize"` on a clear divider uses the horizontal resize cursor.

Use the paragraph’s line positions for inline links. Each visible fragment
belongs to its link control even when that control has no frame of its own.
The viewport hit test chooses the same control for cursor updates and presses.
Expose the union of a link’s fragments as its accessibility frame. Keep
paragraph children in document order because their frames can be empty.
The two pointer windows check the pointing hand on a box with `cursor="pointer"`,
a standalone link and both lines of a wrapped link. They check adjacent
text, activation by mouse and accessibility, and the link’s frame and
reading order before and after a text edit.

Deliver the latest motion at the next display callback, or on the next main queue turn for a hidden window. Flush any remaining motion before release. Losing key status ends a live drag once. Removal or reuse of the view invalidates capture. Deliver release to a live capture even if a toolbar has covered the point. A button press also requires that the button still owns the hit inside its hit bounds and that the pointer moved at most four points from the start. Apply the same hit check to a drag at its original mouse-down point and to spring loading at the current point (LLP 1263.003 D1 and D2).

A layout `pan` selects this same path even when it is the only handler. At the first drag beyond four points, reserve horizontal movement for `pan-x` and vertical movement for `pan-y`. Start a pan only when the other axis dominates, or on either axis for automatic policy and `none`. Keep that decision until release.

Use window positions so moving the target leaves the distance unchanged. Count from mouse down through the first delivery, then from the previous delivery with positive y down. Include a changed mouse-up position before `panrelease`. Estimate points per second from successive mouse samples before combining motion for display. Release at rest after more than 100 ms stationary or on loss of key status. Recheck the owner after each delivery (LLP 1215.003 D3).

The list navigation exercises press a row with different document and sheet heights and top insets. They check coordinates, drag outside the row, interrupt a pan, deliver a document release during sheet capture and cover the pressed row with a dialog or a full-screen page before mouse up. The direct engine also opens a dialog from the final pan delta and verifies that the row receives no pointer up.

`mail::list_pointer_on_appkit` and `mail::list_pointer_on_main` send window events through the worker and direct paths. They move the pan target under capture, check the reserved axis and release speed, and combine pan with pointer and press handlers. They drag a seven-point divider beyond its bounds, check the last move before release, resign the window during a drag and distinguish a click from a drag and a replacement. Attach a toolbar between down and up. Check that the button receives the release without a click, the covered divider cannot capture a new press and the system keeps its cursor.

#### Revealing a selection

Give AppKit the measured size of the scroll document on each axis.
`NSClipView.documentRect` fills spare space inside the insets. A 300-point
document in a 400-point clip with a 66-point toolbar has no travel.
Compare both limits against a native clip in
`appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`.
Keep a virtual list on its vertical axis. For a listener, use the axis
in the current scroll extent even when both directions have travel
from margins alone (LLP 1172.002 E7). Without a listener, report
horizontal travel when only the inset-adjusted width overflows. When
both axes can move, keep the horizontal axis for a strip wider than
the pane whose height fits the pane. When the axis changes or
a regular document gains or loses travel after a report,
refresh the position and maximum together even when the
clip stays still. Read the final range when several resizes precede
one delivery. A layout change alone cannot finish a gesture.
Record the axis and maximum the worker accepted. Resample a range
change after a new revision only for the same session, publication,
view and node generation. A stale or refused completion cannot
cancel the new range. Retry the geometry alone. Keep a pending
drag live across resizes even if the axis switches back before
delivery. Compare the pending position and maximum with the
clip even while its origin is negative inside the leading inset.
Settle the drag when the gesture ends. Growing the document below
a stationary row preserves its hover target. When any enclosing
scene scroll view is live, a revision leaves hover
and cursor alone under a resting pointer. A moving row can
still send a leave before reuse. Pointer motion updates the
target immediately. Scroll settlement checks it again. Select this
deferral with the scroll host. A window without scene scroll views
updates the pointer immediately, including over a local web reader.

When the document and pane resize together, sample the reader and any
list follow decision against the old clip. Away from the resting origin,
apply growth on each axis before placing the pane and shrinkage afterward.
Otherwise AppKit can clamp a valid position against a temporary range.
At the origin, place the pane first. Growing a strip’s document first
can introduce vertical travel while AppKit aligns its clip to a pixel
in a fractionally scrolled parent.

Ignore a bounds notification during geometry adjustment when the clip
has no reported range, stays at the logical origin and has no live
gesture. Measure the new viewport after placement. A listener or list
that needs a report still gets one through the viewport check. Once
the engine has received a range, report changes to the final position
and range together without ending a gesture.

In `appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`,
grow a strip from 140 to 192 points high under a fractional offset.
Check that a bounds notification at rest sends no report for a quiet
strip and one for a listener. A reader 91 points into an 868-point
strip keeps that position as the pane grows from 580 to 930 and the
document grows to 1159.
At a document width of 986 only 56 points remain. Also check a page
that narrows while growing taller. Preserve 91 points on both axes
through the round trip. In a sheet growing from 200 to 340 points,
append rows while introducing 32 points of bottom clearance. Keep
ordinary readers at the position just before the append. Follow the
new end only within the list’s requested tolerance.

Apply `scrollBy(id, x, y)` to the named scroll view in the active window
after accepting the scene (LLP 1258.001 D3). Read its live clip position
for each command. Clamp against the clip’s range, which already includes
the content insets. Adding the indicator insets would count clearance paid
by document padding twice. Leave enclosing scroll views alone.

In both `mail::scroll_actions` tests, start at 368 in a strip with 480
points of travel. Move forward 200, move a second list back 16 and move
the strip back 48 in one action. The strip ends at 432 and the list moves
from 1248 to 1232. Check the strip’s scroll event as well as its position.

Apply `scrollIntoView` after the scene that contains the target. Walk the
scene from the target out through each enclosing scroll view, including
layout-only rows. Translate the rectangle by the inner scroll movement
before aligning an outer view. Use the current clip bounds, since native
scrolling within loaded rows can move the clip without reporting to Core.

For each clip, exclude the current content insets and the share of the
safe area credited to document padding. The logical scroll position
already includes the leading content insets. Shift the target by just
the leading credit when aligning it. Translate the result into the
outer document using the inner clip’s native origin. A toolbar can
change these distances without changing the window size.
`appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`
checks all four alignments under a toolbar and compares a nested reveal
with AppKit’s conversion of the row rectangle.

Expand the target once by its `scroll-margin`. Leave each scroll view's
`scroll-padding` between this rectangle and the unobscured edges. If the
clearance cannot fit, reduce the two padding values on that axis in
proportion. Keep a row inside that area in place for `nearest`. Otherwise
move it the shortest distance and clamp to the document. A signed offset
restores the exact position relative to the keyed row on its list axis,
independent of margins and padding. Animate a requested smooth
move only within one viewport and with reduced motion off. A distant
jump may have no intermediate rows to display.

An immediate reveal can move within the measured list window without
posting each intermediate offset. Use the same quiet interval as a drag.
A scroll listener, a completed movement with a scrollend listener, or a
position outside that interval requires a report. Without a live gesture
to signal the end, report the last skipped position after 100 ms at rest.
A gesture takes over settlement. Recycling a scroll view cancels the wait.

`mail::scroll_actions_on_appkit` and `mail::scroll_actions_on_main` check
the native offsets after pagination, repeated keys in both directions,
a missing key, unequal top and bottom padding, signed restoration and
horizontal element alignment with both a margin and padding.

#### Padding a virtual list

AppKit supports top and bottom padding on virtual lists (LLP 1258.003 D4).
Read the resolved top padding from the first child's origin. The leading
spacer and the first row start at the same position. Track that position
even when the document height stays the same, since the bottom padding
can change by the opposite amount.

Keep the top and bottom attached. Use the same visible edge as a pinned
heading to decide whether the reader has reached the rows. The clip's
logical position includes the content inset. Add the toolbar clearance
paid by document padding. Inside the leading gap keep the distance from
the clip’s resting origin, even if AppKit takes over part of the toolbar
clearance. In the rows, add the change in top padding to the reading
row's movement. Navigation applies this change for a primary view at
rest.

During a gesture leave the clip with AppKit. When padding or toolbar
clearance first changes, record whether the reader is in the rows, the
gap above them and the first row’s distance from rest. This distance
includes the clip’s top inset. When AppKit and the document trade
responsibility for the same toolbar clearance, the distance stays
constant. At release, add the change in that distance once if the reader
started in the rows and stayed past the original gap. Reaching the end
or replacing the list cancels the adjustment. Check full and partial
toolbar clearance in both directions in
`appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`.

Bind navigation padding to the list generation that reported it. A
replacement cannot inherit the previous list’s gap or pending movement.
At rest, classify the reader before moving any rows. When both the
padding and the row change, combine their effects before clamping to
the new range. An intermediate position could fall inside the gap.
Changes to horizontal padding alone leave the list’s vertical placement
intact.

A stationary gesture with no net movement must leave snap alignment
alone. Count row edits and padding together, then clear the adjustment
even when they cancel. If the same list grew at the pinned end, resolve
that end on release even when no alignment is due. Wait for navigation
to report toolbar clearance before choosing between the end and an
edited row. Compare padding and clearance at release with their initial
values. When both match, follow the keyed edit even if the toolbar
moved temporarily. Otherwise keep the end pinned unless the reader
moved away.

Either vertical clip inset can change the scroll range at fixed
document height. Sample the old end before applying either change
or returning control to AppKit, even when one edge offsets the other.
For the same list and row count, settle at the new end on release.
Keep the original range, bottom inset and offset with the pending end.
If clearance returns to its initial value, apply a keyed edit from
that offset even if AppKit temporarily clamped it.
Only leading clearance determines whether the reader is in the gap.
Moving away, replacing the list or appending to an ordinary list
cancels the pending adjustment. In the navigation inset test, grow
the bottom inset by 36 points. A live offset of 880 must stay at 880
until release and then reach 916. In the reverse case, shrink and
restore the inset during the gesture. An edit moving the row up 20
points must finish at 896 even if the clip temporarily stopped at 880.
A temporary clamp alone does not make a reader follow the end.
A reader at 900 out of 916 returns to 900, or to 880 with the same
edit, unless they scroll away.
Use the old legal range to exclude elastic travel from that offset.
Apply the displayed list’s end tolerance to inset changes and to
document growth at the same row count. Preserve the actual offset within that tolerance.
With four points of tolerance, a reader at 914 of 916 returns to 914
after the same temporary clamp if no row changed.
Use the same rule when the document pays for bottom clearance.
Its padded height can shrink before the navigation update while
the native clip inset stays zero. For the same list and row count,
sample the position before contraction. Keep AppKit in control
until release. Removing and restoring 36 points of padding clamps
a live reader at 900 to 880. On release return to 900, or to 880
if an edit moved the row up 20 points. A new scroll to 840 wins.
Exercise these cases at 900, 912, 914 and 916 in
`appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`.
On scrollbar release, resolve a pending end once, without first
restoring the thumb.
AppKit can deliver the last drag on mouse-up. Accept that movement
when the scroller still reports its knob and the pointer moved along
the held axis since the last displayed position. Dragging away cancels
the pending end. A bounds jump with a stationary pointer, movement
across the track or movement after the knob was released cannot do so.

Keep the scrollbar that AppKit identifies as held for the drag.
If neither scroller reports its knob, use the first movement of the
clip outside layout. Apply the one-point end tolerance only along
that axis. The listener selects the reported offset and maximum.
Changing it cannot move the other scrollbar. During layout keep
the displayed origin and preserve a held end until release.

In the same AppKit check, give a 220 by 40 document 80 points of
horizontal travel and 20 of vertical travel through safe insets.
Switch listeners before mouse-up at (80, 6) and (28, 20). Repeat
one point from the other end. Keep both coordinates and deliver one
completion on the new axis. Also add the vertical insets during a
horizontal drag. Extending the right inset by 14 points moves a held
end from 80 to 94 at release. Dragging back to 45 takes precedence.

Compare the native scrollers of an ordinary AppKit scroll view and
the scene in a 400 by 300 pane. Use a 396 by 290 document with travel
only from safe insets. Queue the drag and release together. On each
axis, drag both ways within the track and past each end. Match the
native clip position on both axes and deliver one completion at the
final offset.

When the row count changes, follow an append only on an `End` row
from Core (LLP 1172.002.001). With `scrollFollowEnd=true`, Core uses
the pin from before the edit. This includes a short or empty list
that first overflows. Keep the end pending through consecutive appends
during a stationary gesture and move once on release. A movement away
or a new node generation cancels that pending move.
Exercise both policies in the navigation inset test and both link paths
in the worker selection test.

When an append changes safe-area padding, use the same end decision
for document growth and the final inset adjustment. A short list
touches both edges. Follow its first overflow only when opted in.
An ordinary list keeps the position it had just before the append,
even if a separate layout already moved its last row above a new
bottom inset. Check both orders with 32 points of bottom clearance
and with and without an `End` row. Use four points of tolerance in
the test to distinguish readers two and four points from the end.

A collapsing header can make a list shorter even as rows arrive. Use
the row count and the change in top padding to recognize that append.
During a gesture let AppKit clamp the clip. Keep the original row
through consecutive appends and cancel the saved position on movement.
On release an opted-in reader within tolerance follows the new last
row even when the range is unchanged. Otherwise keep the old row.
Check a 32-point header with one, two and three new 16-point rows,
at the end and two and four points away.

The two Mac scroll action tests swap 24 points of padding between the
ends, reveal a distant key and remove the padding. Check the position
and signed offset in every scroll callback. The navigation inset test
combines a live padding change with a keyed edit and checks that primary
navigation applies the change once.

#### Loading rows above the reader

Link the placement row reader only with the list placement consumer.
A plain scroll view can use a scene catalogue without that table.
The AppKit parity test compiles a plain scroll view with its generated
links and no placement row type. The release test runs `apps/tier2-text`
with the same selection.

When a keyed edit moves the first visible row, keep the same part of
that row in view. Read the logical count and end tolerance from the
direct session or the displayed worker frame. Read the cumulative
displacement from the scene's `Delta` request (LLP 1172.002.001 D2).
Subtract what the view has already applied in this run. This accounts
for several edits between frames and applies each sequence only once.
Use the clip's position before resizing the document, even if the total
height stays the same.

While a gesture runs, defer the correction until release. Apply the
remaining displacement to the final native position if the reader has
moved no more than one viewport since the edit. Keep a reader at the
start there to show the new first row. A held `End` moves the clip to the measured end unless
cancelled. Discard pending movement on replacement or reuse.
A valid row reveal uses the current layout and supersedes prior deferred
placement even when the clip is already at its destination. Count the
superseded displacement toward its run so a later edit contributes only
its own movement. Relative motion leaves the pending adjustment in place.

Both Mac scroll action tests insert 15 rows above a partially visible
message, load another page from `reachstart` and check the first
reported key and offset. The navigation inset test moves the live clip
between updates and trims rows at constant height. It also restores a row
at 360 after an 80-point trim during a gesture. Release must leave the
clip at 360.

#### Jumping to the end of a list

An estimated row can be shorter than the first layout of that row.
Report the end of a list gesture even when there is no scrollend
listener, so the engine can distinguish a held position from a
released jump (LLP 1172.002 E7).

Record the logical row count from the displayed worker frame or the
direct session at each scroll view placement. Different counts can
produce the same estimated height. When the document grows under a
clip at its old end, keep the end if the previous placement had the
same positive count. A new page leaves the reader at the previous
position. During a live gesture, defer the correction until release.
A movement away, a different count, replacement or recycling cancels it.

`mail::list_shaped_text_on_appkit` jumps across 80 rows without a height
hint. It checks coverage on the first measured update while held and
the final row after both immediate and delayed release. The scroll
action tests check the native position after each appended page.

#### Grouped headers and pixel alignment

Keep eligible grouped headers at the adjusted leading edge of their own clip view (LLP 1263.004 D1–D3). Update them synchronously on bounds changes and after inset layout, independently of scroll reports. Keep the label and its pointer and accessibility geometry in the moving view.

Placement returns the absolute origin of the child, including offsets from flattened boxes. Snap the absolute leading and trailing edges. Subtract the snapped parent origin for local placement. Adjacent boxes must agree at a fractional boundary on both 1× and 2× displays.

#### Scroll indicators

For a scroll view or list with `scrollbar-width`, use AppKit’s own scrollers on both axes. Choose the small control size for `thin`, the regular size for `auto` and remove the scrollers for `none`. Keep the document, scroll range, automatic inset policy and scroller insets intact. Let AppKit keep auto-hiding visible scrollers. Check the clip bounds before and after each switch and scroll an offscreen rectangle into view with and without indicators. The worker list check restores thin scrollers on the same view after a button press.

#### Progress indicators

Expose one accessibility element per progress view. A bar reports the same fraction it paints, from zero to one. A spinner reports the busy indicator role without a numeric range. The Product Tabs window check reads both roles and verifies the change from 40% to 80% after “Upload more”.

#### Content under window chrome

For a session with `viewport-fit`, map cover to the window’s `.fullSizeContentView` style. Read the effective fit on startup and after a whole revision or a change to the viewport table, including removal. Suppress synchronous layout reports while AppKit changes the style.

Make the title bar transparent during cover so AppKit can hit the page
beside the window controls. Restore the opaque title bar when cover ends.
In `buttons::painted_controls_in_the_title_bar_receive_clicks`, click a
pressable box, its label and a painted button. Check that a disabled
button leaves its space draggable and a visible toolbar keeps its hits.

The worker selects the opening style at build time. A direct session asks Core at launch. Both use the same check for a literal `viewport-fit="cover"` on the unconditional window root (LLP 1245.000 S3). Apply that style before sampling the window. Queue the worker’s size and insets ahead of open (LLP 1250.001 D2). Once a scene exists, read the fit of its first root. In `mail::viewport_edges_without_fit_or_style_reads`, repeat the fixed-size inset changes with a covering child. Neither session should acquire full-size content.

`worker_opens_only_a_literal_cover_root_before_the_first_frame` checks link selection. The `mail::spring_loaded_drop` tests require a full-size content view at launch and compare the first collection link with AppKit’s safe edge before starting the drag. A later toolbar can change that edge. Read the window again after the toolbar changes. AppKit can lay out the window synchronously while the host applies a scene. Coalesce those viewport requests until the host acknowledges or refuses that scene. A button caption measurement can take a second scene during acknowledgement. Keep the pending request until the outermost application returns. Ask AppKit for layout then, so the host reads the settled edges and can take the resulting revision. A resize during application can otherwise leave the new field under the toolbar even after the session accepts the new inset.

For the optional document edges in LLP 1263.000 D2, convert `NSWindow.contentLayoutRect` from window coordinates into the content view and account for its flipped axis. Read `NSScreen.safeAreaInsets` directly from the window’s current display. Observe the content rectangle only for a window read and display changes only for a screen read. Schedule a layout on notification. Send the settled edges with the session view sample in one direct call or one queued event. A detached source withdraws its value. Skip identical samples and retry a refused enqueue.

The session view supplies all four edges from `NSView.safeAreaInsets`. Observe changes to schedule layout even when the bounds stay fixed. At startup and during layout, send size, font and edges together. Use the session’s `resize_with_insets` entry point unless the sample also carries document edges or the system scheme. Skip a sample equal to the last accepted one. A refused sample remains eligible for retry. Open once the first report succeeds. Resample before leaving layout if opening first reveals cover. This lets content such as the shop header use `env(safe-area-inset-top)` without measuring a title bar or toolbar.

Select this observer for a local or window read of the safe area or any of its five layout regions (LLP 1263.000 D2). A region can depend on the safe area even when the style has no explicit safe-area read. Select the observer for any safe edge of `exactViewport()` even without a fit or style declaration. Check fixed-size changes with `mail::viewport_edges_without_fit_or_style_reads`. A window can have additional insets at a fixed size with its ordinary title bar. Leave the window style alone unless the fit requests cover. Inspect the style expression’s string operands, including conditional branches. Text labels and keyboard-only reads do not select the observer. A name supplied entirely at runtime requires an explicit fit to select reporting. Check selection in `inset_reads_select_appkit_samples_without_changing_window_style` and vary the insets in both `header_search` window tests.

A read of `exactViewport().prefersColorScheme` alone selects viewport reports. Observe
`NSApp.effectiveAppearance` before opening and on changes, even at a fixed size
(LLP 1069.000 D1). Window and view overrides affect painting only. While
`NSApp.appearance` is set, keep the last system reading or the initial light
default. Sample again when the application clears its override.

For a reproducible launch, `--exact-appearance light` or `--exact-appearance dark`
supplies the system preference for the process. Use it for the first viewport
report and window appearance. Keep the window background adaptive so it follows
later painting overrides. Returning to the system scheme restores the requested
appearance. The `cold_boot` tests check startup order and the first frame in
direct and worker windows.

Send the scheme with the same size and edges in one direct or queued report.
Update only bit 4 of the preferences. A full queue leaves the sample pending
and delays open. Release the observer when the session retires.
`appkit_reports_the_system_scheme_under_window_overrides` exercises these
changes in a fixed-size window.

Plans without viewport support and the size-only local origin archive retain the size callback. They install no observer.

#### Window page zoom

Select `setPageZoom` through the window command drain (LLP 1021, LLP 1047.001). Kinds 74 and 75 carry the low and high words of the double in order. Reserve 61 through 65 for text replacement and 66 through 73 for selection (LLP 1258.001 D3), even in windows without an editor. Each session starts at actual size. Refuse a nonpositive or nonfinite factor, clamp positive values to 0.25 through 5 and snap values within 1e-9 of a menu step. Skip a repeated factor.

Keep window chrome and separate sheets in window points. Divide the content frame and safe edges by the factor to report one logical viewport (LLP 1123). Use the same bounds transform for hit testing, accessibility, native children and overlays. Give a page popover its own matching transform and keep its content in logical points during native resize. Leave menu bar popovers in window points. Keep the clip origin in document coordinates, subject to backing pixel alignment (LLP 1057.001.000). Multiply the display scale by the factor for text and raster placement without changing the window backing scale. Refresh that scale even when a simultaneous window resize preserves the logical viewport.

Preserve the content frame when the toolbar changes and use it to size new windows. Snap each page and its descendants to the presenting window’s pixel grid. Recompute their edges on a change of grid even when the page origin stays fixed. The raw hierarchy in LLP 1263.000 D6 reports window points independently of the logical viewport.

The `page_zoom` tests exercise selection, two independent windows, toolbar and auxiliary window sizing, sheet placement, raw insets, pointer conversion, native child geometry, scroll position and reset. At 150% zoom, `status_popover_follows_its_button` checks that the same 240-point popover stays 240 points wide on the menu bar and spans 360 points on the page, including after a resize.

#### External links

The builder takes the built-in `href` schemes from Contract (LLP 1191 D2.4). AppKit hands admitted URLs to `NSWorkspace` so the system chooses the handler. Internal links stay in the session.

For an accessibility URL query, read the destination from the displayed
snapshot and apply the same scheme check as a press. Only a mounted,
accessible link in a live session can supply a URL. Keep no URL on the
view between uses. An internal route has no external destination.

#### Scroll snapping

When a gesture settles, use the snap areas of that scroll view in the
accepted scene (LLP 1253.000 D1). Clamp each interval to the native
range. Keep an offset inside an interval and otherwise choose the
nearest endpoint, breaking ties toward the lower offset. Proximity
snapping reaches up to one third of the visible length left after
`scroll-padding`. The target already includes `scroll-margin`. Read the
clip’s current bounds and content insets. Deduct the part of the safe
area paid by document padding from the visible space on each side.
The normalized leading edge already accounts for the content inset.
Leave an axis without targets alone. The worker and main-thread scroll action tests
check separate strips, ties, removed and resized targets, intervals
wider than the port, changes to spacing and proximity.

#### Navigation scrolling

The primary vertical scroll in a covering route uses its local side padding (LLP 1245.000 S3). Keep automatic adjustment off while those sides read zero. The clip still clears the toolbar once. When a side expands, the grid can lose a column without gaining horizontal travel. The collection window tests move both sides independently while reading 103 points down the document, on the worker and on the main thread.

Use the route’s published `navigationScroll` target as the primary scroll view. AppKit adjusts that view’s content insets automatically unless its padding reads a matching inset. Naming the scroll selects the clearance query even in a default window. A local adjustment alone needs no document viewport observer. Other scroll views keep their existing placement, including documents that pad a child explicitly. When the primary view itself pays part of an edge in document padding (LLP 1245.000 S3), use its current `safeAreaInsets` minus that part for content. Add the credited part to `scrollerInsets` so the scrollbar clears the entire band. Restore automatic adjustment when the matching read disappears. Revoke the binding on reuse or a change of target. A pinned section heading uses the document credit after padding scrolls away. Include the part of the safe band removed by a negative content margin and exclude authored track offsets (LLP 1263.000 D5.1 and LLP 1263.004 D2).

In `mail::inspector_on_main` and `mail::inspector_on_worker`, extend the pane through the bottom safe area while the list keeps its normal edges. Change the bottom inset from 34 to 15 to zero in the sheet and in the column. The native clip gains exactly the inset in travel, the scroller needs no extra offset and the last row stops at the pane’s safe edge. Keep the reader fixed during each change.

Repeat with bottom padding capped at 20 points of the local safe area. At 34 points the clip supplies 14 and the scroller clears the other 20. Start 320 points down the sheet and open a column with less travel. Change the column’s bottom inset to 34, 15, zero and 34. Keep the last row at the safe edge while clamped. Returning to the sheet restores 320 even as the column’s clearance disappears. Appending a row in the column cancels that restoration (LLP 1263.001 D1).

Start with 480 points of rows in a 494-point column. Set the bottom inset to 34, 15, zero and 34. The clip permits 20, 1, zero and 20 points of travel. A fresh list stays at the top. From 69 points down the sheet, follow each limit and return to 69. From 7 points, expect 7, 1, zero and 7. Scroll to 20 in the column before returning and require 20 in the sheet. Check automatic adjustment and a document that supplies up to 20 points of padding.

When applying a changed `scrollTop` to the list, discard the saved row even if AppKit has already clamped the clip to the requested origin. From 69 points down the sheet, open a column that fits every row. A horizontal request alone must return to 69. Repeat with a request for the top and require zero on return (LLP 1245.000 S3).

Move 34 points of clearance from the bottom to the top and back, including a split of 19 above and 15 below. The column still permits 20 points of travel. AppKit can withdraw the bottom inset before the pane moves, briefly clamping the reader to zero. Save the position before that clamp. In the other direction, wait for the pane’s top measurement and the list’s padding before using the extra range. A reader at 7 stays at 7 after each transfer. Move from 1 above and 33 below to all 34 above. A temporary limit of 7 does not mean the reader chose to follow the end. A reader clamped at 20 must never jump past 20, even during layout. A scroll to 20 in the column replaces the saved position across the transfer and the return to the sheet.

Keep the same inset policy while an edge reads zero. AppKit can otherwise adjust the clip before the engine reports how much of the new safe area the document supplies. With 96 points of minimum top padding, changing the local top from 0 to 18, 46, 12 and back to 0 must leave a reader at y = 160 throughout. Check the row during native layout, on a repeated prior measurement and after the new credit arrives. At rest the scroller clears the entire top band.

A change from fixed padding to the same length read from a safe edge can change the credit without publishing a scene. On a successful take with no revision, read the clearance of each mounted primary scroll view again. Use the existing navigation binding and skip unchanged contributions. Apply the same rule on the main thread and on a worker (LLP 1250.001 D3). When a direct session accepts changed window insets without a scene, refresh the binding immediately. For a sheet measurement or withdrawal accepted without a scene, refresh the binding for that route alone. Do so after recording the measurement and before an unrelated scroll report can take another turn. Skip duplicate, refused and queued samples. The worker delivers changed sources and amounts together.

The clip view owns the legal bounds. Its resting origin includes negative leading insets. Report and snap in distances from that origin. Translate back on scripted scrolls and snap settlement. Preserve native elastic scrolling and use the clip view’s own constraint when the document shrinks. Read the used padding and its credit together (LLP 1245.000 S3). Preserve the reading position across a document or credit change. While the document pays for clearance, keep the same row through both AppKit layout and the settled credit update. Before resizing the document, save the clip view’s native origin and which edges it touches. AppKit can lay out a new inset before the final clearance arrives. In the middle of the document, shift the saved origin only by the change in leading padding. Resolve attached edges against the new clip range. Check both axes with full and partial credit in `appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`. An indicator change alone must leave the clip position untouched. When the padding on an axis stays fixed and its safe-area credit changes, preserve a pinned end on that axis even if the document grows. Let AppKit control the position during live scrolling. Clamp within the final range.

For a primary scroll view, apply an authored content inset change with the navigation padding from the same scene. Configuration precedes placement. Withdrawing the old inset before the document grows can leave a temporary zero range. Let the clip keep its old inset until placement supplies the document and the navigation binding supplies the new padding. Resolve each axis once. A change in leading padding shifts the document origin. Without that shift a change in policy preserves distance from rest. Apply secondary ports and indicator-only changes immediately.

In `appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`, exchange 84 points of authored inset with document padding. Keep the start, a 21-point reading position and the end of a 40-point range on both axes. Repeat with AppKit layout during placement. Moving 12 points from the trailing edge to the leading edge moves the interior position to 33. Appending 73 points of content leaves the old end at 40. In both mounted inspector tests, change the bottom inset to equal padding in the sheet while reading 21 points from the end.

AppKit can lay out the resized document before receiving its new padding. Keep the reader off the temporary end while the clip and document both supply clearance. At settlement compare the extent change with the change in padding on each axis. Padding alone keeps the last item visible. Growth beyond that padding keeps the previous document point. For a keyed list retain its row placement decision.

In `appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`, start at (600, 600) in a 320 by 200 pane. Give it 84 points of right clearance and 32 below. Padding alone moves the end to (684, 632). Append 80 points of cards and 60 of rows in the same update. The range reaches (764, 692) and the reader stays at (600, 600), as in an automatically adjusted AppKit scroll view. If native layout already moved the reader before the append, keep that position instead. Check fixed minimums independently and repeat the report without another inset write.

Count an unchanged extent as zero growth when comparing it with a change in padding. For a 320 by 200 pane, release 84 points on the left and 32 at the top, then add that much content. The document with padding stays 1004 by 832. The offset moves from (684, 632) to (600, 600) to preserve the same item. Compare both axes separately and together with a plain scroll view after AppKit lays out the released edges.

When a horizontal strip inside a page resizes, read its position before changing the frame. Keep the distance from the leading edge for a reader partway through the strip. Keep the last card visible for a reader at the trailing edge. Use the clip view's measured range after placement. If the strip fits or travel falls short, remember which position AppKit clamped. A position within half a point of that clamp can still represent an interior reader. A new gesture, a horizontal scroll request or reuse cancels the saved position. A change in child count or a document resize alone leaves placement to AppKit. The primary scroll view keeps its own navigation inset handling.

In `appkit_navigation_scroll_keeps_native_range_and_indicator_clearance`, give a 658-point row 580 points of space. Begin at zero, 58 and 78 points. Reserve 82 points on the right, reduce travel to 10, let the whole strip fit, then restore 28, 78 and 238 points of travel. Compare the clip and its report. Check a height change, a move to four points, a live gesture, an append and reuse.

A resized pane can reach under a fixed control while the document's padding and credit stay unchanged. When the host handles the inset, reconcile the view's safe area before releasing the saved clip position. Check both orders of AppKit layout and navigation refresh (LLP 1263 R67). Keep the reader at (91, 91) through a temporary limit of (38, 38) and report the final range of (122, 122) once. A subsequent append alone leaves the position and inset values untouched.

Moving a mounted page between a document window and a sheet can change all four safe edges without a new scene. If the document already reads the safe area, apply the same position correction on attachment as on layout. Preserve the document point in the interior and follow the clip limits at either end. With automatic adjustment, let AppKit keep the distance from rest.

During repeated arrow navigation, keep the selected row and its instant reveal in one Core Animation transaction (LLP 1258.001 D3). The transaction spans application, acknowledgement and delivery of the accepted commands. Keep implicit actions disabled only while applying the scene. A commit before the reveal can expose a one-row jump even within one main-thread turn.

Check the displayed window during key repeat. Sample the selection at a fixed column away from text and images. Once the list scrolls, the selected row must stay at its scroll margin until the direction changes or the document reaches an edge. A fresh render of the view hierarchy only shows the final state. On a 728 pt viewport with 36 pt rows, 72 pt scroll padding and a 1 pt inset, the highlight must stay 34 pt tall and its top must stay at 621 pt going down and 73 pt going up while scrolling away from the ends. Reject an intervening frame at 657 or 37 pt.

A burst of scripted reveals inside the quiet range reports the final offset once. Check the report after the 100 ms timer has had a turn to run. A busy turn can pass both the timer’s due date and the end of a single test wait. Reusing the view must cancel any pending report.

### D4. Staged Vertical Slices (`W4`, Hardware-Measured Between Every Slice)

#### Slice 1a (Immediate First Implementation & Hardware Measurement Gate)
- **Objective:** One thin, rock-solid end-to-end native macOS `.app` pipeline (`exact build macos`) + ABI lock + `no_std` `apps/hello` + interactive paint/button/text app + external `NSAccessibility` + `LLP 1158.003` floor benchmark.
- **Deliverables:**
  1. `scene/build.rs` `Table` sparse-extension partitioning + `#if canImport(UIKit) ... #elseif canImport(AppKit) import AppKit` for `textDecoration`/`textAlignment` + `exact_no_scene_colours` unified across `scene/`, `engine/core-engine/`, `engine/core-link/`, and `engine/core-plan/` + ABI parity test (including `GlyphLines`).
  2. Shared Core-product recipe selector (`apple/tool` + `host/macos`, single archive per binary) + unmask `exact_session_scroll_quiet` under `exact_core_product` in `apple/inputs/{entries,captured}.rs`.
  3. `host/macos/` workspace crate (`exact-macos`), `owners.toml`, `pieces.toml` (ceiling 3,500), `loop/tables/units/macos-host.toml` (fast blocking unit, Linux-safe), `loop/tables/units/macos-host-appkit.toml` (`gate = false`, macOS hardware suite), `rules/DEFERRED.md` waiver, and `llp/0000-exact3.explainer.md` row.
  4. Core AppKit presenter in `host/macos/swift/`: `App.swift` (`NSApplicationDelegate`, `NSWindow` from `app.json` with safe defaults when `host.macos` is omitted, minimal `App`/`Edit`/`Window` `NSMenu`, key-window tracking), `SessionView.swift` (flipped layer-backed root, single `NSTrackingArea` + `cursorUpdate`, session lifecycle + one-in-flight `take`/`acknowledge`/`refuse`), `Snapshot.swift`, `Applier.swift` (layer-backed `wantsUpdateLayer` box/paint/border/radius/opacity/clipping, basic flipped `NSScrollView` presentation + content extent + snap alignment for `Kind::Scroll` in `apps/apple-appearance` and `apps/apple-text`, `PixelGrid` 1/64-pt snapping, `viewDidChangeBackingProperties`/`viewDidChangeEffectiveAppearance`, write-diffed `NSAccessibility`), `Text.swift` (CoreText `CTLine` rendering + styled `ExactStyledMeasure` + `AsciiGlyphTable`), `Controls.swift` (`Pressable`/`Button` + SF Symbols), `Input.swift` (lazy `NSWindow` key-view-loop traversal hook, synchronous owed-`focusout` flush at input funnel, snapshot pointer hit-test + hover/cursor).
  5. `exact build macos` wired in `cli/src/ops/release.rs` (using current working directory like `build ios`, preserving `--plan` dry-run classification, `--out`, `--unsigned`, `--release`, and `operations.toml` output schema) + `exact setup` macOS SDK/arch probe.
  6. Minimal AppKit floor app (`host/macos/bench/floor.swift`) + outside-process macOS verification harness (`P16`: launch `.app`, verify window frame, screenshot pixels, scroll, and external `AXUIElement` accessibility tree).
  7. **Measured Slice 1a Apps:** `apps/hello` (release `no_std` + dev), `apps/apple-appearance` (interactive buttons, opacity, `pointer-events: none/auto`, disabled states, horizontal scroll container, zero network), and `apps/apple-text` (styled typography + horizontal scroll strip).

#### Slice 1b (Opens Only After Slice 1a Hardware Measurements Pass)
- **Deliverables:**
  1. Virtualized list scrolling & recycling (`Scroll.swift` + `RowRecycle.swift`): upgrade `SceneScrollView` with latched wheel routing (`overscroll-behavior`/chaining), `exact_clock_shown_scroll_quiet` quiet-band caching, live-scroll end / knob-drag flush, and `Revision::replaces` subtree adoption & resets for scroll + dataset swap.
  2. `Field.swift`: single-line `NSTextField` / `NSSecureTextField` and multiline `NSTextView` with field-editor `hasMarkedText()` / `pendingValue` / `discardMarkedText()` IME fencing, selection preservation, and undo/spellcheck policy.
  3. Tier-2 `EXGL` text (`ExglWire.swift` + AppKit `GlyphTextView` using `exact_session_font_ref` + `CTFontDrawGlyphs`, cluster hit-testing, BiDi selection, Copy/Select All).
  4. Dedicated local 100-row & 10,000-row virtualized list benchmark fixture with `j`/`k` cursor move, `F13` post-commit unhandled key, `Tab` full-dataset swap, field typing, and 120 Hz wheel stream — measuring median & p95 turn time, missed 8.33 ms (120 Hz) frames, created views/layers, `NSTrackingArea` count, and key-loop rebuild count at 8× size scaling (`W10`).
  5. **Measured Slice 1b Apps:** `apps/tier2-text` (with fallback default window config) and the 100 / 10,000-row list benchmark fixture.

#### Slice 1c (Opens Only After Slice 1b Hardware Measurements Pass)
- **Deliverables:**
  1. Async HTTP transport via reused `apple/transport/Carrier.swift` + `EXLS`/`EXKP` kept answers (single `transport`/`inputs` archive).
  2. Shared CoreGraphics/ImageIO `ImageDiskCache` / `ImageDecodeScheduler` core (cleanly factored out of `apple/image-pipeline/` without touching `apple/swift/`), `CGImage` image layers + `exact_session_image_sizes` intrinsic sizing, `SceneVectorView` (`exact_vector::bake_uikit`), and route `Entry` stack/tab switching.
     A vector paint row with no resolved colour uses the current appearance’s label colour (LLP 1177.019 §6). An explicit zero RGBA value is transparent. The bitmap cache skips drawings that depend on the system label colour.
     For fixed geometry, defer the first paint until display so the window
     supplies the scale and appearance. Put a cached image directly on the
     backing layer. Build shape layers only on a cache miss and release
     them once the image is cached. Snapshot capture flushes pending paint.
     Create layers for bound shapes before reading their rows, even before
     the view has a frame. Keep them live and outside the bitmap cache.
     Each view owns its outline and metrics. Only a bound `d` selects the
     path reader in the per-app archive and the Swift presenter. Bound radii
     and strokes select the metric updates independently. The shared vector
     development host includes both.
  3. `exact dev macos` (`MacosRunner` backed by a fast-reloading dynamic-core macOS host so `.contract` edits do not trigger a fat-LTO Rust relink, updating `cli/tables/operations.toml`, `help_bytes`, and `cli/REFERENCE.md`).
  4. **Measured Slice 1c Apps:** `apps/apple-list` (against local fixture server), `apps/notes`, and `apps/shop`.

#### Slice 2 (Post-Slice-1) — `LLP 1115.002` Native Mac Structure & Local Origin
- Typed `NSMenu` bar projection (custom top-level menus, separators, ordering, tooltips, `NSMenuItemValidation`, checkmarks, O(1) `[KeyChord: [UInt32]]` root `performKeyEquivalent` map), context menus, `NSPopover`, `NSAlert`, `NSWindow.beginSheet` (`SheetTransitions`), multi-window `NSWindow` over `apple/src/window.rs` (`ExactApp`), `NSSplitViewController`, `window-controls-overlay`, `NSGlassEffectView`/`NSVisualEffectView` (`LLP 1053.000`), `apps/notes/fixtures/local` + `apps/notes/release` (`exact-apple-origin` + Keychain), `session/macos` CLI host (`exact open macos /`), and `Host::Appkit` (`Paint -> Layer`) if Slice 1b measurements show per-row `NSView` overhead warrants it.

#### Slice 3 (1.0 GA) — Desktop Packages, Drag-and-Drop, Worlds & Notarized Packaging
- Host-carrier AppKit drag-and-drop (`NSDraggingDestination`/`NSDraggingSource`), `@exact/desktop-{window,shell,update}` + `@exact/global-shortcuts`, embedded Metal worlds (`apple/world`), `AVPlayerLayer` `<video>`, `NSTableView` semantic tables, and hardened-runtime signed/notarized `.app`/`.dmg` + digest-keyed symbol archives (`LLP 1209.004`).

### D5. Verification, W1 Seeded Negative Controls, and Measurement Protocol

1. **Fast blocking gate unit (`cargo test -p exact-macos`, runs on macOS and Linux):**
   - **ABI parity test + W1 seed:** parses every `SceneTable` and `SceneArray` constant across generated `Scene*.swift` catalogues (including Tier-2) and asserts exact equality with Rust `exact_scene::Table` and `exact_scene::Array`, plus live `exact_snapshot_row` / `exact_snapshot_side_text` round-trip for `GlyphLines`; W1 seed shifting `GlyphLines` by `+1` fails.
   - **Source-contract tests + W1 seeds (`host/macos/swift/`):** `<= 1500` lines/file, `xcrun swift-format` clean (gated on `#[cfg(target_os = "macos")]`), zero `static var` (`P12`), zero `resetCursorRects` overrides, at most 1 `NSTrackingArea` construction site (only in `SessionView.swift`), and zero `syncKeyViewLoop` calls from `keyDown`; each backed by a W1 seeded mutation that fails.
   - **Manifest & plist tests + W1 seeds:** validates `app.json` `host.macos` parsing, default window synthesis when `host.macos` is absent, XML escaping, `NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac`, and refusal of non-positive window dimensions.
   - **Window dimensions in the CLI:** A window of 300 by 300 points falls below the default minimum width of 320 points. A window of 400 by 200 points falls below the default minimum height of 240 points. On every developer host, `exact check macos` reports `check.finding` and exits with status 1. On a Mac, `exact build macos` reports the same `app.json` error and exits with status 1 before writing a bundle. Check with `macos_window_dimensions_are_manifest_findings`.
   - **Recipe selector tests:** verifies single-archive selection (never links two `staticlib` archives), `exact_no_scene_colours` propagation, `exact_core_no_std` selection for release `hello`, and matching `Links.swift` constructor/prefix pairing.
2. **macOS hardware qualification (`macos-host-appkit`, run manually per slice before opening the next slice):**
   - **Slice 1a:** Build, sign, launch, and inspect `apps/hello` (release `no_std` + dev), `apps/apple-appearance`, and `apps/apple-text` from outside the process (`AXUIElement` roles/labels + screenshot capture + click verification). Record in §3: stripped binary size, zipped `.app` size, cold & warm launch (`exact_process_start` to first presented frame), and `footprint` / RSS at 3 s and 30 s beside `host/macos/bench/floor.swift` (`LLP 1158.003`), plus `nm` verification that `apps/hello` links zero `URLCarrier`/`GlyphTextView`/`row_pairs` symbols.
   - **Slice 1b:** Measure 100-row vs 10,000-row virtualized list key latency (`F13` post-commit, `j`/`k`, `Tab` swap, field typing: median, p95, missed 8.33 ms frames) and 120 Hz wheel scrolling (live `NSTrackingArea` count = 1, key-loop rebuilds on non-Tab keys = 0, quiet-interval suppressed wake count, warmed `created == 0` recycled row views/layers).

### D6. App calls in a Mac window

Use the shared desktop source partition, import tracking and TypeScript
build from LLP 1231.000 D25. The Mac host owns its store declaration,
workspace settings and archive selection.

For an ordinary plan, `exact check macos`, `exact dev macos` and
`exact build macos` use the shared TypeScript build in LLP 1207. The entry
point is `app.ts`. It can import local modules, types from `./app.contract`
and shared packages. Each package resolves from the nearest `node_modules`
directory containing it in the app or an ancestor. Strict type checking and named exports cover the TypeScript
sources in the plan. The builder compiles the bundle to Ibex3 bytecode,
puts `app.ibc` beside `plan.bin` and links the VM into the Core archive.
The compiler stays in the build tool. The delegate pins the plan and
bytecode together at launch so new windows use the same generation.
LLP 1258.002 covers signed updates.

The build reads the pinned tools in `EXACT_TS_TOOLS_DIR` or the shared
`exact/ts-tools/esbuild-0.28.2-tsc-7.0.2` cache. On Apple Silicon macOS,
these commands populate an empty cache from the platform packages.

```sh
root="${XDG_CACHE_HOME:-$HOME/.cache}/exact/ts-tools/esbuild-0.28.2-tsc-7.0.2"
npm install --prefix "$root" --ignore-scripts --no-audit --no-fund --save-exact \
  @esbuild/darwin-arm64@0.28.2 @typescript/typescript-darwin-arm64@7.0.2
cp -R "$root/node_modules/@esbuild/darwin-arm64/bin" "$root/bin"
cp -R "$root/node_modules/@typescript/typescript-darwin-arm64/lib" "$root/lib"
```

A trusted local app that sets `host.macos.store` to true compiles its
`store.rs` into the archive. Each window opens one `Store::open(PathBuf)`
under its bundle identifier in Application Support. It invokes
`Store::call(&str, &[u8]) -> Reply` with encoded plan values. With only a
store, all ordinary app calls go to the store. With both a store and
`app.ts`, `host.macos.storeSources` must name a nonempty, distinct, proper
subset of the app's sources. These names are fixed in the archive. All
remaining app sources must have exactly one TypeScript export. An error
never retries through the other provider. Origin collections use a separate
archive. A standalone `rust.module` does not provide a Mac call handler.

With both `host.macos.store` and `rust.module.package`, the store can import
the named package's Rust library by its crate name. Declare the package
in the app's Cargo workspace beside `store.rs` and include the lockfile.
Admission reads local target metadata without running build scripts.
The local build uses the locked offline graph, the archive's Rust
toolchain, target and deployment floor. Cargo identifies the library
and dependency paths, including host macros. A change to their contents
invalidates the session even if Cargo reused the filenames. Build this
configuration locally because the host pack records only the adapter.
A store without a named package keeps its existing build path.

A single reply can carry a full page of long previews. Mac inputs
archives that handle app calls use the SIMD UTF-8 validator, compiled
for speed. It stops at the first invalid block. Mac archives without
app calls keep the standard validator. Both paths check the declared
byte count before validating the string (LLP 1208 D2).

For a primary window with a native store, create the session view and
start its app worker before constructing the window. The store can build
its index while AppKit sets up the window. Reuse that worker when the
view boots. Report a refused bytecode load even before the engine is
attached. Open the engine only after attaching the view so its first
layout has the window's scale and safe area. Other windows and apps
without a store start their worker at boot. Both mailbox exercises
check that starting again keeps the same worker.

The window hands off one owned batch at a time. Typing and navigation may
invalidate a ticket before its reply arrives. Core decides whether the
ticket is current. The engine owner handles delivery, turn settlement and
clock rearming. Section 8 defines which windows use the engine worker.
A closed window discards pending wakes and releases the session after the
active turn returns. File I/O and JS execution never borrow an AppKit
object or a live session on the worker.

The Fieldbook editor is keyed by note id. Equal text in two notes must
still have distinct undo histories. The active row carries its pressed state
to the table described in LLP 1115.002. Fieldbook uses TypeScript for
writing statistics and six native calls for persistence and sync (LLP 1254).
A failed bytecode load reports a delivery refusal while the store remains
available. Marked text delays refresh until composition ends so a pending
edit keeps its original revision. A window with an active edit or save
cannot discard a draft until that work settles. After all dirty windows
confirm discard, each native `discardDraft` worker acknowledges deletion
asynchronously. A cancelled review leaves the drafts intact. The Mac `fieldbook` and `ibex` tests exercise
the routing, stale replies, imports and strict type checks.

## 3. Non-Goals (Slice 1a)

- Do **not** fork `CoreEngine`, `exact-scene`, or `exact-apple-session` for macOS (`P11`).
- Do **not** add `#if os(macOS)` branches inside `apple/swift/` or raise `apple/ratchets.toml` (`P9`).
- Do **not** add `Host::Appkit` to `scene/tables/scene.json` before Slice 1a/1b hardware measurements confirm whether `wantsUpdateLayer` `NSView`s need `CALayer`-only box promotion.
- Do **not** pull `apps/shop` HTTP/images/vectors, `exact dev macos`, or `NSMenu` authored-shortcut projection into Slice 1a (`W4`).

## 4. Slice 1a Hardware Measurements (2026-12-10, `aarch64-apple-darwin`)

Measured via `cargo test -p exact-macos --test appkit_hardware -- --ignored --nocapture --test-threads=1` on Apple Silicon macOS (release builds, `strip -x`, ad-hoc signed, `ditto -c -k` zipped `.app`, `exact_process_start()` to first presented frame):

| App | Piece / Catalogue | `no_std` | Stripped Exec | Zipped `.app` | Cold Launch | Warm Launch | RSS @ 3 s | Footprint @ 3 s | Live `NSTrackingArea`s | Key-Loop Rebuilds on Boot |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **AppKit Floor (`floor.swift`)** | — | — | `77,472 B` | `15,534 B` | `169.0 ms` | `121.1 ms` | `78.9 MB` | `21.0 MB` | — | — |
| **`apps/hello`** | `session` / `rust` | `true` | `1,477,968 B` | `806,690 B` | `261.8 ms` | **`109.7 ms`** | `86.9 MB` | **`21.0 MB`** | **`1`** | **`0`** |
| **`apps/apple-appearance`** | `inputs` / `rust-native` | `false` | `3,262,176 B` | — | — | `192.6 ms` | — | — | **`1`** (19 views) | **`0`** |
| **`apps/apple-text`** | `inputs` / `rust-native` | `false` | `3,245,552 B` | — | — | `267.2 ms` | — | — | **`1`** (18 views) | **`0`** |

- **`P9` symbol audit on `apps/hello`:** `nm` confirmed zero `URLCarrier`, `GlyphTextView`, `row_pairs`, or `collect_from_revision` symbols linked.
- **`apps/hello` parity vs AppKit Floor:** identical physical memory footprint at rest (`21.0 MB` vs `21.0 MB`), faster warm launch (`109.7 ms` vs `121.1 ms`), `807 KB` zipped `.app` bundle, `1` live `NSTrackingArea` across all mounted views, and `0` eager key-view-loop rebuilds.

## 5. Slices 1b, 1c, 2 & 3 Hardware Measurements (2026-12-10, `aarch64-apple-darwin`)

Measured via `cargo test --locked -p exact-macos --test appkit_hardware -- --ignored --nocapture --test-threads=1` on Apple Silicon macOS:

| Slice | Target / Workload | Stripped Exec | Key Hardware Verification Metrics | `NSTrackingArea`s | Key-Loop Rebuilds |
|---|---|---:|---|---:|---:|
| **Slice 1b** | **`apps/tier2-text`** (9 scripts, EXGL v3 auto-promoted) | `3,472,528 B` | `35` `MacGlyphTextView`s mounted; warm launch `264.2 ms`; `1` Tab rebuild | **`1`** | `1` (after 1 Tab) |
| **Slice 1b** | **`apps/apple-fields`** (`SceneTextField`, placeholder hints, IME fencing) | `3,353,248 B` | `2` `SceneTextField`s mounted; 2 stage presses (`0.125 ms` median); warm `259.9 ms` | **`1`** | **`0`** |
| **Slice 1b** | **1,000-row virtualized list benchmark** (40 cursor moves + scroll + dataset swap) | `3,532,336 B` | **`0.075 ms`** median turn, **`2.577 ms`** p95 (`< 8.33 ms` 120 Hz budget), `4` quiet-band skips, **`148`** views recycled (`RowRecycle`), `121` created | **`1`** | **`0`** |
| **Slice 1c** | **`apps/apple-vectors`** (baked `vectors.bin` + `CAShapeLayer`) | `3,432,736 B` | `13` `SceneVectorView`s mounted, live stroke press updated, warm `195.0 ms` | **`1`** | **`0`** |
| **Slice 1c** | **Native images** (SF Symbol + bundled PNG + `contain`/`cover` + tint) | `3,037,072 B` | `3` `SceneImageView`s mounted, live tint toggle, warm `197.9 ms` | **`1`** | **`0`** |
| **Slice 1c** | **`apps/notes`** (live `URLCarrier` HTTP + router) | `6,608,288 B` (dev) | Fetched & rendered live loopback notes `["Alpha note", "Beta note"]` | **`1`** | **`0`** |
| **Slice 1c** | **Stampable dynamic-core `exact dev macos` host** | `10,253,072 B` (dev) | Warm re-stamp of `apps/apple-vectors` in **`23.0 ms`** (`28` views rendered) | **`1`** | **`0`** |
| **Slice 2** | **`apps/notes/fixtures/local`** (`exact-apple-origin` + `MacOriginStartup`) | `5,626,656 B` | Embedded `Resources/origin.plan`, initialized local Origin store, typed & added note (`7` views) | **`1`** | **`0`** |
| **Slice 2** | **Interactive `MacControlServer`** (`AF_UNIX` socket) | (dev host) | `ping` -> `show` (`19` views) -> `close` clean shutdown over domain socket | **`1`** | **`0`** |
| **Slice 3** | **`apps/plant-life`** (embedded 3D Metal `MacWorldView` + baked shaders/assets) | `19,097,216 B` | Verified `macos` baked shaders (`1.17 MB`) + dual-family assets (`6.00 MB`), zero `naga::` symbols, `52` HUD+world views mounted on `CAMetalLayer` | **`1`** | **`0`** |
| **Slice 3** | **Release `.dmg` & `.dSYM` packaging** (`hdiutil` + `dsymutil`) | — | `Hello.dmg` `1,282,985 B` (`UDZO` with `/Applications` link) + digest-keyed `.dSYM.zip` | — | — |

- All four structural AppKit work laws held across every slice: strictly `1` app-owned viewport `NSTrackingArea`, `0` eager key-view-loop rebuilds on non-Tab interactions, `0.075 ms` median / `2.577 ms` p95 1,000-row virtualized list turns with `148` recycled views and quiet-band skip hits, and `23.0 ms` hot-stamp `exact dev macos` turnaround.

## 6. Hardening & Pixel-Audit Measurements (2026-12-10, `aarch64-apple-darwin`)

Verified via real PNG window captures (`--exact-snapshot-png`) and live AppKit hardware runs across `apps/hello`, `apps/apple-text`, `apps/apple-alerts`, `apps/apple-navigation`, hover+keydown, and full `apps/shop`:

| Target / Audit | Key Hardening Verification Metrics | `NSTrackingArea`s | Key-Loop Rebuilds |
|---|---|---:|---:|
| **`apps/hello` (release `no_std`)** | `1,533,952 B` exec (`836,742 B` zip), `111.6 ms` warm launch, `23.0 MB` footprint; strict `nm` + `strings` audit confirms **zero** `SceneScrollView`, `MacDialogHost`, `MacMenuHost`, `MacToolbarHost`, `MacMaterialView`, `MacDragDropHost`, `SceneTextField`, `SceneSecureTextField`, `SceneTextAreaView`, `SceneImageView`, `SceneVectorView`, `MacGlyphTextView`, `URLCarrier`, `MacOriginStartup`, or `MacControlServer` symbols; crisp upright CoreText PNG (`460` ink px at `(1,3)..(75,15)`) | **`1`** | **`0`** |
| **`apps/apple-text`** | Visually verified CoreText tall-path framing, CSS half-leading vertical centering, full-width `line-clamp=2` + ellipsis truncation, `tabular-nums`, strikethrough, underline, italic, `pre-wrap`, opacity, and red disabled text (`10,474` ink px) | **`1`** | **`0`** |
| **`apps/apple-alerts`** | `dialogs_presented=4`, `dialogs_open=1`; real `ExactSceneInvocation` (`show-modal`/`close`/`request-close`) + `ExactSceneDialogPart` actions reached `remove|3` and `cancels:1` with `cancel=preventDefault()` genuinely blocking dismissal via `exact_session_native_decision` | **`1`** | **`0`** |
| **`apps/apple-navigation`** | Real internal `href="/detail"` link navigation (`SceneNativeEvent.navigate`) routed to `"Detail screen"` | **`1`** | **`0`** |
| **Hover + W3C `keydown`** | Installed `install_hover_receiver` / `install_key_receiver` / `install_field_policy` / `install_field_submit` before `open("/")`; verified root `hitTest` superview-space conversion and W3C payload delivery (`hover:1|key:Enter`) | **`1`** | **`0`** |
| **Full `apps/shop` (Alder & Spindle)** | Literal-colour Apple role fallback (`LinkText`) enabled full `apps/shop` Core product admission; rendered `133` views (`53` Tier-2 `MacGlyphTextView`, `23` rounded `SceneImageView`, `4` `SceneVectorView`, custom-painted pill `SceneTextField`), executed live GraphQL `Home` + debounced `Search` (`"jacket"`) returning `"Hearthline Jacket"` and `"Breakwater Jacket"` | **`1`** | **`0`** |

## 7. Bounded mail workload on AppKit

Run `cargo test --locked -p exact-macos --test appkit_hardware mail:: -- --include-ignored --nocapture --test-threads=1`
on an Apple silicon Mac. The default output is `target/macos-mail/offscreen.json`.
`EXACT_MAIL_OUT` selects another output directory. With a graphical login,
`EXACT_MAIL_VISIBLE=1` opens the window, calls `displayIfNeeded()` and writes
`desktop.json` with an additional five-second idle CPU sample.

`EXACT_MAIL_VISIBLE=live` keeps `NSApplication.run` and a visible,
non-deferred window. It sends 64 synthetic repeats through
`NSWindow.sendEvent`. `EXACT_MAIL_VISIBLE=physical` also activates the test
window and requests 12 seconds of two-finger scrolling with a flick.
The test times wheel dispatch in that window and observes the list's
clip changes, travel and live scroll notifications. AppKit can handle a
gesture after delivering only its first event to the window. The report
counts exposed momentum phases separately. The physical run requires a
precise drag, at least one viewport of travel in each direction, live
start and end, settled reports and mounted rows throughout the viewport
at display callbacks. Trial CPU includes pauses between gestures and
settling. Only an observed momentum phase can establish momentum. Both modes write
`live.json`. The after-commit run-loop boundary and subsequent display-link
target are timing proxies. If a callback starts at or after its target,
carry the committed inputs to the next callback with a future target.
Wait for that target before pausing or stopping the display link.
The display link stops before a five-second idle sample of process CPU,
main-loop wakes and publications.

`EXACT_MAIL_VISIBLE=stage` leaves the signed bundle at the printed path.
Run its executable from a fresh working directory on a graphical login,
pointing `HOME`, `CFFIXED_USER_HOME` and `TMPDIR` there. Pass `--trackpad`
for physical input or no arguments for repeat keys only. It writes
`report.json` there.

On a 60 Hz MacBook Air, 64 synthetic repeats moved the cursor correctly
with p95 of 1.38 ms in dispatch and 2.02 ms through the run-loop boundary.
Two physical scrolls moved 29,561 points across 461 clip changes. The
window received two precise starts. The list reported two starts and
two ends. No momentum phase reached the observer. The sample establishes
travel and settlement. It cannot separate momentum from dragging.

No display callback found an uncovered row. Of 793 display-link intervals,
22 exceeded 1.5 frame periods. The longest was 50.00 ms. Clip change to the
next run-loop wait measured 0.86 ms p50 and 27.30 ms p95, with 40 of 461
above 16.67 ms. These spans can include other work or more than one change.
They do not measure time on screen. The trial took 13.66 seconds at 15.09%
process CPU, with 52 scroll reports and 597 quiet hits. Idle CPU fell to
0.15% over 5.33 seconds with 37 main-loop wakes and no revision or report.

The concurrent inbox test (`mail::load::incoming_mail_during_key_repeat`) sends 120 repeated keys on a 60 Hz schedule to a deferred window. The baseline follows selection through 200 threads. Three more cases insert 24 new unread threads while dropping the tail. One keeps a worker touching 48 MiB and one changes the window size at every step. Each move must show the expected selected ID and unread count and bring the whole selected row inside the native viewport. The report separates start lag, work before the key, dispatch, application through layout and total time through the follow scroll. The window is offscreen, so these samples exclude display presentation.

The app-owned worker creates 100,000 deterministic in-memory threads in two
splits and returns 200 summaries per call. The release app and exercise use
the same Core archive, plan, generated links and optimized Swift presenter.
The offscreen exercise drives a real AppKit window on the main thread. It
replaces the outer application loop and defers presentation. The 36-point rows
must fill the first viewport before input. End reaches the final thread,
99,999. The store test rejects truncated, reordered and stale pages.

Launch times start at process creation. The first j must advance the cursor
before the explicit 200 ms settling interval. Timed actions run from dispatch
of a constructed key-down event through layout. The separate dispatch
sample ends when the key handler returns. For selection, archive and undo,
wait for the expected count because a pending update can publish first.
Tab, End and Home include the worker reply, loaded count and visibility of
the requested row. The test verifies each visible subject through its native
accessibility label after the timer stops. The report retains all 50 switches
in order in `tab_rows_ms`. The palette uses a native key equivalent. Insertion
uses the native field editor or text view after explicit focus. Search filters
the loaded page. This workload has a small command set, a text conversation
preview and local triage state. It omits disk queries, mail sync, avatar
decoding and rich message rendering.

The 40 repeats at 30 ms intervals and 120 repeats at 60 Hz check every cursor
advance. The app calls `scrollIntoView` on the selected thread with nearest
alignment. A mailbox switch waits for the first ID of the requested page
before centering the selected thread. End and Home check the last and first
threads of the split. The timer includes the worker acknowledgement and
stops only when the label matches and the whole native row is visible.
The inbox checks for 72 points on either side of that row where the
document and viewport allow two more rows.
Count view creation and recycling across each entire burst, including
worker refills between keys. Each burst must create zero views. Core
keeps the available row slots during nearest reveals (LLP 1190 C10).
Keep key deadlines fixed to measure lateness.

The sweep samples coverage before each of 400 clip movements at 60 Hz.
If a scroll tick is late by a full period, record the delay and resume
the schedule from that tick. Replaying missed ticks in one run-loop
turn would measure multiple positions before AppKit can apply a reply.
Keep every sample and require zero gaps.
The separate scroll traces move the native clip view by 12 points
at 120 Hz and by 54 points in bursts of eight. A posted report can include a
settle. Percent CPU includes the worker and main thread during each paced
phase, where one saturated core is 100%. Timings report nearest-rank p50 and
p95, maxima and counts over 8.33, 16 and 100 ms. Work counts include changed
turns, created and recycled views, key-loop rebuilds and the sum of placements
in the last apply of each changed turn. These samples measure dispatch and
layout. They cannot measure physical input loss, wheel momentum, compositor
presentation or display latency.

### Reusing text measurements in list windows

Replacing a keyed row retires its layout leaves. On a return to that split,
the new leaves have no previous text measurements. In a styled AppKit list
session, the window keeps up to 1,024 short CoreText answers across those
replacements. Only single runs of at most 256 UTF-8 bytes with the paragraph
style and an unconstrained height qualify. Inline boxes, additional edges,
exclusions, markup atoms and nonfinite answers bypass reuse. The lookup
compares the exact text, complete resolved paragraph, including font and
wrapping, and width offer. The hash only selects a bucket of eight candidates.
The callback measures in points with system fonts and fixed bundle fonts.
A new window or reopened plan starts empty. Even when dynamic links
support every feature, a plan without a list uses the original measurer.

Run `cargo test --locked -p exact-apple-session --lib mac_text::` to check
the callback count on identical, altered, colliding and evicted requests,
window isolation and bypass for large text. A changed split still makes
a worker call for 200 summaries with new logical IDs. No data reply or row
identity is cached by the measurer.

### Offscreen sample on Apple silicon, 2026-12-12

Before reuse, 50 switches measured 11.60 ms p50 and 16.26 ms p95. Sampling
located repeated CoreText measurement inside the main-thread application
of the worker reply. In three alternating instrumented runs per build, the
median of per-run p95 times for that step fell from 10.90 to 5.87 ms. The
corresponding full-switch p95 times were 17.21 and 11.77 ms. Switches over
16 ms fell from 35 to 3 per 150. The comparison included the shortcut
change and preceded the viewport retention change.

The table reports medians of per-run percentiles across three complete runs
of the optimized offscreen bundle, including viewport retention. The window
measured 1,250 × 800 points. Counts total all three runs.

| Action | p50 ms | p95 ms | Over 16 ms |
| --- | ---: | ---: | ---: |
| j | 0.46 | 0.75 | 0/72 |
| k | 0.42 | 0.70 | 0/72 |
| x | 0.47 | 0.80 | 0/288 |
| e | 1.50 | 2.10 | 0/72 |
| z | 1.55 | 1.82 | 0/72 |
| Tab through rows | 7.78 | 9.51 | 3/150 |
| Enter | 0.87 | 1.15 | 0/72 |
| Escape | 0.65 | 4.08 | 0/288 |
| ⌘K | 2.06 | 2.83 | 0/72 |
| Palette focus | 0.57 | 0.85 | 0/72 |
| Palette insertion | 0.81 | 1.12 | 0/72 |
| Search | 1.39 | 1.86 | 0/72 |
| Search insertion | 4.13 | 5.03 | 0/72 |
| Compose | 1.78 | 2.33 | 0/72 |
| Compose insertion | 0.63 | 0.76 | 0/72 |
| F13 | 0.01 | 0.02 | 0/72 |
| Held j at 30 ms | 1.05 | 1.35 | 0/120 |
| Held j at 60 Hz | 1.14 | 1.41 | 0/360 |
| Selection follow | 1.20 | 1.53 | 0/420 |
| Scroll at 120 Hz | 0.72 | 1.43 | 0/720 |
| 54-point bursts | 0.94 | 1.55 | 0/360 |

All 480 repeats advanced the cursor. None started a full period late.
Median process CPU was 7.0% for 30 ms repeat, 16.1% for 60 Hz repeat
and 10.8% for 120 Hz scrolling. Each run mounted 43 rows for 22 visible
slots, recycled 12,900 views across the 50 switches and created no views
on switches or Escape. Each had one app tracking area and zero key-loop
rebuilds.

Cold ⌘K dispatch took up to 11.44 ms and first field focus took up to
9.82 ms. The third Tab, the first switch after native text editing, took
52.86, 49.97 and 77.89 ms. These samples include deferred work on the main
loop. No timed action in these three runs exceeded 100 ms.

To attribute deferred work to the first edit, run a separate diagnostic
with `EXACT_MAIL_EDIT_TURN=1`. It records `first_palette_edit_turn` wall
and CPU time from the start of ⌘K through focus, insertion and the first
`beforeWaiting` boundary. The extra turn changes which event pays for
work still queued after focus (LLP 1258.001 D2.1). Leave the option unset
for comparable split timings.

On the M5 MacBook Air with a graphical login, the same three-run offscreen
exercise yielded a median split-switch p95 of 9.52 ms with 3 of 150 over
16 ms. All 480 repeats advanced without a full-period delay. Median time
to rows was 260 ms and through the first key was 261 ms. In separate cold
edit diagnostics the first command through insertion and a run-loop wait
took 35.49, 32.47 and 35.40 ms. The following switch took 6.41, 6.68 and
6.04 ms.

Median time to rows was 115 ms and through the first j was 116 ms.
An earlier run during concurrent builds took 874 ms to rows, missing the
500 ms goal. With no graphical login, AppKit logged service connection
failures. The requested 200 ms settling interval after the first two keys
took 0.21 to 4.15 seconds across these runs. The report records it separately
from launch and action timings.

### First edit in an Ibex3 window on the M5 MacBook Air, 2026-12-13

The first selection initializes AppKit cursor services. Allocating the shared field editor alone left median first edit at 29.43 ms, compared with 29.47 ms without preparation in six pairs of hidden windows with backing allocated at launch. Initializing the selection at the first idle boundary competed with the first rows and sender images. Across eight more pairs the median interval from rows to the first completed list key increased from 17.55 to 30.63 ms.

The following comparison starts the idle preparation after 100 ms (LLP 1258.001 D2.1). It uses 48 fresh processes, alternating order within each window configuration. The standard background exercise defers the window backing. A second hidden exercise allocates it at launch as a foreground window does. Each cell is a median in ms across 12 launches. First edit runs from ⌘K through insertion and the next run-loop wait. Combined times sum preparation and first edit within each launch.

| Measurement | Deferred before | Deferred after | Backing allocated before | Backing allocated after |
| --- | ---: | ---: | ---: | ---: |
| Rows to first completed list key | 14.32 | 13.35 | 16.94 | 17.47 |
| Editor preparation | 0 | 11.53 | 0 | 6.21 |
| First edit | 35.44 | 13.46 | 30.31 | 15.23 |
| Combined elapsed | 35.44 | 25.21 | 30.31 | 22.51 |
| Combined process CPU | 30.89 | 22.70 | 29.00 | 20.91 |

Four further pairs ran the full `mail::ibex_mail_on_appkit` exercise with `EXACT_MAIL_EDIT_TURN=1` and a deferred window, alternating order. Median first edit fell from 34.89 to 13.40 ms. Median subsequent palette focus was 0.84 and 0.83 ms. All 1,280 repeated keys arrived without a full-period delay and every sampled viewport was covered. Median time to rows was 117 and 160 ms, ranging from 108 to 425 ms across both builds. The exercise first makes the window key after timing the rows. Median peak resident memory across the full exercise was 138.0 and 139.9 MiB.

An eligible window that never edits can still pay the preparation cost. These runs exclude foreground compositing and physical input. The first-key comparison does not establish a launch speedup.

### Switching inboxes during launch on the M5 MacBook Air, 2026-12-13

Sixteen pairs of signed Ibex3 builds alternated order in hidden windows.
Each fresh process sent Tab 64 times starting as soon as the window
became key. Each switch waited for the new selection, 200 loaded messages
and a covered selection in the viewport. The exercise checked sender
images and subjects in the visible rows before sending the next key.

| Measurement | Fixed delay | Quiet interval |
| --- | ---: | ---: |
| Median first switch (ms) | 20.50 | 22.93 |
| Median of all subsequent switches (ms) | 6.85 | 6.78 |
| Median of the slowest subsequent switch per run (ms) | 29.40 | 7.31 |
| Subsequent switches over 16 ms | 16 / 1,008 | 1 / 1,008 |
| Longest subsequent switch (ms) | 48.00 | 20.20 |

With a fixed delay each run stalled once between switches 12 and 14.
Waiting for quiet (LLP 1258.001 D2.1) reduced the slowest subsequent
switch in every pair, by 8.05 to 40.76 ms. The one remaining delay
occurred on switch 51. The first switch still exceeded 16 ms in every
run. Its paired median increased by 0.46 ms. This exercise ends before
idle preparation and excludes display presentation and physical input.

Four separate hidden runs of the full Ibex3 exercise with the quiet
interval left time for preparation after the opening list keys. Median
time from ⌘K to first insertion through the next run-loop wait was
12.99 ms (12.82 to 16.95 ms). All four runs covered the viewport
and reported no late keys or missed movements.

### Native caption drawing during inbox switches on the M5 MacBook Air, 2026-12-13

This comparison allocates the window backing at launch and makes the
hidden window key after starting the worker, before the first rows.
The host pays for drawing when it commits the layer changes. Sixteen
pairs of signed Ibex3 builds alternated order, with 32 switches per
launch and the same selection and row checks as the launch experiment.

| Measurement | Reapply all captions | Keep unchanged captions |
| --- | ---: | ---: |
| Median first switch (ms) | 22.46 | 22.07 |
| Median subsequent switch (ms) | 18.01 | 17.10 |
| Median subsequent main-thread CPU (ms) | 14.61 | 13.12 |
| Median subsequent process CPU (ms) | 20.48 | 18.91 |
| Subsequent switches over 16.67 ms (using 1/60 s) | 496 / 496 | 416 / 496 |

The per-run median time after the first switch decreased in 15 pairs.
Main-thread CPU decreased in all 16, by 0.61 to 2.14 ms per switch.
Separate instrumentation found four native face draws per switch at
the median, falling to one for the changed title (LLP 1258.003 D1).
Most switches still exceeded one display period. The test counts work
through layout and excludes screen presentation.

### Following keyboard selection on the M5 MacBook Air, 2026-12-13

Four pairs of signed Ibex3 builds alternated order in background windows.
Both builds ran the same plan, Rust archive and key sequence. One sent
each clip movement to Core. The other used the measured quiet interval
and settled after the last movement. Each run sent 40 keys at 30 ms
intervals and 120 at 60 Hz. The first 20 moves fit in the viewport.

| Measurement | Report each movement | Settle quiet movements |
| --- | ---: | ---: |
| Reports during 160 keys per run | 140 | 16 |
| Mean process CPU at 30 ms (% of one core) | 18.57 | 13.74 |
| Mean process CPU at 60 Hz (% of one core) | 45.79 | 32.59 |
| Median of four 60 Hz run p95 times (ms) | 5.26 | 5.82 |
| Longest 60 Hz key through visible selection (ms) | 23.10 | 7.22 |
| 60 Hz keys over 8.33 ms | 10 / 480 | 0 / 480 |

All 1,280 moves reached the expected thread with its entire row inside
the clip. Neither build started a key a full period late. All four pairs
used less CPU at both rates. At 60 Hz the saving ranged from 9.76 to
17.66 percentage points of one core. The extra report after a quiet
sequence can fall outside the measured interval. The runs exclude
foreground compositing and physical input. The p95 results vary by pair.

## 8. Off-main Core for lists and workspaces

Release builds select the Apple engine worker by default for compatible
plans with a virtualized list or a scrolling workspace. Rows can be local or supplied
by HTTP, Ibex3 or a native store in the same window. Set `host.macos.workerEngine` to `false`
in `app.json` to keep Core on main. Setting it to `true` preserves the
capability checks in `host/macos/src/select.rs`. Development builds,
prebuilt hosts, signed update plans and plans requiring direct session
access keep Core on main.

Each macOS worker schedules one allocator pass after three seconds of
quiet following startup, a revision, a batch of replies, a route open
or a resize. A batch arms relief once if any reply survives delivery,
even when the last reply is dropped and no frame is taken.
Input and acknowledgements postpone a pending pass. Live scrolling
suspends relief even when a quiet interval suppresses scroll reports.
Count gesture starts and ends separately from the interactive flag on
each position report. A batch can finish while a gesture is still live.
The last gesture to settle starts a fresh interval. The utility queue
holds a weak reference to the session and releases the metadata lock
before asking malloc to return empty pages. Relief applies to the process.
Where the accounting trap identifies the four-argument deferred reclamation
flush, the worker also flushes the task's buffer using the borrowed task
port. The worker tests advance the deadline and check that eight passes
leave the task's send-right count unchanged.

The host keeps one immutable mapping of the bundled plan for the process
lifetime, using the verified expansion for a framed resource (D1). When
the base address and length both match, the worker can borrow that mapping
across startup. The decoder borrows node rows, bytecode, data and validated
string spans from it (LLP 1248 D4). A staged update retains its own bytes.
Both paths validate the input before admission. Validation of a stored
plan uses one private page and leaves the dispatch cache unchanged.

The product links select the owned bytecode decoder at build time. A
fixed product links paging only if its plan fits the compression budget.
Hosts that accept replacement plans also link paging because the next
plan may have a larger pool. A flat product links neither the codec nor
the cache. Check the release `hello_core` executable and the arm64 iOS
link rooted at `exact_session_create` for zero growth.

For owned bytecode of at least 64 KiB, the decoder tries independent
16 KiB LZ4 blocks. Pages that do not shrink stay raw. The payload, offsets
and at least one decoded page must fit in seven eighths of the original
byte count. The remaining budget holds up to 16 decoded pages, evicting
the least recently used first. Editing a clone detaches its bytecode into
one writable buffer. Appending preserves every existing offset. Replacing
the pool discards the old pages without decoding them.

The engine and script workers copy transient plans of at least 1 MiB
into private anonymous mappings. Dropping the copy after decoding
unmaps its pages. Smaller inputs and failed mappings use the heap.
The Apple session tests check bundle identity and the mapping threshold.
`boot_bytes` reads the copy after the caller frees its buffer and checks
that dropping the copy unmaps both the first and last pages.

The workspace uses its own window worker for input, layout and app
replies. AppKit owns the split view, table, panels and native editors.
Before a close or quit decision, check the engine, outstanding calls and
unreturned replies in addition to the store. An edit can still be queued
when the store is idle and the window looks clean. Review uses the
published unsaved state once those turns finish (LLP 1115.002).

Standalone AppKit apps link AVKit's inline player only when a video
requests `controls=true` or binds `controls` to an expression that can
enable them. A change to the controls or loop setting keeps the player
and playhead. An Origin app reports each request at its binding.
Both products refuse audio elements, which share the video node type.

A video in a virtualized list uses the same engine owner as the list.
AppKit reads the source, fit and playback flags from the displayed
snapshot. Changing pause or mute keeps the player and its position.
Recycling, removing a view and closing a session release the old player
even when another object still holds the view (LLP 1253.000 D1).

The AppKit tests `mail::video::list_video_on_appkit` and
`mail::video::list_video_on_main` decode a bundled clip, play and pause it,
scroll to another clip and remove the list. They retain each departed
view to check its player directly, including at shutdown.

An internal link can name a window independently of the route's entity
policy (LLP 1212.002 D3). Boot the window at that route and keep its
name across navigation. Reusing the name for a different destination
navigates the existing window. A name reader sees `main` in the primary
window and an empty name in an unnamed secondary. Bind the name before
running initial tasks. The launch handle shares the app, and the worker
owns its copy before the caller releases the handle.

The Settings shortcut on an internal link without a target opens
`settings`. A click, the app menu and the shortcut all activate the same
link. An explicit target takes precedence. An action keeps its own handler.
Show the active pane heading in the title bar. Disable minimize, zoom and
tabbing. Repeating the Settings command keeps the shown pane. Remember
its frame and pane for the same entry route and authorization epoch
during this run. Closing the window still retires its session.

The four dimensions in `host.macos.window` measure content in points.
`width` and `height` set the main window's opening size. Apply `minWidth`
and `minHeight` to the main window and every named window with
[`NSWindow.contentMinSize`](https://developer.apple.com/documentation/appkit/nswindow/contentminsize)
so the title bar leaves the layout its full minimum height. Clamp inherited
and restored frames to the resulting frame minimum before starting the session.

`menus::settings_link_opens_and_reuses_its_own_window` checks clicks,
menu commands, keys, pane titles, reopening and distinct names at one URL.
At the minimum frame it checks for 820 by 540 points of content with and
without a title bar and after reopening Settings.
`mail::list_windows_on_appkit` and `mail::list_windows_on_main` check page
names, navigation of an existing window and sign-out on both engine paths.

Set `host.macos.window.compactToolbar` to true for AppKit’s unified compact toolbar. Document windows use the system style by default. Route sheets keep their own style.

`host.macos.window.keepRunning` is a boolean that defaults to false.
In a regular app with this setting enabled or a status item placed, Close
and `hideWindow()` hide the primary window and keep its session. Refuse
`hideWindow()` otherwise.
A bare `focus()` restores the issuing window and clears its pending Dock
reopen. A launch action can hide the window before its first presentation.
On a Dock reopen request, bring the hidden primary window forward once,
even if another window is visible. Leave later requests to AppKit. Closing
an auxiliary window still retires its session. Quit still reviews unsaved
work. Stamp the setting in the bundle so a reused development host uses
the current manifest. Release builds omit the reopen callback by default.

`host.macos.activationPolicy` defaults to `regular`. An `accessory` app
sets `LSUIElement` and starts without a Dock tile or a main menu. Refuse
`navigate-new` as the selected launch mode because document windows need
a Dock tile. Read the bundle setting in the reusable development host on
each launch. Offscreen runs of regular apps keep the regular menu policy.

An accessory waits for its primary session to place status items in the
first accepted frame. With an enabled item, keep the window hidden until
a command shows it. Otherwise show it immediately. Show it again if its
last enabled item goes away while hidden. Without a way back, Close ends
the session and `hideWindow()` is refused even with `keepRunning`. The
accessory window tests exercise both initial states and both engines.

`choosing_a_pickup_location` checks two close and reopen cycles and Quit.
The list window tests check that the scrolled inbox and a second window
keep their state when the primary is hidden and a third window closes.

A multi-window list has one worker per window and one shared application
(LLP 1212.003 D1). AppKit can open or reuse a destination even when the
source window has no new frame. Until its first frame, a window reserves
its requested destination and checks the opening epoch. From then on Core
supplies the current destination. A link may request reuse on a route
without that policy. Check its requested URL against the live session
before reusing such a window.
On sign-out the application wakes the other owners, including idle ones.
AppKit checks each request against the current sign-out epoch before acting
and stops draining a session when its window retires.

The AppKit tests `mail::list_windows_on_appkit` and
`mail::list_windows_on_main` pop out a scrolled row, edit and reuse its
window, and open an independent copy. They check that the inbox keeps its
position, that closing a copy releases its session, and that signing out
closes both guarded windows.

In a network list, the window starts requests through the shared Apple
URL carrier. A worker wake drains the session, releases new requests and
saves updated answers for `keep` resources. The first frame can display
the saved rows while the next response is in flight (LLP 1240.002 D4).
The `mail::network` AppKit tests hold the second response until that frame
appears. They also scroll after each response. The mixed case checks 80
Ibex3 answers alongside the HTTP list.

A routed list can use the worker. AppKit posts internal links and Back to
the session that owns the list. Each route root has a view while mounted,
even when it has no paint. Hiding that view keeps the covered list and
its scroll position together. When an entry moves, reconsider both roots
and restore the visibility of any view the entry releases.

The AppKit tests `mail::list_navigation_on_appkit` and
`mail::list_navigation_on_main` open a link inside a virtual row, change
the top inset without resizing the window, check toolbar clearance and
use Command-[ to return to the same list at the same position twice.
On each visit, switch 32 points of top padding from the window inset to
a fixed length and back. Require the same revision and scroll view,
unchanged used padding and automatic adjustment only for the fixed length.
At a scroll position of 120 points the document must stay within half a
point of its original position in the window.
They then check the hit targets and all four edges of a stationary overlay (LLP 1263.000 D1).

Apply changed `scrollLeft` and `scrollTop` axes after the document and its
insets settle, before commands such as `scrollIntoView` (LLP 1172.023.000).
A live gesture keeps the clip until settlement. A scroller under an inert
ancestor waits until it can report its position. On activation a list
reports its clip once even if the new request leaves the origin unchanged.
The worker may have prepared different rows while the list was inert.
When an entry changes or disappears, retry pending writes after inset
layout. A split can uncover a retained list without moving its frame.
Keep deferred axes and their generation in the session, keyed weakly by
view. Allocate the table on the first deferral. A plan without authored
positions reserves zero bytes for it and for each scroller's requests.
An empty windowed list waits for its first rows. Unless a reveal has chosen the
window, the worker clamps the original request again as row measurements
change the range. Test the follow tolerance against that clamped offset.
For a changed vertical request above the start, AppKit uses the measured
end when the remaining gap is positive, strictly inside that tolerance
and at most half a physical pixel. This keeps pixel rounding from moving
the clip a full pixel away. Only the measured native position can fire a reach
action. With four initial rows, 100 rows of 90 points and a 360-point
clip, `mail::authored_positions_on_worker` and
`mail::authored_positions_on_main` check the last four rows at 8,640 points
and one end notification. A request for 8,639.5 must show the last four
rows too. Reactivating a retained list must show row 50 after a seek to
4,500 or row 0 when activation resets that request to zero.
`mail::retained::retained_position_on_split` checks that widening a
640-point window to 1,000 points exposes row 50 with one report. The first
worker publication must cover the clip at 9,500 points when rows
estimated at 90 points measure 360.

Lists with `scroll`, `reachstart` or `reachend` can use the worker. The
window posts the latest position through the same observation path as
other lists. A scroll handler needs each movement, so the window cannot
skip reports within a quiet interval. An edge handler alone retains
quiet intervals that exclude its armed edge. Core can append rows in
the edge action before it reports the resulting position (LLP 1172.002).

The AppKit tests `mail::scroll_actions_on_appkit` and
`mail::scroll_actions_on_main` check both owners. They cross the same
edge twice as the list grows, return to the start, repeat a position
and page a horizontal strip.

Within one scene update or appearance refresh, reuse the first eight
system fonts requested by labels, links and button titles. Match the
size, weight, slant, digit spacing and family. Resolve additional
faces normally. Release the lookup table at the end of the pass so
the next update can use the current system settings.

A list can use a bundled face, an installed family or a stack that falls
back to a system design. The window and worker resolve the same face,
glyph fallback order and digit spacing. Cache up to 64 resolved custom
fonts per window. A plan that uses only standard system weights and no
font family omits the worker font adapter. This includes a conditional
choice between regular and bold. Intermediate or open weights alone
select only the system design (LLP 1250.001 D1).

A balanced title or other Tier-2 text keeps the same engine owner as
the rest of the list. For each changed glyph row, the worker resolves
new face and size pairs in the session catalogue (LLP 1186.003 D4).
The published frame retains the immutable Core Text fonts. Reuse
previous bindings for unchanged rows. AppKit borrows a font from the
displayed frame until it takes another frame or closes the window.
The shaper and mutable catalogue stay on the worker.

`mail::list_shaped_text_on_appkit` compares rendered pixels with the
worker on and off at both ends of an 80-row list and after returning
to the start. The far end introduces a new font size and script.
In two hidden window runs per mode at 2×, 80 warm jumps per mode
took a median of 0.26 ms on the worker path and 2.82 ms on the
direct path to return from the scroll and settle calls. The median
through layout was 2.92 ms and 2.93 ms respectively. This excludes
display presentation and the first jump in each direction.

Round a label's natural width up to a device pixel before laying out
its siblings. At 2× a 40.25 point advance takes 40.5 points. The same
label takes 41 points at 1×. Read the window's backing scale at startup,
attachment and backing changes. Use it both for measurement and for
aligning the edges of mounted views (LLP 1190 C4, LLP 1250.001 D1).

The AppKit tests `mail::list_fonts_on_appkit` and `mail::list_fonts_on_main`
compare the published width to the pixel-rounded CoreText advance of the
drawn label at both ends of an 80-row list. They check the face, a
missing family, a missing glyph, an intermediate weight, italic serif
text and equal widths for tabular digits. `mail::system_label_widths_on_appkit`
and `mail::system_label_widths_on_main` check all 24 widths and origins
against the drawn fonts in a wide row and a narrow wrapping row after a
weight change. They check italic text on either side of a system face
transition and alternate 1× and 2× without resizing the viewport.
The scale change can arrive as a partial revision. Align every mounted
view to the new grid even when its layout box did not change. The same
windows check a nested button and its adjoining divider after fractional
moves and scale changes (LLP 1253.000 D1).

A virtualized inbox can display local HTML messages in a WebKit reader.
The worker selects the document for the displayed frame and receives
height observations. AppKit retains the guest across unrelated list
updates and window resizes. The reader supplies its own AppKit safe area to
WebKit and measures the page at the resulting width (LLP 1253.002 D2, D3, D6).

Native checkboxes, switches, pop-up buttons and sliders use the same
worker input path (LLP 1258.001 D1). After the timing samples the hidden
mail window turns on selection mode, checks rows at opposite ends of
the list and switches mailboxes. It archives a checked row distinct from
the cursor and checks the pop-up value, switch state and slider step.

Archive removes the checked messages or, with no selection, the active
message. Earlier removals stay out of the local inbox. After removing
the last row, keep the cursor on the last surviving message. One undo
restores the previous membership, cursor and checkboxes. The hidden
exercise records the first 24 consecutive removals in `archive_first_ms`
through the expected count and layout, then verifies the message IDs
outside the timed interval. It runs the page down to zero rows and
undoes the final removal. On a separate archive and undo, twelve
surviving views must shift by one row and keep their identity. Only
the one whose selection changes should request a repaint.

Keep the mailbox header controls in place while the selection changes.
Reserve room for both mailbox names, five digits in a thread number,
three digits in each count and the longest mode name. Use tabular
digits for the numbers. Once the natural image has loaded, check the
native frames through mailbox switches, selection, opening a thread,
composition, archive and undo. The frames must fit the minimum window
width and the labels must fit their frames to within a pixel of rounding.

External links can share the list worker. AppKit resolves them from the
displayed frame without borrowing Core. The mail test substitutes a
window-local opener and checks mail and web destinations by accessibility,
mouse and Return. It switches mailboxes during a press to check that
releasing the mouse cannot activate a replacement link.

Right-click menus can share the list worker. The mail window checks
two different rows and a repeat click on the second. It activates
the native menu item, rejects a superseded action and scrolls the
target out of view before trying its old menu again. It also sends
right clicks to a plain row and a button inside a listening row
(LLP 1258.001 D2).

A hover handler can run on the same worker as a virtualized list. From
one AppKit hit, the nearest enabled ancestor or hit view with a hover
handler owns the transition. A button inside that row can take clicks and
set the hand cursor without hiding the row action. Post leave and enter
against one displayed revision, then take the next one. During live
scrolling clear the old target before recycling and wait until settlement
to hit-test for a new hover target. The mail test moves onto Archive,
crosses into a sibling row and scrolls that row out of view and back.

Raster images, system symbols and SVG can appear in a worker list.
An option whose icon comes from data shows the same system symbol as a
literal reference to the icon. Check the first mount and reuse of a
keyed row with a different icon (LLP 1190 C7).

AppKit clears the old bitmap on a source change. It batches natural sizes at the
end of the turn so a cache hit during scene application cannot reenter the
presenter. A full queue leaves the batch pending for retry. A replacement
measurement supersedes the previous one for that node, and Core checks the
session, generation and source before applying dimensions (LLP 1011).
Core commits all changed sizes in one layout turn. It records dimensions
only after that turn succeeds, keeps one generation per image node and
discards entries when their nodes leave the scene or change generation.
An unchanged batch makes no layout turn.

A plan with image handlers links the shared Apple image result coordinator
(LLP 1172.023.000 §5). Queue the selected outcomes until the host accepts
the scene. Discard results that arrive after refusal until the next
apply begins. Match the mounted view, node generation, source kind and exact
UTF-8 bytes again before posting. A resize that keeps usable pixels is
neither a new load nor a terminal failure. Retirement drops pending results.

When the same image view and source survive a generation change, send
the natural size once for the new generation. The view can reuse a
matching bitmap. A pending decode reports only to the current generation.
If the previous decode failed and left no pixels, retry for the new generation.
If a requested symbol cannot be drawn, keep the previous pixels visible
and wait for a successful drawing to report the size. Changes in backing
resolution alone do not repeat a measurement.

Draw system symbols into a bitmap at the destination window's scale.
An implicit AppKit context can choose the primary display instead.
Use the scene size until attachment and the pixel-aligned bounds once
placed. Recheck the scale on attachment and backing changes. Keep the
symbol's natural size in points. For SVG, update the scale of the
container, groups and shapes in place, preserving the baked paths.

Reuse the current symbol while its source, size, scale, appearance,
fit, tint and paint mode match. An opaque monochrome tint preserves the
symbol mask, so a new tint can use the displayed bitmap. After a
translucent tint, draw the symbol again to restore the original mask.
Apply tint through the alpha of the source for both raster images and
symbols. A transparent tint leaves no visible pixels. Recycle clears
the bitmap and its drawing state.

The Mac loader shares ImageIO decoding with the Apple remote image
loader (LLP 1240.003 D4). Choose the thumbnail limit after accounting
for orientation. A 40 by 20 source covering 10 by 10 pixels needs a
20 by 10 bitmap. The same source contained in 40 by 10 pixels also
needs 20 by 10. Keep the original pixels for unscaled images. AppKit
can fall back to the original frame if ImageIO cannot make a thumbnail.
Only hosts with images include this code.

Configure a recycled image with the incoming frame before AppKit places
the view. Recheck the required pixels on placement, fit changes and
display scale changes. Keep the current bitmap when it supplies enough
detail. During live window resizing, defer upgrades until the resize
ends. While a decode runs, keep the latest target and check it when
the result arrives. Recheck remote waiters after calling completions
so a second size can use the same response. Report natural dimensions
only when they change. A failed upgrade preserves the displayed pixels.
Changing the source or recycling the view clears them immediately.

During a PNG capture, clip each material backdrop to its own bounds.
AppKit can otherwise clear the photo and text behind a glass button.
Restore each changed clip after the copy, including on failure. The
owner and the glass group keep their original overflow during capture.

Keep the displayed tint on the image layer while the decoded bitmap
and resolved tint match. A border, background or frame change can reuse
those pixels. Removing the tint restores the decoded image. Apply the
crop when the fit, radius or backdrop changes, including when the source
is empty. The image test checks bitmap identity through layout and
border changes, compares pixels across tints and replaces the raster
at a higher resolution for both bundled and remote cache hits.

Publish the resolved font size and weight for standalone symbols as well as
button symbols. Ask AppKit for a standalone symbol's natural size with
both values. Fall back to the system font size and regular weight for
missing values. A weight change invalidates the glyph even if the frame
and ink stay fixed. Only reuse a tinted mask at the same size and weight.
The placed frame and display scale size the bitmap. Neither changes the
intrinsic measurement. If a bitmap allocation fails, retry on layout at
the requested point size, even when the frame stays the same.
The image test places a hexagon at its measured
size, resizes it, then changes its font size and checks the new report.
At 24 points, changing regular to black must change the bitmap. Repeating
black must reuse it without a new measurement.

Fit the symbol within the bitmap before drawing it. Stretch for fill,
preserve the aspect ratio for contain and cover, and center the natural
size for none. Scale-down uses contain only if the symbol would exceed
the box. Keep the bitmap the size of the box even when the drawing
extends beyond it. At 1× and 2× the image test compares a contained
paperclip with the padded original, and a covered one with the center
third of an enlarged copy. Changing fit alone must replace a stale
crop without sending a new size.

The image test changes a 64-point square from contain to cover, doubles
the scale and grows the square to 96 points. For a 512 by 256 source,
the decoded widths are 64, 128, 256 and 384. Shrinking reuses the last
bitmap. Switching to unscaled needs all 512 pixels.

Each window keeps up to 48 MiB of decoded raster pixels. Compare the
source by UTF-8 bytes when updating an image view and when looking up
its pixels. Two canonically equivalent paths can name different images.
Key each decode by bundled path or resolved URL, requested pixel dimensions
rounded up and fit. Keep the key with each pending request so a completed
decode serves only matching requests. The image test alternates between
two spellings of the same filename and checks the displayed bitmap for
both bundled paths and URLs.

A hit for a bundled or remote image moves that size and fit to the most recently
used end of the list. Evict from the opposite end until the next bitmap
fits (LLP 1240.003 D2). Each hit and each eviction takes constant work
in the number of images. The image test fills a two-image cache, reuses
one image and checks which survives a third insertion on both paths.

Bundled images and system symbols need no network session or disk cache.
For a remote image, the window's serial disk queue resolves the cache
path, hashes the URL and checks the stored bytes. Only a miss creates
the window's shared network session. Create the cache directory on the
first write. Register the completion handler before making a task
available for cancellation. If the last waiter has already left, cancel
the suspended task (LLP 1240.005 D1).

The mail fixture uses a bundled 40 by 20 bitmap at its natural size in the
header and cropped to a circle in each row. Use the session window’s
backing scale when requesting each decode, including before a new row
joins that window. Otherwise detached and recycled rows can request
different pixel sizes for the same avatar. The first mailbox switch
checks every visible sender and bitmap before row edits can warm a
second size in the image cache.

When a row changes owners, keep a finished, untinted bundled bitmap on
its layer if the new bundled path has identical UTF-8 bytes. Clear the
old label and size callback. Give the new owner a fresh size report even
if the generation matches. Recheck the requested pixel size so a failed
upgrade in the old row cannot suppress a retry. Discard pending, remote
or tinted images on transfer. The mail test observes the avatar layers
across a jump and requires both row reuse and zero bitmap writes.

Measure launch from process start. Record the first laid-out rows
(`launch_rows_ms`), then send J without waiting for image decoding.
Record `launch_first_key_ms` when the cursor has moved and its row is
visible. Record `launch_ready_ms` once the header has its natural size,
the first avatar has pixels and no images are pending. Check that the
same selection is still visible. Use this last time for the combined
launch budget.

A list can use `focus`, `blur` and `setScheme` on the worker (LLP 1258.001 D3).
The mail test opens the palette with Command-K and search with slash.
It waits for the new input to own the window's field editor and inserts
the first character. It then blurs and refocuses the mounted input while
changing the window appearance, keeping the typed query.

A supported list can include dialogs. The mail test opens a glass keyboard
shortcuts panel, vetoes the first dismissal, allows the second without an
edit, then reopens the panel and closes it by command. Both the native
store and Ibex3 use the same AppKit path (LLP 1258.001 D2.2).

The application worker owns the VM and store. It exchanges owned batches
through the window. Only the engine worker applies replies to Core and
settles the resulting turns. It also owns layout and text measurement.
AppKit handles the native scroll view, editing and applying the
published scene on main. The first list layout fills the measured viewport
before publication. The window reads the shown identity, scroll intervals
and test identifiers of the revision it takes. A later turn cannot change
them while that revision awaits acknowledgement. Closing detaches the wake
target and signals stop without waiting on the window thread.

The §7 tests run the same mailbox with two providers. Filter to
`mail::ibex_mail_on_appkit` for TypeScript or `mail::bounded_mail_on_appkit`
for the store. The store holds all 100,000 threads. TypeScript computes the
requested 200 rows. A separate test compares every field at both ends of
both mailboxes. Use `EXACT_APPLE_WORKER=0` for the main-thread baseline or
leave it unset to exercise default selection. Each test verifies the
selected engine, coverage of the first viewport and the visible rows over
400 scroll steps, and the final selection after two bursts of 16 keys.
Use `EXACT_MAIL_VISIBLE=replay` for two round trips in a foreground window.
Use `EXACT_MAIL_VISIBLE=acceleration` for the §11 accelerated round trip
with the window hidden. Both require a connected display. In a staged
mail test, `--exact-background` selects the hidden run. Add `--replay`
for the 400-step control. Record the interval between callback entries
separately from display timestamps. At the first callback with the
largest batch, record the clip position and how many views were new.
Before starting the five idle seconds, check both AppKit scroll reports
and the worker. A worker publication can outlive the last clip movement.
The display link paces the clip movement and checks the preceding frame's
mounted rows. Dispatch measures time spent in the input handler. A run-loop
wait after a scroll can precede worker completion. Neither measurement
establishes when the display presented the pixels.

Count display timestamp gaps and callback entry gaps separately. Each
is late above 1.5 display periods. For each late callback record both
gaps, time remaining to its target, main-thread CPU and the number of
views created or recycled since the preceding entry. A late callback can
have a normal display timestamp interval. The next timestamp can jump
even when the next callback arrives immediately. Start a new sample for
the scroll, excluding the key sequence from both peaks and counts.

### Frame deadlines on the 60 Hz M5 MacBook Air, 2026-12-13

A separate test ran the Mac wake code with a screen display link and
120 consecutive deadlines at 60 Hz. A hidden window supplied a visible
occlusion state. Eight pairs alternated which version ran first. Each
run delivered all deadlines. Reusing a link across deadlines reduced
subscriptions per run from 120 to one. Median main-thread CPU per run
fell from 19.16 to 11.16 ms. Four intervals between wakes exceeded
25 ms with separate links and five with reuse. This isolates the wake
code from application work and does not measure visible frame rate.
The mailbox replay drives its own display link independently.

### Display callback delays on the 60 Hz M5 MacBook Air, 2026-12-13

Six pairs of signed, hidden Ibex3 runs exercised the same 400 positions
in both orders. The display link and a 60 Hz main run-loop timer drove
the same clip and checked the same rows. Of 2,400 intervals per driver,
20 display callbacks and three timer callbacks were more than 25 ms
apart. Eight display callbacks had already passed their targets.
The longest gap was 109.79 ms, with 0.47 ms of main-thread CPU and no
row mounts. The timer's longest gap was 54.24 ms. All runs covered every
viewport and delivered every key.

Separate samples during both motion and rest found the main thread
waiting in a display status query before the display link called the
fixture. The mailbox plan runs without frame-paced wakes. These hidden
measurements do not establish the cause of every gap or the timing of a
physical scroll.

Eight signed, hidden runs compared Ibex3 with a separate AppKit process
on the same screen. Both recorded callback entry times on the same
monotonic clock. The AppKit process also ran an 8 ms timer on its main
loop and another on a background queue. Of 3,200 mailbox intervals,
nine callback gaps exceeded 25 ms. Eight overlapped a display callback
gap over 25 ms in the other process. None overlapped a timer gap over
25 ms. The longest mailbox callback gap was 31.04 ms. No mailbox
display timestamp gap exceeded 25 ms. All scroll positions were covered.

Two foreground runs of the signed Ibex3 mailbox used 20.04% and 20.88%
of one core over 400 steps each. One of 800 intervals took 33.33 ms
with 63 views created or recycled and 9.89 ms of main-thread CPU. All
other callbacks arrived within 25 ms of the preceding one. No targets
expired. Both runs sent 68 scroll reports and reached 6,442 points,
returned to zero, covered all rows, delivered all 64 keys and sent no
scroll reports during the five idle seconds. These automatic runs used
no trackpad input.

### Visible replay on the 60 Hz M5 MacBook Air, 2026-12-12

One native-store run per build used the same driver and 1,250 × 800 window.
Both covered every visible row, delivered 64 keys, reached 6,442 points
and returned to zero. Both sent 68 scroll reports, remained visible and
issued no scroll reports during five seconds idle.

| Measurement | Main | Worker |
| --- | ---: | ---: |
| Scroll dispatch p50 / p95 (ms) | 0.112 / 6.532 | 0.106 / 0.191 |
| Slowest scroll dispatch (ms) | 21.99 | 0.85 |
| Display intervals over 1.5 periods | 3 / 452 | 0 / 400 |
| Time for 400 movements (s) | 7.60 | 6.68 |
| Process CPU during movement (% of one core) | 18.0 | 20.1 |
| Key dispatch p95 (ms) | 3.91 | 0.09 |
| Key through matching selection and run-loop wait p95 / max (ms) | 4.31 / 8.59 | 3.59 / 21.30 |

The driver waits for a run-loop boundary before issuing the next movement,
so callback counts can differ. One worker key exceeded a display period.
These trials measure automatic clip movement. They do not establish a
change in trackpad latency or energy use.

### Ibex3 input checks on the same Air, 2026-12-12

In one physical run, the list traveled 32,012.5 points over 13.46 seconds.
All 453 clip movements reached the next run-loop wait within 2.20 ms
(p95 1.29 ms). The display link recorded 28 late intervals out of 778,
with a 42.65 ms maximum. A late interval exceeds 1.5 display periods.
Coverage held throughout. This run does not establish a reduction in late
intervals during physical scrolling. The 64 automatic key repeats before
scrolling reached the matching selection and run-loop wait in 3.97 ms
at p95 and 6.07 ms maximum.

Two automatic 400-movement runs compared the ordinary quiet interval with
one narrowed by 15% of a viewport at each edge. The narrower interval
reduced peak created or recycled views per callback from 54 to 36, raised
scroll reports from 68 to 109 and recorded two late intervals versus zero.
Keep the ordinary interval. Both runs settled with full coverage and zero
idle scroll reports. Neither run missed a key.

## 9. Text drawing in recycled rows

A text view keeps its normalized string and layout inputs. Drawing a new
image builds the styled text. A paragraph with links also uses it on the
first hit test or accessibility query at a given size, since the row
can reuse a cached image.
Keep the link rectangles with the view and discard them when the label
changes. The accessibility label comes from the string even before the
first draw. Recycling clears the old string, layer contents and
accessibility identifier.

For a Tier 1 paragraph with text children, read the leaves in document
order from the same snapshot on every descendant edit. Resolve the
whitespace of each run across boundaries (LLP 1186.005 D1). A single
attributed string carries the fonts, spacing, decorations and colors
through drawing, selection and tail truncation. Its plain text supplies
the accessible label. Key shared images by the run ranges and styles
and by the active appearance, since a child can change color while the
parent keeps the same ink. The two system label width tests check
advances and pixels across edits, appearance changes and scale changes.

Resolve the default label color and the default SVG `currentColor` in the
inherited AppKit appearance. A vibrant appearance can change opacity
within the same light or dark scheme. A view reuses its last text bitmap
only under the same appearance. Authored colors still follow their
light and dark values. Both label tests compare the title pixels and
icon stroke to AppKit across eight appearances, including the vibrant
and high contrast variants.

Track whether the view drew a background, border or rounded corners.
AppKit can coalesce updates, so the next label configuration alone cannot
tell whether the layer still carries the previous paint. Clear that paint
on the first plain draw or on reuse, whichever comes first. The scroll
exercise counts zero writes to the four box properties when drawing and
recycling a plain label. It checks both ways of clearing a badge.

In §8 worker builds, a scroll view can reuse a short label's immutable
image. The key includes the text, font, alignment, decoration, spacing,
line height, clamp, ellipsis, resolved foreground color, exact point size,
backing scale and bitmap color space. Labels with box paint draw separately
because padding affects glyph placement. Strings over 64 UTF-8 bytes
bypass storage. Charge each image its actual row stride times its height,
including padding. Each scroll view retains at most 128 images. Images
up to 64 KiB share a 2 MiB allowance. Recycling the scroll view releases
the cache.

Live scrolling cancels eviction. After settlement or any cache hit or
insertion at rest, one timer drops the shared images after 2.5 seconds
of quiet. That gives their pages half a second to become available
before the worker's allocator pass when both timers start together.
A mounted label keeps its image in the layer. Detaching the view or
deferring a new drawing clears the old pixels. The row drawing check
evicts the cache, verifies reuse on screen and compares pixels after
a deferred draw and after reattachment.

A mounted list can extend well beyond the clip. Defer drawing a new
label bitmap outside the clip and its preparation margin. Keep the
label’s layout and accessibility state current. When the clip moves
or a row moves into view, request display for the returning labels.
A window snapshot draws all deferred labels.

During a live scroll,
cache prepared labels on the same terms as visible ones so a reversal
can reuse them. When the list is stationary, a label outside the clip
can reuse any cached image and can add one up to 16 KiB, the average
share of the small image allowance across 128 slots. For larger misses,
draw the label but only record its hash or store its pixels if some part
of the label intersects the clip. Convert the label bounds to clip
coordinates because AppKit can extend a view’s visible rectangle into
the prepared rows. This keeps prefetched rows from displacing large
labels in the viewport. The scroll exercise moves a nested label one
point into view and back out, checking both admission and reuse.

At 2× scale or higher, a single line of preview text can exceed 64 KiB.
For images above 64 KiB through 128 KiB, remember the last 64 distinct
key hashes in insertion order. Admit a preview when its hash recurs.
A collision can admit an extra image, but retrieving pixels always
requires the full key. This lets a list reuse previews across mailbox
switches without keeping images for each message scrolled past once.
Cap all cached pixels together at 5 MiB. Larger images bypass storage.

Draw scroll-view labels without box paint or ellipsis in the window's
RGB color space when it supports output in the standard range. This
lets Core Text convert the ink before drawing and saves a conversion of
the whole image during the layer commit. Use device RGB elsewhere.
Reconsider the profile when the backing changes, even at the same scale.
The mail test switches between sRGB and Display P3 at a fixed scale. It
checks the image profile, the premultiplied ink and reuse after recycling.

Use second-chance replacement. A cache hit marks its slot. Before inserting
an image, free enough slots to meet all limits. Visit slots in circular
order, skipping vacancies. While the small images exceed their allowance,
visit only small images. Clear and skip marked slots and evict unmarked
ones. One pass clears all eligible marks. Reuse
vacancies before growing the array. Repeated senders can survive a stream
of unique subjects. Once a sender stops recurring, it can be evicted on
the next pass. The scroll exercise fills the pixel budget with 64 padded
bitmaps, hits the first, then inserts one twice their size. Only the
second and third bitmaps leave. It also checks a pass over 65 distinct
previews, readmission on repeat, the scale and size bounds, and eviction
under each byte limit in a mixed list.

The §7 mail test checks sharing for checkboxes and repeated senders, and
separation for weight, text, selection, appearance, fractional width and
letter spacing. It checks a recurring sender among unique subjects,
eviction once reuse stops, a full cache with every slot marked, the length
and image size limits, and the removal of a recycled view's old image
and accessibility label. An offscreen comparison on M5 Ultra
matched the labels and bitmap bytes for 1,564 samples in each of light
and dark appearances.

### Repeated inbox labels on the M5 MacBook Air, 2026-12-13

Three sets of 16 pairs repeated the §7 native caption experiment with
the same native caption updates in both builds. Each launch switched
inboxes 32 times. Both builds went first equally often. A separate
instrumented comparison counted 112 and 91 new text bitmaps at the
median after the first switch. The repeated labels included sender
names, checkboxes and unread markers.

| Measurement | Insertion order | Second chance |
| --- | ---: | ---: |
| Median first switch (ms) | 22.23 | 21.62 |
| Median subsequent switch (ms) | 17.13 | 16.31 |
| Subsequent switch p95 / p99 (ms) | 18.62 / 20.59 | 18.53 / 23.81 |
| Subsequent switches over 1/60 s | 1,279 / 1,488 | 383 / 1,488 |
| Subsequent switches over 25 ms | 9 / 1,488 | 9 / 1,488 |
| Median subsequent main-thread CPU (ms) | 13.16 | 12.37 |
| Median subsequent process CPU (ms) | 18.89 | 18.10 |
| Median peak resident memory (MiB) | 130.77 | 129.31 |

The median subsequent switch took less time in 44 of 48 pairs. Paired
changes ranged from 1.25 ms saved to 0.94 ms extra. The p95 increased
in two sets and decreased in one. The runs show less typical work and
still include stalls. They exclude screen presentation and physical
input.

In two further pairs, hashes of label strings, image dimensions, row
strides and bitmap bytes matched at each switch. Each launch checked
1,800 label positions including 1,560 nonempty bitmaps across four light
and four dark switches.

### Drawing in the window profile on the M5 MacBook Air, 2026-12-13

Two sets of 16 pairs repeated the §7 native caption experiment with
second-chance replacement in both builds. The order reversed between
sets. Each launch switched 32 times in a hidden window with backing.

| Measurement | Device RGB | Window profile |
| --- | ---: | ---: |
| Median first switch (ms) | 21.91 | 17.36 |
| Median subsequent switch (ms) | 16.44 | 12.23 |
| Subsequent switch p95 / p99 (ms) | 18.67 / 26.90 | 14.43 / 17.98 |
| Subsequent switches over 1/60 s | 352 / 992 | 18 / 992 |
| Subsequent switches over 25 ms | 11 / 992 | 4 / 992 |
| Median subsequent main-thread CPU (ms) | 12.45 | 8.31 |
| Median subsequent process CPU (ms) | 18.24 | 13.96 |
| Median peak resident memory (MiB) | 129.46 | 113.48 |

The per-run median subsequent switch improved in all 32 pairs, by
2.77 to 5.41 ms. The longest switch after the first still took 35.38 ms.
These runs exclude physical input and screen presentation.

A separate pair compared 1,560 nonempty label images after drawing them
into the window profile over four light and four dark switches. Strings,
dimensions, alpha, red and green matched across all 11,545,984 pixels.
Blue differed by one 8-bit level in 314,948 pixels. The two paths round
at different stages of color conversion and antialiasing.

### Offscreen Ibex3 scrolling on M5 MacBook Air, 2026-12-12

Three paired runs per step size alternated build order. Each run moved
the clip through two round trips with a 17 ms wait per step. For each
publication after startup, the timer covered applying the revision,
drawing dirty text layers including buffered rows, and counting distinct
label images. Both builds handled the same number of views at each speed.
Peak distinct images fell from 192 to 126.

| Step (pt) | Updates per build | Apply and draw p95 (ms), before → after | Updates over 16.67 ms, before → after | Maximum (ms), before → after |
| ---: | ---: | ---: | ---: | ---: |
| 64 | 201 | 10.61 → 8.95 | 0 → 1 | 15.03 → 19.40 |
| 128 | 90 | 16.87 → 14.70 | 7 → 0 | 22.17 → 15.54 |

A second trial used the Air's 60 Hz display link with the window hidden.
At each speed each build ran three 400-step sweeps. The table counts
intervals over 25 ms separately from row updates over one display period.
Every sampled viewport was covered.

| Step (pt) | Apply and draw p95 (ms), before → after | Updates over 16.67 ms, before → after | Late callbacks per 1,200, before → after |
| ---: | ---: | ---: | ---: |
| 64.42 | 9.90 → 7.79 | 0 → 0 of 198 | 0 → 1 |
| 128.84 | 17.46 → 13.59 | 17 → 3 of 171 | 2 → 2 |

At the faster speed two updates with sharing took 33.30 and 52.05 ms.
The slowest update without sharing took 24.50 ms. The lower p95 did
not produce fewer late callbacks. Both trials exclude compositing and
scanout. The effect on physical trackpad scrolling remains unmeasured.

## 10. Keeping fast list refills small

Core allows a measured list to skip scroll reports within a quiet interval.
It also expands the buffer ahead of a jump of at least 0.45 viewports
since the previous report. At some speeds the first movement outside the
interval crosses both thresholds. That turns steady scrolling into repeated
large batches of AppKit views.

For vertical lists using the §8 worker, project one more movement of
the same size and direction, clamped to the document. When moving away
from the last accepted report, queue the current clip offset if the
projection reaches the jump threshold. Do this even inside a widened
quiet interval. Waiting for its boundary can make small steps add up
to another jump. Skip the early report if the quiet interval reaches
the end of the document in that direction.

When the interval still covers the trailing document edge, a refill
can require a whole batch of new views. Report before the projected
movement leaves the interval in the other direction, even below the
jump threshold. In the middle of the document, the usual rule lets
the list reuse rows leaving the opposite edge. The mail test pins an
interval of 0.36 viewports ahead. Four steps of 0.08 trigger a report
at either end and stay quiet in the middle.

A busy main loop can process several batches of input without reaching
`beforeWaiting`. A worker window uses a single one-shot observer at
`beforeSources` and `beforeWaiting`. The first of these boundaries posts
the latest offsets so the worker can refill the list during the next
batch. No extra wake is needed. A window running Core on the main thread
keeps the `beforeWaiting` boundary. The AppKit test moves the clip from
120 back to 110 points and runs one turn with no time to sleep. Only 110
reaches the worker.

Later movement in the same turn replaces any queued offset, including
on reversal. Record the reported offset only when the engine accepts
the post. Recycling the scroll view clears both offsets. Core still
chooses all mounted rows and the size of the buffer. At either end of
a list, Core can retain rows within the space left by the clipped
buffer (LLP 1190 C10). Reversing direction can then reuse the same
views. AppKit reads the quiet interval from the measured rows as usual.
If the clip turns within this interval, the distance between reports
can be small even at high speed. Core uses the previous lead on the
first step back within the limits of LLP 1190 C10. This lets AppKit
recycle the rows leaving the window before the next large step.
If the clip turns twice near the same edge, the second turn can need
those edge rows immediately. Keep them within the existing window
when the full buffer ahead still fits (LLP 1190 C10).
In a dense list the last report can be over a viewport from the edge
while the clip still reaches the edge without a report. On the first
step back, retain the measured rows ahead within the same limit. This
avoids dropping rows just before the clip needs them again.

If the worker queue fills, keep the unaccepted position in the window's
pending reports. Retry after draining the worker, including a wake that
brings no new scene (LLP 1250.001 D2). A later movement replaces the
pending one. Check the session, publication generation, view and node
generation before retrying. Across revisions, resample only live motion.
A completed offset still uses the worker's reserved capacity.

The first movement can outrun the initial window. In a 758-point
viewport with 36-point rows, the usual 43 rows end at 1,548 points.
A first step of 805.25 points needs coverage through 1,563.25.
At an opening edge the extra eighth of a viewport in LLP 1190 C10
brings the count to 45 on a list without a scroll handler. This costs
two rows before the first scroll. A list with a scroll handler can
spend more of the clipped buffer on two movements in the same turn
(LLP 1270.005).
Exclude this reserve from the quiet interval at the edge. With 50-point
steps the projected position at 250 is 300, so AppKit reports 250 before
the clip accelerates to 400. The host still posts the actual position
without waiting for the worker.

A distant jump uses a smaller buffer than continuous travel. On landing
at or near either end, use the clipped part of that buffer for the first
movement back into the list (LLP 1190 C10). For dense lists, keep
available rows up to a jump threshold on each side. A jump from
the end to the middle can cross a partial row on each side. Trim
only the excess so the next jump back to the edge can still reuse
the other rows. Keep reporting movement until the list leaves the
compact window.

After a refill, Core measures the new rows. If their measured window
matches the placement and its subscriptions still hold, the worker
can keep that placement (LLP 1190 C10). AppKit still receives the
quiet interval for the committed measurements.

A delayed display callback can be followed immediately by another.
During sustained travel over a viewport per step, Core reserves space for a
burst within the existing maximum lead (LLP 1190 C10). As the document
ends, keeping the unused part behind the clip lets a fast return reuse
those rows. A turn inside the quiet interval can hide part of that
movement from Core. In a dense list, prepare for the burst even on a
shorter step if two steps would leave at least a row uncovered.
If a dense list needs to extend the buffer during a fast movement,
doing all the work in one refill can delay the rows needed first.
Away from the ends, Core can spread the growth across two movements
while keeping the next two steps covered within the lead limit.
As a dense list slows into an edge, keep the measured rows that fit in
the clipped part of the three-step buffer. Entering the padding at either
end still leaves those rows available for the return. Measure the buffer
from the row bounds and report the actual clip position, including padding.

A return can accelerate before the worker replies. Even without a previous
fast movement, allow three steps ahead up to the ordinary limit of one and
a half viewports. Carry a larger reserve forward for up to three current
steps and release it as movement slows (LLP 1190 C10).

A scroll handler receives each position. For a dense list reporting those
movements, grow the reserve gradually toward two viewports ahead. Allow
more during acceleration and keep the far row on a turn. Use the remaining
space inside the fast window for rows already mounted behind the clip.
When the step fits in one viewport, reserve up to two such steps of
those rows before filling the forward buffer (LLP 1190 C10). A worker
reply for the previous direction can then cover a pair of movements
back through the list without another refill. This leaves the opening
cost and the 5.2-viewport window limit unchanged.

The mail test holds the quiet interval fixed near the end of the list.
Small steps and a reversal stay quiet. Two successive movements of 0.17
viewports queue the second position. Reversing again before the flush
replaces it and produces one report. In a widened interval, the fourth
step of 0.10 viewports queues a report in either direction. Moving
toward a fully covered document end stays quiet until settlement.

### Ibex3 replay on the 60 Hz M5 MacBook Air, 2026-12-12

One instrumented foreground pass per build used the §8 replay with 50
steps per leg. Each pass moved the clip 128.84 points per display callback
for four round trips. Of 24 late intervals in the first pass, 23 included
new or recycled views. The slowest such update took 63.66 ms elapsed and
21.03 ms of main-thread CPU. The other long intervals also included
substantial CPU work. Row update time below includes the time inside
AppKit while applying revisions between callbacks with new or recycled views.

| Measurement | Before | Earlier refill |
| --- | ---: | ---: |
| Late display intervals over 25 ms | 24 / 400 | 0 / 400 |
| Longest display interval (ms) | 72.54 | 16.80 |
| Row update p95 / maximum (ms) | 27.43 / 63.66 | 11.76 / 18.56 |
| Peak views created or recycled per callback | 132 | 48 |
| Scroll reports | 59 | 164 |
| Elapsed time (s) | 7.13 | 6.68 |
| Process CPU time (s) | 2.08 | 2.48 |
| Process CPU (% of one core) | 29.2 | 37.2 |

Both passes covered every viewport, delivered all 64 repeat keys, settled
at zero and posted no scroll reports in five idle seconds. More frequent
refills cost CPU. In a separate hidden pass at 64.42 points per movement,
both builds applied 66 row updates and created or recycled 3,444 views.
Display intervals measure callback timing. A single automatic comparison
does not establish physical input latency.

## 11. Drawing and ordering during live scrolling

For wheel events without a gesture phase or momentum, the receiving
scroll view stays live until 120 ms after the last event. A native
gesture takes over settlement if it begins during that interval.
The navigation check moves the clip eight times inside the quiet
band and expects one final report.

A native button keeps the cell’s drawing on its layer. Reuse the
bitmap across scroll redraws while the caption, symbol, bezel,
highlight, size, raster scale and appearance stay the same.

In a painted row, layout requests another draw only when the bounds
differ from the last draw. A solid fill can use the backing layer alone.
A divider can use a separate edge layer at every size. Neither layer
arrangement tells us the bounds changed. A scene change or an appearance
change can still request a draw at the same size. Forget the recorded
bounds on reuse.

The scene configures the clip before placing the view. Fit the mask to
the placed bounds during layout and keep its authored path. Both
`scroll_actions` window tests check the first placement, eight unchanged
layouts with a fill and with a divider, and the new edge after resize.

A repaint keeps the measured document size while the inputs to the
extent calculation stay fixed (LLP 1253.000 D1). The navigation test
places a scroll view eight more times without measuring its descendants
or moving the clip. A whole scene, a node change, a removal, a dialog
update, an extent update or reuse of the view requires a fresh measurement.

Keep the reporting cadence in §10. Sorting recycled views can rebuild
the AppKit layer tree. During live scrolling in a worker window, defer
that sort for vertically separated rows whose labels and clipped images
stay inside the row. Exclude images that extend into a safe area. A row may
have hover actions and a context menu. Hover waits for settlement and
a context click can reach only one row when hit areas are disjoint.

While the sort is deferred, use the same ordered views for a binary
search by vertical position. Ask at most one row for the actual hit.
The document takes gaps. A pinned header can move independently of a
revision, so exclude it from deferral. The AppKit navigation test compares
hits with native traversal at 32 and 256 rows, counts row visits and
checks that overlapping rows regain normal hit testing on a revision
or when the gesture ends.

In the hidden Ibex3 mailbox on an M5 Air, 45 mounted rows included 20
fully visible rows. Each sample hit those 20 centers through the window
24 times. Eight launches each alternated the two paths over 14 pairs with
the same views. Median main thread CPU per hit was 19.46 microseconds
with ordinary traversal and 2.45 with the ordered rows. Every hit reached
the same row. The comparison covers hit testing while an order is
available and excludes sorting, physical input and display presentation.

Sort immediately for vertical hit slop, pressable or focusable rows,
key or pointer handlers, controls, overhang, overlap, shadows, material,
visual effects and nonzero row stacking ranks. A backdrop inside a row
prevents deferral. Materials outside the list do not affect the check.
The accessibility settings that disable recycling also disable deferral.

Recheck the rows at the next revision, even on a text-only change.
Restore the current document order before returning accessibility
children or finishing the gesture. The mail test exercises overlap,
overflow, clipped avatars, expanded hit areas, controls, the exact row
boundary, accessibility and settlement.

Updating the window title after a row change can walk the entire
list. Ask for reading order only to break a tie among the deepest
active titles (LLP 1172.001 E5). A later focus traversal can still
request the current order from the applied snapshot.

The live mail exercise observes wheel events as the window forwards
them to AppKit. Keep the selected host event handler in place. Count
display callbacks with newly mounted or recycled views and record how
often the document still has a pending sort at those callbacks.

Single-run measurement and drawing share the whitespace rules. For
normal and nowrap text, a carriage return or CRLF between words
becomes one space. Pre-line keeps the break and trims the spaces
around it. Pre and pre-wrap keep spacing and convert line endings to
LF. Return the original string when its UTF-8 bytes need no changes.
Measure pre and nowrap at intrinsic width. Clip each line at the
available edge. Pre starts a new line only at an explicit break.
Nowrap displays one line. Include clipping in the bitmap key so a
change between pre-wrap and pre redraws identical text. The list font
windows compare the second line with a standalone line after a long
first line and check that switching back restores the wrapped pixels.

After whitespace handling, compare and hash the exact UTF-8 bytes
for label updates, row bitmaps and measured text (LLP 1250.001 D1).
Canonically equivalent strings can draw differently. For example,
Georgia can give U+01F0 a different advance from U+006A U+030C.
Updating the same view must also replace its accessibility text. The
list font exercises check the widths on original and recycled rows,
change the spelling in place and return to the original. The worker
must reuse its original bitmap only on that return.

For a plain, single-line ASCII label in a worker scroll view, Core Text
still lays out the line at its full width. If the line starts at the
left edge, its bitmap can end two device pixels past the rightmost
glyph. The layer keeps its original position and bounds. Decorated,
truncated and box-painted text use the full bitmap. Offscreen comparisons
on the M5 Ultra and M5 MacBook Air restored transparent padding before
comparing pixels. All 4,758 label samples per machine matched across
light and dark appearances. The combined pixel area fell by about 58%
on each machine. This counts repeated uses of the same image.

A label can use a single Core Text line only when its normalized text
has no mandatory break. Scan the UTF-8 for line feed, vertical tab,
form feed, carriage return, next line, line separator and paragraph
separator. Normalize first so a form feed collapses in ordinary text
and breaks a line in preserved text. A retained break requires a frame
even if the combined glyph advances fit the offered width. The two
list font exercises compare each break with an explicit second line.

For clamped text, start with 32 points of path height per requested
line plus one more line. Double the height until the text fits, Core Text
returns at least one hidden line or the ordinary path limit is reached.
Keep the same width and measure each baseline from the top of the actual
path. This works for large fonts and explicit line heights without
framing a whole message to draw a short preview.

Creating a framesetter shapes the entire input, even with a short path.
For a long clamped label, try a prefix before shaping the whole string.
Allow two lines beyond the clamp. Try a prefix only when the label
has at least 128 UTF-16 units per budgeted line. Estimate 2.75 units
per em of available width from the first font, rounding up to between
64 and 512 units per line. A fixed allowance can run out of text in a
wide reading pane. Skip the trial if each unit has at least an em of
space. Cap the prefix at half the text. If the prefix contains at
least three more line feeds than the clamp, stop at that many breaks.
This leaves two context lines and evidence of overflow even when
each paragraph fits on one line. Otherwise cut before the last space
in the second half of the range. If there is no such space, ask the
platform line break tokenizer for the start of the token at the limit.
Accept only a break within the same half of the range. This allows
Japanese, Chinese and Korean text without spaces to use a short trial.
An unbroken word still requires the full string. The two list font
tests compare the visible line ranges and advances with a full frame.

The estimate decides only how much text to try. For wrapped text keep
the trial frame only if two complete lines beyond the clamp fit before
the cut.
A line feed or paragraph separator ends the paragraph and fixes its
direction. If the last visible paragraph continues beyond the frame,
check its direction independently of earlier paragraphs. Require a letter
and no right-to-left runs, direction controls or line breaks in that
portion. A Unicode line separator does not end the paragraph. Use the
full string when the direction is uncertain. The mail test checks the
shaped range for medium and long previews, wide labels, unbroken words,
neutral prefixes and right-to-left paragraphs. Both list font windows
compare the visible lines and their positions with a full frame.

For a full paragraph of at least 64 UTF-16 units that is too short
for a prefix or has no clamp, both Mac measurement paths can reuse
one Core Text typesetter. Shape the whole line to test the fit. If it
overflows, create the framesetter from that typesetter with the same
line height. This applies to finite offers of at least one point.
Keep one-line titles, tabs and mandatory breaks on their own paths.
The two system label tests check the wrapped frame and compare its
metrics with an independent full layout at fractional width.

For a single run with zero spacing, a finite offer of at least one
point and a positive clamp, both Mac measurement paths can use a
prefix to rule out a fit. For a one-line title, shape the prefix as
one line. Reject the fit only if the direction is stable and the
advance excluding trailing whitespace exceeds twice the offer.
This leaves room for shaping near the cut. For a possible fit or
an intrinsic width, measure the whole line. The two list font tests
check the amount shaped at two widths and require the whole line for
a wide offer, an intrinsic width and ambiguous or right-to-left text.

For a clamp of two or more lines, try the frame first. Apply any
fixed line height. If the advances in the accepted frame exceed
twice the offer after subtracting trailing whitespace on each line,
reuse that frame for the visible metrics. Otherwise check the fit
as for a one-line title.

For a clipped single line aligned left or naturally, the same proof
of overflow and stable left-to-right direction allows drawing the
prefix. Keep the full width for centered and right-aligned lines.
For a one-line ellipsis, use wrapped lines to bound the tail supplied
to AppKit. Only the first line is visible.

Direct and worker sessions share Core Text measurement for nonempty
single runs. A wrapping label clamped to one line without mandatory
breaks keeps its intrinsic advance up to the available width. If it
overflows, use the full offer. A word break can fall short of the
room AppKit needs to tighten the title and place the ellipsis.

Measure height and baseline from the visible lines. A fallback font in
the first line can change both, while one beyond the clamp must change
neither. For one-line titles, try a frame first if the first 64 UTF-8
bytes contain non-ASCII text. This bounds the cost of choosing which
measurement to try. On the line path reuse an overflowing line only
when it has one glyph run. For mixed runs use the visible frame.
Both label width windows compare metrics with Core Text for fitting
and truncated titles, fixed and natural heights, letter spacing,
preserved breaks and fallback fonts before and after the clamp.

For an inline ellipsis, keep the baseline of the last visible Core Text
line. AppKit positions text from the top of its drawing rectangle using
the fonts up to the first hard break, including text it replaces with the
ellipsis. Fit that rectangle to those fonts and offset it by their ascent
so the visible glyphs keep the original baseline.
The label width tests compare pixels at both scales when the parent
changes from 24 to 10 points and when a 60-point run follows the cutoff.

When the last visible line overflows and the author requests an ellipsis,
let AppKit tighten spacing unless the author sets nonzero letter spacing.
Give it at least two more shaped lines. Cut at a Core Text line boundary
once the paragraph ends or two line widths of advances accumulate,
excluding trailing whitespace. In a continuing paragraph keep the full
tail when there is too little context, no letter, an explicit direction
control or a right-to-left run in the candidate. Later words can set the
direction of a numeric prefix. Preserve the full accessibility
label and cache key. Fieldbook uses ellipses for titles, previews and tags.

The Ibex3 mail test compares twelve cached bitmaps with native string
drawing, including long and mixed-direction subjects. It checks line
ranges and baselines against a full frame for clamps of one to three
lines at 13 and 93 points. A separate comparison of widths, scripts,
alignment, spacing and line heights matched all 1,728 bitmap hashes on
each of the M5 Ultra at 1× and the M5 MacBook Air at 2×.

### Clamped previews on the M5 MacBook Air, 2026-12-13

Eight pairs of signed builds alternated order in hidden windows. Each
launch drew ten batches per length, discarding the first for timing.
Each batch configured and updated 20 distinct labels, 280 by 34 points,
with two lines of 13-point system text, a 16-point line height and an
ellipsis. Hashes of all 600 bitmaps matched across all 16 launches.

| UTF-16 units per label | Full layout median / p95 (ms) | Short layout median / p95 (ms) |
| --- | ---: | ---: |
| 52–53 | 1.08 / 1.35 | 1.03 / 1.37 |
| 536–537 | 11.36 / 11.75 | 6.19 / 6.92 |
| 4,408–4,409 | 119.37 / 122.86 | 24.52 / 29.37 |

The median fell in every pair at the two longer lengths. One medium
batch and all 72 long batches with shorter layout exceeded 1/60 s.
These timings include normalization and rasterization. They exclude
worker measurement, layer presentation and physical input.

### Shaping clamped previews on the M5 MacBook Air, 2026-12-13

Repeat the preceding experiment with short paths in both builds.
A one-second main-thread sample of repeated long batches found
framesetter creation in 392 of 467 samples inside label updates.
Sixteen pairs alternated build order. Each length has 144 timed batches
per build. All 32 runs produced the same digest over the 600 bitmaps.

| UTF-16 units per label | Full shaping median / p95 (ms) | Prefix trial median / p95 (ms) |
| --- | ---: | ---: |
| 52–53 | 1.04 / 1.51 | 1.03 / 1.42 |
| 536–537 | 6.19 / 6.97 | 5.00 / 5.49 |
| 4,408–4,409 | 24.55 / 27.45 | 5.24 / 5.79 |

The median fell in all 16 pairs for both longer lengths. Long batches
over 1/60 s fell from 144 to one. The longest remaining batch took
27.84 ms. The short case had mixed paired results. A separate comparison
of longer mixed-script labels matched all 2,592 bitmap hashes on each of
the M5 Ultra at 1× and M5 MacBook Air at 2×. These are offscreen drawing
measurements. They do not measure input latency or frame presentation.

### First mailbox switch on the M5 MacBook Air, 2026-12-13

Use an offscreen Ibex3 mailbox with 200 messages per folder. Give each
row a 280-point preview at 13 points, a 16-point line height and a
two-line clamp. Each message contains 4,412 to 4,416 UTF-16 units.
The first scene mounts 45 rows. In one profile, creating the single line
accounted for 54 of 72 worker text measurement samples.

Compare the full one-line fit test with the prefix test. Alternate build
order across 32 pairs of launches. Time first rows from process start.
After two selection keys and a 150 ms pause, switch mailboxes 12 times.
Time each key through the new rows and layout. Check the visible senders
and subjects, avatar contents and a bitmap of the first preview after
each switch.

| Operation | Samples per build | Full line median / p95 (ms) | Prefix median / p95 (ms) |
| --- | ---: | ---: | ---: |
| First rows | 32 | 180.46 / 371.27 | 135.45 / 309.13 |
| First switch | 32 | 71.78 / 75.05 | 28.90 / 30.63 |
| Later switches | 352 | 13.54 / 14.51 | 13.57 / 14.86 |

The first switch improved in all 32 pairs. The median paired saving
was 42.98 ms. Later switches split evenly by launch median, with two
over 1/60 s before and six after. All 64 preview bitmap digests matched.
On each of the 1× and 2× Macs, 480 combinations of text, width, clamp and
spacing gave identical width, height and baseline bits before and after
in both Mac measurement paths. These timings end before presentation.

### Label whitespace on the M5 MacBook Air, 2026-12-13

Repeat the offscreen switch exercise with 32 switches per launch and
16 pairs of launches for each preview length. For the two selection
keys before the exercise, wait for the requested cursor. A focus or
image update can arrive first. In all 32 short-preview launches, the
first key saw a new revision before the requested cursor arrived.

| Later switches | Prior median / p95 (ms) | Shared normalization median / p95 (ms) |
| --- | ---: | ---: |
| Ordinary snippets | 6.87 / 7.52 | 6.87 / 8.12 |
| Two-line previews of long messages | 13.38 / 15.71 | 12.61 / 13.22 |

Each cell covers 496 switches. Long-preview medians fell in all 16
pairs. Switches over 1/60 s fell from 16 to four. Short-preview
medians fell in seven pairs and one switch exceeded 1/60 s with the
shared function, up from zero. The first preview bitmap digests
matched across all runs of each length. The runs give no consistent
evidence of faster launch.

### Mandatory breaks on the M5 MacBook Air, 2026-12-13

The two-line preview exercise above used 32 pairs of signed builds
with 32 switches each, alternating launch order. Compare searching
for a line feed with scanning normalized UTF-8 for mandatory breaks.

| Operation | Samples per build | Line feed median / p95 (ms) | Mandatory breaks median / p95 (ms) |
| --- | ---: | ---: | ---: |
| First rows | 32 | 130.87 / 143.59 | 130.20 / 166.75 |
| First switch | 32 | 25.84 / 32.75 | 22.63 / 25.87 |
| Later switches | 992 | 10.37 / 13.41 | 10.42 / 12.80 |

The first switch improved in 30 pairs with a median paired saving
of 2.95 ms. Every first switch still exceeded one 60 Hz interval.
First rows improved in 15 pairs and the median subsequent switch
in 13. The preview bitmap digest matched across all 64 runs.
The 480 text measurement cases above matched between builds on
both Macs. These timings end before display presentation.

### Reusing layout for long Mac previews on the M5 MacBook Air, 2026-12-13

Measure 24 distinct previews at each width per launch with the 13-point
font, 16-point line height and two-line clamp above. Alternate order
across eight pairs of signed hidden launches. Each cell gives the median
of 192 individual measurements in microseconds, including a cache miss
on the worker. The last width fits the entire message.

| Width (pt) | Worker before / after | Direct before / after |
| ---: | ---: | ---: |
| 280 | 220 / 142 | 214 / 113 |
| 525 | 1,255 / 190 | 1,170 / 161 |
| 800 | 2,306 / 265 | 2,207 / 236 |
| 2,100 | 2,338 / 576 | 2,250 / 548 |
| 60,000 | 1,157 / 1,085 | 1,127 / 1,059 |

Both paths improved in each pair at each width. In a separate comparison
of 1,792 combinations of text, width, clamp and line height, both paths
gave the same width, height and baseline bits as before on both the 1×
and 2× Macs.

In the Ibex3 switch exercise the 280-point preview used 32 pairs and
the wide preview used 16 pairs. The latter requested 800 points in the
row and measured 778 points in the window. Both mounted 45 rows. Each
launch made 32 switches after two selection keys. The times include
layout and exclude presentation.

| Preview | First switch median before / after (ms) | First return median before / after (ms) | Remaining 30 switches median before / after (ms) |
| --- | ---: | ---: | ---: |
| 280 pt | 24.04 / 20.44 | 11.34 / 11.23 | 11.13 / 10.83 |
| 778 pt | 133.91 / 29.81 | 132.59 / 25.78 | 14.40 / 14.38 |

The first switch improved in 28 of 32 pairs at 280 points and all 16
pairs in the wide case. Every first switch still exceeded one 60 Hz
interval. In the wide case all 16 first switches exceeded 100 ms before
and one after, at 105.97 ms. The first returns over 100 ms fell from
16 to zero. The preview bitmap digest matched across launches at each
width. These results show little change for repeated switches.

### Cache keys for Mac labels on the M5 MacBook Air, 2026-12-13

Repeat the hidden Ibex3 mailbox switches with exact UTF-8 equality
for text metrics and row images. Alternate build order within pairs
and reverse the starting order in the second 280-point comparison.
Each launch makes 32 switches. Time through layout and compare a
preview bitmap on each switch.

| Preview | Pairs | Median first switch before / after (ms) | Median paired saving on first switch (ms) | Median later switch before / after (ms) |
| --- | ---: | ---: | ---: | ---: |
| Short snippet | 16 | 10.16 / 10.29 | −0.11 | 7.79 / 7.91 |
| 280 pt | 32 | 19.97 / 17.92 | 2.83 | 10.36 / 9.82 |
| 280 pt repeat | 32 | 28.50 / 20.29 | 2.26 | 14.95 / 11.47 |
| 778 pt | 16 | 41.06 / 30.12 | 3.82 | 19.39 / 18.82 |

Both 280-point comparisons used the same binaries. The first switch
improved in 31 and 28 pairs respectively. The later switches exceeding
one 60 Hz interval rose from 6 to 17 of 992 in the first comparison
and fell from 431 to 249 of 992 in the repeat. Timing varied between
runs. The results do not establish fewer stalls. The preview bitmap
digest matched for each workload. The two font exercises also passed
on the 1× desktop and the 2× Air, including both spellings of U+01F0.

### One-line titles on the M5 MacBook Air, 2026-12-13

Repeat the 280-point Ibex3 workload with a one-line clamp. Each
hidden window starts with 45 mounted rows. Alternate the order of
signed builds across 32 pairs. Each launch makes 32 switches and
compares a title bitmap at every step. The builds use the same app,
plan and Rust archive. Times run through layout and exclude display
presentation and physical input.

| Time in ms | Full line | Prefix fit check |
| --- | ---: | ---: |
| Median launch to first rows | 176.98 | 127.08 |
| Median first switch | 61.39 | 15.97 |
| 95th percentile first switch | 76.20 | 18.87 |
| Median later switch | 9.96 | 9.85 |
| 95th percentile later switch | 11.47 | 11.39 |

The first switch improved in every pair. The median paired saving
was 45.47 ms. The number of first switches within a 60 Hz interval
rose from zero to 28. The slowest still took 19.35 ms. Of 992 later
switches, zero before and two after exceeded that interval.

The bitmap digests matched within each machine. On both the 1× desktop
and 2× Air, the worker and direct paths each preserved their width,
height and baseline bits across 3,300 inputs varying script, offer,
clamp, spacing, line height and whitespace.

### Japanese previews on the M5 MacBook Air, 2026-12-13

Use 280-point, two-line previews with roughly 4,440 UTF-16 units of
Japanese text per row and no spaces. Alternate order in 16 pairs of
signed hidden launches with the same plan, app and Rust archive. Each
launch mounts 45 rows, switches 32 times and checks a preview bitmap
after each switch. Timings include layout and exclude presentation
and physical input.

| Time in ms | Full text | Native line break |
| --- | ---: | ---: |
| Median launch to first rows | 361.73 | 145.26 |
| Median first switch | 230.19 | 27.99 |
| Slowest first switch | 483.45 | 43.88 |
| Median later switch | 16.60 | 16.61 |
| 95th percentile later switch | 21.03 | 19.10 |

Launch and first switch improved in every pair. The median paired
saving on the first switch was 201.61 ms. Every first switch still
exceeded one 60 Hz interval. Of 496 later switches, 240 before and
239 after exceeded that interval.

The preview digests matched. In a separate comparison within each
of the 1× and 2× Macs, 1,152 label bitmaps matched and the direct and
worker paths each preserved their metrics on 1,344 inputs. These
included combining marks, emoji, punctuation and mixed directions.

### Paragraphs in two-line previews on the M5 MacBook Air, 2026-12-13

Eight pairs of signed offscreen builds alternated order. Each launch
configured and drew seven batches of 20 distinct labels per case.
Exclude the first batch from timing. Measure main-thread CPU through
drawing for the remaining 48 batches per case and build. Each preview
used 280 by 34 points, 13-point system text, a 16-point line height,
preserved line breaks and a tail ellipsis.

| Message of roughly 4,500 UTF-16 units | Prior median / p95 (ms) | Paragraph cutoff median / p95 (ms) |
| --- | ---: | ---: |
| One paragraph | 4.08 / 6.82 | 3.94 / 4.56 |
| Greeting followed by one long paragraph | 16.21 / 22.42 | 3.85 / 4.47 |
| Repeated short English paragraphs | 29.29 / 36.65 | 1.93 / 2.54 |
| Repeated short Arabic and numeric paragraphs | 290.03 / 374.30 | 4.61 / 5.60 |

The median fell in every pair for each multiline case. The repeated
paragraphs stress layout of hidden text. These timings exclude display
and input. All 16 launches produced the same digest over 560 bitmaps.
At each of 1× and 2×, a separate comparison matched 864 bitmaps and
preserved width, height and baseline bits for 1,152 inputs per path.
Compare each of the worker and direct paths with its own prior output.

### Clamped label measurements on the M5 MacBook Air, 2026-12-13

Across 1,152 inputs the two paths disagreed on 148 widths, 24 heights
and 288 baselines. Some labels had more than one difference. Sharing
the measurement reduced the number of differing inputs from 392 to
zero on both the M5 Air and the M5 Ultra. The comparison varied
message, width, spacing, clamp, line height and whitespace. The label
width windows separately compare both paths with Core Text.

Twelve pairs of signed background launches alternated order on the Air.
Each launch timed seven batches of 100 distinct labels per workload,
discarding the first. Measure CPU inside the worker measurer on one
thread, including cache misses and excluding drawing and presentation.

| Median ms per 100 labels | Prior | Shared |
| --- | ---: | ---: |
| Short | 0.277 | 0.281 |
| Truncated | 1.167 | 1.184 |
| Long title | 5.192 | 5.199 |
| Mixed Arabic and Latin title | 2.881 | 3.383 |
| Two-line preview | 6.928 | 6.918 |

Mixed titles took longer in all twelve pairs. With 13-point system
text and a visible Arabic fallback, the measured line needed 17 points
of natural height. The nominal font alone gave it 16.

### Line breaks and clipping on the M5 MacBook Air, 2026-12-13

Compare width, height and baseline for 16 strings at four widths,
three clamps, two spacings, two line heights and five whitespace
modes. Of 3,840 offers, the direct and worker sessions disagreed on
1,064 before sharing all single-run measurements and none afterward.
The two width windows also check each path against Core Text.

Eight pairs of signed background launches alternated order. Each
launch drew seven batches of 20 labels at 280 by 34 points with
13-point system text and 16-point line height. Discard the first batch.
The medians measure main-thread CPU to update the layers offscreen.

| Median ms per 20 labels | Prior | Shared |
| --- | ---: | ---: |
| Long title with ellipsis | 3.293 | 3.327 |
| Long clipped title | 1.412 | 1.445 |
| Two explicit lines, pre | 0.871 | 0.805 |
| Same text, pre-wrap | 0.858 | 0.857 |
| Short label | 0.469 | 0.478 |

The long titles contained 120 repetitions of a short sentence.
Clipping cost more in all eight pairs. Pre took less time in all
eight. Only clipped titles and pre changed pixels. In two more pairs
all five sets of bitmaps matched full-string clipping at double scale.

### System symbols on the M5 MacBook Air, 2026-12-13

Eight pairs of signed background launches alternated order. Each
updated 80 image views with eight 24-point system symbols at each
scale. Discard the first of seven batches. The table reports median
main-thread CPU in milliseconds at double scale, excluding display.

| Update | Prior | Window scale and reuse |
| --- | ---: | ---: |
| Same symbols and tint | 10.360 | 0.023 |
| Change tint | 10.376 | 0.681 |
| Replace every symbol | 10.531 | 9.411 |

Each case improved in all eight pairs. At single scale the prior build
still produced 48-pixel images on the Air. On a desktop Mac with
single-scale output it always produced 24 pixels. In one desktop run
replacing every symbol at double scale cost 10.48 ms for 48 pixels
instead of 9.82 ms for 24 pixels.

The updated desktop Mac and Air matched all 48 bitmap samples across
both scales. The AppKit width windows alternate the reported backing
scale and check the system bitmap and SVG shape layer. The image test
checks bitmap reuse, tint opacity, paint changes and recycling.

### Writing Ibex3 replies on the M5 MacBook Air, 2026-12-13

Compare the direct string writer in LLP 1208 D2 with the previous
writer. Each row covers 32 pairs of signed hidden launches. Alternate
order within pairs and reverse the starting order in the repeats.
Hold the plan, app, Swift code and inputs fixed within each comparison.
Use the preceding two-line 280-point Japanese and English previews
and the original short mailbox snippets. Each launch mounts 45 rows.
Measure 31 switches after the first, through layout. Check a preview
bitmap on every switch. The digests matched within each workload.

| Text | Median later switch before / after (ms) | Median paired saving (ms) | Pairs faster | Later switches over 1/60 s before / after, out of 992 |
| --- | ---: | ---: | ---: | ---: |
| Japanese | 17.46 / 14.57 | 3.37 | 28 | 693 / 382 |
| Japanese repeat | 19.13 / 18.00 | 2.82 | 28 | 852 / 554 |
| English with emoji | 11.61 / 11.70 | −0.01 | 16 | 271 / 202 |
| Short | 8.08 / 8.25 | −0.10 | 13 | 47 / 119 |
| Short repeat | 12.41 / 12.71 | −0.27 | 12 | 379 / 380 |

The median switch time pools all 992 later switches in each build.
The paired columns compare the median of those switches in each
launch with its partner. The 95th percentile for Japanese text fell
from 42.25 to 38.79 ms and from 57.84 to 37.11 ms. Both runs still
include stalls. In the Japanese repeat, total process CPU time fell
in 24 of 32 pairs, with a median paired saving of 96 ms per launch.
This includes launch and the bitmap checks.

Short snippets were slightly slower at the median in both runs. Their
95th percentile rose from 16.16 to 20.76 ms and from 25.16 to 26.21 ms.
The benefit is clearest for long Japanese previews. These timings vary
between runs and exclude physical input and display presentation.

### Recording mailbox replies on the M5 MacBook Air, 2026-12-13

Use the preceding mailbox comparison with the direct Ibex3 writer in
both builds. Compare the byte scan with the eight-byte prefix scan
in LLP 1172.005 E12. Each row covers 32 alternating pairs of hidden
launches and 992 later switches per build. Reverse the starting order
in the repeats. The paired saving compares each launch’s median after
the first switch with its partner. The bitmap digests matched.

| Text | Median later switch before / after (ms) | Median paired saving (ms) | Pairs faster | Later switches over 1/60 s before / after |
| --- | ---: | ---: | ---: | ---: |
| Japanese | 37.47 / 34.35 | 1.46 | 20 | 983 / 985 |
| Japanese repeat | 12.71 / 11.98 | 0.70 | 31 | 7 / 5 |
| English with emoji | 19.00 / 18.95 | 0.28 | 19 | 530 / 533 |
| English repeat | 10.02 / 9.74 | 0.31 | 25 | 4 / 7 |
| Short | 8.13 / 8.12 | −0.03 | 16 | 19 / 68 |
| Short repeat | 7.17 / 7.27 | −0.04 | 13 | 5 / 4 |

The machine ran more slowly in the first comparisons. In the Japanese
repeat the 95th percentile fell from 14.11 to 13.27 ms. Total process
CPU time, including launch and bitmap checks, fell in 27 pairs with a
median paired saving of 28.70 ms per launch. Short snippets show no
reliable gain. Their 95th percentile rose from 13.71 to 18.30 ms in
the first run and from 9.32 to 9.47 ms in the repeat. These runs
exclude foreground presentation and physical input.

### Validating UTF-8 in Mac app replies, 2026-12-13

Compare the standard plan reader with the SIMD reader in D6. Use
the same Ibex3 inboxes and 45 mounted rows. Each row covers 16 pairs
of alternating, signed hidden launches on the M5 MacBook Air. Reverse
the starting order for repeats. Compare the median of the 31 later
switches in each launch with its partner. Each build has 496 later
switches per row. The preview digests matched.

| Text | Median later switch before / after (ms) | Median paired saving (ms) | Pairs faster | Later switches over 1/60 s before / after |
| --- | ---: | ---: | ---: | ---: |
| Japanese | 11.79 / 11.11 | 0.59 | 16 | 4 / 4 |
| Japanese repeat | 28.50 / 26.03 | 2.21 | 11 | 496 / 489 |
| English with emoji | 9.44 / 9.42 | 0.05 | 9 | 1 / 3 |
| Short | 9.90 / 9.64 | 0.16 | 11 | 33 / 10 |
| Short repeat | 14.44 / 12.97 | 0.44 | 9 | 115 / 80 |

An extended English comparison used 16 pairs of 224 switches. Each
build exceeded 1/60 s on 14 of 3,568 later switches. The paired
saving was 0.05 ms. The 95th percentile was 11.14 ms before and
11.08 ms after. These timings exclude display and physical input.

Launch times varied. For short snippets, launch to first rows took
10.90 and 14.64 ms longer at the paired median on the Air. In 32
pairs on the M5 Ultra, stopping at first rows before keyboard focus,
the signed build with SIMD took 1.34 ms less at the paired median.
On the same desktop, 14 of 16 Japanese pairs switched faster, saving
0.91 ms at the paired median. The signed test binaries grew by 2,256
bytes for short snippets and 2,656 bytes for long previews.

Isolate the decoder on the Air with 16 pairs of processes. Encode
200 rows per page once and time 16 batches of ten decodes each.
Compare the median time per decode in each process. The SIMD reader
saved 881 µs per Japanese page and 50 µs per English page at the paired
median. The short page took 0.6 µs longer. Optimizing the validator
for size instead made the mixed English page slower in all 16 pairs.

### Offscreen CPU comparison on the M5 MacBook Air, 2026-12-12

Eight paired runs alternated build order. The display link drove each
hidden window through 400 movements of 128.84 points as in §10. Each
publication applied its revision, drew dirty text layers and flushed
the transaction. Process CPU covers the sweep. Main-thread CPU below
counts only that apply, draw and flush work. Timing ended at the last
movement, before any deferred sort at settlement.

| Measurement | Before | After |
| --- | ---: | ---: |
| Mean process CPU per sweep (ms) | 1,390 | 1,329 |
| Mean main-thread CPU for row updates per sweep (ms) | 704 | 639 |
| Row update elapsed time p95 (ms) | 8.44 | 7.83 |
| Parent sorts across all sweeps | 1,736 | 388 |
| Display intervals over 25 ms | 6 / 3,200 | 0 / 3,200 |
| Uncovered viewports | 0 | 0 |

Seven pairs used less process CPU. The mean reduction was 4.4%.
The hidden window excludes foreground compositing.

### Foreground CPU comparison on the M5 MacBook Air, 2026-12-12

Two pairs of visible Ibex3 runs repeated the §10 replay at 60 Hz,
reversing build order for the second pair. Both builds used the same
timing hooks and the §10 refill policy. Each sweep took 6.68 seconds,
posted 164 scroll reports and created or recycled 6,762 views. Row
update time counts revision work on callbacks with new or recycled
views, as in §10.

| Measurement | Before | After |
| --- | ---: | ---: |
| Mean process CPU per sweep (ms) | 2,405 | 2,326 |
| Mean process CPU (% of one core) | 36.0 | 34.8 |
| Mean main-thread CPU for row updates per sweep (ms) | 1,445 | 1,240 |
| Row update elapsed time p95 / maximum (ms) | 12.76 / 19.78 | 11.96 / 15.71 |
| Display intervals over 25 ms | 0 / 800 | 0 / 800 |
| Uncovered viewports | 0 | 0 |

Both pairs used less process CPU, with a mean reduction of 3.3%.
All four runs delivered all 64 repeat keys, returned to the top and
posted no scroll reports in five idle seconds. The replay measures
display callbacks and excludes physical trackpad input.

### Physical trackpad check on the same Air, 2026-12-12

Three live scroll gestures moved the Ibex3 list 22,984 points in
14.13 seconds. The display link recorded 3 late intervals out of 844
with a maximum of 33.79 ms. Two of the three included new or recycled
views. Across 510 clip movements, time to the next run-loop wait was
1.63 ms at p95 and 5.88 ms at most. Every sampled viewport was covered.
The list settled and posted no further scroll reports during five idle
seconds. Process CPU averaged 11.29% of one core during the trial and
0.12% at idle.

The gesture sequence covered less distance than the §8 physical run.
The two runs cannot isolate the effect of the changes. The test observed
no separate momentum events, so it cannot measure momentum independently.

### Accelerating through the quiet interval on the same Air, 2026-12-12

Acceleration can cross the jump threshold in a single movement.
Two hidden replays that waited for the quiet boundary moved from zero
to 250 points in 50-point steps. Only the sixth position differed,
at 340 or 350 points.
At a viewport height of 758 points the threshold was 341.1. Both
replays continued from 400 to 6,400 in 50-point steps and ended at
6,442. The smaller movement kept every batch at 54 views or fewer.
The larger one produced 120 views followed by seven batches of 108.

A foreground Ibex3 comparison used 254 identical clip movements per
build. After the first report at 50 points, the clip reached 250 in
50-point steps and then moved to 400. The resulting 350-point report
extended the quiet interval to 1,053.3. With 50-point steps restored,
waiting for the projected movement to leave the interval delayed the
next report until 1,050. The §10 rule reported at 700. Both clips
reached 6,442 points, then returned to zero in 50-point steps except
for 100-point steps from 6,192 and 5,342 and the last 42 points.

| Measurement | Wait for boundary | §10 |
| --- | ---: | ---: |
| Scroll reports | 27 | 38 |
| Revisions creating or recycling at least 100 views | 8 | 1 |
| Row revisions taking over one 60 Hz period to apply | 8 | 1 |
| Row revision apply p95 / maximum (ms) | 30.73 / 37.22 | 13.50 / 22.46 |
| Display intervals over 25 ms | 5 / 255 | 0 / 254 |
| Process CPU during movement (% of one core) | 18.57 | 18.28 |

Three late intervals included row work. The other two immediately
followed intervals with row work. Both runs covered every viewport,
settled at zero and sent no idle scroll reports. The §10 rule broke the
sequence of large batches but still applied 120 views on the first
jump. One pair cannot establish a CPU improvement. The physical run
recorded aggregate counts only, so its individual stalls cannot be
attributed to this mechanism.

Repeating the §10 replay produced one large update and no late
display-link timestamps in 254 intervals. The first jump created 120
views and recycled none. It took 19.37 ms to apply, with 29.49 ms
between actual callback entries. The display-link timestamps were
16.67 ms apart for that interval. Every later update created or
recycled at most 54 views.

A separate hidden control used four half-cosine sweeps over the list,
alternating direction over 144, 94, 68 and 114 movements. Each of two
runs per build sent 72 reports, peaked at 60 new or recycled views per
callback and covered every viewport.

### Leaving a list edge on the 60 Hz M5 MacBook Air, 2026-12-13

Four pairs of signed Ibex3 replays alternated order with the window
hidden. Each accelerated sweep visited 254 positions. The largest batch
fell from 98 views at 400 points, all new, to 63 views at 1,800 points,
seven new. Each sweep sent 38 reports instead of 37. Mean process CPU
during movement went from 8.69% to 8.28% of one core.

The 400-step control peaked at 63 views in both builds. The first
such batch went from 63 new views to all recycled views. Reports rose
from 67 to 68. Mean CPU went from 9.16% in four runs to 10.14% in three.
All 15 sweeps covered every viewport, delivered all 64 keys and posted
no scroll reports at idle. The smaller peak during acceleration does
not establish an improvement in power consumption or display timing.

### First Ibex3 list movement on the 60 Hz M5 MacBook Air, 2026-12-13

Sixteen pairs of signed builds alternated order using the same bundle
name and a hidden window. At the first display callback with the inbox
ready, move 805.25 points and check the mounted rows immediately, before
the worker can reply. Both builds started with the first viewport covered.

| Measurement | Usual window | Opening reserve |
| --- | ---: | ---: |
| Complete first movements | 0 / 16 | 16 / 16 |
| Native views created by the first callback | 321 | 335 |
| Native views created after five movements | 790 | 790 |
| Median process CPU through the first sample (ms) | 94.24 | 94.33 |

This measures available rows. The display can receive the worker reply
before drawing. In two runs with the reserve, the second movement
arrived within 3.3 ms and exceeded the mounted rows. Both recovered by
the next callback. The reserve covers only the first movement.

### Reversing a distant jump on the M5 MacBook Air, 2026-12-13

Eight pairs of signed Ibex3 builds alternated order with hidden windows
and backing allocated. Each launch repeated 16 jumps from the middle to
either end of the list. Once the end row arrived, move the 758-point clip
back by 320 or 450 points. Check every needed row before the worker can
reply. Then wait for the farthest required row and run layout.

| Measurement | Clipped buffer | Shifted buffer |
| --- | ---: | ---: |
| Reversals covered immediately | 0 / 128 | 128 / 128 |
| Rows ready at top / bottom | 29 / 27 | 34 / 34 |
| Median time to end row (ms) | 21.16 | 20.45 |
| Median time through reversal (ms) | 35.22 | 20.54 |
| Time through reversal p95 (ms) | 43.08 | 26.77 |

The median time through reversal decreased in every pair by 10.69 to
17.75 ms. Landing alone was faster in six pairs and slower in two.
The new landing creates or recycles 238 native views instead of 203 at
the top or 189 at the bottom. After allowing 65 ms for settlement, both
builds had created or recycled a total of 357 views for a 320-point
reversal and 434 for 450 points.

A separate 600-point reversal at either edge still exceeded the ready
rows by 134 points. These measurements cover row availability and layout.
They exclude screen presentation and physical input.

### Reusing rows through larger reversals on the M5 MacBook Air, 2026-12-13

Repeat the preceding hidden-window comparison over 32 pairs of signed
builds. Each launch makes 16 jumps, alternating ends. Use four reversal
distances in increasing order for half the pairs and decreasing order
for the rest. Both builds go first equally often in each set.

| Measurement | Shifted buffer | Use available rows |
| --- | ---: | ---: |
| Reversals covered immediately | 256 / 512 | 512 / 512 |
| Rows ready in middle / at edge | 34 / 34 | 42 / 41 |
| Time to end row, median / p95 (ms) | 19.42 / 26.17 | 20.55 / 29.62 |
| Time through reversal, median / p95 (ms) | 25.90 / 42.69 | 20.65 / 29.72 |
| Median through 320 points (ms) | 20.37 | 22.25 |
| Median through 450 points (ms) | 20.18 | 22.01 |
| Median through 600 points (ms) | 35.55 | 19.78 |
| Median through 660 points (ms) | 36.75 | 19.67 |
| Median process CPU through settlement (ms) | 33.78 | 31.66 |

Both builds covered the shorter reversals immediately. The extra rows
cost time on those movements. On the two longer reversals they avoided
waiting for another worker reply. Across the four distances, the per-run
median through reversal fell in every pair. CPU fell in 28 pairs. Neither
build created native views on landing. Through settlement the larger
buffer saved 49 new views per trial, with the same total created or
recycled. These runs exclude physical input and screen presentation.

### Consecutive jumps in the Ibex3 mailbox

Repeat the reversal exercise from an end. Jump to the middle, then back
to that end before reversing. Alternate ends and use the same four
distances. For a 758-point viewport and 36-point rows, the middle at
3,221 points intersects 42 rows with both extensions. The end supplies
41. Keep 41 in the middle and on returning to the end. That covers a
660-point reversal with 58 points left. Check whether the rows cover
the clip immediately after it moves, before the next worker reply.
Account for both the time to land and the time through the reversal.

Sixteen pairs of signed hidden windows on the M5 MacBook Air alternated
build order. Each launch made 16 reversals. Timings start with the jump
back to the edge and end when the target row is available after layout.

| Measurement | Compact fallback | Retain available rows |
| --- | ---: | ---: |
| Reversals covered immediately | 128 / 256 | 256 / 256 |
| End row ready, median / p95 (ms) | 19.08 / 26.22 | 21.19 / 29.75 |
| Through reversal, median / p95 (ms) | 27.27 / 46.03 | 21.31 / 29.88 |
| Through 320 / 450 points, median (ms) | 16.23 / 22.05 | 19.03 / 23.13 |
| Through 600 / 660 points, median (ms) | 35.93 / 36.99 | 22.60 / 20.50 |

The median through reversal improved in all 16 pairs. The shorter
movements were already covered and paid for seven extra rows on
landing. The longer movements no longer waited for a second reply.
Neither build created views on landing. The runs exclude physical
input and screen presentation.

### Illustrated Ibex3 rows on the 60 Hz M5 MacBook Air, 2026-12-13

Signed builds alternated order within each set of paired hidden-window
runs. The longer replay took 400 steps and the accelerated replay took
254. Both builds used the same rows with hover, context menus and avatars.

| Measurement | Immediate sort | Defer eligible rows |
| --- | ---: | ---: |
| Long sweep mean process CPU time, 8 pairs (ms) | 764.9 | 715.4 |
| Accelerated mean process CPU time, 4 pairs (ms) | 407.5 | 392.1 |
| Mount callbacks with a pending sort | 0 / 684 | 684 / 684 |
| Display intervals over 25 ms, long sweeps | 1 / 3,200 | 3 / 3,200 |
| Longest display interval (ms) | 46.08 | 110.42 |

Five long pairs and two accelerated pairs used less CPU. The paired
difference ranged from 169.1 ms saved to 58.9 ms extra on long sweeps
and from 51.4 ms saved to 22.0 ms extra on accelerated sweeps. All three
late intervals with deferral occurred in one long sweep. Only one of
them coincided with mounting views. No accelerated sweep ran late.

Both builds created or recycled 40,432 views and posted 696 scroll
reports each. All 24 runs covered every viewport, delivered all 64 keys,
returned to the top and posted no scroll reports in five idle seconds.
The runs show that sorting moved out of the scrolling path. CPU varied
between pairs and the runs exclude foreground compositing and physical
input. They do not establish smoother scrolling or longer battery life.
