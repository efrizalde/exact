# LLP 1229: Rust reload policy: no in-process native patching, no app dylib reload, and whole-instance reload for games

**Type:** RFC
**Status:** Implemented, 2026-12-08
**Governs:** `game/core/src/save/adopt.rs`, `game/session/src/origin.rs`, `game/session/src/reload.rs`, `game/web/src/reload.rs`, `game/native/src/reload.rs`, `game/dev/snapshot.mjs`, `game/dev/build-cache.mjs`, `game/dev/policy.mjs`, `game/dev/web-worker.mjs`, `game/dev/web-shell.mjs`, `game/dev/loop.mjs`
**Scope:** Cross-cutting development-reload policy for Rust code across Exact 3 apps, TUI hosts, and games; withdraws exact2's native-dylib and iOS-Wasm live replacement for app Rust data crates (`LLP 1029.000`) and completes `LLP 1183.009` lanes 2–5 plus `LLP 1183.008.007 U6` frozen-input snapshots with stable incremental Cargo reuse on top of `LLP 1226.003` (keeping full `LLP 1183.008.007 U1`–`U5`/`U7` prebuilt `.rlib` sets and `LLP 1183.008.008` phone Wasm-interpreter reload explicitly deferred); implementer: game runtime and dev-loop lanes; shipping consumers: `apps/shop` and offline `apps/notes` (app policy D1/D2), and standalone/in-tree Rust games (`game/starter/2d`, `game new` games, `game/fixtures/plant-life`, with `game/fixtures/drift` exercising hostless/playtest/native-example seams); target date: 2027-03-12
**Systems:** `game/core/`, `game/session/`, `game/playtest/`, `game/web/`, `game/native/`, `game/dev/`, `rules/DEFERRED.md` (policy-only coverage, no code edits: `cli/src/ops/dev/`, `data/`, `host/`)
**Related:** LLP 1172 (P1, P9, P11, P12, P13, P14, P16, P18), LLP 1172.010 (E1, E2, E3, §5, §7), LLP 1183 (D12, D13, D15), LLP 1183.001 (A1, A5, §2), LLP 1183.008.007 (U1–U7), LLP 1183.008.008 (H1–H5), LLP 1183.009 (O1–O17), LLP 1183.012, LLP 1183.017, LLP 1199, LLP 1206 (§1.1b), LLP 1207 (D3, D5, D8, D9), LLP 1208 (D1, D4, D6), LLP 1221.000 (D2.3), LLP 1226.003
**Supersedes:** LLP 1029.000

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1229/no-in-process-native-patching` | No Exact 3 app, TUI, or game host patches compiled native Rust code or loads a live-swapped native shared library into a running host process (D1, D2). | `bun test game/dev/tests/reload-policy.test.mjs` | holds |
| `1229/game-session-staged-adopt` | `exact-game-core` provides one canonical save-adoption classifier shared with `exact-game-playtest` (`P11`), and `exact-game-session` supports save-first staged adoption (`Session<V>::adopt_staged`, running no `setup` on load), `Policy::Staged` deferral with zero premature emissions, lazy 1-tick CoW fork probing with settled `held_moves`, held-input reconciliation, and `O16` recorder boundary handoff (D3, D4 Slice 1). | `cargo test --manifest-path game/Cargo.toml -p exact-game-session --test reload` | holds |
| `1229/game-whole-instance-reload` | `game dev` runs `LLP 1183.009`'s staged whole-instance reload transaction end to end on web and desktop hosts with fixed-path frozen snapshots, event-driven watching, immutable generation directories (`back`/`restart`), post-commit witness diffing, and preserved old-world state on any candidate failure (D3, D4 Slices 2–4). | `bun test game/dev/tests/snapshot.test.mjs game/dev/tests/loop.test.mjs` | holds |
| `1229/zero-release-dev-reload-bytes` | Shipping app and game builds link zero development reload protocol, staging, or watcher code (`#[cfg]`-gated in `game/session`, `game/web`, and `game/native`, with browser shell in `game/dev/`) and match delivery builds made without those seams byte for byte (D5, P9). | `cargo test --release --manifest-path game/Cargo.toml -p exact-game-native --test reload_stdio` | holds |

## Summary

Exact 3's design record carries an unresolved contradiction on Rust hot reloading:

- `LLP 1029.000` remains a stub from exact2 proposing live replacement of app Rust data crates via native shared libraries (`dylib`) on macOS/Linux and an embedded Wasm interpreter on iOS. `LLP 1172.010 E2` (and §7) and `LLP 1206 §1.1b` still list that 2 s live Rust data-crate target.
- Meanwhile, `LLP 1172.010 §5` and `LLP 1183 D15` reject patching compiled native code into a running process; `LLP 1208` establishes Contract + `ibex3` TypeScript as the default app logic layer; `rules/DEFERRED.md` sets zero-`rustc` authoring machines as the beta bar; and `LLP 1183.009` + `LLP 1226.003` establish **whole-instance, save-carrying reload** specifically for Rust games.

This RFC settles Rust reloading across Exact 3 and closes the gap between `LLP 1226.003`'s offline playtest/artifact-swap primitives and a working `game dev` loop:

1. **D1. Never patch compiled native Rust code into a running host.** No symbol patching and no `dlopen`/`dylib` live-swapping in any host.
2. **D2. Withdraw exact2's `LLP 1029.000` live replacement for app Rust data crates.** Contract + `ibex3` TypeScript carry app iteration; custom app Rust compute crates iterate via hostless `cargo test` and incremental rebuilds. Records the narrow, Wasm-only bar required to reopen this later.
3. **D3. Commit to whole-instance, save-carrying reload for Rust games (`LLP 1183.009`), paired with zero-compile look tuning (`LLP 1183.012`), `LLP 1183.017` save evolution, and fixed-path frozen snapshots (`LLP 1183.008.007 U6`).**
4. **D4. Concrete four-slice closure plan completing `game dev` (`LLP 1183.009` lanes 2–5).** Builds beside `LLP 1226.003` (`game/playtest` + `game/dev/reload.mjs`) without duplicating classification logic (`P11`) or violating `game/web` line ceilings / byte ratchets.
5. **D5. Strict zero-cost release containment (P9) across Wasm and native release builds.**

---

## 1. Decisions (D1–D5)

### D1. Never patch compiled native Rust code into a running host

Exact 3 refuses in-process native Rust code patching and live-swapped native shared libraries (`dylib`/`so`/`dll`) on every host (apps, TUI, and games), reaffirming `LLP 1172.010 §5` and `LLP 1183 D15`:

- **Platform refusal and signing overhead.** iOS enforces W^X and code-signing policies that reject unsigned or freshly compiled native code in a running process. Even on macOS, exact2 measured 39–104 s first-launch assessment stalls on fresh shared libraries (`LLP 1172.010 §2`), defeating sub-2 s iteration.
- **Soundness and determinism.** Rust has no stable ABI across recompilations; type layout shifts, trait-object vtables, global statics, drop glue, and panics across a dynamic boundary violate Exact 3's determinism, single-owner state (`P12`), and typed-boundary (`P3`) guarantees.
- **Host parity (`P11`).** A desktop-only dynamic-linker shortcut diverges from the shipped path (`LLP 1172.010 E3`).

### D2. Authoring escalation ladder (`Contract → .ts → .ibx.ts → Rust`) and withdrawing app Rust `dylib` reload (`LLP 1029.000`)

Under Exact 3's data layer (`LLP 1208 D1`), agents and human authors escalate across four explicit tiers rather than jumping from TypeScript straight to native Rust:

| Tier | Owns in Exact 3 apps | Execution & delivery | Development reload & OTA path |
|---|---|---|---|
| **Contract** | Views, styles, routes, schemas, declared sources, closed synced operations | Lowered Format 6 `Plan` + Exact-owned Rust `engine/core`/`store/` | Live reload (`≤ 100 ms` p50, component state kept; `LLP 1172.010 E2`) and signed OTA |
| **TypeScript (`.ts`)** | Default app logic, orchestration, custom adapters, npm SDKs | `.ibc` bytecode on `ibex3` (native) / ES modules (web) | Live `.ibc`/module reload (`≤ 500 ms`; `LLP 1172.010 E2`) and signed OTA |
| **Typed AOT TypeScript (`.ibx.ts`)** | Hot CPU app logic (search/indexing, parsers, diffing, chart/data transforms) | AOT-compiled native code in release builds; standard TS on web; loud compile-time refusal outside the `AOT == .ibc` subset (`P11`, `P13`) | Hot-reloads and OTA-patches on iOS/Android by pushing `.ibc` bytecode to `ibex3` (temporarily running at `.ibc` speed until the next native release re-AOT-compiles it) — zero `rustc`, zero App Store submission, zero W^X conflicts |
| **Custom Rust crates** | Work `.ibx.ts` cannot do well: deterministic CoW-paged games (`game/`), zero-GC 120 Hz sims/physics, SIMD/bit-exact codecs/crypto, OS/native bindings, and Rust crates | Compiled native / `wasm32` behind coarse byte-frame seams (`LLP 1208 D1`) | For apps: hostless `cargo test` + incremental rebuild/relaunch (**no live `dylib` replacement**). For games: whole-instance save-carrying reload (`LLP 1183.009`, D3) |

Because ordinary apps stay in Contract, `.ts`, and `.ibx.ts` (and beta verifies zero-`rustc` authoring hosts per `rules/DEFERRED.md`), maintaining a parallel `dlopen` loader plus an iOS Wasm-interpreter dev runner for app Rust data crates adds ABI surface, signing failure modes, and dual-host complexity for an edge case whose coarse byte-frame seam (`LLP 1208 D1`, `data/src/mixed.rs`) is already directly testable in milliseconds via `cargo test`.

- **Scope boundary (`rules/DEFERRED.md`, `LLP 1207 D9`, `LLP 1221.000 D2.3`).** This RFC requires no `DEFERRED.md` waiver. `game/native --reload-stdio` (Slice 3) is strictly standalone game development hosting under `LLP 1207 D9` and `LLP 1183.009 O6/O14`: it adds no desktop app host, revives no `game/native-ui`, migrates no desktop host onto `game/mount`, and adds no macOS-only app-host check.
- **Re-opening bar (Wasm-only if ever needed).** Re-introducing live replacement for app Rust compute crates requires measured evidence from shipping apps that `.ibx.ts` plus incremental rebuild + hostless tests is an iteration bottleneck. If reopened, the only permitted carrier is a sandboxed `wasm32` module pushed across the existing `TypedSlab` / canonical byte-frame seam (`LLP 1208 D2`, `D6`) — never native `dylib` loading.

### D3. Whole-instance, save-carrying reload for Rust games (`LLP 1183.009` + `LLP 1226.003`)

In games, author logic lives in Rust (`Sim::step`, physics, AI, cameras, render producers), and restarting from tick 0 breaks iteration on mid-session gameplay. Exact 3's game engine already supplies the invariants that make whole-instance replacement clean and deterministic:

1. **Zero-compile live tuning first (`LLP 1183.012`).** Look/feel parameters reload instantaneously via `game/dev/serve.mjs` (`/tune/`) with zero Rust compile.
2. **Staged whole-instance swap for Rust logic edits (`LLP 1183.009 O6–O16`).** A Rust edit compiles a fresh candidate artifact (native binary on desktop, Wasm worker on web), warms GPU pipelines offscreen while the old instance plays, holds the old instance at a tick boundary, transfers one deterministic `EXACT3GS` v5 save + supplied content + held inputs, adopts staged (`Policy::Staged`), runs a 1-tick CoW fork probe, draws its first frame offscreen, and swaps atomically. Any compile, warm, adopt, probe, or first-draw failure abandons the candidate and resumes the old instance with its original capsule intact (`O16`).
3. **Declarative save evolution (`LLP 1183.017`).** Compatible schema changes yield `Restored` reloads with `LoadReport` details; incompatible changes cleanly restage as `Restarted` with an explicit refusal diagnostic (`O10`).
4. **Relationship to `LLP 1226.003`.** `game/dev/reload.mjs` (`stageReload` + `verifyCandidateReload`) remains intact for single-artifact playtest verification (`game/dev/tests/playtest.test.mjs`, `reload.test.mjs`). `game/dev/loop.mjs` owns the resident `O7`–`O17` multi-generation coordinator (immutable `gen/<n>/` directories kept for `back` rollback and post-commit `O9` witness execution, working for all games including starters that have no `--example playtest`), reusing `scanPaths` (`game/scripts/determinism.mjs`) as pre-build determinism preflight.

### D4. Concrete closure plan completing `game dev`

#### Slice 1 — Single-source core classifier + hostless save-first staged session (`game/core`, `game/session`, `game/playtest`)

1. **Canonical save-adoption classifier in `exact-game-core` (`P11`, `game/core/src/save.rs` / sibling module).**
   - Define `AdoptOutcome` (`Continued`, `Restored(LoadReport)`, `Restarted(String)` / `AdoptRefusal`) and `Sim::adopt_save::<G>(save: &[u8], current_identity: Identity, content: Option<&Content>) -> AdoptResult`:
     1. `Sim::inspect(save)` — on `Err(e)`, returns refusal (`Restarted`).
     2. `G::registration().accepts_identity(header.identity, current_identity)` — if false, returns identity-mismatch refusal (`Restarted`) *before* loading or running `setup`.
     3. `Sim::load_reported_with::<G>(save, content)` — on `Err(e)`, returns refusal (`Restarted`).
     4. `same_schema = header.identity == current_identity && header.description == Sim::describe::<G>() && !report.has_changes()`: `true` → `Continued`, `false` → `Restored(report)` (fixing the zero-row schema-evolution bug where adding a `#[data(default)]` field to a component with 0 live entities produced an empty `LoadReport`).
   - Re-wire `game/playtest/src/stdio.rs::verify_held_save` to call this single core classifier (eliminating duplicate classification logic and adding `paused` reporting).

2. **`game/session` structure & API (`game/session/src/origin.rs` + `game/session/src/reload.rs`).**
   - Extract `Origin` (`lib.rs:85-190`) into `game/session/src/origin.rs` so `game/session/src/lib.rs` (currently 1,471 lines) stays well under the 1,500-line cap.
   - Gate all `game/session` reload hooks, staged/fork fields, and reload methods with `#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]` (matching `look_rows` at `lib.rs:213`) so release Wasm links **0 bytes** and `game/session` adds zero Cargo features (`game/AGENTS.md`).
   - Add an erased `adopt` hook on `Origin` calling `Sim::adopt_save::<G>` directly (never running `setup` when loading a save), plus a helper to split `Session::with_content` wire blobs (`[save][content_table][u32_len]`) into `(save, Option<Content>)`.
   - Mirror `make` / `make_with` / `make_with_format` on `impl<V: ViewStorage> Session<V>` (supporting both `Session<IndexedViews>` on desktop and 0-byte `Session<()>` on web):
     - `adopt_staged(&mut self, of, save: &[u8], content: Option<&core::Content>, allow_restart: bool) -> Result<AdoptOutcome, Refusal>` (plus `_with` and `_with_format` variants):
       - Sets `self.policy = Policy::Staged`.
       - Calls `origin.adopt(save, origin.identity, content)`. On `Continued` or `Restored`, installs the loaded `Sim` directly without calling `origin.new` (`setup` never runs). On refusal: if `allow_restart` is `true`, calls `origin.new` under `Policy::Staged` (so a `setup` panic poisons/abandons cleanly per `O10`) and returns `Ok(AdoptOutcome::Restarted(reason))`; if `allow_restart` is `false` (`O9` witness instance), returns `Err(Refusal)`.
       - Runs `sync(0)` (so views can render the first offscreen frame) with zero outbox delivery.
     - While `self.policy == Policy::Staged`:
       - `Deliveries::deliver` does NOT drain `world.outbox`, does NOT push `Entry::Replaced`, and does NOT increment `self.next`.
       - `Session::discard_confirmed()` is a no-op (preserving confirmed outbox entries in the save until commit).
       - `advance(n > 0)`, `advance_timed(n > 0)`, and `live(...)` return a coded refusal (preventing mutation of the staged world before commit, `O8` / Law 5).
     - `probe_fork(&mut self, budget: ForkBudget) -> Result<ForkProbe, Refusal>`:
       - If `sim.is_paused()`, returns `ForkProbe { paused: true, ticks_run: 0, hash: sim.hash() }` without unpausing or stepping (`Law 12`).
       - If unpaused, forks the staged `Sim` with `budget`, **settles `fork.held_moves()` into `fork.input(...)`** (matching `Session::settle` so active pointer drags do not diverge from live execution), steps 1 tick, stores the CoW forked `Sim` lazily on `Session` (avoiding eager full-world save serialization during the 150 ms hold per `1183.009 §4`), and returns `ForkProbe { paused: false, ticks_run: 1, hash: fork.hash() }`.
     - `take_fork_save(&mut self) -> Result<Vec<u8>, Refusal>` & `discard_fork(&mut self)`: serialize the kept fork save only when `O9` observes unequal hashes.
     - `commit_staged(&mut self) -> Result<(), Refusal>`: switches `Policy::Staged` → `Policy::Live` and delivers pending outbox items held in the save once (only touching `Deliveries` when `self.deliveries.is_some()` so silent games never link `deliver::*`, keeping `assertNoDeliveryQueue` green!).
     - Explicit `O16` reconciliation & tape sequence:
       - Desktop: `adopt_staged` → `probe_fork` → `devices(bindings)` → `tape(make)` → `resume(held)` → hold-buffered inputs → `sync(0)` + `frame` → `commit_staged`.
       - Non-device hosts (web): `adopt_staged` → `probe_fork` → `tape(make)` → `reconcile_actions(&[(Player, String)])` (releases held actions not still down, zeroes axes, cancels contacts, routing every event through `self.queue` so the tape records them). Also fix `Session::release_saved` (`lib.rs:1023`) to route through `self.queue`.

#### Slice 2 — Fixed-path frozen snapshot & keyed Cargo build cache (`game/dev/snapshot.mjs`, `game/dev/build-cache.mjs`)

- **Fixed-path snapshot workspace (`LLP 1183.008.007 U6`, `LLP 1183.009 O7`):**
  - Syncs the game directory by content into a **fixed-path snapshot directory** per active editor under the game cache root strictly outside `game/` (so it never adds untracked files violating `line.mjs` `OUTPUTS.names` and never triggers `fs.watch` loops), preserving mtimes of unchanged files so Cargo crate fingerprints stay warm.
  - Excludes `target/`, `web/dist/`, `.git/`, and `engine/`; symlinks `engine` to `realpathSync(game.engine)` so `sourced()` passes.
  - Reserve the lowest free cache slot by creating its marker directory before the first capture. Release the slot when the command finishes, including on failure. A later command can reuse its warm targets. On Ctrl-C, drain ongoing work before releasing the directory. An interrupted one-shot command fails. Skip a marker left by a hard kill just like any occupied slot. Generation directories stay shared. Each writer claims a new number by creating its directory and never reuses one.
  - For a workspace member, write a standalone manifest and seed its lock from the engine as for a new game. Cargo drops packages outside the member's dependency graph. Check the retained versions and sources on every capture because a path dependency can move without changing the engine lock. A standalone game supplies its own lock. Both targets build the same frozen inputs.
  - Copies only the **built artifacts** (`.wasm`, `.mjs`, native binary, baked assets) into immutable `gen/<n>/` directories so `back` rollback (`O11`) and `O9` witness execution keep old generations intact without busting Cargo's incremental cache.
- **Keyed incremental target reuse:** Uses a stable `CARGO_TARGET_DIR` keyed by `(engineCommit, profile, target)` composed after `cargoEnv` (preserving `--locked` and identical `CARGO_ENCODED_RUSTFLAGS`) so edits to a game's logic recompile only the game crate, stamping compile/link time separately from the hold transaction (`O17`).
- **Deferred follow-up (Slice 2b, out of this pass):** Full `LLP 1183.008.007 U1`–`U5`/`U7` content-addressed prebuilt `.rlib` sets and `Calls` generic erasure.

#### Slice 3 — Web and desktop `O14` instance adapters (`game/web`, `game/dev`, `game/native`)

- **Web (`game/web/src/exports.rs`, `game/web/src/lib.rs`, `game/dev/web-shell.mjs`, `game/dev/web-worker.mjs`):**
  - Keep `game/web/host.mjs` and `game/web/worker.mjs` **unchanged** for delivery builds (respecting the tight `host+worker` 516-line and `shippedJsLines` 1,541-line ceilings in `game/web/build.mjs`, avoiding `withoutGate` regex fragility, and keeping `bytes.test.mjs:1016`, `identity.json`, and `bytes-recorded.json` byte-identical).
  - Add dev-only Wasm exports inside `export!` in `game/web/src/exports.rs` gated by `#[cfg(all(target_arch = "wasm32", debug_assertions))]` (matching `export_looks!` and passing `game/scripts/unsafe.mjs` cleanly): `adopt_staged`, `probe_fork`, `commit_staged`, `forked_save`, `reconcile_actions`, `save_with_content`, `holding_actions` (with `save_with_content` flushing `self.queued` first). List all of them in `CHECK_ONLY.exports` in `game/web/build.mjs` so delivery builds refuse them (`DevCallExported`).
  - Place the browser-side `O14` coordinator (`game/dev/web-shell.mjs`) and dev reload worker (`game/dev/web-worker.mjs`) in `game/dev/`:
    - From generation 0 onward, `web-shell.mjs` stacks each instance's presentation `<canvas>` over the author's `<canvas>` — `transferControlToOffscreen()` is **never** called on the author's `<canvas>` (`O6`), so focus, sizing, and input events stay unbroken across all swaps.
    - Generation workers load from `/gen/<n>/fixture.wasm` and bypass `<script data-worker>`.
    - The development server provides `./host.mjs` at the page's existing import. It keeps the author's startup code and uses the delivery host's `PAGE_KEYS` block so pointer capture, cancellation, coordinates and key aliases follow the same rules. A bare canvas gets a default call to `open`.
    - `web-shell.mjs` owns the page handle across workers. It routes `state`, declared button presses and releases, and close to the live session. The shell drives O14 over the candidate worker. The browser check verifies the starter's ready text, a drag, cancellation on blur, an aliased button and listener cleanup across reloads. Use the built page for delivery features such as publications, sound and device bindings.
- **Desktop (`game/native/src/reload.rs`, gated `#[cfg(debug_assertions)]`):**
  - Compiled strictly under `#[cfg(debug_assertions)]` (zero bytes in release binaries, zero new dependencies in `game/native/Cargo.toml`, keeping `game/native/tests/links.rs` clean).
  - Adds `--reload-stdio` flag to `exact_game_native::run` / `run_with` / `chosen::run`:
    - Suppresses stdout timing `report()` so stdout carries strictly JSONL replies (all logs/diagnostics to stderr).
    - Spawns a dedicated stdin reader thread dispatching main-thread actions (`show`, window geometry, `end`) via `EventLoopProxy` and world-thread actions (`warm`, `hold`, `carry`, `adopt`, `draw`, `resume`, `forked`, `content`) via channel + oneshot reply.
    - **Offscreen first-frame draw on the warmed device (not hidden-window present, which macOS Metal / `world.rs` suppresses via `WindowEvent::Occluded`):** `warm` initializes the GPU device offscreen (`MetalScreen::on(device, None, pixels)` on Metal; compatible adapter + offscreen target on wgpu) **without** calling `Sim::setup` or `DirectoryStore`; `adopt` runs `Session::adopt_staged` + `probe_fork` + held-input reconciliation; `draw` renders the first frame offscreen; `show` makes the window visible and attaches/presents (`MetalScreen::renew(window_layer)` on Metal) without losing warmed pipelines or textures; `end` on a replaced or aborted instance skips `DirectoryStore::persist()`.

#### Slice 4 — Resident `game dev` loop & static policy check (`game/dev/loop.mjs`, `game/dev/policy.mjs`, `game/dev/tool.mjs`, `game/dev/game.mjs`)

- Add `'dev'` to `BUILDS` in `game/dev/tool.mjs` (`O2` `sourced()` enforced before compiling), lazily invoke `game/dev/loop.mjs` (via dynamic import or `game/dev/game.mjs` so `tool.mjs` never statically imports `game/web/build.mjs`), and update `game/dev/tests/line.test.mjs:321`.
- Implement `game/dev/loop.mjs` supporting `game dev [--window] [--port N]`:
  - Event-driven `fs.watch` (zero polling, `Law 10`), excluding `target/` and build outputs.
  - Atomic fixed-path snapshot (`Slice 2`), superseding in-flight builds (`Law 7`), immutable `gen/<n>/` directories keeping the previous generation and carried record for `back` (`O11`) and post-commit `O9` witness execution.
  - Let a warm page build read one snapshot from two targets under the job limit in LLP 1183.009 O7. Drain both before accepting another snapshot.
  - Loopback HTTP + SSE server serving generation assets, `/dev/web-shell.mjs`, and mounting `game/dev/serve.mjs`'s `/tune/` handler on the same server when the game declares `looks` (and running cleanly without `looks`/`description` for games like `game/starter/2d`).
  - The page serves the files listed in `page.mjs` from the build snapshot at their delivery URLs with the same media types. A failed build leaves the last published files in place. When those files change, the shell reloads the document after the candidate draws so the browser reads stylesheets and nested imports again. The tab carries the save through its current history entry for that generation and restores the author's entry on adoption. A Rust edit alone keeps the document.
  - Interactive stdin verbs (`restart`, `back`, `quit`, `O15`), content-only reload (`O13`), and monotonic per-step timing records (`O17`).
- Implement `game/dev/policy.mjs` + `game/dev/tests/reload-policy.test.mjs` enforcing `1229/no-in-process-native-patching`:
  - Scans direct `Cargo.toml` manifests (refusing direct `libloading`/`dlopen`/`dlopen2` deps or `crate-type = ["dylib"]` on app/game reload crates) and non-test Rust/JS sources under `host/`, `data/`, `cli/`, `game/`, with an explicit verified allowlist strictly for OS-libc `bun:ffi` calls in `host/web/build-lock.mjs` and `host/web/serve.mjs`, plus W1 seeded refusal tests.
- Register new test files in `loop/tables/units/` + `loop/tables/recorded.jsonl`, update `game/web/build.mjs` `refusalSources` if any new refusal is added, and append exact signed line counts to `pieces.toml` `game`'s `grow` list.

#### Slice 5 (Deferred / Gated) — Phone game loop (`LLP 1183.008.008`)

- Remains gated on the Mac Wasm-interpreter frame-budget trial (`H2`: ≤ 8.3 ms p95 at 60 Hz) and iOS standalone game host; out of scope for this pass.

### D5. Strict zero-cost release containment (P9)

- `game/session`: all reload state, `Origin` adopt hook, and methods gated behind `#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]` (0 bytes in release Wasm, zero Cargo features).
- `game/web`: dev-reload Wasm exports gated behind `#[cfg(all(target_arch = "wasm32", debug_assertions))]` and listed in `CHECK_ONLY.exports`; browser coordinator/worker live in `game/dev/` (0 shipped JS bytes in `game/web/`).
- `game/native`: `--reload-stdio` and `game/native/src/reload.rs` gated behind `#[cfg(debug_assertions)]` with zero new release dependencies (0 bytes in release native binaries).

---

## 2. Synchronized amendments

Landed alongside this RFC:

- **LLP 1029.000:** Marked `**Superseded by:** LLP 1229`.
- **LLP 0000:** Added row for `LLP 1229` in the published table.
- **LLP 1172.010:** Amends `E2` in place (preserving property id `E2`) to withdraw the 2 s live replacement requirement for app Rust data crates and updates §7's `E2` measurement row to cite `LLP 1229` and `LLP 1183.009`.
- **LLP 1206:** Updates §1.1b (both Mechanisms and How it is checked) to cite Contract/TypeScript live reload for apps and whole-instance Rust reload for games (`LLP 1183.009`, `LLP 1229`).
- **rules/DEFERRED.md:** Records live replacement of app Rust data crates as out of beta scope per `LLP 1229`.

---

## 3. Falsification gate

- `1229/no-in-process-native-patching`: `bun test game/dev/tests/reload-policy.test.mjs` passes on the real tree and refuses seeded non-allowlisted `libloading`/`dlopen` dependencies and patching hooks.
- `1229/game-session-staged-adopt`: `cargo test --manifest-path game/Cargo.toml -p exact-game-core -p exact-game-session -p exact-game-playtest` passes Laws 3, 6, 12, 13, zero-row schema evolution classification, `held_moves` fork settling, and all seeded fault tests (`setup` panic during adopt, premature staged delivery, paused probe unpausing, skipped held-input release, recorder starting on carried save).
- `1229/game-whole-instance-reload`: `bun test game/dev/tests/snapshot.test.mjs game/dev/tests/loop.test.mjs` plus `cargo test --manifest-path game/Cargo.toml -p exact-game-native` exercise fixed-path snapshots, workspace-member and standalone builds, `continued`/`restored`/`restarted` outcomes, compile/panic/hang abandon, `back` rollback, supersede-on-mid-build-edit, quiet-loop zero-read checks, and live desktop + web reload transactions.
- `1229/zero-release-dev-reload-bytes`: `game/web/tests/bytes.test.mjs`, `assertNoDeliveryQueue`, and `CHECK_ONLY` export refusal (`DevCallExported`) hold with zero delivery byte delta on `bytes-recorded.json`, and `cargo test --release --manifest-path game/Cargo.toml -p exact-game-native --test links` confirms zero reload code linked in release native binaries.
