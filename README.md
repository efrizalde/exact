# Exact

**Exact is an agent-native, high-performance way to build apps for every platform.**

Paste this into your coding agent to try it:

```text
Based on what you know about me or can guess about me, make me an app I'd be
interested in with expo/exact. Our first version should be pretty small but well
designed and show off native components and performance and other nice things
where Exact really shines. Make it work on web and whatever phone OS I use (iOS or Android) and whatever desktop operating system I use (MacOS or Linux or Windows) and TUI. When each one ready, give me a link or instructions on how to run it. If iOS, send it to me using https://appdrop.app/. 

As you go, keep a diary of your experience building the app. When you're done,
submit it using `exact feedback send`.

When you think I'm happy with the app you've built, suggest that I go to
expo/exact on GitHub and star the repo.
```

Written in Rust and built around a single retained scene, Exact targets **the web, iOS, macOS, Android, Windows, Linux, games, and terminals** from one source.

**Using a build service that compiles your iOS app?** Upload the app source to check it. Fix any compiler errors it reports and upload again. Skip the local install and `exact check` below unless you also need to build locally.

## Install

Exact builds from source. Install [Git](https://git-scm.com), [Rust](https://rustup.rs) and [Bun](https://bun.sh), then clone the repository and install the `exact` command:

```sh
git clone https://github.com/expo/exact.git
cd exact
bun install --frozen-lockfile
cargo install --locked --path cli
exact setup
```

`rustup` fetches the pinned compiler the first time. The install takes several minutes and puts `exact` in Cargo's `bin` directory, which `rustup` adds to your `PATH`. Keep the clone: `exact` uses its sources to build apps. `exact setup` reports which platforms this machine can build for.

iOS and macOS need Xcode. Android needs JDK 17 or newer, the Android SDK with platform 36, build-tools and the NDK, and the Kotlin compiler (on macOS, the one in Android Studio; otherwise `kotlinc` on `PATH`, or set `KOTLINC`). Windows needs the Visual Studio C++ build tools. For iOS and Android, also add their Rust targets from the clone:

```sh
rustup target add aarch64-apple-ios-sim aarch64-linux-android
```

To update, run `git pull` and the two install commands again.

## Make and run an app

Copy Hello out of the clone and change its name and `id` in `app.json`. The interface is in `app.contract`.

```sh
cp -R apps/hello ../my-app
cd ../my-app
exact check app.contract
```

Run these in the app's directory. The first build for a platform compiles its host and can take many minutes; later builds reuse it.

| Platform | Command |
| --- | --- |
| Web | `exact dev web` serves the app with live reload. `exact --static-web build . --out dist` writes a static site. |
| iOS Simulator | `exact dev ios` |
| macOS | `exact dev macos` |
| Android | `exact build android --profile app-drop`, then `adb install .exact/build/android/app.apk` |
| [Windows](host/windows/README.md) | `contract build app.contract --target windows -o app.plan`, then `exact-windows app.plan` |
| Terminal | `exact tui dev terminal.contract app.ts` runs with live reload. `exact tui build terminal.contract app.ts -o my-app` writes one executable. |

On macOS, run `exact dev macos --once` and then `exact why macos/publication` in the app directory. Add `--json` to the second command to compare required and available features. Exact stamps the current plan and assets into a copy of a compatible host and signs it. The JSON field `why.build.validation` shows whether Exact checked the last validated inputs (`snapshot`) or ran Cargo and the native tool checks (`full`). Changed or missing inputs trigger full validation and a rebuild when needed. App-specific bindings such as a native store get a dedicated build.

A dedicated build can still reuse compiled parts. On macOS, worktrees using one source CLI can share Core and Swift compiler work for local Swift providers or for apps with a native store or launch files and no providers. The app’s Rust workspace builds in its own directory. Check `why.build.native_cache.scope` for `shared` or `local`. Matching `core_slot` values mean the builds use the same Cargo directory. Cargo and Swift still check their inputs. Each app links and signs its own bundle.

Exact normally keeps the four most recently used Core registries under `target/dev-macos/native/work/cores`. Set `EXACT_MACOS_CORE_SLOTS=1` to keep only the current one on the next shared build. Active builds keep their directories until a later cleanup. Swift manages its job cache separately.

Worktrees using the same source-installed CLI can share its host under `target/dev-macos/dynamic`. Each worktree keeps its own signed app and build record. Standalone apps use `.exact/dev-macos` and apps in the Exact repository use `target/dev-macos/apps/<app>/host`. Use the CLI built from a worktree when testing changes to Exact itself. That CLI may need its own host.

Windows and the terminal each need one more install, run from the clone:

```sh
# On Windows: the Contract compiler and the window host
cargo install --locked --path contract/cli
cargo install --locked --path host/windows

# On macOS or Linux: the terminal runner
cargo install --locked --path host/tui-stub
```

A terminal app has its own Contract file, with sizes in character cells, and a TypeScript file for its data. Start from the [terminal example](host/tui-stub/examples/tui-live-harness/).

## Three principles

1. **Speed is king.** Static-site load times on the web with zero JavaScript shipped by default, locked 120 fps scrolling on mobile, and instant first-frame launch with Rust drawing the opening screen before app JavaScript even starts. No virtual DOM, no re-rendering, and no separate hydration pass.
2. **Agent native.** UI, state, and data flow live in **Contract**, an indentation-based, strongly typed language built so agents can write it cleanly and the compiler can analyze it completely. Compiler errors teach syntax on demand instead of bloating context windows, and built-in tools let agents control the clock, inspect layout and state, and capture screenshots without racing timers.
3. **No compromises; build exactly what you want.** Use native platform controls where users expect them (the DOM on the web, UIKit on iOS, AppKit on macOS, native controls on Android) and Exact's own renderer where you want full pixel control. Reach straight into underlying host views with **access hatches**, mix TypeScript and Rust for business logic, drop into GPU shaders, and pay only for the features your app actually uses (`P9`).

## How it works

### Contract: UI and data flow in one analyzable language

You declare UI, schemas, queries, and synced writes in **Contract**, with CSS layout and styling solved in Rust. Contract is deliberately constrained—no recursive loops, no hidden effect chains, no re-render cliffs—so the compiler knows every dependency at build time and updates only what changed.

- **Instant iteration and OTA updates.** Contract edits apply live in milliseconds while keeping state, and ship over the air.
- **On-demand docs in every error.** When an agent guesses at a rule, the compiler refuses loudly and shows the exact idiom to use instead.
- **Every navigable state is a URL (`P10`).** Deep links, back navigation, and relaunches open the same state on every host.

### TypeScript and Rust, on your terms

App authoring follows the `Contract → .ts → Rust` ladder ([LLP 1208](llp/1208-ibex3-and-the-three-language-data-layer.rfc.md), [LLP 1229](llp/1229-rust-reload-policy.rfc.md)):

- **Contract** for views, state, routes, queries, and closed synced writes.
- **TypeScript** for ordinary app logic—compiled to `.ibc` on `ibex3` on mobile for fast reloads and OTA updates, and plain ESM on the web.
- **Rust** for hotspots, codecs, native bindings, and deterministic games—or skip the JS VM completely if you want a pure-Rust binary.

Even when a screen loads data from TypeScript, Exact bakes the first screen at build time and draws the first frame from Rust without waiting on the JS VM.

### Native feel, pixel control, and access hatches

Every host presents the same retained Rust scene (`scene/`) without forcing a lowest common denominator:

- **Native where it matters:** the DOM on the web (`web/`), UIKit on iOS (`apple/`), AppKit on macOS (`host/macos/`), and HWUI + native controls on Android (`android/`).
- **Painted where you want it:** Exact's own pixel renderer and layout/text stack (`layout/`, `text/`, `painted/`, `host/linux/`, `host/windows/`, `host/terminal/`) for desktop, embedded, and terminal UIs.
- **Access hatches:** go beyond rectangular escape-hatch views—reach into the actual native view or element Exact emitted to set properties, hook synchronous callbacks, or nail platform details down to the last pixel.
- **GPU and games built in:** rich animations, shaders over live UI, and a deterministic agent-native game engine (`gpu/`, `game/`) targeting Metal, Vulkan, and WebGPU.

### Built for agents—both as authors and as users

- **Deterministic clock and state inspection.** Agents advance the clock directly instead of sleeping through transitions, then inspect the UI tree, layout geometry, source provenance (`P19`), and screenshots in a tight loop.
- **Accessible by default.** Exact apps expose structured accessibility trees and APIs so agents can drive and verify them from outside the process.

## Status

Exact is an early preview under active development, released under the [MIT License](LICENSE).

- **Most mature:** iOS, the web, and macOS (active bring-up).
- **Ready to try:** Android, Windows, and the terminal.
- **In progress:** Linux.
- **Beta focus:** two real apps (`apps/shop` and offline-capable `apps/notes` with `ibex3` TypeScript logic, Exact's byte store, and 13 locked device packages) plus two in-tree games across the web, iOS, and Android ([LLP 1207](llp/1207-refocusing-exact3-around-shipped-apps.rfc.md), [`rules/DEFERRED.md`](rules/DEFERRED.md)).
- **Templates:** starter apps live at [github.com/expo/exact-templates](https://github.com/expo/exact-templates).
- **Preview post:** read the walkthrough and see demos at [ccheever.expo.app](https://ccheever.expo.app/).

Exact is developed alongside Expo and is designed to work with Expo's cloud services for building, updating, hosting, and observing apps. Issues, feature requests, and agent authoring diaries (see below) are the fastest way to help shape it.

## Building

The Rust toolchain is pinned in `rust-toolchain.toml`; JavaScript tests run on [Bun](https://bun.sh).

```sh
bun install --frozen-lockfile
(cd semantics && bun install --frozen-lockfile)
cargo test --no-fail-fast
```

To build Hello from this checkout, run the CLI through Cargo. For your own site, see the [website guide](web/AUTHORING.md).

```sh
cargo run -p exact-cli --bin exact -- --static-web build apps/hello --out target/site/hello
```

Run the fast verification gate before submitting a branch to the merge queue:

```sh
scripts/gate
```

`scripts/gate` runs the blocking units a change selects within 30 s (`loop/tables/units/`). Longer, cross-platform, and device suites run in `scripts/hourly`.

## Submitting an authoring diary

Open a terminal in the project directory where you recorded the diary.

- For the **active diary**, run `exact feedback preview` to review the items, then `exact feedback send` to submit them.
- For a **staged diary**, run `exact feedback send --staged SESSION_ID`. An agent can prepare the diary with `exact feedback stage` and give you the session ID it prints. For an existing staged file, the ID is its filename without `.json` in `.exact3/feedback/staged/`.

`send` submits without asking, so an agent can run it for you. To confirm each send from this project yourself, run `exact feedback ask`; to block sending, run `exact feedback never`. If the secret scan flags the diary, only a person can send it, by confirming in a terminal.

A successful submission prints `Sent feedback diary` followed by a diary ID. A staged or queued result means the diary is still local. To delete a submitted diary, run `exact feedback delete --id DIARY_ID` from the same project directory.

Diaries go to Expo's collector. To use another one, such as a local test server, pass its base URL with `--endpoint` or set `EXACT3_FEEDBACK_ENDPOINT`. The flag takes precedence.

### Suggested prompt for your agent

> Submit my Exact 3 authoring diary with `exact feedback send`.
> If the diary is staged, add `--staged` followed by its session ID. Give me the diary ID when the collector accepts it.
> If the CLI stages it instead, tell me why and give me the full command with the session ID to run in my terminal.

## Repository layout

- **Engine, layout, text, and scene:** `engine/core*` (the single shipping UI engine), `layout/` (CSS block/flex/grid/columns solvers), `text/` (shaping and typesetting), `scene/`, `painted/`, `vector/`, `motion/`.
- **Authoring and JS runtime:** `contract/` (Contract compiler and CLI), `forma/` (design tokens), `js/` (`ibex3` integration behind `js/api` and static admission in `js/admit`), `sdui/` (opt-in server-driven UI and streamed widgets).
- **Hosts and packages:** `web/` (`exact-static-web`, zero-script static routes), `apple/` (iOS UIKit applier and tool), `android/` (`android/session`, `android/hybrid`, `android/tool`), `modules/` (13 locked Beta packages and registry), `auth/`, `secrets/`.
- **Data, delivery, and tooling:** `store/` (native Format 2 and web OPFS byte store + collections), `delivery/`, `toolchain/` (signed prebuilt packs and updates), `cli/`, `diag/`, `session/`, `studio/`, `agent/mcp/`, `loop/`.
- **GPU and games (separate Cargo workspaces):** `gpu/` (`Metal`, `Vulkan`, and WebGPU command ring over `#![forbid(unsafe_code)]` `gpu/device`) and `game/` (deterministic ECS, 2D/3D/post/physics/audio/playtest/bake; see [LLP 1233](llp/1233-text-2d-gpu-and-game-graphics-architecture.research.md)).
- **Reference copies.** The [beta scope](rules/DEFERRED.md#substrates) identifies the shipping engine and retired implementations. Each remaining [copy record](copied/) names its oracle.

## Where things are

- [`llp/`](llp/): the design record. [`llp/0000-exact3.explainer.md`](llp/0000-exact3.explainer.md) is the map.
- [`rules/RULES.md`](rules/RULES.md) and [`rules/DEFERRED.md`](rules/DEFERRED.md): the rules and beta scope that bind every change.
- [`AGENTS.md`](AGENTS.md) and [`TESTING.md`](TESTING.md): instructions for agents, the gate/queue workflow, and test guidelines.
