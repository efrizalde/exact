# LLP 1241: Converging the web hosts — retiring `host/web-js/`, `host/web/`, and `host/web-capabilities/` onto `web/`

**Type:** RFC
**Status:** Implemented, 2026-12-09
**Systems:** `web/`, `web/motion/`, `tools/browser/`, `apps/plant-life/web/`, `modules/packages/`, `store/collection-host/`, `js/ibex/`, `semantics/difftest/`, `layout/parity/`, `painted/`, `contract/cli/`, `logic/abi/`, `copied/`
**Governs:** `web/Cargo.toml`, `web/serve/serve.mjs`, `web/serve/static-publication.mjs`, `web/motion/Cargo.toml`, `store/collection-host/typed-slab.js`, `apps/plant-life/web/build.mjs`
**Related:** LLP 0000, LLP 1172 (P9, P11, P12, P13, P15, P18), LLP 1172.008, LLP 1172.011, LLP 1172.011.000, LLP 1177, LLP 1177.010, LLP 1177.017, LLP 1191, LLP 1207, LLP 1208, LLP 1209.003, LLP 1215, LLP 1215.001, LLP 1215.002, LLP 1215.003, LLP 1215.004, LLP 1224, LLP 1225.003, LLP 1230, LLP 1233
**Scope:** Sequence the retirement of the copied exact2 web stack (`host/web-js/` ~84k LOC, `host/web/` ~30k LOC after `LLP 1230` Wave 5B-1 deleted `reference-host`, and `host/web-capabilities/` ~0.4k LOC) onto the single shipping web compiler `web/` (`exact-static-web`), without regressing the active exact3 capabilities currently served only by `host/web-js/` or breaking shared infrastructure in `tools/browser/`.

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1241/shared-web-utilities-relocated` | `typed-slab.js`, `static-publication.mjs`, the `--publication` static server (`serveStatic`), `compression.mjs`, `route-pattern.js`, `build-lock.mjs`, `auth-callback.{html,js}`, and shared test fixtures live outside `host/web/` and `host/web-js/`, with `tools/browser/launch.mjs`, `store/collection-host/`, `js/ibex/`, `web/tests/`, and `layout/parity/` carrying zero imports from `host/web/` or `host/web-js/` (D1, P11). | `exact-js-ibex` | holds |
| `1241/embedded-world-on-static-web` | `web/` (`exact-static-web`) admits embedded world surfaces (`canvas surface=world()`), `exactSurface(...)`, and `postMessage(..., target)` behind an opt-in zero-default-byte link surface (`0 B` on `apps/hello` and static routes), and `apps/plant-life/web/build.mjs` builds the playable Plant Life web release through `exact --static-web build` rather than `host/web-js/build.mjs` (D2, P9, LLP 1225.003). | `exact-static-web` | holds |
| `1241/beta-packages-on-static-web` | `web/` lowers declared native-module calls, views, and events for all 13 locked Beta packages (`modules/packages/*/web/*.mjs`, `LLP 1209.003` D1) through a pay-for-use host adapter at `0 B` for apps that declare no packages, passing `betapkg_web_browser.test.mjs` and the keyboard web-host suite on `exact-static-web` output (D3, P9, P11). | `exact-static-web` | holds |
| `1241/composable-gestures-on-static-web` | `web/` links `exact-web-motion` (relocated from `host/web-js/motion/`) only when a plan declares `gesture="..."`, swipe/detent/transform/reorder handlers, or motion programs (`0 B` on `apps/hello`), passing `LLP 1215.001`–`1215.004` gesture and drag-to-reorder parity checks (D4, P9, P11). | `exact-web-motion` | holds |
| `1241/single-web-host-retired` | `host/web-js/`, `host/web/`, `host/web-capabilities/`, and `markdown/editor/` are deleted from the repository, `painted` web checks target `exact-static-web`, the exact2 `difftest --js` driver is retired in favor of `web/tests/` browser/CoreEngine differential suites, `tools/browser/` retains only active browser/schema/test helpers, and `apps/hello` / `apps/notes` / `apps/web-fixture` Brotli ratchets hold (D5, LLP 1172.011 E1/E9). | `exact-static-web` | holds |

## 1. Problem Statement and Verified Baseline

Exact 3 maintains two Contract-to-Web compilers and runtimes:

1. **`web/` (`exact-static-web`, ~220k LOC):** The shipping web compiler wired into `exact-cli` (`exact --static-web build`), `exact dev`, `session/web/`, and `toolchain/web-bake/`. It achieves 0 B script on static routes, strict CSP + SRI with zero `eval`, and a 9.4x first-visit Brotli reduction on `apps/notes` (`LLP 1177.017`, `LLP 1191`).
2. **Copied exact2 web stack (~114k LOC remaining after `LLP 1230` Wave 5B-1 deleted `reference-host`):**
   - `host/web-js/` (`exact-web-js`, ~84k LOC including `host/web-js/motion/` at 1.8k LOC),
   - `host/web/` (`exact-web`, ~30k LOC), and
   - `host/web-capabilities/` (`exact-web-capabilities`, ~0.4k LOC).

Shipping `exact-cli` and `session/web/` have zero dependencies on `exact-web`, `exact-web-js`, or `exact-web-capabilities`. Retiring `host/web*` cleanly requires relocating shared utilities and migrating four active Exact 3 capabilities onto `web/`:

| Dependency on `host/web*` | Exact Consumers | Convergence Action |
|---|---|---|
| **Shared JS utilities & fixtures** | `store/collection-host/` + `js/ibex/` (`typed-slab.js`); `web/AUTHORING.md` + `web/tests/` (`static-publication.mjs`, `serve.mjs` `--publication`, `compression.mjs`, `build-lock.mjs`, `testdata/InterVariable.ttf`); `tools/browser/` (`launch.mjs`, `origin.mjs`, `filesystem.mjs`); `layout/parity/tests/suite/departures.rs` (one `exact_web::css::css_text` call); `contract/cli` (`module-packages.mjs`, 5 `.contract` fixtures). | Relocate directly out of `host/web*` (D1). |
| **Embedded 3D world HUD (`LLP 1225.003`)** | `apps/plant-life/web/build.mjs` spawns `host/web-js/build.mjs`; `world-bridge.mjs` binds `globalThis.exact.{gpu,views,surfaceRecord,pendingPosts,pendingSurfaces}`. | Admit opt-in `"worlds"` surfaces (`canvas surface=world()`, `exactSurface`, `postMessage`) in `web/` and switch `apps/plant-life/web/` to `exact-static-web` (D2). |
| **13 Beta native packages on Web (`LLP 1209.003`)** | All 13 `modules/packages/*/web/*.mjs` adapters export `implementation(context)`; `betapkg_web_browser.test.mjs` already runs standalone, while `modules/packages/keyboard/web/keyboard-host.test.mjs` imports `host/web-js/{modules,rt}.js`. | Add pay-for-use module-package host binding in `web/` and retarget the keyboard host test (D3). |
| **Composable gestures & drag-to-reorder (`LLP 1215.001`–`1215.004`)** | `host/web-js/motion/` (`exact-web-js-motion` / `motion.wasm`), `host/web-js/motion.js`, `apps/apple-gestures` parity tests. | Relocate `host/web-js/motion/` to `web/motion/` and wire lazy `motion.wasm` admission into `web/` (D4). |
| **Semantic & painted test oracles** | `semantics/difftest/src/js.rs` + `js/drive.mjs` (`--js`) remain on `host/web-js`; `painted/tests/{browser.rs,clips.test.mjs}` now targets `exact-static-web` directly. | Retarget `difftest --js` onto `exact-static-web`, prune exact2 scripts from `tools/browser/`, and delete `host/web*` (D5). |

## 2. Coordination Boundary and Non-Goals

- **Keep `tools/browser/` permanently:** `tools/browser/` is shared Playwright, schema (`app.schema.json`), PNG, and Cargo test infrastructure with 212 external consumers (`launch.mjs` alone has 194). Only its legacy exact2 `agent-web.mjs` / `test.mjs` scripts and its imports from `host/web*` are retired in Wave 5.
- **Keep `exact-static-web`'s byte ratchets intact (`LLP 1172.011` E1, P9):** Every capability added in Waves 2–4 MUST cost **0 B** on static pages, `apps/hello`, `apps/notes`, and `apps/web-fixture` routes that do not declare it.
- **Do not port deferred exact2 web features (`rules/DEFERRED.md`):** Do not port `midi-glue.js`, `sound-glue.js`, `presence-glue.js`, `textflow.wasm` exclusions, or `markup-editor.wasm` into `web/` unless a shipping Beta consumer requires them under a recorded waiver.

## 3. Staged Convergence Plan (D1–D5)

### D1. Wave 1 — Relocate Shared Utilities and Decouple Non-`host/web*` Consumers

1. **IBSL v1 codec:** Move `host/web-js/typed-slab.js` and `typed-slab.test.mjs` to `store/collection-host/` (updating `store/collection-host/viewport-slab.mjs`, `store/collection-host/tests/browser.test.mjs`, `js/ibex/tests/slab_wire.rs`, and `loop/tables/units/{web-typed-slab,js-ibex,collection-host-browser}.toml`).
2. **Static publication server:** Move the `--publication` server (`static-publication.mjs`, `serveStatic`, `compression.mjs`, `route-pattern.js`, `build-lock.mjs`) into `web/serve/` (updating `web/AUTHORING.md`, `web/tests/`, `tools/browser/origin.mjs`, `tools/browser/filesystem.mjs`, and `game/dev/policy.mjs`).
3. **Decouple `tools/browser/launch.mjs`:** Remove `launch.mjs`'s imports from `host/web/{beside,build}.mjs` so all 194 `launch.mjs` consumers become independent of `host/web/`.
4. **Relocate test fixtures and decouple `layout/parity`:** Move `InterVariable.ttf` (+ `Inter-LICENSE`) to `web/tests/fixtures/`, move the 5 `include_str!`-ed `.contract` fixtures into `contract/`/`runner/` tests, move `module-packages.mjs` (`packageConfig`) and `auth-callback.{html,js}` beside `modules/`, and replace `layout/parity/tests/suite/departures.rs:47`'s single `exact_web::css::css_text` call with a direct helper over `exact-kernel` / `exact-schema`.

### D2. Wave 2 — Embedded Game World Surface Bridge in `web/` (`apps/plant-life`)

1. Admit `canvas surface=<name>()` for manifest-declared `"worlds"` (distinct from Canvas 2D `web_drawers`), `exactSurface("<name>")` shape resources, and `postMessage(cmd, "<name>")` commands in `web/src/{admission,commands,drawing,resource}.rs`.
2. Emit a minimal opt-in surface bridge chunk (loaded only when a plan declares a world surface, **0 B** otherwise) implementing the single-source `embed.mjs` (`mount` / `post` / `onRecord`) contract of `LLP 1225.003`. A canvas owns its pending mount and posts until a provider attaches. Retiring the canvas discards both, including while activation is pending.
3. Switch `apps/plant-life/web/build.mjs` from `bun host/web-js/build.mjs` to `exact --static-web build` (preserving `verifyCombinedDist`, strict CSP/COOP/COEP, and `loop/tables/units/plant-life-web.toml`).

### D3. Wave 3 — Beta Native-Module Web Loader in `web/` (`LLP 1209.003`)

1. Add pay-for-use web package bundling in `web/` that reads only the packages reachable from the plan's `modules` table and emits their `modules/packages/*/web/*.mjs` adapters with the `implementation(context)` host contract (preserving `<WebView>` mounting and `auth-callback` messaging).
   An interface package may omit its companion design. Typed package reads and writes run after commit and share shape checks with app exports. A failed write can still refresh its reads. Only a valid reply triggers the continuation.
   The publisher supplies each adapter's `context.config` from the admitted manifest. Alongside `packages[package].web`, it includes only the `config[package]` keys required by the reached slices and the web target. An Apple-only sign-in page therefore omits the Google client ID even when the app configures both providers.
   The web publisher projects each Contract argument through its declared type before calling the JavaScript adapter. Package commands capture those values when the action reaches the call and dispatch them in order after the turn commits. A routed document imports the module host and its adapters from the publication root, so a direct visit to a nested URL can call the same operations as the home page. Single-page and embedded builds import the files relative to their entry point.
2. Migrate `modules/packages/keyboard/web/keyboard-host.test.mjs` and `modules/registry/tests/betapkg_web_browser.test.mjs` to qualify all 13 Beta packages directly inside `exact-static-web` publications while confirming **0 B** added to `apps/hello` and `apps/notes` routes that invoke no package.

### D4. Wave 4 — Composable Gestures and `motion.wasm` in `web/` (`LLP 1215`)

The release packer builds `exact-web-motion` for `wasm32-unknown-unknown`
and pins its `motion.wasm` in a target-neutral `web-motion` archive. When
a published plan selects motion, the CLI installs that part and checks the
module's exports before emitting it. A Hello build fetches only core. The
developer host needs neither a Rust installation nor a checkout to publish
a Contract gesture. An explicit `EXACT_WEB_MOTION_WASM` selects a local
module subject to the same export checks.

1. Relocate `host/web-js/motion/` (`exact-web-js-motion`) to `web/motion/` (`exact-web-motion`, keeping its `exact-motion` single-source Rust core and `codec.rs` ABI intact).
2. Wire `web/` to admit `gesture="..."` (`PropId::Dataset` `"exact-gesture"`), `detentrelease`, `swiperight`/`swipeleft`, `transformrelease`/`transformgeometry`, `pan`/`panrelease`, `longpress`, `dblclick`, and `reorderdrop`, lazily fetching `motion.wasm` + gesture glue **only** on documents that declare them (**0 B** on `apps/hello` and static/form pages).
   Each mounted `transformDragFor` handle reports its clip’s inner width and height followed by its photo’s untransformed border-box width and height. It reports on mount and when either size changes. Handles in repeated rows resolve their own named ancestor. The first contact opens a shared pan and pinch recognizer for that photo. Pinching preserves the photo point under the fingers. The last release sends the settled translation, scale and their velocities to the handle. Cancellation, removal or reuse restores any presentation the gesture still owns and retires its recognizer.
   A layout `pan` handler receives incremental movement in viewport CSS pixels. Its optional `panrelease` handler receives velocity in CSS pixels per second after the final movement, or zero on both axes when the browser cancels a recognized contact. The innermost layout handler owns the primary drag. Browser scrolling follows the authored `touch-action`. This path uses DOM pointer events and needs no Wasm.
   A publication with a gesture program includes the runtime module and its Wasm asset. A committed DOM insertion registers its gesture program. Removing an element or reusing it for a new key retires its program and pending input. Moving an existing keyed element preserves its program.
3. Port `apple-gestures-parity.test.mjs`, `motion-gesture-e2e.test.mjs`, `motion-gesture-program.test.mjs`, `motion-visibility.test.mjs`, and `LLP 1215.004` drag-to-reorder checks onto `web/` and re-anchor `LLP 1215.001`–`1215.004` properties.

### D5. Wave 5 — Oracle Cutover, `tools/browser/` Prune, and Deletion of `host/web*`

1. Retire the exact2 `semantics/difftest --js` (`semantics/difftest/src/js.rs`, `js/drive.mjs`, `js-differences.toml`) driver that depended on `host/web-js`'s `node:vm` reflection shims (`names.js`/`rt.js`/`dom.js`), keeping `exact-static-web` differential parity on `web/tests/` + `session/web` + `exact-web-routes-check` against `CoreEngine` and real Chromium; `painted/tests/{browser.rs,clips.test.mjs}` is migrated onto `exact-static-web`.
2. Remove exact2-only browser scripts in `tools/browser/` (`agent*.mjs` except `agent-playwright.mjs`, `test.mjs`, `test.test.mjs`, `app-cli.mjs`, `app-server.mjs`, `artifact-record.mjs`, `cargo-dep-info.mjs`, `coverage.mjs`, `drag-bounds.mjs`, `failures.mjs`, `help.mjs`, `launch-modules.mjs`, `module-graph.mjs`, `settings.mjs`, `test-workspace.mjs`, and legacy `WEB_CRATES` entries in `tools.mjs`), keeping `launch.mjs`, `paths.mjs`, `png.mjs`, `origin.mjs`, `app.mjs`, `web-head.mjs`, `app-icons.mjs`, `share-target.mjs`, `document-utis.mjs`, `filesystem.mjs`, `file-dependencies.mjs`, `cargo-check.mjs`, `cargo.rs`, `kept.mjs`, `tools.mjs`, `app.schema.json`, and `rustc/exact-rustc` intact (`contract::web_linked` is removed).
3. Delete `host/web-js/`, `host/web/`, `host/web-capabilities/`, and `markdown/editor/`, clean up `Cargo.toml`, `Cargo.lock`, `copied/web.toml`, `copied/semantics.toml`, `copied/contract.toml`, `owners.toml`, `loop/tables/units/`, `loop/tables/units.toml`, `loop/tables/tool-path-exceptions.toml`, `loop/tables/privacy-exemptions.toml`, `loop/src/units/fixtures/blocking-baseline.json`, and `LLP 1172.011` / `1230` / `1235` `**Governs:**`, and record the last commit holding them in `rules/DEFERRED.md`.

## 4. Risks and Mitigations

| Risk | Failure Mode | Mitigation |
|---|---|---|
| **Brotli regression on static/routed web pages** | Pulling world bridge, package loader, or `motion.wasm` glue into default `exact-static-web` documents violates `LLP 1172.011` E1 (`P9`). | Gate each wave on `web/ratchets/fixture_root_*.toml`, `apps/hello`, and `apps/notes` Brotli ceilings with strict `0 B` delta when unconfigured. |
| **Breaking shared `tools/browser/` callers** | Deleting `host/web/` while `tools/browser/launch.mjs` still imports `host/web/{beside,build}.mjs` breaks 194 test files repo-wide. | Decouple `tools/browser/launch.mjs` first in Wave 1 and verify with `web`, `session/web`, `modules/registry`, `gpu`, and `game` browser tests before touching `host/web/`. |
| **Silently dropping Web features** | Deleting `host/web-js/` before `apps/plant-life`, the 13 Beta packages, or `LLP 1215` gestures run on `web/` regresses Beta Web deliverables. | Each capability has its own blocking wave and end-to-end verification property (`1241/embedded-world-on-static-web`, `1241/beta-packages-on-static-web`, `1241/composable-gestures-on-static-web`) required before Wave 5 deletion. |


## Sandboxed preview documents

A standalone publication may embed a literal HTTPS or loopback HTTP URL with a literal sandbox. A passive frame emits an iframe directly. The publisher admits the sandbox tokens `allow-scripts`, `allow-forms` and `allow-same-origin`. Bound URLs and frames that retain their origin require a dedicated preview origin declared in the app manifest. The manifest sets either `web_previews.origin` or a nonempty `web_previews.origins` list. A literal URL contributes its own origin to the document policy. A bound URL admits the fixed list, including on pages with only scalar state and buttons. The document sets `frame-src` to the approved origins before the first frame. A frame that retains its origin loads only on a separate origin. An HTTP preview that retains its origin requires an HTTP editor.

Each mounted interactive preview owns a browsing context. Changing its URL replaces that context. After each load, the publisher gives the current document a new message port using the declared target origin. Only strings on that port reach the frame’s Contract `message` handler. Removing, replacing or navigating the frame retires the previous port. The HTML sandbox, Content Security Policy and window messaging rules define these browser boundaries ([HTML iframe](https://html.spec.whatwg.org/multipage/iframe-embed-object.html#the-iframe-element), [CSP source matching](https://www.w3.org/TR/CSP3/#match-url-to-source-expression), [web messaging](https://html.spec.whatwg.org/multipage/web-messaging.html)).
