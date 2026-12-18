# LLP 1199: Interactive development launcher and human simulator targets

**Type:** RFC
**Status:** Accepted (implemented), 2026-11-25
**Systems:** `cli/`, `diag/`, `apple/tool/`, `apple/swift/`, `apple/development/`
**Related:** LLP 1172.010, LLP 1172.025, LLP 1177, LLP 1185.005
**Governs:** `cli/tables/operations.toml`, `cli/src/ops/`, `apple/tool/src/`, `apple/swift/App.swift`, `apple/development/Listener.swift`

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1199/dev-table` | `exact dev` is declared in the operation table with optional non-engine host semantics, passes schema validation under `--once`, and refuses unsupported registered hosts by name | `cargo test -p exact-cli --test table` | holds |
| `1199/human-simulator` | Human simulator selection excludes pool-owned and `exact3-*` devices, enforces iOS 16+ eligibility, supports exact and platform-scoped substring matching, persists `.exact/simulator`, and refuses ambiguity when non-interactive | `cargo test -p exact-apple-tool interactive` | holds |
| `1199/resident-interactive` | Under `#if RESIDENT` with `--interactive` and no `--host-socket`, the iOS development host sizes the opening viewport, opens the location, sets `hostStarted`, lends the live wall clock after open, and presents frames | `cargo test -p exact-apple-tool --test resident_sources resident_interactive_launches_and_presents -- --ignored` | holds |
| `1199/interactive-http` | Interactive iOS preflight names the HTTP source it refuses, while deterministic iOS preflight admits the same plan (D3). | `cargo test -p exact-cli --lib only_interactive_ios_refuses_an_http_source` | holds |
| `1199/web-dev-server` | The local web dev server serves built static pages and `routes.json` entries on loopback, uses run-unique generation directories, advances build revisions on both passes and failures, and injects reload markup only in dev server responses | `cargo test -p exact-cli dev_` | holds |
| `1199/web-replacement` | Replacing a watched file with one of equal length and write time refreshes the web preview, including an import outside the directory walk (D4). | `cargo test -p exact-cli --lib ops::dev::` | holds |
| `1199/mac-imports` | On macOS a change in an imported package, its entry metadata or a missing dependency triggers a rebuild without scanning unrelated packages (D4). | `cargo test -p exact-cli --lib dev_watch` | holds |
| `1199/zero-release-bytes` | Shipped static web byte ratchets are unchanged by `exact dev` | `cargo test -p exact-static-web` | holds |

## Summary

`exact3` currently optimizes its CLI and simulator pool for deterministic sessions and automated verification: every verb returns a single envelope, and the iOS host boots headless simulators locked to a single OS and device type (`apple/tool/simulator-pin.json`), cleaning and reusing pooled devices and deleting idle or disposable ones (`session/ios/src/pool.rs:610`). There is no single-command interactive development workflow for a person iterating on an app across web and iOS.

This RFC adds `exact dev` to `cli/tables/operations.toml` and separates human interactive iOS simulator targets from the deterministic verification pool:

1. **`exact dev` (D1):** One foreground command that serves the app on loopback HTTP with automatic rebuild and browser reload on source edits, provides single-key interactive controls on a TTY (`w` web, `i` iOS Simulator, `Shift+I` pick simulator, `r` rebuild/reload, `l` toggle iOS logs, `q` / `Ctrl+C` quit), supports immediate platform launch via `exact dev web` or `exact dev ios`, prints live status to stderr so stdout stays strictly the operation envelope, and provides a scriptable `--once` mode that returns a passing envelope.
2. **Human simulator targets separate from the verification pool (D2):** Interactive iOS launches discover any available iOS 16+ simulator on the machine, exclude pool-owned and `exact3-*` devices, support exact and platform-scoped substring `--sim` matching, persist per-app selection in `.exact/simulator`, offer an interactive TTY picker when ambiguous or requested via `--pick`, raise the simulator window, and never erase or delete the simulator.
3. **Interactive live mode on the prebuilt iOS development host (D3):** Stamping the cached prebuilt resident host (`apple/tool/src/build/resident.rs`) into rotating generation directories and launching with `--interactive` runs the app on the live wall clock after opening and sizing the first scene, reusing the warm prebuilt host cache without recompiling Exact on every app edit. Before launch or reload, `Resident::preflight_interactive` refuses a plan that needs an app-source carrier or an HTTP source.
4. **Zero release overhead (D4):** The web dev reload hook is injected only by `exact dev`'s loopback HTTP server, never by `exact-static-web`, keeping every shipped web byte ratchet unchanged (P9, LLP 1172.011 E1).

## Current friction

1. **No human-facing dev loop verb.** `cli/tables/operations.toml` has 41 verbs covering verification, session driving, static web builds (`--static-web`), and toolchain management, but no `dev` verb that serves an app locally with file watching and live reload.
2. **Pinned, headless iOS pool.** `session/ios/src/pool.rs` and `apple/tool/src/simulator.rs` create `exact3-session-pool-v1-*` and `exact3-<session>` devices locked to `apple/tool/simulator-pin.json`, keep them headless, clean app state between runs, and delete disposable or idle devices. That isolation is right for `exact test`, `exact verify`, and `exact open ios`, but wrong for a person who wants to open their own simulator window on whatever iOS 16+ runtime they have installed and keep app state across launches.
3. **Resident host assumes a deterministic socket driver.** In `apple/swift/App.swift`, `#if RESIDENT` skips `session.open(location)` and waits for `--host-socket <path>` (`Listener.swift`), while `SessionView.hostStarted` starts `false` (`Applier.swift:375`) and blocks `take()` and `resize()` until set. Launching the stamped prebuilt bundle directly without an interactive startup path renders a blank screen.

## Design

### D1 — `exact dev` in `cli/tables/operations.toml` and `diag/tables/diagnostics.toml`

In `cli/tables/operations.toml`, `without_host` makes the host optional and describes what the verb does when the host is omitted. Session verbs use `engine = true` to default to the session's engine. A row can set only one of these fields.

For `dev`, the table drives all four uses of the optional host.

- `OpSpec::usage()` prints `exact dev [host] ...`.
- `help.rs` appends `optional (with none, serves the app interactively).` to the list of hosts.
- `schema.rs` allows the listed hosts and `null`. Its description reads “When the host is null, the command serves the app interactively.”
- `parse.rs` accepts omitted host (`request.host == None`), refuses unsupported registered host names (e.g. `exact dev android`) with `cli.host-unsupported` and a fix suggesting `exact help dev` (never `"Run it on the session's engine"`), and leaves arbitrary non-host words refused by `cli.unexpected-argument`.

Add two `dev.*` diagnostic IDs (with fixtures in `diag/fixtures/`) to `diag/tables/diagnostics.toml` (raising `budget.ids` by 2):

- `dev.no-app` (`class = "usage"`): no `app.contract` in the current directory.
- `dev.refused` (`class = "environment"`): the dev server or target host could not build, bind, select a simulator, or launch.

Using `dev.*` rather than `session.*` ensures `cli/tests/table.rs:157-168` does **not** silently exempt `dev` from automatic passing-envelope schema coverage, and a real `exact dev --once` case is added to `cli/tests/table.rs`.

Row in `cli/tables/operations.toml` (raising `budget.verbs` from 41 to 42, raising `budget.help_bytes` by the exact rendered delta, and regenerating `cli/REFERENCE.md`):

- **Verb:** `dev`
- **Hosts:** `["web", "ios", "macos", "linux"]`, `without_host = "serves the app interactively"`
- **Flags:**
  - `--pick`: open an interactive iOS Simulator picker on a TTY before launching iOS (refused with `dev.refused` when non-interactive, `--once`, `--json`, or `host = web`).
  - `--no-interactive`: disable TTY single-key controls and interactive pickers.
  - `--once`: build the web dev output (and resolve the target simulator if `host = ios`), return the passing envelope, and exit without entering the foreground loop.
- **Named arguments:**
  - `--port` (`integer`, `min = 0`, `max = 65535`): loopback HTTP port. When omitted (`None`), scan `8765..=8864` for the first free port; when explicitly `0`, bind an OS-assigned ephemeral port (`127.0.0.1:0`).
  - `--sim` (`string`): iOS Simulator selector (UDID, exact name, or unambiguous case-insensitive iOS substring; overrides `EXACT_SIM` and `.exact/simulator`).
- **Side effects, progress, cancellation, refusals:**
  - `side_effects = ["writes-files", "network", "spawns", "device"]`
  - `progress = "events"` (all live human progress, keybar, rebuild timing, and log lines go strictly to **stderr** so stdout remains exclusively the final JSON/text envelope)
  - `cancellation = "instant"` (note: stopping `exact dev` leaves web build cache directories and leaves any booted user simulator running)
  - `refusals = ["dev.no-app", "dev.refused"]`
- **Output schema (`result`):**
  - `url`: string or null (`http://127.0.0.1:<port>/`, or `null` under `--once`)
  - `host`: `"web"`, `"ios"`, or `null`
  - `rebuilds`: non-negative integer count of web builds performed
  - `simulator`: `{ "udid": string, "name": string, "runtime": string }` or `null`
  - `interactive`: boolean
- **Toolchain preflight (`cli/src/main.rs:34-66`):** Recognize `dev` in `parts()` so installed-toolchain mode prepares `Use::WebBuild` without triggering `Use::Browser` (which requires `CHROME`).
- **Crate dependency (`cli/Cargo.toml`):** Add workspace dependency `exact-apple-tool = { path = "../apple/tool" }` so `cli/src/ops/dev/` calls `exact_apple_tool::interactive` and `Resident` directly without adding any third-party crate. Pure simulator selection compiles cross-platform; macOS-only `xcrun simctl` / `open` execution refuses cleanly on non-macOS hosts.
- **Interactive TTY controls and signal-safe cleanup (`#[cfg(unix)]`):**
  - Enabled only when stdin and stdout are terminals, `--no-interactive`, `--once`, and `--json` are absent, and `CI` is unset.
  - Every `stty` command opens `/dev/tty` or passes `.stdin(Stdio::inherit())` explicitly (because Rust's `Command::output()` defaults stdin to `Stdio::null()`).
  - Saves exact prior settings via `stty -g` and sets `stty -icanon -echo -isig min 0 time 1`:
    - Disabling `isig` delivers `Ctrl+C` as byte `0x03` directly to the main event loop rather than terminating via default `SIGINT`, guaranteeing orderly teardown (restoring saved `stty` mode, shutting down the HTTP server, killing and reaping any log tail child, and emitting the clean final envelope through normal return).
    - Zero-byte reads from `min 0 time 1` are treated as poll timeouts, not EOF.
    - Terminal restoration also runs in a panic-safe wrapper before `cli/src/lib.rs:271`'s panic hook calls `process::exit` (without introducing global mutable state that violates P12, e.g., catching unwind around the interactive loop body so the local guard's `Drop` always executes before unwinding out to `main`). `SIGKILL` cannot be intercepted by any process.
  - Keybindings (all prompts/status printed to stderr):
    - `w`: open the served web URL in the system browser (`open` on macOS, `xdg-open` on Linux).
    - `i`: build/stamp, install, raise Simulator, and launch on the selected human iOS Simulator; activates automatic iOS reload on source edits.
    - `I` (`Shift+I`): temporarily restore canonical terminal mode, run the interactive iOS Simulator picker, persist selection in `.exact/simulator`, re-enter raw mode, and launch.
    - `r`: rebuild the web bundle and reload browser clients (and re-stamp/relaunch iOS if active).
    - `l`: toggle streaming iOS Simulator logs filtered by the launched PID.
    - `q` or `Ctrl+C` (`0x03`): restore terminal mode, stop server/log tail, return passing envelope.

### D2 — Human simulator target resolution (`apple/tool/src/interactive.rs`)

Add a dedicated interactive simulator module in `exact-apple-tool`, keeping `apple/tool/src/simulator.rs`'s `SimulatorPin` and `session/ios/src/pool.rs` untouched for deterministic sessions.

- **Discovery and eligibility:**
  - Runs `xcrun simctl list devices available -j`.
  - Keeps only `com.apple.CoreSimulator.SimRuntime.iOS-*` runtimes with version ≥ 16.0 (matching `prebuilt.rs:44`'s `arm64-apple-ios16.0-simulator` deployment target), parsed and compared as integer tuples `(major, minor, patch)`.
  - Excludes all pool-owned UDIDs recorded under the user cache directory (`.cache/exact3/simulator-pool-v1`) **and** any device whose name starts with `exact3-` (covering both `exact3-session-pool-v1-*` pool devices and `apple/tool/src/simulator.rs:438`'s `exact3-<session>` tool devices).
- **Selection precedence (pure cross-platform function `select_simulator`):**
  1. Explicit query (`--sim` or `EXACT_SIM`):
     - Exact UDID match among eligible iOS simulators.
     - Exact name match (if duplicated across runtimes, prefer booted, then highest iOS version tuple).
     - Case-insensitive substring match on device name strictly among eligible iOS simulators (if one match, or identical names across runtimes with booted/newest tie-break, select it; if multiple distinct names match, return `Selection::Ambiguous(matches)`).
     - Otherwise return `Selection::NotFound`.
  2. No explicit query, among eligible iPhones (`deviceTypeIdentifier` containing `iPhone`, falling back to any eligible iOS device if no iPhone exists):
     - If 1 iPhone is booted, select it.
     - If ≥ 2 iPhones are booted:
       - If an installed bundle identifier is provided and exactly 1 booted device has it installed, select it.
       - Else if `.exact/simulator` names one of the booted candidates, select it.
       - Else return `Selection::Ambiguous(booted)`: on a TTY, `exact dev` opens the interactive picker; non-interactive callers receive `dev.refused` listing each booted simulator and `--sim <udid|name>`.
     - If 0 iPhones are booted: prefer the UDID remembered in `.exact/simulator` if still eligible, else the newest iOS runtime's `iPhone-*-Pro` model, else the newest available iPhone.
- **Persistence:** Whenever the user explicitly names `--sim` or chooses a device in the interactive picker, atomically write `<udid>\n` to `<app>/.exact/simulator` (temp file + rename).
- **Lifecycle, window raising, and launch:**
  - Boot shut-down simulator via `simctl boot <udid>` + `simctl bootstatus <udid> -b`.
  - Raise the simulator window (`open -a Simulator --args -CurrentDeviceUDID <udid>`, falling back to `open devices://device/open?id=<udid>` when Simulator.app is absent; skipped when `EXACT_SHOW_SIMULATOR=0`).
  - Launch with `xcrun simctl launch --terminate-running-process <udid> <publication.identifier> --interactive --url exact3:///` (parsing `<bundle-id>: <pid>` from stdout for PID-scoped log filtering). Note: the stamped bundle ID is `Publication.identifier` (`org.exact.skeleton.<manifest-id>.development.dev-interactive`), not the raw manifest ID.
  - **Never erase, shut down, or delete** a human simulator on exit.

### D3 — Interactive live mode on the prebuilt iOS development host

- **Shared opening sequence in `apple/swift/App.swift` and `apple/development/Listener.swift`:**
  - Extract the routed navigation-bar safe-area probe (`Listener.swift:30-39`, using `exact_host_routes` and a probe `UINavigationController`) into a shared helper `sizeOpeningScene(_ host: SessionView) throws` called by both `HostListener.init` and interactive startup.
  - Add `SessionView.openInteractive(_ location: String)` under `#if RESIDENT`:
    1. Guard `if let session = self.session` (no force-unwrap).
    2. Run `sizeOpeningScene(self)`.
    3. Call `exact_session_open(session, ...)` first; on failure, call `refuse(sessionError())` and return.
    4. Run `#if VIEWPORT` `prepareOpeningViewport()`; on error, call `refuse(error)` and return.
    5. Set `hostStarted = true`.
    6. Under `#if CLOCK`, if `!wake.live`, call `exact_session_live_clock(session, { hostNow() })` (checking its boolean return value and refusing on failure) and set `wake.live = true`. Because `exact_session_open` already succeeded, `lend_clock` is accepted rather than returning `Ended`.
    7. Clear any prior failure label and call `take()` (presenting the first frame and arming live wakes).
  - In `ScreenController.viewDidLayoutSubviews()` under `#if RESIDENT`:
    - If `--host-socket <path>` is present, run `ResidentListener` unchanged.
    - Else if `--interactive` is in `CommandLine.arguments`, call `first.openInteractive(location)` (where `location` defaults to `"exact3:///"`).
- **Scope and honest capability boundaries:**
  - Before stamping a launch or reload, `exact dev` runs `Resident::preflight_interactive("dev-interactive", app)`. An initial `exact dev ios` refusal returns `dev.refused`. A shortcut or reload reports the error on standard error. If preflight refuses a reload, the current app keeps running. The next edit repeats the check.
    - For an app-source carrier, point to `exact open ios` for a deterministic carrier session.
    - The interactive host has no network transport or socket client to answer HTTP requests. If the compiled plan needs an HTTP source, name the first such source, omit its URL and point to a standalone simulator build. A deterministic session can still answer the request over its socket.
    - Warm Core cache hits stamp without recompiling Exact's Rust or Swift. The first run after editing `App.swift` or Swift host sources rebuilds the resident cache once (or surfaces the publisher error when `cache:apple-resident` is declared absent); `ResidentKind::Canvas` compiles a per-app binary per `prebuilt.rs:851-879`.
- **Development cache locations.** For apps under the checkout’s `apps/`, use `target/dev-<platform>/<checkout-relative app path>/host` for web, iOS and macOS. This keeps generated files outside the source paths the gate fingerprints. Other apps use `<app>/.exact/dev-<platform>`.
- **Rotating generation directories for re-stamping (no `Publication` lock deadlock):**
  - Each `Publication` holds an exclusive lock on its output directory (`apple/tool/src/build/publication.rs:25-55`). `exact dev` therefore stamps into invocation-unique rotating generation directories `<iOS cache>/run-<pid>-<ms>/gen-<n>/`, retaining the previous `Publication` until the new generation stamps and installs cleanly, then dropping and pruning older generations.
  - Serializes watch-triggered and key-triggered stamps so concurrent edits coalesce into one follow-up stamp.
- **PID-scoped simulator log streaming:**
  - Pressing `l` spawns `xcrun simctl spawn <udid> log stream --style compact --predicate 'processID == <pid> OR eventMessage BEGINSWITH "Exact refused"'` using the exact PID returned by `simctl launch` (never filtering on the shared resident executable name `"Hello"` or `#if OBSERVATION`-gated `org.exact.skeleton`), and automatically restarts the stream with the new PID after each edit-triggered relaunch.

### D4 — Local web dev server, input watching, and zero-overhead reload

Implemented in `cli/src/ops/dev/` using Rust standard library `std::net::TcpListener` (no new external Cargo crates, no process-wide mutable state per P12).

- **Run-unique generation directories and verdict handling:**
  - Creates a run-unique root `<web cache>/run-<pid>-<ms>/` (cleaning stale directories from dead prior runs on start) and builds each generation into `gen-<n>/` (always a fresh non-existent directory, satisfying `web/src/output.rs:77`).
  - Calls `exact_static_web::build(&Build { app, out, development: true, fragment: None })`.
  - Branches on `envelope.verdict == Verdict::Pass` (not `envelope.findings.is_empty()`, so builds with warnings still serve normally while printing warnings to stderr).
  - Retains the current and previous generation directories while active HTTP connections finish, pruning older generations safely.
  - Advances a run-unique revision token (`"<run-id>-<gen>"`) on **both** successful builds and failed builds (so restarting `exact dev` or introducing/fixing a compile error always notifies open browser tabs).
- **Serving and `routes.json` resolution:**
  - Serves on `127.0.0.1:<port>` (preventing path traversal outside the active generation root).
  - Reads `routes.json` (`[{ pattern, document, status?, redirect? }]`, per `web/src/routes.rs:555-593`) from the active generation:
    1. Exact static asset path when present on disk.
    2. Matching route in `routes.json`: honors `308` redirects and serves the route's `document` (e.g. `index.html` or `routes/<i>.html` for parametric routes) with its declared status.
    3. Otherwise serves `404.html` (status 404) when present, or a plain 404 response.
  - When the latest build failed (`verdict != Pass`), serves an HTML diagnostic error page (status 500) carrying the formatted diagnostics and the same reload polling script so saving a fix automatically recovers the tab.
  - Exposes `/__exact_dev/version` (`text/plain`, `cache-control: no-store`) returning the current `"<run-id>-<gen>"` revision token.
  - For all `text/html` responses served by `exact dev` (including `404.html` and the error page), injects a script that reloads when the token changes. A visible page polls `/__exact_dev/version?<token>`. If the token still matches, the server waits up to 400 ms for a new revision. Hidden pages poll without holding a connection open.
  - Because `exact-static-web` itself is unmodified, shipped release builds carry zero dev-server bytes (P9, LLP 1172.011 E1).
- **App input watching:**
  - When the Mac host is active and an idle input scan takes at most 1 ms, check for saves every 100 ms. Keep the 300 ms interval for slower scans and other hosts. Measure the clean scan after a rebuild separately from compilation.
  - Compares sorted file paths and metadata across polls (walking files under `<app>` excluding `.exact/`, `target/`, `node_modules/`, and VCS `.git/` — covering `app.contract`, imported `.contract` files, `app.forma`, `app.json`, `strings/`, `assets/`, `packages/`, and `app.ts`), plus tracking missing optional files so newly created files trigger a rebuild. On Windows the watcher reads the volume serial number and file index from the same handle as the size and write time. If the handle cannot be opened, the watcher still compares size and write time.
  - Web and macOS watch the SVG files that icon tokens name in app and package designs. A failed read still records the path so creating or repairing the file rebuilds the preview.
  - Starting macOS directly or pressing `m` enables TypeScript dependency tracking. On startup and each rebuild the TypeScript resolver records the files, package manifests and missing candidates it checks for `app.ts`. For each package, the Mac build uses the nearest `node_modules` installation containing that package in the app or an ancestor. Installing a local version shadows the shared package until the local copy is removed. Idle polls check metadata at those paths. They skip recursive walks of dependency directories.
  - Sample the root `strings/` directory and `.shells/surfaces.json` before startup. An empty locale directory requires a base table. The surface declaration affects admission even though the app walk skips hidden directories.
  - Web and native macOS builds each report the Contract files and package lookups they visit. Web publication also reports `app.ts`, its relative TypeScript imports, local assets, response snapshots, reached Wasm drawers and provider entries by their authored paths. A failed build adds its lookups to that target’s watch list so a repair can trigger a rebuild. A successful build replaces the list. An absent implicit package design stays on the watch list and contributes no bytes to the publication.
  - Recheck inputs after each build. A newly discovered path outside the walk needs one follow-up build because it had no pre-build stamp. A change during a build also triggers an immediate follow-up. Retire paths once both targets stop using them.

### D5 — Governance, budgets, and non-goals

- **Operation table and reference page:** Update `cli/tables/operations.toml` (`budget.verbs = 42`, updated `budget.help_bytes`), `diag/tables/diagnostics.toml` (`budget.ids` +2 for `dev.no-app` and `dev.refused` + fixtures), and regenerate `cli/REFERENCE.md` and `diag/REFERENCE.md`.
- **Ownership and piece ceilings:** New files live under `cli/src/ops/` (owned by `cli`) and `apple/tool/src/` (owned by `apple`), both already covered by `owners.toml`. Append measured `grow` pairs to `pieces.toml` for `cli` and `apple` if required by the repository check.
- **No global mutable state (P12):** All server, watcher, simulator, terminal-guard, and child-process state lives in explicit structs owned by the `dev` invocation.
- **Non-goals for this slice:**
  - Replacing `session/ios/src/pool.rs` for `exact test`, `exact verify`, or `exact open ios`.
  - Network transport or `app.ts` carrier bridging inside `--interactive` resident builds.
  - Physical iPhone signing/provisioning or Android/desktop hosts in `exact dev`.

## Verification

1. `cargo test -p exact-apple-tool interactive`: unit tests for `select_simulator`, pool/`exact3-*` exclusion, iOS 16+ filtering, integer-tuple version ordering, exact/substring matching, ambiguity reporting, `.exact/simulator` atomic persistence, and `simctl launch` PID parsing.
2. `cargo test -p exact-cli`: operation table budgets, regenerated `cli/REFERENCE.md`, `exact dev --once` passing envelope + schema validation, unsupported registered host refusal (without session-engine wording), `--pick` refusals, and HTTP dev server tests (`routes.json` parametric/redirect/404 handling, run-unique generations, warning-bearing Pass builds, compile-error recovery page, reload script injection, and file-change rebuilds).
3. `cargo test -p exact-diag --test fixtures`: validates `dev.no-app` and `dev.refused` fixtures.
4. `cargo test -p exact-governs --test record`: verifies LLP 1199 header syntax, `Governs:` trailing-slash directories, `0000-exact3.explainer.md` entry, and properties checks.
5. `cargo test -p exact-static-web`: confirms shipped web byte ratchets are unchanged.
6. `scripts/gate`: full blocking gate passes, including privacy checks, formatting, governance, and all affected units.
